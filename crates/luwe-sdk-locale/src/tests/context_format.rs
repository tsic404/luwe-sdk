use crate::context::create_with_root;
use crate::elements::{DateStyle, NumberStyle, TimeStyle};
use crate::error::ErrorCode;
use crate::Decimal;
use crate::Instant;

fn context(
    root: &std::path::Path,
    preferences: &[&str],
    region: &str,
    zone: &str,
    hour_cycle: &str,
    cldr: &str,
    tzdb: &str,
) -> crate::LocaleContext {
    create_with_root(root, preferences, region, zone, hour_cycle, cldr, tzdb)
        .expect("context should be created")
}

#[test]
fn resolves_language_chain_and_rejects_invalid_context_input() {
    let root = super::data_root();
    let ctx = context(
        &root,
        &["zh-Hans-CN", "en"],
        "CN",
        "Asia/Shanghai",
        "h23",
        "48.2.3",
        "2024a",
    );
    assert_eq!(ctx.resolved_languages(), ["zh-Hans-CN", "zh-Hans", "en"]);
    assert_eq!(ctx.data_versions().locale_data_version, "48.2.3");
    assert_eq!(ctx.data_versions().tzdb_version, "2024a");

    let extension_ctx = context(
        &root,
        &["en-Latn-US-x-private"],
        "US",
        "UTC",
        "h12",
        "48.2.3",
        "2024a",
    );
    assert_eq!(extension_ctx.resolved_languages(), ["en"]);

    let canonical_ctx = context(
        &root,
        &["ZH-hans-cn", "EN"],
        "CN",
        "UTC",
        "h23",
        "48.2.3",
        "2024a",
    );
    assert_eq!(
        canonical_ctx.resolved_languages(),
        ["zh-Hans-CN", "zh-Hans", "en"]
    );

    let error =
        create_with_root(&root, &["not_a_tag"], "CN", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidLanguageTag);

    let error =
        create_with_root(&root, &["zz"], "CN", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedLanguage);

    let error = create_with_root(&root, &[], "CN", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedLanguage);

    let error = create_with_root(&root, &["en"], "C", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRegion);

    let error = create_with_root(
        &root,
        &["en"],
        "US",
        "Mars/Olympus",
        "h23",
        "48.2.3",
        "2024a",
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidTimeZone);

    let error =
        create_with_root(&root, &["en"], "US", "UTC", "h23", "2099.1", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::DataVersionUnavailable);

    let error =
        create_with_root(&root, &["en"], "US", "UTC", "h23", "48.2.3", "2099z").unwrap_err();
    assert_eq!(error.code, ErrorCode::DataVersionUnavailable);
}

