use fixed_decimal::Decimal as IcuDecimal;
use icu::datetime::options::TimePrecision;
use icu::datetime::preferences::HourCycle as IcuHourCycle;
use icu::datetime::{
    fieldsets::{T, YMD, YMDE},
    DateTimeFormatter, DateTimeFormatterPreferences, NoCalendarFormatter,
};
use icu::decimal::options::DecimalFormatterOptions;
use icu::decimal::DecimalFormatter;
use icu::plurals::{PluralOperands, PluralRules};

use crate::data::{icu_locale, pack_corrupt, CldrPack, LocaleData, Zone};
use crate::decimal::{render_digits, Decimal};
use crate::elements::{
    civil_from_days, split_utc, DateStyle, HourCycle, Instant, NumberStyle, PluralCategory,
    TimeStyle,
};
use crate::error::{Error, ErrorCode, Result};

pub(crate) enum PluralInput<'a> {
    Int64(i64),
    Decimal(&'a Decimal),
}

pub(crate) fn format_number(
    pack: &CldrPack,
    locale_tag: &str,
    locale: &LocaleData,
    value: &Decimal,
    style: NumberStyle,
    precision: u8,
    currency: Option<&str>,
) -> Result<String> {
    if precision > 9 {
        return Err(Error::new(
            ErrorCode::InvalidArgument,
            "precision must be between 0 and 9",
        ));
    }
    let currency_format = match style {
        NumberStyle::Currency => {
            let code = currency.ok_or_else(|| {
                Error::new(
                    ErrorCode::InvalidArgument,
                    "currency style requires an ISO 4217 code",
                )
            })?;
            if code.len() != 3 || !code.chars().all(|ch| ch.is_ascii_uppercase()) {
                return Err(Error::new(
                    ErrorCode::InvalidArgument,
                    "currency code must be three uppercase letters",
                ));
            }
            Some(locale.currencies.get(code).ok_or_else(|| {
                Error::new(
                    ErrorCode::InvalidArgument,
                    "currency code is not available in the pinned data",
                )
            })?)
        }
        NumberStyle::Decimal | NumberStyle::Percent => {
            if currency.is_some() {
                return Err(Error::new(
                    ErrorCode::InvalidArgument,
                    "currency code is only valid for currency style",
                ));
            }
            None
        }
    };

    // C-36: percent scales by exactly 100 before rounding; the decimal base is
    // always formatted through ICU4X.
    let scaled;
    let source = if matches!(style, NumberStyle::Percent) {
        scaled = value.scale_pow10(2)?;
        &scaled
    } else {
        value
    };
    let (integer, fraction) = source.round_abs(precision);
    let mut fraction_len = fraction.len();
    while fraction_len > 0 && fraction[fraction_len - 1] == 0 {
        fraction_len -= 1;
    }
    let is_zero = integer.iter().all(|&digit| digit == 0) && fraction_len == 0;
    let negative = source.is_negative() && !is_zero;

    let mut unsigned = render_digits(&integer);
    if fraction_len > 0 {
        unsigned.push('.');
        unsigned.push_str(&render_digits(&fraction[..fraction_len]));
    }

    let icu_locale = icu_locale(locale_tag)?;
    let formatter = DecimalFormatter::try_new_with_buffer_provider(
        &pack.provider,
        (&icu_locale).into(),
        DecimalFormatterOptions::default(),
    )
    .map_err(|_| pack_corrupt())?;
    let number = formatter.format_to_string(&parse_icu_decimal(&unsigned)?);
    let (sign_prefix, sign_suffix) = if negative {
        sign_affixes(&formatter)
    } else {
        (String::new(), String::new())
    };

    Ok(match style {
        NumberStyle::Decimal => format!("{sign_prefix}{number}{sign_suffix}"),
        NumberStyle::Percent => {
            format!("{sign_prefix}{number}{sign_suffix}{}", locale.percent)
        }
        NumberStyle::Currency => {
            let format = currency_format.expect("validated above");
            if format.prefix {
                format!("{sign_prefix}{}{number}{sign_suffix}", format.symbol)
            } else {
                format!("{sign_prefix}{number}{sign_suffix} {}", format.symbol)
            }
        }
    })
}

fn parse_icu_decimal(text: &str) -> Result<IcuDecimal> {
    text.parse::<IcuDecimal>().map_err(|_| {
        Error::new(
            ErrorCode::InvalidArgument,
            "number cannot be represented for formatting",
        )
    })
}

/// Extracts the CLDR minus sign affixes for a locale from the ICU4X
/// formatter itself, so currency composition keeps the data-driven sign.
fn sign_affixes(formatter: &DecimalFormatter) -> (String, String) {
    let Ok(positive) = "1".parse::<IcuDecimal>() else {
        return ("-".to_string(), String::new());
    };
    let Ok(negative) = "-1".parse::<IcuDecimal>() else {
        return ("-".to_string(), String::new());
    };
    let rendered_positive = formatter.format_to_string(&positive);
    let rendered_negative = formatter.format_to_string(&negative);
    if let Some(prefix) = rendered_negative.strip_suffix(&rendered_positive) {
        (prefix.to_string(), String::new())
    } else if let Some(suffix) = rendered_negative.strip_prefix(&rendered_positive) {
        (String::new(), suffix.to_string())
    } else {
        ("-".to_string(), String::new())
    }
}

