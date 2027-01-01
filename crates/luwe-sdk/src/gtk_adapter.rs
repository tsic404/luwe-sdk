use std::collections::HashMap;
use std::sync::mpsc::TryRecvError;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Orientation, TextDirection};
use luwe_sdk_controls::{
    AccessibilityPreferences, Control as ControlsControl, DisplayTokens, ExtendedControlModel,
    ExtendedEventStream, ExtendedView as ControlsExtendedView,
};

use crate::accessibility::model_accessible;
use crate::adapter::{AccessibleNode, BackendAdapter};
use crate::capability::{BackendCapabilities, Capability, CapabilitySupport};
use crate::error::{error, UiError, UiErrorKind};
use crate::events::{convert_extended_kind, UserEvent};
use crate::ids::{Revision, SurfaceId, ViewId, WindowId};
use crate::model::{LayoutAxis, LayoutDirection, LayoutSpec, ViewModel, ViewNode};
use crate::presentation::{
    CompositingState, ContrastMode, PresentationValue, ResolvedPresentation, ThemeVariant,
};
use crate::runtime::WindowSpec;

struct AdapterWindow {
    id: WindowId,
    window: gtk4::Window,
    content: GtkBox,
    closed: Arc<AtomicBool>,
}

struct NodeBinding {
    _view: ControlsExtendedView,
    stream: ExtendedEventStream,
}

struct AdapterView {
    window: WindowId,
    model: ViewModel,
    entries: Vec<NodeBinding>,
}

/// GTK 4 backend adapter. It is private to the SDK: applications never see
/// native widgets, only neutral models and handles (C-76).
pub(crate) struct GtkAdapter {
    windows: HashMap<u64, AdapterWindow>,
    views: HashMap<u64, AdapterView>,
    #[cfg(test)]
    activation_request: Option<Arc<AtomicBool>>,
}

impl GtkAdapter {
    pub(crate) fn new() -> Self {
        Self {
            windows: HashMap::new(),
            views: HashMap::new(),
            #[cfg(test)]
            activation_request: None,
        }
    }

    /// Lets conformance fixtures drive the same activation path as a real
    /// click without exposing widgets outside the adapter.
    #[cfg(test)]
    pub(crate) fn with_activation_request(flag: Arc<AtomicBool>) -> Self {
        Self {
            activation_request: Some(flag),
            ..Self::new()
        }
    }

    fn platform_presentation() -> ResolvedPresentation {
        ResolvedPresentation {
            theme_variant: PresentationValue::Available(ThemeVariant::Light),
            contrast_mode: PresentationValue::Available(ContrastMode::Standard),
            reduced_transparency: PresentationValue::Available(false),
            compositing_state: PresentationValue::Available(CompositingState::Composited),
            material_support: PresentationValue::Available(true),
            blur_support: PresentationValue::Available(true),
            shadow_support: PresentationValue::Available(true),
            corner_radius_support: PresentationValue::Available(true),
            material_contrast: PresentationValue::Available(false),
        }
    }
}

impl BackendAdapter for GtkAdapter {
    fn capabilities(&self) -> BackendCapabilities {
        let capabilities = BackendCapabilities::new(1)
            .with(
                Capability::WindowContainersLayout,
                CapabilitySupport::supported(1),
            )
            .with(Capability::Accessibility, CapabilitySupport::supported(1))
            .with(Capability::ThemesResources, CapabilitySupport::supported(1))
            .with(Capability::Clipboard, CapabilitySupport::supported(1))
            .with(Capability::DragDrop, CapabilitySupport::supported(1))
            .with(Capability::Ime, CapabilitySupport::supported(1))
            .with(Capability::CustomCanvas, CapabilitySupport::unsupported())
            .with(
                Capability::SystemIntegration,
                CapabilitySupport::unsupported(),
            );
        capabilities.with(Capability::ProtectedInput, CapabilitySupport::supported(1))
    }

    fn initialize(&mut self) -> Result<(), UiError> {
        if gtk4::is_initialized() {
            return Ok(());
        }
        gtk4::init().map_err(|_| error("initialize", UiErrorKind::BackendFailure))
    }