#[test]
fn formats_numbers_with_explicit_locale_and_region() {
    let root = super::data_root();
    let en_us = context(&root, &["en"], "US", "UTC", "h23", "48.2.3", "2024a");
    let de = context(
        &root,
        &["de"],
        "DE",
        "Europe/Berlin",
        "h23",
        "48.2.3",
        "2024a",
    );
    let fr = context(
        &root,
        &["fr"],
        "FR",
        "Europe/Berlin",
        "h23",
        "48.2.3",
        "2024a",
    );

    let value = Decimal::parse("1234.5").unwrap();
    let text = en_us
        .format_number(&value, NumberStyle::Decimal, 2, None)
        .unwrap();
    assert_eq!(text.text, "1,234.5");
    assert_eq!(text.language, "en");
    assert_eq!(text.region, "US");
    assert_eq!(text.locale_data_version, "48.2.3");

    let text = de
        .format_number(&value, NumberStyle::Decimal, 2, None)
        .unwrap();
    assert_eq!(text.text, "1.234,5");
    assert_eq!(text.region, "DE");

    let text = fr
        .format_number(&value, NumberStyle::Decimal, 2, None)
        .unwrap();
    assert_eq!(text.text, "1\u{202f}234,5");

    let percent = Decimal::parse("0.045").unwrap();
    let text = en_us
        .format_number(&percent, NumberStyle::Percent, 1, None)
        .unwrap();
    assert_eq!(text.text, "4.5%");
    assert!(!text.text.contains("0.045"));

    let text = en_us
        .format_number(
            &Decimal::parse("2.5").unwrap(),
            NumberStyle::Decimal,
            0,
            None,
        )
        .unwrap();
    assert_eq!(text.text, "2");
    let text = en_us
        .format_number(
            &Decimal::parse("3.5").unwrap(),
            NumberStyle::Decimal,
            0,
            None,
        )
        .unwrap();
    assert_eq!(text.text, "4");

    let negative = Decimal::parse("-1234.5").unwrap();
    assert_eq!(
        en_us
            .format_number(&negative, NumberStyle::Decimal, 2, None)
            .unwrap()
            .text,
        "-1,234.5"
    );

    assert_eq!(
        en_us
            .format_number(&value, NumberStyle::Currency, 2, Some("USD"))
            .unwrap()
            .text,
        "$1,234.5"
    );
    assert_eq!(
        de.format_number(&value, NumberStyle::Currency, 2, Some("EUR"))
            .unwrap()
            .text,
        "1.234,5 \u{20ac}"
    );
    assert_eq!(
        fr.format_number(&value, NumberStyle::Currency, 2, Some("EUR"))
            .unwrap()
            .text,
        "1\u{202f}234,5 \u{20ac}"
    );

    for (style, precision, currency) in [
        (NumberStyle::Decimal, 10, None),
        (NumberStyle::Currency, 2, Some("usd")),
        (NumberStyle::Currency, 2, Some("XXX")),
        (NumberStyle::Decimal, 2, Some("USD")),
    ] {
        let error = en_us
            .format_number(&value, style, precision, currency)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert!(!error.diagnostic.contains("1234"));
    }
}