pub(crate) fn numeric_offset(offset: i64) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let absolute = offset.unsigned_abs();
    let hours = absolute / 3600;
    let minutes = (absolute % 3600) / 60;
    let seconds = absolute % 60;
    // Historical LMT offsets carry seconds; keep them instead of truncating.
    if seconds == 0 {
        format!("{sign}{hours:02}:{minutes:02}")
    } else {
        format!("{sign}{hours:02}:{minutes:02}:{seconds:02}")
    }
}

pub(crate) fn format_date_time(
    pack: &CldrPack,
    locale_tag: &str,
    zone: &Zone,
    instant: Instant,
    date_style: DateStyle,
    time_style: TimeStyle,
    hour_cycle: HourCycle,
) -> Result<String> {
    if date_style.is_none() && time_style.is_none() {
        return Err(Error::new(
            ErrorCode::InvalidArgument,
            "date_style and time_style cannot both be none",
        ));
    }
    let offset = zone.offset_at(instant.seconds);
    let local_seconds = instant.seconds + offset;
    let days = local_seconds.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let (_, (hour, minute, second), _) = split_utc(local_seconds);

    let locale = icu_locale(locale_tag)?;
    let mut prefs: DateTimeFormatterPreferences = (&locale).into();
    prefs.hour_cycle = Some(match hour_cycle {
        HourCycle::H11 => IcuHourCycle::H11,
        HourCycle::H12 => IcuHourCycle::H12,
        HourCycle::H23 => IcuHourCycle::H23,
    });

    let date = icu::calendar::Date::try_new_gregorian(year, month as u8, day as u8)
        .map_err(|_| invalid_civil_fields())?;
    let time = icu::time::Time::try_new(hour as u8, minute as u8, second as u8, 0)
        .map_err(|_| invalid_civil_fields())?;
    let datetime = icu::time::DateTime { date, time };

    macro_rules! render_date_time {
        ($fieldset:expr) => {{
            let formatter =
                DateTimeFormatter::try_new_with_buffer_provider(&pack.provider, prefs, $fieldset)
                    .map_err(|_| pack_corrupt())?;
            formatter.format(&datetime).to_string()
        }};
    }
    macro_rules! render_time {
        ($fieldset:expr) => {{
            let formatter =
                NoCalendarFormatter::try_new_with_buffer_provider(&pack.provider, prefs, $fieldset)
                    .map_err(|_| pack_corrupt())?;
            formatter.format(&time).to_string()
        }};
    }

    let mut rendered = match (date_style, time_style) {
        (DateStyle::None, TimeStyle::None) => unreachable!("validated above"),
        (DateStyle::None, style) => match style {
            TimeStyle::Short => render_time!(T::short().with_time_precision(TimePrecision::Minute)),
            TimeStyle::Medium => {
                render_time!(T::medium().with_time_precision(TimePrecision::Second))
            }
            TimeStyle::Long | TimeStyle::Full => {
                render_time!(T::long().with_time_precision(TimePrecision::Second))
            }
            TimeStyle::None => unreachable!("validated above"),
        },
        (style, TimeStyle::None) => match style {
            DateStyle::Short => render_date_time!(YMD::short()),
            DateStyle::Medium => render_date_time!(YMD::medium()),
            DateStyle::Long => render_date_time!(YMD::long()),
            DateStyle::Full => render_date_time!(YMDE::long()),
            DateStyle::None => unreachable!("validated above"),
        },
        (date_style, time_style) => {
            let time_precision = if matches!(time_style, TimeStyle::Short) {
                TimePrecision::Minute
            } else {
                TimePrecision::Second
            };
            match date_style {
                DateStyle::Short => {
                    render_date_time!(YMD::short().with_time(time_precision))
                }
                DateStyle::Medium => {
                    render_date_time!(YMD::medium().with_time(time_precision))
                }
                DateStyle::Long => render_date_time!(YMD::long().with_time(time_precision)),
                DateStyle::Full => render_date_time!(YMDE::long().with_time(time_precision)),
                DateStyle::None => unreachable!("validated above"),
            }
        }
    };
    // Long and full time styles carry zone information, and a repeated wall
    // time always needs the numeric offset to stay unambiguous.
    let folded = zone.is_folded(instant.seconds);
    if folded || matches!(time_style, TimeStyle::Long | TimeStyle::Full) {
        let offset_text = numeric_offset(offset);
        if !rendered.ends_with(&offset_text) {
            rendered.push(' ');
            rendered.push_str(&offset_text);
        }
    }
    Ok(rendered)
}

fn invalid_civil_fields() -> Error {
    Error::new(
        ErrorCode::InvalidInstant,
        "instant is outside the supported calendar range",
    )
}

pub(crate) fn select_plural_category(
    pack: &CldrPack,
    language: &str,
    input: &PluralInput<'_>,
) -> Result<PluralCategory> {
    let locale = icu_locale(language)?;
    let rules =
        PluralRules::try_new_cardinal_with_buffer_provider(&pack.provider, (&locale).into())
            .map_err(|_| pack_corrupt())?;
    // C-35: selection uses the exact value; ICU4X derives the operands from it.
    let operands = match input {
        PluralInput::Int64(value) => PluralOperands::from(*value),
        PluralInput::Decimal(value) => PluralOperands::from(&value.to_fixed_decimal()?),
    };
    Ok(crate::data::plural_category_from_icu(
        rules.category_for(operands),
    ))
}
