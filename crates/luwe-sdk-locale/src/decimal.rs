use std::fmt;
use std::str::FromStr;

use crate::error::{Error, ErrorCode, Result};

/// Exact finite decimal value. Binary floating point is never used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decimal {
    negative: bool,
    /// Significant digits, most significant first, without leading zeros.
    /// Zero is represented by an empty vector.
    digits: Vec<u8>,
    /// Value = digits_as_integer * 10^exp10.
    exp10: i32,
}

impl Decimal {
    /// Parses an exact decimal such as `-1234.50`, `0.045` or `1.5e3`.
    /// At most 34 significant digits and scientific exponents -6143..=6144 are accepted.
    pub fn parse(value: &str) -> Result<Self> {
        parse_decimal(value)
    }

    pub(crate) fn is_negative(&self) -> bool {
        self.negative
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    pub(crate) fn scale_pow10(&self, power: i32) -> Result<Self> {
        let mut copy = self.clone();
        copy.exp10 = copy
            .exp10
            .checked_add(power)
            .ok_or_else(|| Error::new(ErrorCode::InvalidArgument, "decimal exponent overflow"))?;
        Ok(copy)
    }

    /// Rounds to at most `fraction_digits` decimal places using ties-to-even and
    /// returns the absolute digits split at the decimal point.
    pub(crate) fn round_abs(&self, fraction_digits: u8) -> (Vec<u8>, Vec<u8>) {
        let fraction = i32::from(fraction_digits);
        let exponent = self.exp10 + fraction;
        let mut digits = self.digits.clone();
        if digits.is_empty() {
            return (vec![0], Vec::new());
        }

        if exponent >= 0 {
            digits.extend(std::iter::repeat_n(0, exponent as usize));
        } else {
            let drop = (-exponent) as usize;
            if drop >= digits.len() {
                let first = if drop == digits.len() { digits[0] } else { 0 };
                let rest_nonzero =
                    drop == digits.len() && digits[1..].iter().any(|&digit| digit != 0);
                digits = if should_round_up(0, first, rest_nonzero) {
                    vec![1]
                } else {
                    Vec::new()
                };
            } else {
                let kept_len = digits.len() - drop;
                let first = digits[kept_len];
                let rest_nonzero = digits[kept_len + 1..].iter().any(|&digit| digit != 0);
                let last_kept = digits[kept_len - 1];
                digits.truncate(kept_len);
                if should_round_up(last_kept, first, rest_nonzero) {
                    round_up_in_place(&mut digits);
                }
            }
        }

        let mut integer = digits;
        while integer.first() == Some(&0) {
            integer.remove(0);
        }
        if integer.is_empty() {
            integer.push(0);
        }
        if fraction == 0 {
            return (integer, Vec::new());
        }
        let fraction_len = fraction as usize;
        let mut all = integer;
        while all.len() <= fraction_len {
            all.insert(0, 0);
        }
        let split = all.len() - fraction_len;
        let fraction = all.split_off(split);
        (all, fraction)
    }

    /// Converts the exact value into ICU4X `fixed_decimal::Decimal`, preserving
    /// the significant digits and the exponent without expanding the number.
    pub(crate) fn to_fixed_decimal(&self) -> Result<fixed_decimal::Decimal> {
        if self.digits.is_empty() {
            return Ok(fixed_decimal::Decimal::default());
        }
        let digits = render_digits(&self.digits);
        let mut decimal = fixed_decimal::Decimal::try_from_str(&digits).map_err(|_| {
            Error::new(
                ErrorCode::InvalidArgument,
                "decimal value cannot be represented",
            )
        })?;
        let exponent = i16::try_from(self.exp10).map_err(|_| {
            Error::new(
                ErrorCode::InvalidArgument,
                "decimal exponent is out of range",
            )
        })?;
        decimal.multiply_pow10(exponent);
        if self.negative {
            decimal.set_sign(fixed_decimal::Sign::Negative);
        }
        Ok(decimal)
    }
}

fn should_round_up(last_kept: u8, first_dropped: u8, rest_nonzero: bool) -> bool {
    first_dropped > 5 || (first_dropped == 5 && (rest_nonzero || last_kept % 2 == 1))
}

fn round_up_in_place(digits: &mut Vec<u8>) {
    let mut index = digits.len();
    loop {
        if index == 0 {
            digits.insert(0, 1);
            return;
        }
        index -= 1;
        if digits[index] == 9 {
            digits[index] = 0;
        } else {
            digits[index] += 1;
            return;
        }
    }
}

fn parse_decimal(value: &str) -> Result<Decimal> {
    let invalid = || Error::new(ErrorCode::InvalidArgument, "not a finite decimal value");
    let bytes = value.as_bytes();
    if bytes.is_empty() {
        return Err(invalid());
    }
    let mut index = 0;
    let negative = match bytes[0] {
        b'-' => {
            index = 1;
            true
        }
        b'+' => {
            index = 1;
            false
        }
        _ => false,
    };
    let mut mantissa = Vec::new();
    let mut fraction_digits = 0i32;
    let mut seen_digit = false;
    let mut seen_point = false;
    while index < bytes.len() {
        match bytes[index] {
            b'0'..=b'9' => {
                seen_digit = true;
                mantissa.push(bytes[index] - b'0');
                if seen_point {
                    fraction_digits += 1;
                }
                index += 1;
            }
            b'.' if !seen_point => {
                seen_point = true;
                index += 1;
            }
            b'e' | b'E' => break,
            _ => return Err(invalid()),
        }
    }
    if !seen_digit {
        return Err(invalid());
    }
    let mut exponent = 0i32;
    if index < bytes.len() {
        index += 1;
        let exponent_negative = match bytes.get(index) {
            Some(b'-') => {
                index += 1;
                true
            }
            Some(b'+') => {
                index += 1;
                false
            }
            _ => false,
        };
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            exponent = exponent
                .checked_mul(10)
                .and_then(|value| value.checked_add(i32::from(bytes[index] - b'0')))
                .ok_or_else(invalid)?;
            index += 1;
        }
        if index != bytes.len() || start == index {
            return Err(invalid());
        }
        if exponent_negative {
            exponent = -exponent;
        }
    }