    fn shutdown(&mut self) {
        self.views.clear();
        for (_, window) in self.windows.drain() {
            window.window.destroy();
        }
    }

    fn initial_surface_presentation(&mut self, _surface: SurfaceId) -> ResolvedPresentation {
        Self::platform_presentation()
    }

    fn create_window(&mut self, window: WindowId, spec: &WindowSpec) -> Result<(), UiError> {
        if !gtk4::is_initialized() {
            return Err(error("create_window", UiErrorKind::BackendFailure));
        }
        let native = gtk4::Window::new();
        native.set_title(Some(&spec.title));
        native.set_default_size(spec.size.min_width as i32, spec.size.min_height as i32);
        let content = GtkBox::new(Orientation::Vertical, 0);
        native.set_child(Some(&content));
        let closed = Arc::new(AtomicBool::new(false));
        let closed_flag = Arc::clone(&closed);
        native.connect_close_request(move |_| {
            closed_flag.store(true, Ordering::SeqCst);
            gtk4::glib::Propagation::Proceed
        });
        native.present();
        self.windows.insert(
            window.value,
            AdapterWindow {
                id: window,
                window: native,
                content,
                closed,
            },
        );
        Ok(())
    }

    fn close_window(&mut self, window: WindowId) {
        if let Some(entry) = self.windows.remove(&window.value) {
            entry.window.destroy();
        }
    }

    fn pump(&mut self) {
        let context = gtk4::glib::MainContext::default();
        while context.iteration(false) {}
    }

    fn take_closed_windows(&mut self) -> Vec<WindowId> {
        let closed: Vec<u64> = self
            .windows
            .iter()
            .filter(|(_, entry)| entry.closed.load(Ordering::SeqCst))
            .map(|(key, _)| *key)
            .collect();
        let mut windows = Vec::with_capacity(closed.len());
        for key in closed {
            if let Some(entry) = self.windows.remove(&key) {
                entry.window.destroy();
                windows.push(entry.id);
            }
        }
        windows
    }

    fn close_surface(&mut self, _surface: SurfaceId) {}

    fn set_root(
        &mut self,
        window: WindowId,
        view: ViewId,
        model: &ViewModel,
        revision: Revision,
        tokens: &DisplayTokens,
        accessibility: &AccessibilityPreferences,
    ) -> Result<(), UiError> {
        let content = match self.windows.get(&window.value) {
            Some(entry) => entry.content.clone(),
            None => return Err(error("set_root", UiErrorKind::BackendFailure)),
        };
        let mut bindings = Vec::new();
        let root = build_node(
            model,
            &model.root,
            revision,
            tokens,
            accessibility,
            &mut bindings,
        )?;
        clear_children(&content);
        content.append(&root);
        self.views.insert(
            view.value,
            AdapterView {
                window,
                model: model.clone(),
                entries: bindings,
            },
        );
        Ok(())
    }

    fn update_view(
        &mut self,
        view: ViewId,
        model: &ViewModel,
        revision: Revision,
        tokens: &DisplayTokens,
        accessibility: &AccessibilityPreferences,
    ) -> Result<(), UiError> {
        let Some(window_id) = self.views.get(&view.value).map(|entry| entry.window) else {
            return Ok(());
        };
        let content = match self.windows.get(&window_id.value) {
            Some(window) => window.content.clone(),
            None => return Ok(()),
        };
        let mut bindings = Vec::new();
        let root = build_node(
            model,
            &model.root,
            revision,
            tokens,
            accessibility,
            &mut bindings,
        )?;
        clear_children(&content);
        content.append(&root);
        self.views.insert(
            view.value,
            AdapterView {
                window: window_id,
                model: model.clone(),
                entries: bindings,
            },
        );
        Ok(())
    }

    fn close_view(&mut self, view: ViewId) {
        self.views.remove(&view.value);
    }

