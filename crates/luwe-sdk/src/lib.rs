//! Backend-neutral UI runtime facade for LUWE applications.
//!
//! Applications depend on this crate for neutral models, control handles, the
//! presentation contract, capability negotiation and the headless runtime.
//! Native backend crates stay private to the SDK.
// Runtime objects live on the UI executor only; they are never sent across
// threads, so the non-Send/Sync adapters they own do not need Send bounds.
#![allow(clippy::arc_with_non_send_sync)]

mod accessibility;
mod adapter;
mod capability;
#[cfg(test)]
mod conformance;
mod controls;
mod error;
mod events;
mod gtk_adapter;
mod headless;
mod ids;
mod layout;
mod metrics;
mod model;
mod page;
mod presentation;
mod runtime;

pub use adapter::{AccessibleNode, AccessibleRole, AccessibleState};

pub use capability::{
    BackendCapabilities, Capability, CapabilityFallback, CapabilityOutcome, CapabilityParameters,
    CapabilityProfile, CapabilityRequest, CapabilityRequirement, CapabilitySupport,
    ResolvedCapability,
};
pub use controls::{Control, ExtendedView, PasswordBinding, View};
pub use error::{ErrorContext, UiError};
pub use events::{EventStream, UserEvent, UserEventKind};
pub use headless::HeadlessRuntime;
pub use ids::{
    ControlHandle, NodeId, PresentationRevision, ResourceHandle, ResourceId, Revision, RuntimeId,
    SurfaceHandle, SurfaceId, ViewId, WindowHandle, WindowId,
};
pub use metrics::{TextMetrics, WindowMetrics, WindowMetricsChanged, WindowMetricsEventStream};
pub use model::{
    ContainerModel, LayoutAlignment, LayoutAxis, LayoutDirection, LayoutFlow, LayoutSpec,
    ViewModel, ViewNode,
};
pub use page::{
    Card, CardRole, FocusHandle, FocusIntent, FocusTarget, Heading, HeadingRole, LiveField,
    LiveFieldInput, PageEvent, PageEventStream, PageModel, PageNode, PageSnapshot, Text, TextRole,
    TextTone, VerticalScroll,
};
pub use presentation::{
    BlurSupport, CompositingState, ContrastMode, CornerRadiusSupport, MaterialContrast,
    MaterialSupport, PresentationChanged, PresentationEventStream, PresentationIntent,
    PresentationScope, PresentationSnapshot, PresentationValue, ReducedTransparency,
    ResolvedPresentation, ShadowSupport, ThemeVariant,
};
pub use runtime::{
    Application, ApplicationConfig, ApplicationContext, ExitStatus, PageViewHandle,
    ResourceDescriptor, RuntimeSnapshot, SizeConstraints, SurfaceSpec, ViewHandle, ViewLifecycle,
    WindowLifecycle, WindowSpec,
};

pub use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus, Button,
    ButtonIcon, CheckboxModel, CollectionItem, CollectionState, CollectionViewModel,
    ConfirmationDialog, ControlId, ControlModel, Direction, DisplayTokens, ExtendedControlModel,
    ExtendedEventStream, ExtendedUserEvent, ExtendedUserEventKind, Field, FieldStateModel,
    FieldStatus, ItemId, MenuOrigin, MenuTarget, MessageBar, MessageSeverity, NavigationGroup,
    NavigationItem, NavigationItemIcon, PasswordError, PasswordErrorCode, PasswordModel,
    PasswordState, PasswordSubmission, SecretValue, SelectionList, SelectionMode, SelectionOption,
    SliderModel, Switch, SwitchStateLabels, TextareaModel, Theme, ViewMode,
};

#[cfg(feature = "localization")]
pub fn localized_text(
    context: &luwe_sdk_locale::LocaleContext,
    bundle: &luwe_sdk_locale::CatalogBundle,
    message_id: &str,
    arguments: &[(&str, luwe_sdk_locale::Argument<'_>)],
) -> Result<String, luwe_sdk_locale::Error> {
    luwe_sdk_controls::localized_text(context, bundle, message_id, arguments)
}
