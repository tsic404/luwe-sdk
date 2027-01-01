use std::time::Duration;

use crate::error::{error_for, UiError, UiErrorKind};
use crate::events::EventStream;
use crate::ids::WindowId;

/// Deterministic text shaping inputs used for neutral window layout measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMetrics {
    pub font_family: String,
    pub fallback_family: String,
    pub font_size: u32,
    pub scale_percent: u32,
}

impl Default for TextMetrics {
    fn default() -> Self {
        Self {
            font_family: "Sans".to_string(),
            fallback_family: "sans-serif".to_string(),
            font_size: 14,
            scale_percent: 100,
        }
    }
}

impl TextMetrics {
    pub fn validate(&self) -> Result<(), UiError> {
        let invalid = |field: &str| error_for("text_metrics", field, UiErrorKind::InvalidArgument);
        if self.font_family.is_empty() || self.font_family.contains('\0') {
            return Err(invalid("font_family"));
        }
        if self.fallback_family.is_empty() || self.fallback_family.contains('\0') {
            return Err(invalid("fallback_family"));
        }
        if self.font_size == 0 {
            return Err(invalid("font_size"));
        }
        if self.scale_percent == 0 {
            return Err(invalid("scale_percent"));
        }
        Ok(())
    }
}

/// Committed logical content-area size of one window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowMetrics {
    pub window_id: WindowId,
    pub revision: u64,
    pub width: u32,
    pub height: u32,
}

/// One committed window metric or effective text-metric change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowMetricsChanged {
    pub metrics: WindowMetrics,
    pub text_metrics: TextMetrics,
}

#[derive(Clone)]
pub struct WindowMetricsEventStream {
    stream: EventStream<WindowMetricsChanged>,
}

impl WindowMetricsEventStream {
    pub(crate) fn new(stream: EventStream<WindowMetricsChanged>) -> Self {
        Self { stream }
    }

    pub fn next(&self) -> Result<Option<WindowMetricsChanged>, UiError> {
        self.stream.next()
    }

    pub fn try_next(&self) -> Result<Option<WindowMetricsChanged>, UiError> {
        self.stream.try_next()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<WindowMetricsChanged>, UiError> {
        self.stream.recv_timeout(timeout)
    }
}