    fn take_events(&mut self, view: ViewId) -> Vec<UserEvent> {
        #[cfg(test)]
        if let Some(flag) = self.activation_request.as_ref() {
            if flag.swap(false, Ordering::SeqCst) {
                let window_id = self.views.get(&view.value).map(|entry| entry.window);
                if let Some(window_id) = window_id {
                    if let Some(window) = self.windows.get(&window_id.value) {
                        let root: gtk4::Widget = window.content.clone().upcast();
                        activate_first_button(&root);
                    }
                }
            }
        }
        let Some(entry) = self.views.get_mut(&view.value) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for binding in &mut entry.entries {
            loop {
                match binding.stream.try_recv() {
                    Ok(event) => events.push(UserEvent {
                        view_id: view,
                        control_id: event.control_id,
                        action_id: event.action_id,
                        revision: event.model_revision,
                        kind: convert_extended_kind(event.kind),
                    }),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
        }
        events
    }

    fn accessible_state(&mut self, view: ViewId) -> Vec<AccessibleNode> {
        let Some(entry) = self.views.get(&view.value) else {
            return Vec::new();
        };
        model_accessible(&entry.model)
    }

    fn take_presentation_updates(
        &mut self,
    ) -> Vec<(crate::PresentationScope, ResolvedPresentation)> {
        Vec::new()
    }
}

fn clear_children(container: &GtkBox) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

#[cfg(test)]
fn activate_first_button(widget: &gtk4::Widget) -> bool {
    if let Some(button) = widget.downcast_ref::<gtk4::Button>() {
        // Emitting "clicked" drives the same handler a pointer click would,
        // without needing the widget to be realized by a compositor.
        button.emit_by_name::<()>("clicked", &[]);
        return true;
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if activate_first_button(&current) {
            return true;
        }
        child = current.next_sibling();
    }
    false
}

fn orientation(axis: LayoutAxis) -> Orientation {
    match axis {
        LayoutAxis::Horizontal => Orientation::Horizontal,
        LayoutAxis::Vertical => Orientation::Vertical,
    }
}

fn direction(direction: LayoutDirection) -> Option<TextDirection> {
    match direction {
        LayoutDirection::Inherit => None,
        LayoutDirection::Ltr => Some(TextDirection::Ltr),
        LayoutDirection::Rtl => Some(TextDirection::Rtl),
    }
}

fn build_container_widget(layout: &LayoutSpec) -> GtkBox {
    let container = GtkBox::new(orientation(layout.axis), layout.spacing as i32);
    if let Some(dir) = direction(layout.direction) {
        container.set_direction(dir);
    }
    container.set_margin_top(layout.padding as i32);
    container.set_margin_bottom(layout.padding as i32);
    container.set_margin_start(layout.padding as i32);
    container.set_margin_end(layout.padding as i32);
    container
}

fn build_node(
    model: &ViewModel,
    id: &crate::NodeId,
    revision: Revision,
    tokens: &DisplayTokens,
    accessibility: &AccessibilityPreferences,
    bindings: &mut Vec<NodeBinding>,
) -> Result<gtk4::Widget, UiError> {
    let node = model
        .node(id)
        .ok_or_else(|| error("render", UiErrorKind::InvalidArgument))?;
    match node {
        ViewNode::Container(container) => {
            let widget = build_container_widget(&container.layout);
            for child in &container.children {
                let child_widget =
                    build_node(model, child, revision, tokens, accessibility, bindings)?;
                widget.append(&child_widget);
            }
            Ok(widget.upcast())
        }
        ViewNode::Control(control) => {
            let view = ControlsControl::bind_extended(
                ExtendedControlModel::Existing(control.clone()),
                tokens.clone(),
                accessibility.clone(),
                revision,
            )
            .map_err(|_| error("render", UiErrorKind::BackendFailure))?;
            let stream = view.user_events();
            let widget = view.widget().clone();
            bindings.push(NodeBinding {
                _view: view,
                stream,
            });
            Ok(widget)
        }
        ViewNode::Extended(control) => {
            let view = ControlsControl::bind_extended(
                control.clone(),
                tokens.clone(),
                accessibility.clone(),
                revision,
            )
            .map_err(|_| error("render", UiErrorKind::BackendFailure))?;
            let stream = view.user_events();
            let widget = view.widget().clone();
            bindings.push(NodeBinding {
                _view: view,
                stream,
            });
            Ok(widget)
        }
    }
}
