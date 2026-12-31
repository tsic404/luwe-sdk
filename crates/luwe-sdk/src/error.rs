use std::fmt;

/// Non-sensitive operation context attached to every runtime error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorContext {
    operation: &'static str,
    subject: Option<String>,
}

impl ErrorContext {
    pub fn new(operation: &'static str) -> Self {
        Self {
            operation,
            subject: None,
        }
    }

    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    pub fn operation(&self) -> &'static str {
        self.operation
    }

    pub fn subject(&self) -> Option<&str> {
        self.subject.as_deref()
    }
}

/// Stable error categories for every UI runtime operation.
///
/// Errors carry the failed operation and non-sensitive resource or control
/// identifiers only. Secrets and backend error objects never appear here.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiError {
    InvalidArgument(ErrorContext),
    UnsupportedCapability(ErrorContext),
    CapabilityUnavailable(ErrorContext),
    ResourceNotFound(ErrorContext),
    ResourceInvalid(ErrorContext),
    SurfaceNotFound(ErrorContext),
    SurfaceClosed(ErrorContext),
    SurfaceInUse(ErrorContext),
    WindowNotFound(ErrorContext),
    WindowClosed(ErrorContext),
    StaleHandle(ErrorContext),
    WrongRuntime(ErrorContext),
    BackendFailure(ErrorContext),
    Cancelled(ErrorContext),
    ViewClosed(ErrorContext),
    SecureInputUnavailable(ErrorContext),
}

impl UiError {
    pub(crate) fn new(operation: &'static str, subject: Option<&str>, kind: UiErrorKind) -> Self {
        let context = match subject {
            Some(subject) => ErrorContext::new(operation).with_subject(subject),
            None => ErrorContext::new(operation),
        };
        match kind {
            UiErrorKind::InvalidArgument => UiError::InvalidArgument(context),
            UiErrorKind::UnsupportedCapability => UiError::UnsupportedCapability(context),
            UiErrorKind::CapabilityUnavailable => UiError::CapabilityUnavailable(context),
            UiErrorKind::ResourceNotFound => UiError::ResourceNotFound(context),
            UiErrorKind::ResourceInvalid => UiError::ResourceInvalid(context),
            UiErrorKind::SurfaceNotFound => UiError::SurfaceNotFound(context),
            UiErrorKind::SurfaceClosed => UiError::SurfaceClosed(context),
            UiErrorKind::SurfaceInUse => UiError::SurfaceInUse(context),
            UiErrorKind::WindowNotFound => UiError::WindowNotFound(context),
            UiErrorKind::WindowClosed => UiError::WindowClosed(context),
            UiErrorKind::StaleHandle => UiError::StaleHandle(context),
            UiErrorKind::WrongRuntime => UiError::WrongRuntime(context),
            UiErrorKind::BackendFailure => UiError::BackendFailure(context),
            UiErrorKind::Cancelled => UiError::Cancelled(context),
            UiErrorKind::ViewClosed => UiError::ViewClosed(context),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            UiError::InvalidArgument(_) => "InvalidArgument",
            UiError::UnsupportedCapability(_) => "UnsupportedCapability",
            UiError::CapabilityUnavailable(_) => "CapabilityUnavailable",
            UiError::ResourceNotFound(_) => "ResourceNotFound",
            UiError::ResourceInvalid(_) => "ResourceInvalid",
            UiError::SurfaceNotFound(_) => "SurfaceNotFound",
            UiError::SurfaceClosed(_) => "SurfaceClosed",
            UiError::SurfaceInUse(_) => "SurfaceInUse",
            UiError::WindowNotFound(_) => "WindowNotFound",
            UiError::WindowClosed(_) => "WindowClosed",
            UiError::StaleHandle(_) => "StaleHandle",
            UiError::WrongRuntime(_) => "WrongRuntime",
            UiError::BackendFailure(_) => "BackendFailure",
            UiError::Cancelled(_) => "Cancelled",
            UiError::ViewClosed(_) => "ViewClosed",
            UiError::SecureInputUnavailable(_) => "SecureInputUnavailable",
        }
    }

    pub fn context(&self) -> &ErrorContext {
        match self {
            UiError::InvalidArgument(context)
            | UiError::UnsupportedCapability(context)
            | UiError::CapabilityUnavailable(context)
            | UiError::ResourceNotFound(context)
            | UiError::ResourceInvalid(context)
            | UiError::SurfaceNotFound(context)
            | UiError::SurfaceClosed(context)
            | UiError::SurfaceInUse(context)
            | UiError::WindowNotFound(context)
            | UiError::WindowClosed(context)
            | UiError::StaleHandle(context)
            | UiError::WrongRuntime(context)
            | UiError::BackendFailure(context)
            | UiError::Cancelled(context)
            | UiError::ViewClosed(context)
            | UiError::SecureInputUnavailable(context) => context,
        }
    }

    pub fn operation(&self) -> &'static str {
        self.context().operation()
    }

    pub fn subject(&self) -> Option<&str> {
        self.context().subject()
    }
}

impl fmt::Display for UiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.subject() {
            Some(subject) => write!(
                formatter,
                "{} ({}: {})",
                self.code(),
                self.operation(),
                subject
            ),
            None => write!(formatter, "{} ({})", self.code(), self.operation()),
        }
    }
}

impl std::error::Error for UiError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UiErrorKind {
    InvalidArgument,
    UnsupportedCapability,
    CapabilityUnavailable,
    ResourceNotFound,
    ResourceInvalid,
    SurfaceNotFound,
    SurfaceClosed,
    SurfaceInUse,
    WindowNotFound,
    WindowClosed,
    StaleHandle,
    WrongRuntime,
    BackendFailure,
    Cancelled,
    ViewClosed,
}

pub(crate) fn error(operation: &'static str, kind: UiErrorKind) -> UiError {
    UiError::new(operation, None, kind)
}

pub(crate) fn error_for(operation: &'static str, subject: &str, kind: UiErrorKind) -> UiError {
    UiError::new(operation, Some(subject), kind)
}
