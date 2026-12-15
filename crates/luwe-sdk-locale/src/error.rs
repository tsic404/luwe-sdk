use std::fmt;

/// Stable error categories exposed by every public operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    InvalidArgument,
    InvalidLanguageTag,
    UnsupportedLanguage,
    InvalidRegion,
    InvalidContext,
    MissingMessage,
    CatalogInvalid,
    DuplicateMessageId,
    PluralBranchMissing,
    DataVersionUnavailable,
    InvalidTimeZone,
    InvalidInstant,
    ResourceUnavailable,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::InvalidArgument => "InvalidArgument",
            ErrorCode::InvalidLanguageTag => "InvalidLanguageTag",
            ErrorCode::UnsupportedLanguage => "UnsupportedLanguage",
            ErrorCode::InvalidRegion => "InvalidRegion",
            ErrorCode::InvalidContext => "InvalidContext",
            ErrorCode::MissingMessage => "MissingMessage",
            ErrorCode::CatalogInvalid => "CatalogInvalid",
            ErrorCode::DuplicateMessageId => "DuplicateMessageId",
            ErrorCode::PluralBranchMissing => "PluralBranchMissing",
            ErrorCode::DataVersionUnavailable => "DataVersionUnavailable",
            ErrorCode::InvalidTimeZone => "InvalidTimeZone",
            ErrorCode::InvalidInstant => "InvalidInstant",
            ErrorCode::ResourceUnavailable => "ResourceUnavailable",
        }
    }
}

/// Typed error with a stable category and a diagnostic that never echoes user input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: ErrorCode,
    pub diagnostic: String,
}

impl Error {
    pub(crate) fn new(code: ErrorCode, diagnostic: impl Into<String>) -> Self {
        Self {
            code,
            diagnostic: diagnostic.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.diagnostic)
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;
