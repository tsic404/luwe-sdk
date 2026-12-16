use std::path::Path;
use std::sync::Arc;

use crate::bcp47::resolve_chain;
use crate::data::{fixed_root, load_cldr, load_tzdb, CldrPack, LocaleData, TzdbPack};
use crate::decimal::Decimal;
use crate::elements::{DateStyle, HourCycle, Instant, NumberStyle, PluralCategory, TimeStyle};
use crate::error::{Error, ErrorCode, Result};
use crate::format::{format_date_time, format_number, select_plural_category, PluralInput};

/// Immutable formatting context created from explicit caller input.
#[derive(Debug, Clone)]
pub struct LocaleContext {
    pub(crate) resolved_languages: Vec<String>,
    pub(crate) region: String,
    pub(crate) time_zone: String,
    pub(crate) hour_cycle: HourCycle,
    pub(crate) locale_data_version: String,
    pub(crate) tzdb_version: String,
    pub(crate) cldr: Arc<CldrPack>,
    pub(crate) tzdb: Arc<TzdbPack>,
}

/// Value accepted by `plural_category`.
#[derive(Debug, Clone, Copy)]
pub enum NumberValue<'a> {
    Int64(i64),
    Decimal(&'a Decimal),
}

impl LocaleContext {
    /// Creates a context from the fixed data root.
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        language_preferences: &[&str],
        region_code: &str,
        time_zone: &str,
        hour_cycle: &str,
        locale_data_version: &str,
        tzdb_version: &str,
    ) -> Result<Self> {
        create_with_root(
            &fixed_root(),
            language_preferences,
            region_code,
            time_zone,
            hour_cycle,
            locale_data_version,
            tzdb_version,
        )
    }

    pub fn resolved_languages(&self) -> &[String] {
        &self.resolved_languages
    }

    pub fn format_number(
        &self,
        value: &Decimal,
        style: NumberStyle,
        precision: u8,
        currency_code: Option<&str>,
    ) -> Result<FormattedNumber> {
        let language = self.resolved_languages.first().ok_or_else(|| {
            Error::new(
                ErrorCode::InvalidContext,
                "context has no resolved language",
            )
        })?;
        let (tag, locale) = self.format_data(language)?;
        let text = format_number(
            &self.cldr,
            tag,
            locale,
            value,
            style,
            precision,
            currency_code,
        )?;
        Ok(FormattedNumber {
            text,
            language: language.clone(),
            region: self.region.clone(),
            locale_data_version: self.locale_data_version.clone(),
        })
    }

    pub fn format_date_time(
        &self,
        instant: &Instant,
        date_style: DateStyle,
        time_style: TimeStyle,
    ) -> Result<FormattedDateTime> {
        let language = self.resolved_languages.first().ok_or_else(|| {
            Error::new(
                ErrorCode::InvalidContext,
                "context has no resolved language",
            )
        })?;
        let (tag, _) = self.format_data(language)?;
        let zone = self.tzdb.zones.get(&self.time_zone).ok_or_else(|| {
            Error::new(
                ErrorCode::InvalidTimeZone,
                "context time zone is unavailable",
            )
        })?;
        let text = format_date_time(
            &self.cldr,
            tag,
            zone,
            *instant,
            date_style,
            time_style,
            self.hour_cycle,
        )?;
        Ok(FormattedDateTime {
            text,
            language: language.clone(),
            region: self.region.clone(),
            locale_data_version: self.locale_data_version.clone(),
            tzdb_version: self.tzdb_version.clone(),
        })
    }

    pub fn plural_category(
        &self,
        number: NumberValue<'_>,
        language_tag: &str,
    ) -> Result<PluralCategory> {
        if !self
            .resolved_languages
            .iter()
            .any(|tag| tag == language_tag)
        {
            return Err(Error::new(
                ErrorCode::UnsupportedLanguage,
                "language is not a canonical member of the resolved language chain",
            ));
        }
        let input = match number {
            NumberValue::Int64(value) => PluralInput::Int64(value),
            NumberValue::Decimal(value) => PluralInput::Decimal(value),
        };
        select_plural_category(&self.cldr, language_tag, &input)
    }

    pub fn data_versions(&self) -> DataVersions {
        DataVersions {
            language: self.resolved_languages.first().cloned().unwrap_or_default(),
            locale_data_version: self.locale_data_version.clone(),
            tzdb_version: self.tzdb_version.clone(),
        }
    }

    pub(crate) fn format_data(&self, language: &str) -> Result<(&str, &LocaleData)> {
        self.cldr
            .format_data(language, &self.region)
            .ok_or_else(|| {
                Error::new(
                    ErrorCode::UnsupportedLanguage,
                    "context language is unavailable in the pinned data",
                )
            })
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_with_root(
    root: &Path,
    language_preferences: &[&str],
    region_code: &str,
    time_zone: &str,
    hour_cycle: &str,
    locale_data_version: &str,
    tzdb_version: &str,
) -> Result<LocaleContext> {
    let hour_cycle = HourCycle::parse(hour_cycle)?;
    if region_code.len() != 2 || !region_code.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return Err(Error::new(
            ErrorCode::InvalidRegion,
            "region code must be an ISO 3166-1 alpha-2 code",
        ));
    }
    let region = region_code.to_ascii_uppercase();
    if !crate::regions::is_iso_3166_alpha2(&region) {
        return Err(Error::new(
            ErrorCode::InvalidRegion,
            "region code is not assigned in ISO 3166-1",
        ));
    }
    let cldr = Arc::new(load_cldr(root, locale_data_version)?);
    let tzdb = load_tzdb(root, tzdb_version)?;
    if !tzdb.zones.contains_key(time_zone) {
        return Err(Error::new(
            ErrorCode::InvalidTimeZone,
            "time zone is not present in the pinned tzdb data version",
        ));
    }
    let supported = cldr.supported_languages();
    let resolved_languages = resolve_chain(language_preferences, &supported)?;
    Ok(LocaleContext {
        resolved_languages,
        region,
        time_zone: time_zone.to_string(),
        hour_cycle,
        locale_data_version: cldr.version.clone(),
        tzdb_version: tzdb.version.clone(),
        cldr,
        tzdb,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedNumber {
    pub text: String,
    pub language: String,
    pub region: String,
    pub locale_data_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedDateTime {
    pub text: String,
    pub language: String,
    pub region: String,
    pub locale_data_version: String,
    pub tzdb_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataVersions {
    pub language: String,
    pub locale_data_version: String,
    pub tzdb_version: String,
}
