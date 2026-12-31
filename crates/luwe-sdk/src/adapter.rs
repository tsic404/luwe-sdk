use crate::capability::BackendCapabilities;
use crate::error::UiError;
use crate::events::UserEvent;
use crate::ids::{PresentationRevision, Revision, SurfaceId, ViewId, WindowId};
use crate::model::ViewModel;
use crate::presentation::ResolvedPresentation;
use crate::runtime::WindowSpec;
use luwe_sdk_controls::{AccessibilityPreferences, DisplayTokens};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessibleRole {
    Button,
    Switch,
    CheckBox,
    TextBox,
    Slider,
    List,
    Dialog,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessibleState {
    Enabled,
    Disabled,
    Checked,
    Unchecked,
    Focusable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessibleNode {
    pub role: AccessibleRole,
    pub name: String,
    pub states: Vec<AccessibleState>,
    pub children: Vec<AccessibleNode>,
}

/// SDK-private backend boundary. The runtime serializes every mutation and
/// owns lifecycle, revisions and presentation state; adapters translate models
/// and normalized input only.
pub(crate) trait BackendAdapter {
    fn capabilities(&self) -> BackendCapabilities;

    fn initialize(&mut self) -> Result<(), UiError> {
        Ok(())
    }

    fn shutdown(&mut self) {}

    fn protected_input_lease_active(&self) -> bool {
        true
    }

    fn initial_surface_presentation(&mut self, surface: SurfaceId) -> ResolvedPresentation;

    fn create_window(&mut self, window: WindowId, spec: &WindowSpec) -> Result<(), UiError>;

    fn close_window(&mut self, window: WindowId);

    /// Processes one non-blocking turn of the backend event loop.
    fn pump(&mut self) {}

    /// Windows closed by the user or backend since the last call.
    fn take_closed_windows(&mut self) -> Vec<WindowId> {
        Vec::new()
    }

    fn close_surface(&mut self, surface: SurfaceId);

    fn set_root(
        &mut self,
        window: WindowId,
        view: ViewId,
        model: &ViewModel,
        revision: Revision,
        tokens: &DisplayTokens,
        accessibility: &AccessibilityPreferences,
    ) -> Result<(), UiError>;

    fn update_view(
        &mut self,
        view: ViewId,
        model: &ViewModel,
        revision: Revision,
        tokens: &DisplayTokens,
        accessibility: &AccessibilityPreferences,
    ) -> Result<(), UiError>;

    fn close_view(&mut self, view: ViewId);

    fn take_events(&mut self, view: ViewId) -> Vec<UserEvent>;

    fn accessible_state(&mut self, view: ViewId) -> Vec<AccessibleNode> {
        let _ = view;
        Vec::new()
    }

    fn take_presentation_updates(
        &mut self,
    ) -> Vec<(crate::PresentationScope, ResolvedPresentation)> {
        Vec::new()
    }

    #[allow(dead_code)]
    fn presentation_revision_hint(&self) -> Option<PresentationRevision> {
        None
    }
}