#[test]
fn formats_dates_and_times_across_dst_folds() {
    let root = super::data_root();
    let en_ny = context(
        &root,
        &["en"],
        "US",
        "America/New_York",
        "h12",
        "48.2.3",
        "2024a",
    );
    let first = Instant::parse("2024-11-03T05:30:00Z").unwrap();
    let second = Instant::parse("2024-11-03T06:30:00Z").unwrap();
    let first_short = en_ny
        .format_date_time(&first, DateStyle::Short, TimeStyle::Short)
        .unwrap();
    let second_short = en_ny
        .format_date_time(&second, DateStyle::Short, TimeStyle::Short)
        .unwrap();
    assert_eq!(first_short.text, "11/3/24, 1:30\u{202f}AM -04:00");
    assert_eq!(second_short.text, "11/3/24, 1:30\u{202f}AM -05:00");
    assert_eq!(first_short.tzdb_version, "2024a");
    assert_eq!(first_short.locale_data_version, "48.2.3");

    assert_eq!(
        en_ny
            .format_date_time(&first, DateStyle::Medium, TimeStyle::Short)
            .unwrap()
            .text,
        "Nov 3, 2024, 1:30\u{202f}AM -04:00"
    );
    assert_eq!(
        en_ny
            .format_date_time(&first, DateStyle::None, TimeStyle::Short)
            .unwrap()
            .text,
        "1:30\u{202f}AM -04:00"
    );

    let before_spring = Instant::parse("2024-03-10T06:59:00Z").unwrap();
    let after_spring = Instant::parse("2024-03-10T07:00:00Z").unwrap();
    assert_eq!(
        en_ny
            .format_date_time(&before_spring, DateStyle::Short, TimeStyle::Short)
            .unwrap()
            .text,
        "3/10/24, 1:59\u{202f}AM"
    );
    assert_eq!(
        en_ny
            .format_date_time(&after_spring, DateStyle::Short, TimeStyle::Short)
            .unwrap()
            .text,
        "3/10/24, 3:00\u{202f}AM"
    );

    let shanghai = context(
        &root,
        &["en"],
        "CN",
        "Asia/Shanghai",
        "h23",
        "48.2.3",
        "2024a",
    );
    assert_eq!(
        shanghai
            .format_date_time(&first, DateStyle::Short, TimeStyle::Short)
            .unwrap()
            .text,
        "11/3/24, 13:30"
    );

    let zh = context(
        &root,
        &["zh-Hans-CN"],
        "CN",
        "Asia/Shanghai",
        "h23",
        "48.2.3",
        "2024a",
    );
    let zh_instant = Instant::parse("2026-06-01T00:30:00Z").unwrap();
    assert_eq!(
        zh.format_date_time(&zh_instant, DateStyle::Medium, TimeStyle::Short)
            .unwrap()
            .text,
        "2026\u{5e74}6\u{6708}1\u{65e5} 08:30"
    );

    for invalid in [
        "2024-02-30T00:00:00Z",
        "2024-01-01T00:00:00",
        "2024-01-01T00:00:60Z",
        "0000-01-01T00:00:00Z",
    ] {
        assert_eq!(
            Instant::parse(invalid).unwrap_err().code,
            ErrorCode::InvalidInstant
        );
    }

    assert_eq!(
        en_ny
            .format_date_time(&first, DateStyle::None, TimeStyle::None)
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
}

#[test]
fn keeps_contexts_isolated_and_thread_safe() {
    use std::sync::Arc;

    let root = super::data_root();
    let en = Arc::new(context(
        &root,
        &["en"],
        "US",
        "UTC",
        "h12",
        "48.2.3",
        "2024a",
    ));
    let de = Arc::new(context(
        &root,
        &["de"],
        "DE",
        "Europe/Berlin",
        "h23",
        "48.2.3",
        "2024a",
    ));
    let value = Decimal::parse("1234.5").unwrap();
    let instant = Instant::parse("2026-06-01T00:30:00Z").unwrap();

    let en_number = en
        .format_number(&value, NumberStyle::Decimal, 1, None)
        .unwrap()
        .text;
    let de_number = de
        .format_number(&value, NumberStyle::Decimal, 1, None)
        .unwrap()
        .text;
    let en_date = en
        .format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
        .unwrap()
        .text;
    let de_date = de
        .format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
        .unwrap()
        .text;
    assert_ne!(en_number, de_number);

    for _ in 0..3 {
        assert_eq!(
            en.format_number(&value, NumberStyle::Decimal, 1, None)
                .unwrap()
                .text,
            en_number
        );
        assert_eq!(
            de.format_number(&value, NumberStyle::Decimal, 1, None)
                .unwrap()
                .text,
            de_number
        );
        assert_eq!(
            en.format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
                .unwrap()
                .text,
            en_date
        );
        assert_eq!(
            de.format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
                .unwrap()
                .text,
            de_date
        );
    }

    let mut preference = String::from("en");
    let borrowed = context(
        &root,
        &[preference.as_str()],
        "US",
        "UTC",
        "h12",
        "48.2.3",
        "2024a",
    );
    preference.clear();
    assert_eq!(borrowed.resolved_languages(), ["en"]);

    std::thread::scope(|scope| {
        for _ in 0..4 {
            let en = Arc::clone(&en);
            let de = Arc::clone(&de);
            let value = value.clone();
            let en_number = en_number.clone();
            let de_number = de_number.clone();
            let en_date = en_date.clone();
            let de_date = de_date.clone();
            scope.spawn(move || {
                assert_eq!(
                    en.format_number(&value, NumberStyle::Decimal, 1, None)
                        .unwrap()
                        .text,
                    en_number
                );
                assert_eq!(
                    de.format_number(&value, NumberStyle::Decimal, 1, None)
                        .unwrap()
                        .text,
                    de_number
                );
                assert_eq!(
                    en.format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
                        .unwrap()
                        .text,
                    en_date
                );
                assert_eq!(
                    de.format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
                        .unwrap()
                        .text,
                    de_date
                );
            });
        }
    });
}

#[test]
fn formats_region_specific_numbers_and_dates() {
    let root = super::data_root();
    let en_us = context(&root, &["en"], "US", "UTC", "h12", "48.2.3", "2024a");
    let en_gb = context(&root, &["en"], "GB", "UTC", "h12", "48.2.3", "2024a");
    let en_de = context(&root, &["en"], "DE", "UTC", "h12", "48.2.3", "2024a");
    let instant = Instant::parse("2024-11-03T12:00:00Z").unwrap();
    let amount = Decimal::parse("1234.5").unwrap();
    let date = |ctx: &crate::LocaleContext, style: DateStyle| {
        ctx.format_date_time(&instant, style, TimeStyle::None)
            .unwrap()
            .text
    };

    // Same language, different region: users expect their regional patterns.
    assert_eq!(date(&en_us, DateStyle::Short), "11/3/24");
    assert_eq!(date(&en_gb, DateStyle::Short), "03/11/2024");
    assert_eq!(date(&en_us, DateStyle::Medium), "Nov 3, 2024");
    assert_eq!(date(&en_gb, DateStyle::Medium), "3 Nov 2024");
    // A region without its own entry falls back to the language entry.
    assert_eq!(
        date(&en_de, DateStyle::Short),
        date(&en_us, DateStyle::Short)
    );

    let number = |ctx: &crate::LocaleContext| {
        ctx.format_number(&amount, NumberStyle::Decimal, 2, None)
            .unwrap()
            .text
    };
    let de_de = context(&root, &["de"], "DE", "UTC", "h23", "48.2.3", "2024a");
    let de_ch = context(&root, &["de"], "CH", "UTC", "h23", "48.2.3", "2024a");
    assert_eq!(number(&de_de), "1.234,5");
    assert_eq!(number(&de_ch), "1'234.5");
    assert_eq!(
        de_ch
            .format_number(&amount, NumberStyle::Decimal, 2, None)
            .unwrap()
            .region,
        "CH"
    );
    assert_eq!(number(&en_us), number(&en_de));

    // Case-insensitive input is normalised; non-ISO codes are rejected.
    let lowered = context(&root, &["en"], "us", "UTC", "h12", "48.2.3", "2024a");
    assert_eq!(
        lowered
            .format_number(&amount, NumberStyle::Decimal, 2, None)
            .unwrap()
            .region,
        "US"
    );
    for region in ["ZZ", "AA", "QQ", "usd"] {
        let error =
            create_with_root(&root, &["en"], region, "UTC", "h12", "48.2.3", "2024a").unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRegion, "region {region}");
    }
}

