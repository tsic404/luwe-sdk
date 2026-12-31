use std::time::Duration;

use crate::error::UiError;
use crate::events::EventStream;
use crate::ids::{PresentationRevision, SurfaceId, WindowId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeVariant {
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContrastMode {
    Standard,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositingState {
    Composited,
    NotComposited,
}

pub type ReducedTransparency = bool;
pub type MaterialSupport = bool;
pub type BlurSupport = bool;
pub type ShadowSupport = bool;
pub type CornerRadiusSupport = bool;
pub type MaterialContrast = bool;

/// Result of resolving one presentation input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresentationValue<T> {
    /// Known value. `Available(false)` means known to be false, not missing.
    Available(T),
    /// No usable value exists.
    Unavailable(String),
    /// The adapter cannot determine the value yet.
    Unknown(String),
}

impl<T> PresentationValue<T> {
    pub fn available(&self) -> Option<&T> {
        match self {
            PresentationValue::Available(value) => Some(value),
            _ => None,
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            PresentationValue::Available(_) => None,
            PresentationValue::Unavailable(reason) | PresentationValue::Unknown(reason) => {
                Some(reason)
            }
        }
    }
}

/// Partial semantic presentation request attached to a window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PresentationIntent {
    pub theme_variant: Option<ThemeVariant>,
    pub contrast_mode: Option<ContrastMode>,
    pub reduced_transparency: Option<ReducedTransparency>,
    pub compositing_state: Option<CompositingState>,
    pub material_support: Option<MaterialSupport>,
    pub blur_support: Option<BlurSupport>,
    pub shadow_support: Option<ShadowSupport>,
    pub corner_radius_support: Option<CornerRadiusSupport>,
    pub material_contrast: Option<MaterialContrast>,
}

/// Complete effective presentation result of one surface or window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPresentation {
    pub theme_variant: PresentationValue<ThemeVariant>,
    pub contrast_mode: PresentationValue<ContrastMode>,
    pub reduced_transparency: PresentationValue<ReducedTransparency>,
    pub compositing_state: PresentationValue<CompositingState>,
    pub material_support: PresentationValue<MaterialSupport>,
    pub blur_support: PresentationValue<BlurSupport>,
    pub shadow_support: PresentationValue<ShadowSupport>,
    pub corner_radius_support: PresentationValue<CornerRadiusSupport>,
    pub material_contrast: PresentationValue<MaterialContrast>,
}

impl ResolvedPresentation {
    /// Deterministic fallback with every field in the same state and reason.
    pub fn uniform_unavailable(reason: &str) -> Self {
        Self {
            theme_variant: PresentationValue::Unavailable(reason.to_string()),
            contrast_mode: PresentationValue::Unavailable(reason.to_string()),
            reduced_transparency: PresentationValue::Unavailable(reason.to_string()),
            compositing_state: PresentationValue::Unavailable(reason.to_string()),
            material_support: PresentationValue::Unavailable(reason.to_string()),
            blur_support: PresentationValue::Unavailable(reason.to_string()),
            shadow_support: PresentationValue::Unavailable(reason.to_string()),
            corner_radius_support: PresentationValue::Unavailable(reason.to_string()),
            material_contrast: PresentationValue::Unavailable(reason.to_string()),
        }
    }

    /// Deterministic fallback with every field in the unknown state.
    pub fn uniform_unknown(reason: &str) -> Self {
        Self {
            theme_variant: PresentationValue::Unknown(reason.to_string()),
            contrast_mode: PresentationValue::Unknown(reason.to_string()),
            reduced_transparency: PresentationValue::Unknown(reason.to_string()),
            compositing_state: PresentationValue::Unknown(reason.to_string()),
            material_support: PresentationValue::Unknown(reason.to_string()),
            blur_support: PresentationValue::Unknown(reason.to_string()),
            shadow_support: PresentationValue::Unknown(reason.to_string()),
            corner_radius_support: PresentationValue::Unknown(reason.to_string()),
            material_contrast: PresentationValue::Unknown(reason.to_string()),
        }
    }
}

fn resolve_field<T: Clone>(
    base: &PresentationValue<T>,
    requested: Option<&T>,
) -> PresentationValue<T> {
    match base {
        PresentationValue::Available(base_value) => match requested {
            Some(requested) => PresentationValue::Available(requested.clone()),
            None => PresentationValue::Available(base_value.clone()),
        },
        // An explicit request cannot conjure a value the platform input does
        // not provide; the base state and reason win.
        PresentationValue::Unavailable(reason) => PresentationValue::Unavailable(reason.clone()),
        PresentationValue::Unknown(reason) => PresentationValue::Unknown(reason.clone()),
    }
}

pub(crate) fn resolve_window(
    intent: &PresentationIntent,
    base: &ResolvedPresentation,
) -> ResolvedPresentation {
    ResolvedPresentation {
        theme_variant: resolve_field(&base.theme_variant, intent.theme_variant.as_ref()),
        contrast_mode: resolve_field(&base.contrast_mode, intent.contrast_mode.as_ref()),
        reduced_transparency: resolve_field(
            &base.reduced_transparency,
            intent.reduced_transparency.as_ref(),
        ),
        compositing_state: resolve_field(
            &base.compositing_state,
            intent.compositing_state.as_ref(),
        ),
        material_support: resolve_field(&base.material_support, intent.material_support.as_ref()),
        blur_support: resolve_field(&base.blur_support, intent.blur_support.as_ref()),
        shadow_support: resolve_field(&base.shadow_support, intent.shadow_support.as_ref()),
        corner_radius_support: resolve_field(
            &base.corner_radius_support,
            intent.corner_radius_support.as_ref(),
        ),
        material_contrast: resolve_field(
            &base.material_contrast,
            intent.material_contrast.as_ref(),
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PresentationScope {
    Window(WindowId),
    Surface(SurfaceId),
}

impl PresentationScope {
    pub fn runtime_id(self) -> crate::RuntimeId {
        match self {
            PresentationScope::Window(id) => id.runtime_id,
            PresentationScope::Surface(id) => id.runtime_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentationSnapshot {
    pub scope: PresentationScope,
    pub revision: PresentationRevision,
    pub value: ResolvedPresentation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentationChanged {
    pub scope: PresentationScope,
    pub presentation_revision: PresentationRevision,
    pub value: ResolvedPresentation,
}

/// Ordered presentation change stream for one scope.
#[derive(Clone)]
pub struct PresentationEventStream {
    stream: EventStream<PresentationChanged>,
}

impl PresentationEventStream {
    pub(crate) fn new(stream: EventStream<PresentationChanged>) -> Self {
        Self { stream }
    }

    pub fn next(&self) -> Result<Option<PresentationChanged>, UiError> {
        self.stream.next()
    }

    pub fn try_next(&self) -> Result<Option<PresentationChanged>, UiError> {
        self.stream.try_next()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<PresentationChanged>, UiError> {
        self.stream.recv_timeout(timeout)
    }
}
