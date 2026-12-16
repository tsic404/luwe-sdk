//! BCP 47 parsing, canonicalization and language-chain matching.

use std::collections::BTreeSet;

use crate::error::{Error, ErrorCode, Result};

/// Syntactically valid, canonically cased language tag.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageTag(String);

impl LanguageTag {
    pub fn into_string(self) -> String {
        self.0
    }
}

impl std::fmt::Display for LanguageTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Parses and canonicalizes a BCP 47 tag. Extensions and private-use subtags
/// are accepted here and removed by `parents`.
pub fn parse_tag(input: &str) -> Result<LanguageTag> {
    if input.is_empty() || input.len() > 255 || !input.is_ascii() {
        return Err(invalid_tag());
    }
    let subtags: Vec<&str> = input.split('-').collect();
    if subtags.iter().any(|subtag| subtag.is_empty()) {
        return Err(invalid_tag());
    }
    let language = subtags[0];
    if !(2..=8).contains(&language.len()) || !language.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return Err(invalid_tag());
    }

    let mut output = Vec::with_capacity(subtags.len());
    output.push(language.to_ascii_lowercase());
    let mut index = 1;
    let mut seen_script = false;
    let mut seen_region = false;
    // Script and region are optional and may appear in that order only.
    if let Some(subtag) = subtags.get(index) {
        if subtag.len() == 4 && subtag.chars().all(|ch| ch.is_ascii_alphabetic()) {
            output.push(capitalize(subtag));
            seen_script = true;
            index += 1;
        }
    }
    if let Some(subtag) = subtags.get(index) {
        if (subtag.len() == 2 && subtag.chars().all(|ch| ch.is_ascii_alphabetic()))
            || (subtag.len() == 3 && subtag.chars().all(|ch| ch.is_ascii_digit()))
        {
            output.push(subtag.to_ascii_uppercase());
            seen_region = true;
            index += 1;
        }
    }
    let _ = seen_region;
    let mut seen_variant = false;
    while index < subtags.len() {
        let subtag = subtags[index];
        let is_variant =
            (5..=8).contains(&subtag.len()) && subtag.chars().all(|ch| ch.is_ascii_alphanumeric());
        if !is_variant {
            break;
        }
        output.push(subtag.to_ascii_lowercase());
        seen_variant = true;
        index += 1;
    }
    let _ = (seen_script, seen_variant);

    // Extensions and private-use subtags: syntactically validated but kept
    // only so that `parents` can strip them.
    while index < subtags.len() {
        let subtag = subtags[index];
        if subtag.len() == 1 && subtag.chars().all(|ch| ch.is_ascii_alphanumeric()) {
            output.push(subtag.to_ascii_lowercase());
            index += 1;
            let mut extension_len = 0;
            while index < subtags.len() {
                let extension = subtags[index];
                if extension.len() == 1 {
                    break;
                }
                if !(2..=8).contains(&extension.len())
                    || !extension.chars().all(|ch| ch.is_ascii_alphanumeric())
                {
                    return Err(invalid_tag());
                }
                output.push(extension.to_ascii_lowercase());
                index += 1;
                extension_len += 1;
            }
            if extension_len == 0 {
                return Err(invalid_tag());
            }
        } else if subtag.starts_with('x') || subtag.starts_with('X') {
            output.push("x".to_string());
            index += 1;
            let mut private_len = 0;
            while index < subtags.len() {
                let extension = subtags[index];
                if !(1..=8).contains(&extension.len())
                    || !extension.chars().all(|ch| ch.is_ascii_alphanumeric())
                {
                    return Err(invalid_tag());
                }
                output.push(extension.to_ascii_lowercase());
                index += 1;
                private_len += 1;
            }
            if private_len == 0 {
                return Err(invalid_tag());
            }
            break;
        } else {
            return Err(invalid_tag());
        }
    }
    Ok(LanguageTag(output.join("-")))
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => format!(
            "{}{}",
            first.to_ascii_uppercase(),
            chars.as_str().to_ascii_lowercase()
        ),
        None => String::new(),
    }
}

fn invalid_tag() -> Error {
    Error::new(
        ErrorCode::InvalidLanguageTag,
        "language tag is not valid BCP 47",
    )
}

/// Returns the tag itself without extensions/private use, then progressively
/// shorter prefixes down to the language subtag.
pub fn parents(tag: &LanguageTag) -> Vec<String> {
    let mut stripped: Vec<&str> = tag.0.split('-').collect();
    if let Some(position) = stripped.iter().position(|subtag| subtag.len() == 1) {
        stripped.truncate(position);
    }
    let mut candidates = Vec::new();
    while !stripped.is_empty() {
        candidates.push(stripped.join("-"));
        if stripped.len() == 1 {
            break;
        }
        stripped.pop();
    }
    candidates
}

/// Resolves an ordered preference list against a supported language set.
pub fn resolve_chain(preferences: &[&str], supported: &BTreeSet<String>) -> Result<Vec<String>> {
    if preferences.is_empty() {
        return Err(Error::new(
            ErrorCode::UnsupportedLanguage,
            "language preference list is empty",
        ));
    }
    let mut resolved: Vec<String> = Vec::new();
    for preference in preferences {
        let tag = parse_tag(preference)?;
        for candidate in parents(&tag) {
            if supported.contains(&candidate) && !resolved.contains(&candidate) {
                resolved.push(candidate);
            }
        }
    }
    if resolved.is_empty() {
        return Err(Error::new(
            ErrorCode::UnsupportedLanguage,
            "no preferred language is supported by the pinned data version",
        ));
    }
    Ok(resolved)
}
