use std::collections::{BTreeMap, BTreeSet};

use crate::elements::PluralCategory;
use crate::error::ErrorCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParamType {
    Text,
    Int64,
    Decimal,
    Boolean,
    Instant,
}

impl ParamType {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "Text" => Some(ParamType::Text),
            "Int64" => Some(ParamType::Int64),
            "Decimal" => Some(ParamType::Decimal),
            "Boolean" => Some(ParamType::Boolean),
            "Instant" => Some(ParamType::Instant),
            _ => None,
        }
    }

    pub(crate) const fn is_plural_number(self) -> bool {
        matches!(self, ParamType::Int64 | ParamType::Decimal)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParamDecl {
    pub name: String,
    pub ty: ParamType,
}

#[derive(Debug, Clone)]
pub(crate) enum Segment {
    Literal(String),
    Placeholder { name: String, ty: ParamType },
}

#[derive(Debug, Clone)]
pub(crate) enum Pattern {
    Plain(Vec<Segment>),
    Plural {
        selector: String,
        variants: Vec<(String, Vec<Segment>)>,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct Message {
    pub params: Vec<ParamDecl>,
    pub pattern: Pattern,
}

pub(crate) struct ValidationError {
    pub code: ErrorCode,
}

fn invalid(_detail: &'static str) -> ValidationError {
    ValidationError {
        code: ErrorCode::CatalogInvalid,
    }
}

pub(crate) struct RawEntry {
    pub id: String,
    pub params: Vec<(String, String)>,
    pub pattern: Option<String>,
    pub raw_error: Option<&'static str>,
}

pub(crate) enum CatalogFileError {
    Invalid(&'static str),
}

pub(crate) struct CatalogFile {
    pub language: String,
    pub entries: Vec<RawEntry>,
    pub duplicate_ids: BTreeSet<String>,
}

/// Parses the catalog container format. Header or whole-file problems are
/// catalog-level errors; per-message problems are recorded on the entry.
pub(crate) fn parse_catalog(text: &str) -> Result<CatalogFile, CatalogFileError> {
    let mut lines = text.lines().peekable();
    let mut saw_header = false;
    let mut syntax_checked = false;
    let mut language: Option<String> = None;
    let mut entries: Vec<RawEntry> = Vec::new();
    let mut duplicate_ids = BTreeSet::new();
    let mut seen_ids = BTreeSet::new();

    while let Some(raw_line) = lines.next() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !saw_header {
            if trimmed != "luwe-sdk-catalog 1" {
                return Err(CatalogFileError::Invalid("missing catalog document header"));
            }
            saw_header = true;
            continue;
        }
        if trimmed.starts_with("message ") || trimmed == "message" {
            let rest = trimmed.strip_prefix("message").unwrap_or("").trim();
            if rest.is_empty() {
                return Err(CatalogFileError::Invalid("message without identifier"));
            }
            let mut entry = RawEntry {
                id: rest.to_string(),
                params: Vec::new(),
                pattern: None,
                raw_error: None,
            };
            let mut pattern_seen = false;
            while let Some(next_line) = lines.next() {
                let next_trimmed = next_line.trim_end_matches('\r');
                let command = next_trimmed.trim();
                if command.starts_with("message ") || command == "message" {
                    // Start of the next message; re-process on the next iteration.
                    process_message(&mut entry, &mut entries, &mut seen_ids, &mut duplicate_ids);
                    let rest = command.strip_prefix("message").unwrap_or("").trim();
                    entry = RawEntry {
                        id: rest.to_string(),
                        params: Vec::new(),
                        pattern: None,
                        raw_error: if rest.is_empty() {
                            Some("message without identifier")
                        } else {
                            None
                        },
                    };
                    pattern_seen = false;
                    if rest.is_empty() {
                        return Err(CatalogFileError::Invalid("message without identifier"));
                    }
                    continue;
                }
                if command.starts_with("param ") || command == "param" {
                    if pattern_seen {
                        entry.raw_error = Some("parameter declared after pattern");
                        continue;
                    }
                    let rest = command.strip_prefix("param").unwrap_or("").trim();
                    let mut parts = rest.split_whitespace();
                    match (parts.next(), parts.next(), parts.next()) {
                        (Some(name), Some(ty), None) if is_identifier(name) => {
                            if entry.params.iter().any(|(existing, _)| existing == name) {
                                entry.raw_error = Some("duplicate parameter name");
                            } else if ParamType::parse(ty).is_none() {
                                entry.raw_error = Some("unsupported parameter type");
                            } else {
                                entry.params.push((name.to_string(), ty.to_string()));
                            }
                        }
                        _ => entry.raw_error = Some("invalid parameter declaration"),
                    }
                    continue;
                }
                if let Some(rest) = command.strip_prefix("pattern+") {
                    if !rest.trim().is_empty() {
                        entry.raw_error = Some("pattern block must start on its own line");
                        continue;
                    }
                    if pattern_seen {
                        entry.raw_error = Some("multiple patterns in one message");
                        continue;
                    }
                    pattern_seen = true;
                    let mut body = Vec::new();
                    let mut closed = false;
                    for body_line in lines.by_ref() {
                        let body_line = body_line.trim_end_matches('\r');
                        if body_line == "end" {
                            closed = true;
                            break;
                        }
                        body.push(body_line.to_string());
                    }
                    if !closed {
                        entry.raw_error = Some("unterminated pattern block");
                    } else {
                        entry.pattern = Some(body.join("\n"));
                    }
                    continue;
                }
                if let Some(rest) = command.strip_prefix("pattern") {
                    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                        entry.raw_error = Some("invalid pattern directive");
                        continue;
                    }
                    if pattern_seen {
                        entry.raw_error = Some("multiple patterns in one message");
                        continue;
                    }
                    pattern_seen = true;
                    entry.pattern = Some(rest.trim_start().to_string());
                    continue;
                }
                if command.is_empty() {
                    continue;
                }
                if command.starts_with("syntax") || command.starts_with("language") {
                    return Err(CatalogFileError::Invalid(
                        "catalog header must precede messages",
                    ));
                }
                entry.raw_error = Some("unknown catalog directive");
            }
            process_message(&mut entry, &mut entries, &mut seen_ids, &mut duplicate_ids);
            continue;
        }

        if trimmed == "syntax" || trimmed.starts_with("syntax ") {
            if syntax_checked {
                return Err(CatalogFileError::Invalid("duplicate syntax declaration"));
            }
            let value = trimmed.strip_prefix("syntax").unwrap_or("").trim();
            if value != "MF2 2.0" {
                return Err(CatalogFileError::Invalid(
                    "catalog syntax version must be MF2 2.0",
                ));
            }
            syntax_checked = true;
            continue;
        }
        if trimmed == "language" || trimmed.starts_with("language ") {
            if language.is_some() {
                return Err(CatalogFileError::Invalid("duplicate language declaration"));
            }
            let value = trimmed.strip_prefix("language").unwrap_or("").trim();
            let tag = crate::bcp47::parse_tag(value)
                .map_err(|_| CatalogFileError::Invalid("invalid catalog language tag"))?;
            language = Some(tag.into_string());
            continue;
        }
        return Err(CatalogFileError::Invalid(
            "unknown catalog header directive",
        ));
    }

    if !saw_header || !syntax_checked || language.is_none() {
        return Err(CatalogFileError::Invalid(
            "catalog header requires syntax MF2 2.0 and language",
        ));
    }

    Ok(CatalogFile {
        language: language.expect("checked above"),
        entries,
        duplicate_ids,
    })
}

fn process_message(
    entry: &mut RawEntry,
    entries: &mut Vec<RawEntry>,
    seen_ids: &mut BTreeSet<String>,
    duplicate_ids: &mut BTreeSet<String>,
) {
    let taken = std::mem::replace(
        entry,
        RawEntry {
            id: String::new(),
            params: Vec::new(),
            pattern: None,
            raw_error: None,
        },
    );
    if taken.id.is_empty() {
        return;
    }
    if !seen_ids.insert(taken.id.clone()) {
        duplicate_ids.insert(taken.id.clone());
    }
    entries.push(taken);
}

fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn type_map(params: &[ParamDecl]) -> BTreeMap<&str, ParamType> {
    params
        .iter()
        .map(|param| (param.name.as_str(), param.ty))
        .collect()
}

/// Validates an entry's MF2 syntax, allowed subset, and plural branches.
pub(crate) fn validate_message(
    raw: &RawEntry,
    language: &str,
    cardinals: &[PluralCategory],
) -> Result<Message, ValidationError> {
    if let Some(detail) = raw.raw_error {
        return Err(invalid(detail));
    }
    let Some(pattern_text) = raw.pattern.as_deref() else {
        return Err(invalid("message has no pattern"));
    };
    if pattern_text.trim().is_empty() {
        return Err(invalid("message source text is missing"));
    }
    let mut params = Vec::with_capacity(raw.params.len());
    for (name, ty) in &raw.params {
        let ty = ParamType::parse(ty).ok_or_else(|| invalid("unsupported parameter type"))?;
        params.push(ParamDecl {
            name: name.clone(),
            ty,
        });
    }
    let declared = type_map(&params);
    let pattern = parse_pattern(pattern_text, &declared, language, cardinals)?;
    Ok(Message { params, pattern })
}

fn parse_pattern(
    text: &str,
    declared: &BTreeMap<&str, ParamType>,
    language: &str,
    cardinals: &[PluralCategory],
) -> Result<Pattern, ValidationError> {
    let trimmed = text.trim();
    if trimmed == ".match" || trimmed.starts_with(".match ") || trimmed.starts_with(".match\t") {
        parse_matcher(trimmed, declared, language, cardinals)
    } else {
        let segments = parse_plain(text, declared)?;
        Ok(Pattern::Plain(segments))
    }
}

fn parse_plain(
    text: &str,
    declared: &BTreeMap<&str, ParamType>,
) -> Result<Vec<Segment>, ValidationError> {
    let mut segments = Vec::new();
    let mut literal = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        match ch {
            '{' => {
                if chars.get(index + 1) == Some(&'{') {
                    return Err(invalid("nested literal braces are not allowed"));
                }
                if !literal.is_empty() {
                    segments.push(Segment::Literal(std::mem::take(&mut literal)));
                }
                let (segment, next) = parse_placeholder(&chars, index, declared, false)?;
                segments.push(segment);
                index = next;
            }
            '}' => {
                return Err(invalid("unmatched closing brace"));
            }
            _ => {
                literal.push(ch);
                index += 1;
            }
        }
    }
    if !literal.is_empty() {
        segments.push(Segment::Literal(literal));
    }
    Ok(segments)
}

/// Parses `{$name}` or `{$name :number ...}` starting at `start` (the `{`).
fn parse_placeholder(
    chars: &[char],
    start: usize,
    declared: &BTreeMap<&str, ParamType>,
    selector: bool,
) -> Result<(Segment, usize), ValidationError> {
    let mut index = start + 1;
    if chars.get(index) != Some(&'$') {
        return Err(invalid("placeholder must start with a variable reference"));
    }
    index += 1;
    let name_start = index;
    while index < chars.len() && (chars[index].is_ascii_alphanumeric() || chars[index] == '_') {
        index += 1;
    }
    if index == name_start {
        return Err(invalid("placeholder variable name is missing"));
    }
    let name: String = chars[name_start..index].iter().collect();
    let end = find_placeholder_end(chars, index)?;
    let annotation: String = chars[index..end].iter().collect();
    let annotation = annotation.trim();

    let Some(&ty) = declared.get(name.as_str()) else {
        return Err(invalid("placeholder references undeclared parameter"));
    };

    if selector {
        if !ty.is_plural_number() {
            return Err(invalid(
                "plural selector requires an Int64 or Decimal parameter",
            ));
        }
        validate_number_annotation(annotation)?;
    } else {
        if !annotation.is_empty() {
            return Err(invalid("parameters may not carry formatting annotations"));
        }
        if ty.is_plural_number() {
            return Err(invalid(
                "Int64/Decimal parameters may only be used as a plural selector",
            ));
        }
    }
    Ok((Segment::Placeholder { name, ty }, end + 1))
}

fn find_placeholder_end(chars: &[char], from: usize) -> Result<usize, ValidationError> {
    let mut index = from;
    while index < chars.len() {
        if chars[index] == '}' {
            return Ok(index);
        }
        if chars[index] == '{' {
            return Err(invalid("nested placeholder braces are not allowed"));
        }
        index += 1;
    }
    Err(invalid("unterminated placeholder"))
}

fn validate_number_annotation(annotation: &str) -> Result<(), ValidationError> {
    let Some(rest) = annotation.strip_prefix(':') else {
        return Err(invalid("plural selector requires the :number annotation"));
    };
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.is_empty() || tokens[0] != "number" {
        return Err(invalid("plural selector only accepts :number"));
    }
    match &tokens[1..] {
        [] => Ok(()),
        [option] if *option == "select=plural" => Ok(()),
        _ => Err(invalid(
            "plural selector only accepts select=plural without other options",
        )),
    }
}

fn parse_matcher(
    text: &str,
    declared: &BTreeMap<&str, ParamType>,
    language: &str,
    cardinals: &[PluralCategory],
) -> Result<Pattern, ValidationError> {
    let chars: Vec<char> = text.chars().collect();
    let mut index = ".match".len();
    skip_ws(&chars, &mut index);
    if chars.get(index) != Some(&'{') {
        return Err(invalid("matcher requires a selector placeholder"));
    }
    let selector_start = index;
    let annotation_end = find_placeholder_end(&chars, selector_start + 1)?;
    let content: String = chars[selector_start..=annotation_end].iter().collect();
    // Validate the selector using the same parser as placeholders; the
    // annotation must be :number with select=plural (or default).
    let inner = &content;
    if !inner.starts_with('{') || !inner.ends_with('}') {
        return Err(invalid("malformed selector"));
    }
    let inner_chars: Vec<char> = inner.chars().collect();
    let (segment, next) = parse_placeholder(&inner_chars, 0, declared, true)?;
    if next != inner_chars.len() {
        return Err(invalid("selector contains trailing tokens"));
    }
    let selector = match segment {
        Segment::Placeholder { name, .. } => name,
        Segment::Literal(_) => return Err(invalid("selector must be a placeholder")),
    };
    index = annotation_end + 1;

    skip_ws(&chars, &mut index);
    if chars.get(index) == Some(&'{') {
        return Err(invalid("only one selector is allowed in this subset"));
    }

    let mut variants: Vec<(String, Vec<Segment>)> = Vec::new();
    let mut seen_keys: BTreeSet<String> = BTreeSet::new();
    while index < chars.len() {
        skip_ws(&chars, &mut index);
        if index >= chars.len() {
            break;
        }
        let key_start = index;
        while index < chars.len() && !chars[index].is_whitespace() && chars[index] != '{' {
            index += 1;
        }
        if index == key_start {
            return Err(invalid("missing plural variant key"));
        }
        let key: String = chars[key_start..index].iter().collect();
        skip_ws(&chars, &mut index);
        if chars.get(index) != Some(&'{') || chars.get(index + 1) != Some(&'{') {
            return Err(invalid("plural variant pattern must start with {{"));
        }
        index += 2;
        let (body, next) = parse_variant_body(&chars, index, declared)?;
        index = next;
        if !seen_keys.insert(key.clone()) {
            return Err(invalid("duplicate plural variant key"));
        }
        variants.push((key, body));
    }

    if variants.is_empty() {
        return Err(invalid("plural matcher requires variants"));
    }
    let catch_all_count = variants.iter().filter(|(key, _)| key == "*").count();
    if catch_all_count != 1 {
        return Err(invalid("plural matcher requires exactly one * catch-all"));
    }
    let mut declared_keys = BTreeSet::new();
    for (key, _) in &variants {
        if key != "*" {
            declared_keys.insert(key.clone());
        }
    }
    let required: BTreeSet<String> = cardinals
        .iter()
        .map(|category| category.as_str().to_string())
        .collect();
    if declared_keys != required {
        return Err(ValidationError {
            code: ErrorCode::PluralBranchMissing,
        });
    }
    let _ = language;
    Ok(Pattern::Plural { selector, variants })
}

fn parse_variant_body(
    chars: &[char],
    start: usize,
    declared: &BTreeMap<&str, ParamType>,
) -> Result<(Vec<Segment>, usize), ValidationError> {
    let mut segments = Vec::new();
    let mut literal = String::new();
    let mut index = start;
    while index < chars.len() {
        if chars[index] == '}' && chars.get(index + 1) == Some(&'}') {
            if !literal.is_empty() {
                segments.push(Segment::Literal(literal));
            }
            return Ok((segments, index + 2));
        }
        if chars[index] == '{' {
            if chars.get(index + 1) == Some(&'{') {
                return Err(invalid("nested matcher is not allowed"));
            }
            if !literal.is_empty() {
                segments.push(Segment::Literal(std::mem::take(&mut literal)));
            }
            let (segment, next) = parse_placeholder(chars, index, declared, false)?;
            segments.push(segment);
            index = next;
            continue;
        }
        if chars[index] == '}' {
            return Err(invalid("unmatched closing brace in variant"));
        }
        literal.push(chars[index]);
        index += 1;
    }
    Err(invalid("unterminated plural variant"))
}

fn skip_ws(chars: &[char], index: &mut usize) {
    while *index < chars.len() && chars[*index].is_whitespace() {
        *index += 1;
    }
}