#[test]
fn maps_the_three_allowed_hour_cycles_at_midnight_and_noon() {
    let root = super::data_root();
    let midnight = Instant::parse("2024-11-03T00:05:00Z").unwrap();
    let noon = Instant::parse("2024-11-03T12:05:00Z").unwrap();
    let render = |cycle: &str, instant: Instant| {
        context(&root, &["en"], "US", "UTC", cycle, "48.2.3", "2024a")
            .format_date_time(&instant, DateStyle::None, TimeStyle::Short)
            .unwrap()
            .text
    };

    // AC-54 / TC-tech-54: h11 is 0-11, h12 is 1-12, h23 is 0-23.
    assert_eq!(render("h11", midnight), "0:05\u{202f}AM");
    assert_eq!(render("h11", noon), "0:05\u{202f}PM");
    assert_eq!(render("h12", midnight), "12:05\u{202f}AM");
    assert_eq!(render("h12", noon), "12:05\u{202f}PM");
    assert_eq!(render("h23", midnight), "00:05");
    assert_eq!(render("h23", noon), "12:05");
}

#[test]
fn renders_shanghai_times_in_the_context_hour_cycle() {
    let root = super::data_root();
    let instant = Instant::parse("2026-06-01T05:30:00Z").unwrap();
    let render = |cycle: &str| {
        context(
            &root,
            &["en"],
            "CN",
            "Asia/Shanghai",
            cycle,
            "49.0.0",
            "2025b",
        )
        .format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
        .unwrap()
        .text
    };
    // 05:30Z is 13:30 in Shanghai; the context hour cycle decides h12/h23.
    assert_eq!(render("h12"), "6/1/26, 1:30\u{202f}PM");
    assert_eq!(render("h23"), "6/1/26, 13:30");
    assert_ne!(render("h12"), render("h23"));
}