    // Remove leading zeros.
    let first_significant = mantissa.iter().position(|&digit| digit != 0);
    let Some(first) = first_significant else {
        return Ok(Decimal {
            negative: false,
            digits: Vec::new(),
            exp10: 0,
        });
    };
    let mut digits = mantissa[first..].to_vec();
    let mut exp10 = exponent - fraction_digits;
    while digits.last() == Some(&0) {
        digits.pop();
        exp10 += 1;
    }
    if digits.len() > 34 {
        return Err(invalid());
    }
    let scientific_exponent = exp10 + digits.len() as i32 - 1;
    if !(-6143..=6144).contains(&scientific_exponent) {
        return Err(invalid());
    }
    Ok(Decimal {
        negative,
        digits,
        exp10,
    })
}

impl FromStr for Decimal {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        Decimal::parse(value)
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_zero() {
            return f.write_str("0");
        }
        let (integer, fraction) = self.round_abs(34);
        let mut fraction_len = fraction.len();
        while fraction_len > 0 && fraction[fraction_len - 1] == 0 {
            fraction_len -= 1;
        }
        let mut text = String::new();
        if self.negative {
            text.push('-');
        }
        text.push_str(&render_digits(&integer));
        if fraction_len > 0 {
            text.push('.');
            text.push_str(&render_digits(&fraction[..fraction_len]));
        }
        f.write_str(&text)
    }
}

pub(crate) fn render_digits(digits: &[u8]) -> String {
    let mut start = 0;
    while start + 1 < digits.len() && digits[start] == 0 {
        start += 1;
    }
    digits[start..]
        .iter()
        .map(|digit| char::from(b'0' + digit))
        .collect()
}
