use crate::capability::BackendCapabilities;
use crate::error::UiError;
use crate::events::UserEvent;
use crate::ids::{PresentationRevision, Revision, SurfaceId, ViewId, WindowId};
use crate::metrics::TextMetrics;
use crate::model::ViewModel;
use crate::page::{FocusTarget, LiveFieldInput, PageModel};
use crate::presentation::ResolvedPresentation;
use crate::runtime::WindowSpec;
use crate::NodeId;
use luwe_sdk_controls::{AccessibilityPreferences, DisplayTokens};
use std::collections::BTreeMap;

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

    fn text_width(&self, text: &str, metrics: &TextMetrics) -> u32 {
        crate::layout::fallback_text_width(text, metrics)
    }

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

    #[allow(clippy::too_many_arguments)]
    fn set_page_root(
        &mut self,
        window: WindowId,
        view: ViewId,
        page: &PageModel,
        revision: Revision,
        tokens: &DisplayTokens,
        accessibility: &AccessibilityPreferences,
        live: &BTreeMap<NodeId, String>,
        scroll: &BTreeMap<NodeId, u32>,
    ) -> Result<(), UiError> {
        let _ = (live, scroll);
        self.set_root(
            window,
            view,
            &page.legacy_view_model(),
            revision,
            tokens,
            accessibility,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn update_page_view(
        &mut self,
        view: ViewId,
        page: &PageModel,
        revision: Revision,
        tokens: &DisplayTokens,
        accessibility: &AccessibilityPreferences,
        live: &BTreeMap<NodeId, String>,
        scroll: &BTreeMap<NodeId, u32>,
    ) -> Result<(), UiError> {
        let _ = (live, scroll);
        self.update_view(
            view,
            &page.legacy_view_model(),
            revision,
            tokens,
            accessibility,
        )
    }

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

    fn take_live_inputs(&mut self, _view: ViewId) -> Vec<(NodeId, LiveFieldInput)> {
        Vec::new()
    }

    fn focus_page_target(
        &mut self,
        _view: ViewId,
        _target: Option<&FocusTarget>,
        _scroll: &BTreeMap<NodeId, u32>,
    ) {
    }

    fn take_window_size_inputs(&mut self) -> Vec<(WindowId, u32, u32)> {
        Vec::new()
    }

    fn take_text_metric_inputs(&mut self) -> Vec<(WindowId, TextMetrics)> {
        Vec::new()
    }

    fn take_page_focus_inputs(&mut self) -> Vec<(ViewId, FocusTarget)> {
        Vec::new()
    }

    fn has_native_focus(&mut self, _view: ViewId) -> bool {
        false
    }

    #[cfg(test)]
    fn rendered_label_width(&self, _view: ViewId, _node: &NodeId) -> Option<u32> {
        None
    }

    #[cfg(test)]
    fn focused_widget_name(&self, _view: ViewId) -> Option<String> {
        None
    }

    #[cfg(test)]
    fn live_field_text(&self, _view: ViewId, _node: &NodeId) -> Option<String> {
        None
    }

    #[cfg(test)]
    fn focused_widget_matches_node(&self, _view: ViewId, _node: &NodeId) -> bool {
        false
    }

    #[allow(dead_code)]
    fn presentation_revision_hint(&self) -> Option<PresentationRevision> {
        None
    }
}