#[test]
fn renders_the_decimal_base_from_the_pinned_cldr_blob() {
    let root = super::data_root();
    let de_ch = context(&root, &["de"], "CH", "UTC", "h23", "48.2.3", "2024a");
    let fr = context(&root, &["fr"], "FR", "UTC", "h23", "49.0.0", "2025b");
    let value = Decimal::parse("1234.5").unwrap();
    // Grouping and decimal separators are not in locales.txt: ICU4X reads
    // them from the verified CLDR blob.
    assert_eq!(
        de_ch
            .format_number(&value, NumberStyle::Decimal, 1, None)
            .unwrap()
            .text,
        "1'234.5"
    );
    assert_eq!(
        fr.format_number(&value, NumberStyle::Decimal, 1, None)
            .unwrap()
            .text,
        "1\u{202f}234,5"
    );
}

#[test]
fn rejects_hour_cycles_outside_the_allow_list() {
    let root = super::data_root();
    for value in ["h24", "", "H23", "h11 ", "h"] {
        let error =
            create_with_root(&root, &["en"], "US", "UTC", value, "48.2.3", "2024a").unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument, "value {value:?}");
    }
}

#[test]
fn selects_plural_categories_from_exact_decimal_operands() {
    let root = super::data_root();
    let ctx = context(&root, &["en", "fr"], "US", "UTC", "h12", "48.2.3", "2024a");
    let category = |value: &str, language: &str| {
        let decimal = Decimal::parse(value).unwrap();
        ctx.plural_category(crate::NumberValue::Decimal(&decimal), language)
            .unwrap()
    };

    assert_eq!(category("1", "en"), crate::PluralCategory::One);
    assert_eq!(category("1.0", "en"), crate::PluralCategory::One);
    assert_eq!(category("0.001", "en"), crate::PluralCategory::Other);
    // Huge legal exponents must not overflow the integer operand.
    assert_eq!(category("1e100", "en"), crate::PluralCategory::Other);
    assert_eq!(category("1e6144", "en"), crate::PluralCategory::Other);
    assert_eq!(category("1e100", "fr"), crate::PluralCategory::Many);
    assert_eq!(category("1e-3", "fr"), crate::PluralCategory::One);
    assert_eq!(category("1000000", "fr"), crate::PluralCategory::Many);
    assert_eq!(category("1000001", "fr"), crate::PluralCategory::Other);

    // 34 significant digits are accepted; a 35th is rejected at parse time.
    assert!(Decimal::parse("9999999999999999999999999999999999").is_ok());
    assert!(Decimal::parse("99999999999999999999999999999999999").is_err());

    // The exact value drives the operands ICU4X sees: `0.001` keeps three
    // fraction digits, and huge magnitudes stay non-one without overflow.
    assert_eq!(category("0.001", "fr"), crate::PluralCategory::One);
    assert_eq!(category("1e6144", "fr"), crate::PluralCategory::Many);
    assert_eq!(category("1e6144", "en"), crate::PluralCategory::Other);
}

