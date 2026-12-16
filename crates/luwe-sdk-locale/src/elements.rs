use crate::error::{Error, ErrorCode, Result};

/// Hour cycle requested by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HourCycle {
    H11,
    H12,
    H23,
}

impl HourCycle {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "h11" => Ok(HourCycle::H11),
            "h12" => Ok(HourCycle::H12),
            "h23" => Ok(HourCycle::H23),
            _ => Err(Error::new(
                ErrorCode::InvalidArgument,
                "hour_cycle must be one of h11, h12, h23",
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            HourCycle::H11 => "h11",
            HourCycle::H12 => "h12",
            HourCycle::H23 => "h23",
        }
    }
}

/// Number style accepted by `format_number`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberStyle {
    Decimal,
    Percent,
    Currency,
}

/// Date style accepted by `format_date_time`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateStyle {
    Short,
    Medium,
    Long,
    Full,
    None,
}

/// Time style accepted by `format_date_time`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeStyle {
    Short,
    Medium,
    Long,
    Full,
    None,
}

impl DateStyle {
    pub(crate) const fn is_none(self) -> bool {
        matches!(self, DateStyle::None)
    }
}

impl TimeStyle {
    pub(crate) const fn is_none(self) -> bool {
        matches!(self, TimeStyle::None)
    }
}

/// CLDR cardinal plural category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl PluralCategory {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "zero" => Some(PluralCategory::Zero),
            "one" => Some(PluralCategory::One),
            "two" => Some(PluralCategory::Two),
            "few" => Some(PluralCategory::Few),
            "many" => Some(PluralCategory::Many),
            "other" => Some(PluralCategory::Other),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            PluralCategory::Zero => "zero",
            PluralCategory::One => "one",
            PluralCategory::Two => "two",
            PluralCategory::Few => "few",
            PluralCategory::Many => "many",
            PluralCategory::Other => "other",
        }
    }
}

/// A unique instant, stored as seconds and nanoseconds since the Unix epoch in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Instant {
    pub(crate) seconds: i64,
    pub(crate) nanos: u32,
}

impl Instant {
    /// Parses an RFC 3339 timestamp. A timezone offset is mandatory, years span
    /// 0001-9999 and at most nine fractional digits are accepted.
    pub fn parse(value: &str) -> Result<Self> {
        let bytes = value.as_bytes();
        if bytes.len() < 20 {
            return Err(invalid_instant());
        }
        let year: i32 = parse_digits(&bytes[0..4])? as i32;
        if year == 0 || !value.is_char_boundary(4) {
            return Err(invalid_instant());
        }
        if bytes[4] != b'-' || bytes[7] != b'-' {
            return Err(invalid_instant());
        }
        let month: u32 = parse_digits(&bytes[5..7])?;
        let day: u32 = parse_digits(&bytes[8..10])?;
        if !matches!(bytes[10], b'T' | b't') {
            return Err(invalid_instant());
        }
        if bytes[13] != b':' || bytes[16] != b':' {
            return Err(invalid_instant());
        }
        let hour: u32 = parse_digits(&bytes[11..13])?;
        let minute: u32 = parse_digits(&bytes[14..16])?;
        let second: u32 = parse_digits(&bytes[17..19])?;
        if hour > 23 || minute > 59 || second > 59 {
            return Err(invalid_instant());
        }
        if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
            return Err(invalid_instant());
        }

        let mut index = 19;
        let mut nanos = 0u32;
        if bytes.get(index) == Some(&b'.') {
            index += 1;
            let start = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
            let digits = index - start;
            if digits == 0 || digits > 9 {
                return Err(invalid_instant());
            }
            let mut fraction = 0u32;
            for &digit in &bytes[start..index] {
                fraction = fraction * 10 + u32::from(digit - b'0');
            }
            for _ in digits..9 {
                fraction *= 10;
            }
            nanos = fraction;
        }

        let offset = match bytes.get(index) {
            Some(b'Z') | Some(b'z') if index + 1 == bytes.len() => 0i64,
            Some(sign @ (b'+' | b'-')) => {
                if index + 6 != bytes.len() || bytes[index + 3] != b':' {
                    return Err(invalid_instant());
                }
                let offset_hour: i64 = parse_digits(&bytes[index + 1..index + 3])?.into();
                let offset_minute: i64 = parse_digits(&bytes[index + 4..index + 6])?.into();
                if offset_hour > 23 || offset_minute > 59 {
                    return Err(invalid_instant());
                }
                let magnitude = offset_hour * 3600 + offset_minute * 60;
                if *sign == b'-' {
                    -magnitude
                } else {
                    magnitude
                }
            }
            _ => return Err(invalid_instant()),
        };

        let days = days_from_civil(year, month, day);
        let local_seconds =
            days * 86_400 + i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
        Ok(Self {
            seconds: local_seconds - offset,
            nanos,
        })
    }
}

fn invalid_instant() -> Error {
    Error::new(
        ErrorCode::InvalidInstant,
        "input is not a valid RFC 3339 instant",
    )
}

fn parse_digits(bytes: &[u8]) -> Result<u32> {
    let mut value = 0u32;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return Err(invalid_instant());
        }
        value = value * 10 + u32::from(byte - b'0');
    }
    Ok(value)
}

pub(crate) fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub(crate) fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

// Howard Hinnant's civil calendar algorithms.
pub(crate) fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day = i64::from(day);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

pub(crate) fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    let year = year + i64::from(month <= 2);
    (year as i32, month as u32, day as u32)
}

pub(crate) fn split_utc(seconds: i64) -> ((i32, u32, u32), (u32, u32, u32), u32) {
    let days = seconds.div_euclid(86_400);
    let remainder = seconds.rem_euclid(86_400);
    let date = civil_from_days(days);
    let hour = (remainder / 3600) as u32;
    let minute = ((remainder % 3600) / 60) as u32;
    let second = (remainder % 60) as u32;
    (date, (hour, minute, second), 0)
}
