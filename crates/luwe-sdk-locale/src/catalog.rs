use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::bcp47::parse_tag;
use crate::context::LocaleContext;
use crate::data::load_cldr;
use crate::elements::{DateStyle, TimeStyle};
use crate::error::{Error, ErrorCode, Result};
use crate::format::PluralInput;
use crate::mf2::{
    parse_catalog, validate_message, CatalogFileError, Message, ParamDecl, ParamType, Pattern,
    Segment,
};
use crate::Decimal;
use crate::Instant;

/// One structured catalog diagnostic. Never carries argument values or full translations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub language: String,
    pub message_id: Option<String>,
    pub code: ErrorCode,
}

/// Result of loading a catalog bundle. Entry-level and translation-level
/// problems are reported as diagnostics; fatal errors use `Err`.
#[derive(Debug, Clone)]
pub struct CatalogLoadResult {
    pub bundle: Option<CatalogBundle>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Typed argument supplied to `CatalogBundle::translate`.
#[derive(Debug, Clone, Copy)]
pub enum Argument<'a> {
    Text(&'a str),
    Int64(i64),
    Decimal(&'a Decimal),
    Boolean(bool),
    Instant(&'a Instant),
}

#[derive(Debug, Clone)]
struct Catalog {
    messages: HashMap<String, Message>,
}

#[derive(Debug, Clone)]
pub struct CatalogBundle {
    locale_data_version: String,
    source_language: String,
    catalogs: HashMap<String, Catalog>,
    schemas: HashMap<String, Vec<ParamDecl>>,
}

impl CatalogBundle {
    /// Loads a bundle from the fixed data root.
    pub fn load(
        source_language: &str,
        catalogs_by_language: &BTreeMap<String, String>,
        locale_data_version: &str,
    ) -> Result<CatalogLoadResult> {
        load_with_root(
            &crate::data::fixed_root(),
            source_language,
            catalogs_by_language,
            locale_data_version,
        )
    }

    pub fn translate(
        &self,
        context: &LocaleContext,
        message_id: &str,
        arguments: &[(&str, Argument<'_>)],
    ) -> Result<Translation> {
        if context.locale_data_version != self.locale_data_version {
            return Err(Error::new(
                ErrorCode::InvalidContext,
                "context and catalog bundle use different CLDR data versions",
            ));
        }
        let Some(schema) = self.schemas.get(message_id) else {
            return Err(Error::new(
                ErrorCode::MissingMessage,
                "message is not available in this bundle",
            ));
        };
        let requested_language = context.resolved_languages[0].clone();
        let mut resolved: Option<(&str, &Message)> = None;
        for language in &context.resolved_languages {
            if let Some(catalog) = self.catalogs.get(language) {
                if let Some(message) = catalog.messages.get(message_id) {
                    resolved = Some((language.as_str(), message));
                    break;
                }
            }
        }
        if resolved.is_none() {
            if let Some(catalog) = self.catalogs.get(&self.source_language) {
                if let Some(message) = catalog.messages.get(message_id) {
                    resolved = Some((self.source_language.as_str(), message));
                }
            }
        }
        let Some((resolved_language, message)) = resolved else {
            return Err(Error::new(
                ErrorCode::MissingMessage,
                "message has no available translation",
            ));
        };
        let values = validate_arguments(schema, arguments)?;
        let text = render_message(context, resolved_language, &message.pattern, &values)?;
        Ok(Translation {
            text,
            requested_language,
            resolved_language: resolved_language.to_string(),
        })
    }
}

impl CatalogLoadResult {
    pub fn bundle(&self) -> Option<&CatalogBundle> {
        self.bundle.as_ref()
    }
}

/// Final translation result. Owns its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translation {
    pub text: String,
    pub requested_language: String,
    pub resolved_language: String,
}

pub(crate) fn load_with_root(
    root: &Path,
    source_language: &str,
    catalogs_by_language: &BTreeMap<String, String>,
    locale_data_version: &str,
) -> Result<CatalogLoadResult> {
    let pack = load_cldr(root, locale_data_version)?;
    let source_tag = parse_tag(source_language)?;
    let source_language = source_tag.into_string();
    if !pack.locales.contains_key(&source_language) {
        return Err(Error::new(
            ErrorCode::UnsupportedLanguage,
            "source language is not supported by the pinned CLDR data version",
        ));
    }

    // Resolve map keys to canonical tags and require catalogue headers to match.
    let mut raw_catalogs: Vec<(String, &String)> = Vec::new();
    for (key, content) in catalogs_by_language {
        let tag = parse_tag(key).map_err(|_| {
            Error::new(
                ErrorCode::CatalogInvalid,
                "catalog map key is not a valid BCP 47 tag",
            )
        })?;
        let canonical = tag.into_string();
        if canonical != *key {
            return Err(Error::new(
                ErrorCode::CatalogInvalid,
                "catalog map key is not a canonical BCP 47 tag",
            ));
        }
        raw_catalogs.push((canonical, content));
    }

    let source_entry = raw_catalogs
        .iter()
        .find(|(tag, _)| *tag == source_language)
        .ok_or_else(|| {
            Error::new(
                ErrorCode::CatalogInvalid,
                "catalog map must include the source language",
            )
        })?;
    let source_file = parse_catalog(source_entry.1).map_err(|err| match err {
        CatalogFileError::Invalid(detail) => Error::new(
            ErrorCode::CatalogInvalid,
            format!("source catalog: {detail}"),
        ),
    })?;
    if source_file.language != source_language {
        return Err(Error::new(
            ErrorCode::CatalogInvalid,
            "source catalog language does not match the requested source language",
        ));
    }
    if !source_file.duplicate_ids.is_empty() {
        return Err(Error::new(
            ErrorCode::DuplicateMessageId,
            "source catalog contains duplicate message identifiers",
        ));
    }

    let mut diagnostics = Vec::new();
    let mut source_messages: HashMap<String, Message> = HashMap::new();
    let mut schemas: HashMap<String, Vec<ParamDecl>> = HashMap::new();
    for entry in &source_file.entries {
        let cardinals = pack
            .locales
            .get(&source_language)
            .map(|locale| locale.cardinals())
            .unwrap_or(&[]);
        match validate_message(entry, &source_language, cardinals) {
            Ok(message) => {
                schemas.insert(entry.id.clone(), message.params.clone());
                source_messages.insert(entry.id.clone(), message);
            }
            Err(error) => {
                diagnostics.push(Diagnostic {
                    language: source_language.clone(),
                    message_id: Some(entry.id.clone()),
                    code: error.code,
                });
            }
        }
    }
    let mut catalogs: HashMap<String, Catalog> = HashMap::new();
    catalogs.insert(
        source_language.clone(),
        Catalog {
            messages: source_messages,
        },
    );

    for (language, content) in &raw_catalogs {
        if language == &source_language {
            continue;
        }
        if !pack.locales.contains_key(language) {
            diagnostics.push(Diagnostic {
                language: language.clone(),
                message_id: None,
                code: ErrorCode::CatalogInvalid,
            });
            continue;
        }
        let file = match parse_catalog(content) {
            Ok(file) => file,
            Err(CatalogFileError::Invalid(_)) => {
                diagnostics.push(Diagnostic {
                    language: language.clone(),
                    message_id: None,
                    code: ErrorCode::CatalogInvalid,
                });
                continue;
            }
        };
        if file.language != *language {
            diagnostics.push(Diagnostic {
                language: language.clone(),
                message_id: None,
                code: ErrorCode::CatalogInvalid,
            });
            continue;
        }
        let cardinals = pack
            .locales
            .get(language)
            .map(|locale| locale.cardinals())
            .unwrap_or(&[]);
        let mut messages = HashMap::new();
        let mut duplicate_reported: HashSet<&str> = HashSet::new();
        for entry in &file.entries {
            if file.duplicate_ids.contains(&entry.id) {
                if duplicate_reported.insert(entry.id.as_str()) {
                    diagnostics.push(Diagnostic {
                        language: language.clone(),
                        message_id: Some(entry.id.clone()),
                        code: ErrorCode::DuplicateMessageId,
                    });
                }
                continue;
            }
            let Some(schema) = schemas.get(&entry.id) else {
                diagnostics.push(Diagnostic {
                    language: language.clone(),
                    message_id: Some(entry.id.clone()),
                    code: ErrorCode::CatalogInvalid,
                });
                continue;
            };
            if !raw_schema_matches(schema, &entry.params) {
                diagnostics.push(Diagnostic {
                    language: language.clone(),
                    message_id: Some(entry.id.clone()),
                    code: ErrorCode::CatalogInvalid,
                });
                continue;
            }
            let message = match validate_message(entry, language, cardinals) {
                Ok(message) => message,
                Err(error) => {
                    diagnostics.push(Diagnostic {
                        language: language.clone(),
                        message_id: Some(entry.id.clone()),
                        code: error.code,
                    });
                    continue;
                }
            };
            if !same_schema(schema, &message.params) {
                diagnostics.push(Diagnostic {
                    language: language.clone(),
                    message_id: Some(entry.id.clone()),
                    code: ErrorCode::CatalogInvalid,
                });
                continue;
            }
            messages.insert(entry.id.clone(), message);
        }
        catalogs.insert(language.clone(), Catalog { messages });
    }

    Ok(CatalogLoadResult {
        bundle: Some(CatalogBundle {
            locale_data_version: pack.version,
            source_language,
            catalogs,
            schemas,
        }),
        diagnostics,
    })
}

fn raw_schema_matches(schema: &[ParamDecl], params: &[(String, String)]) -> bool {
    if schema.len() != params.len() {
        return false;
    }
    params.iter().all(|(name, ty)| {
        schema
            .iter()
            .any(|param| param.name == *name && ParamType::parse(ty) == Some(param.ty))
    })
}

fn same_schema(left: &[ParamDecl], right: &[ParamDecl]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut left_sorted: Vec<&ParamDecl> = left.iter().collect();
    let mut right_sorted: Vec<&ParamDecl> = right.iter().collect();
    left_sorted.sort_by(|a, b| a.name.cmp(&b.name));
    right_sorted.sort_by(|a, b| a.name.cmp(&b.name));
    left_sorted
        .iter()
        .zip(right_sorted.iter())
        .all(|(a, b)| a.name == b.name && a.ty == b.ty)
}

enum ValidatedArgument<'a> {
    Text(&'a str),
    Int64(i64),
    Decimal(&'a Decimal),
    Boolean(bool),
    Instant(&'a Instant),
}

fn validate_arguments<'a>(
    schema: &[ParamDecl],
    arguments: &[(&str, Argument<'a>)],
) -> Result<HashMap<String, ValidatedArgument<'a>>> {
    if arguments.len() != schema.len() {
        return Err(Error::new(
            ErrorCode::InvalidArgument,
            "argument list does not match the declared parameter schema",
        ));
    }
    let mut values: HashMap<String, ValidatedArgument<'a>> = HashMap::new();
    for (name, argument) in arguments {
        if values.contains_key(*name) {
            return Err(Error::new(
                ErrorCode::InvalidArgument,
                "duplicate argument for a declared parameter",
            ));
        }
        let Some(declaration) = schema.iter().find(|param| param.name == *name) else {
            return Err(Error::new(
                ErrorCode::InvalidArgument,
                "argument is not declared by the message schema",
            ));
        };
        let validated = match (declaration.ty, argument) {
            (ParamType::Text, Argument::Text(value)) => ValidatedArgument::Text(value),
            (ParamType::Int64, Argument::Int64(value)) => ValidatedArgument::Int64(*value),
            (ParamType::Decimal, Argument::Decimal(value)) => ValidatedArgument::Decimal(value),
            (ParamType::Boolean, Argument::Boolean(value)) => ValidatedArgument::Boolean(*value),
            (ParamType::Instant, Argument::Instant(value)) => ValidatedArgument::Instant(value),
            _ => {
                return Err(Error::new(
                    ErrorCode::InvalidArgument,
                    "argument type does not match the declared parameter type",
                ));
            }
        };
        values.insert((*name).to_string(), validated);
    }
    Ok(values)
}

fn render_message(
    context: &LocaleContext,
    resolved_language: &str,
    pattern: &Pattern,
    values: &HashMap<String, ValidatedArgument<'_>>,
) -> Result<String> {
    match pattern {
        Pattern::Plain(segments) => render_segments(context, segments, values),
        Pattern::Plural { selector, variants } => {
            let value = values.get(selector).ok_or_else(|| {
                Error::new(
                    ErrorCode::InvalidArgument,
                    "plural selector argument is missing",
                )
            })?;
            let input = match value {
                ValidatedArgument::Int64(value) => PluralInput::Int64(*value),
                ValidatedArgument::Decimal(value) => PluralInput::Decimal(value),
                _ => {
                    return Err(Error::new(
                        ErrorCode::InvalidArgument,
                        "plural selector requires Int64 or Decimal",
                    ));
                }
            };
            let category =
                crate::format::select_plural_category(&context.cldr, resolved_language, &input)?;
            let chosen = variants
                .iter()
                .find(|(key, _)| key == category.as_str())
                .or_else(|| variants.iter().find(|(key, _)| key == "*"))
                .ok_or_else(|| {
                    Error::new(ErrorCode::CatalogInvalid, "no matching plural variant")
                })?;
            render_segments(context, &chosen.1, values)
        }
    }
}

fn render_segments(
    context: &LocaleContext,
    segments: &[Segment],
    values: &HashMap<String, ValidatedArgument<'_>>,
) -> Result<String> {
    let mut output = String::new();
    for segment in segments {
        match segment {
            Segment::Literal(text) => output.push_str(text),
            Segment::Placeholder { name, ty } => {
                let value = values.get(name).ok_or_else(|| {
                    Error::new(ErrorCode::InvalidArgument, "declared argument is missing")
                })?;
                match (ty, value) {
                    (ParamType::Text, ValidatedArgument::Text(text)) => output.push_str(text),
                    (ParamType::Boolean, ValidatedArgument::Boolean(value)) => {
                        output.push_str(if *value { "true" } else { "false" });
                    }
                    (ParamType::Instant, ValidatedArgument::Instant(instant)) => {
                        let formatted = context.format_date_time(
                            instant,
                            DateStyle::Medium,
                            TimeStyle::Short,
                        )?;
                        output.push_str(&formatted.text);
                    }
                    _ => {
                        return Err(Error::new(
                            ErrorCode::InvalidArgument,
                            "argument type does not match the declared parameter type",
                        ));
                    }
                }
            }
        }
    }
    Ok(output)
}