#[test]
fn renders_shanghai_hour_cycles_in_the_chinese_context() {
    let root = super::data_root();
    // Independent oracle: ICU4X 2.4 NoCalendarFormatter over the pinned
    // CLDR 49.0.0 blob, `T::short().with_time_precision(Minute)` for zh-Hans-CN.
    let render = |cycle: &str, instant: &str| {
        context(
            &root,
            &["zh-Hans-CN"],
            "CN",
            "Asia/Shanghai",
            cycle,
            "49.0.0",
            "2025b",
        )
        .format_date_time(
            &Instant::parse(instant).unwrap(),
            DateStyle::None,
            TimeStyle::Short,
        )
        .unwrap()
        .text
    };
    // 13:30, midnight and noon in Shanghai (UTC+8).
    let afternoon = "2026-06-01T05:30:00Z";
    let midnight = "2026-05-31T16:00:00Z";
    let noon = "2026-06-01T04:00:00Z";

    assert_eq!(render("h23", afternoon), "13:30");
    assert_eq!(render("h12", afternoon), "下午1:30");
    assert_ne!(render("h23", afternoon), render("h12", afternoon));

    // h11 is 0-11, h12 is 1-12 at both boundaries.
    assert_eq!(render("h11", midnight), "上午0:00");
    assert_eq!(render("h12", midnight), "上午12:00");
    assert_eq!(render("h11", noon), "下午0:00");
    assert_eq!(render("h12", noon), "下午12:00");
    assert_eq!(render("h23", midnight), "00:00");
    assert_eq!(render("h23", noon), "12:00");

    for bad in ["h24", "", "H23"] {
        let error = create_with_root(
            &root,
            &["zh-Hans-CN"],
            "CN",
            "Asia/Shanghai",
            bad,
            "49.0.0",
            "2025b",
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument, "hour_cycle {bad:?}");
    }
}

#[test]
fn shows_zone_information_for_long_and_full_time_styles() {
    let root = super::data_root();
    let instant = Instant::parse("2026-06-01T05:30:00Z").unwrap();
    let shanghai = context(
        &root,
        &["en"],
        "CN",
        "Asia/Shanghai",
        "h23",
        "49.0.0",
        "2025b",
    );
    let text = |date: DateStyle, time: TimeStyle| {
        shanghai
            .format_date_time(&instant, date, time)
            .unwrap()
            .text
    };
    assert_eq!(text(DateStyle::None, TimeStyle::Short), "13:30");
    assert_eq!(text(DateStyle::None, TimeStyle::Medium), "13:30:00");
    assert_eq!(text(DateStyle::None, TimeStyle::Long), "13:30:00 +08:00");
    assert_eq!(text(DateStyle::None, TimeStyle::Full), "13:30:00 +08:00");
    assert_eq!(
        text(DateStyle::Medium, TimeStyle::Long),
        "Jun 1, 2026, 13:30:00 +08:00"
    );
    assert_eq!(
        text(DateStyle::Medium, TimeStyle::Full),
        "Jun 1, 2026, 13:30:00 +08:00"
    );
    assert_eq!(
        text(DateStyle::Medium, TimeStyle::Short),
        "Jun 1, 2026, 13:30"
    );
}

#[test]
fn applies_tzdb_rules_beyond_the_compiled_transition_table() {
    let root = super::data_root();
    let ny = context(
        &root,
        &["en"],
        "US",
        "America/New_York",
        "h12",
        "49.0.0",
        "2025b",
    );
    // 2030 summer still follows the DST rule after the explicit table ends.
    let summer = Instant::parse("2030-07-01T12:00:00Z").unwrap();
    assert_eq!(
        ny.format_date_time(&summer, DateStyle::Short, TimeStyle::Short)
            .unwrap()
            .text,
        "7/1/30, 8:00\u{202f}AM"
    );
    // 2030-11-03T06:00Z is the DST end: 05:30Z and 06:30Z share a wall clock.
    let first = Instant::parse("2030-11-03T05:30:00Z").unwrap();
    let second = Instant::parse("2030-11-03T06:30:00Z").unwrap();
    assert_eq!(
        ny.format_date_time(&first, DateStyle::Short, TimeStyle::Short)
            .unwrap()
            .text,
        "11/3/30, 1:30\u{202f}AM -04:00"
    );
    assert_eq!(
        ny.format_date_time(&second, DateStyle::Short, TimeStyle::Short)
            .unwrap()
            .text,
        "11/3/30, 1:30\u{202f}AM -05:00"
    );
    // Asuncion: 2024a keeps DST, 2025b stays at -03:00 permanently.
    let asu_old = context(
        &root,
        &["en"],
        "PY",
        "America/Asuncion",
        "h23",
        "48.2.3",
        "2024a",
    );
    let asu_new = context(
        &root,
        &["en"],
        "PY",
        "America/Asuncion",
        "h23",
        "48.2.3",
        "2025b",
    );
    let asu = Instant::parse("2030-07-01T12:00:00Z").unwrap();
    assert_eq!(
        asu_old
            .format_date_time(&asu, DateStyle::Medium, TimeStyle::Short)
            .unwrap()
            .text,
        "Jul 1, 2030, 08:00"
    );
    assert_eq!(
        asu_new
            .format_date_time(&asu, DateStyle::Medium, TimeStyle::Short)
            .unwrap()
            .text,
        "Jul 1, 2030, 09:00"
    );
}

#[test]
fn resolves_offsets_across_the_whole_instant_range() {
    let root = super::data_root();
    // Independent oracle: Python `zoneinfo` over the same pinned IANA tzdata
    // releases (TZif table plus POSIX footer), converted to UTC instants.
    let render = |zone: &str, tzdb: &str, instant: &str| {
        context(&root, &["en"], "US", zone, "h23", "49.0.0", tzdb)
            .format_date_time(
                &Instant::parse(instant).unwrap(),
                DateStyle::None,
                TimeStyle::Long,
            )
            .unwrap()
            .text
    };
    // Historical offsets: New York Local Mean Time (-04:56:02) and wartime EDT.
    assert_eq!(
        render("America/New_York", "2025b", "1880-01-15T12:00:00Z"),
        "07:03:58 -04:56:02"
    );
    assert_eq!(
        render("America/New_York", "2025b", "1945-07-01T12:00:00Z"),
        "08:00:00 -04:00"
    );
    assert_eq!(
        render("Asia/Shanghai", "2025b", "0002-07-01T12:00:00Z"),
        "20:05:43 +08:05:43"
    );
    assert_eq!(
        render("Europe/Berlin", "2025b", "1880-01-15T12:00:00Z"),
        "12:53:28 +00:53:28"
    );
    // Far future: neither the explicit TZif table nor any 2100 cutoff applies.
    assert_eq!(
        render("America/New_York", "2025b", "5000-07-15T12:00:00Z"),
        "08:00:00 -04:00"
    );
    assert_eq!(
        render("America/New_York", "2025b", "5000-01-15T12:00:00Z"),
        "07:00:00 -05:00"
    );
    assert_eq!(
        render("America/New_York", "2025b", "9999-12-29T12:00:00Z"),
        "07:00:00 -05:00"
    );
    assert_eq!(
        render("America/Asuncion", "2024a", "5000-07-15T12:00:00Z"),
        "08:00:00 -04:00"
    );
    assert_eq!(
        render("America/Asuncion", "2025b", "5000-07-15T12:00:00Z"),
        "09:00:00 -03:00"
    );
    // Plain short time outside the old scan range: 08:00 EDT in July 5000.
    let text = context(
        &root,
        &["en"],
        "US",
        "America/New_York",
        "h23",
        "49.0.0",
        "2025b",
    )
    .format_date_time(
        &Instant::parse("5000-07-15T12:00:00Z").unwrap(),
        DateStyle::Medium,
        TimeStyle::Short,
    )
    .unwrap()
    .text;
    assert_eq!(text, "Jul 15, 5000, 08:00");
}
