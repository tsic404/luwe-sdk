use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::TryRecvError;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use gtk4::glib::translate::from_glib_none;
use gtk4::pango;
use gtk4::pango::prelude::FontMapExt;
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, CssProvider, Orientation, TextDirection};
use luwe_sdk_controls::{
    AccessibilityPreferences, Availability, Control as ControlsControl, DisplayTokens,
    ExtendedControlModel, ExtendedEventStream, ExtendedView as ControlsExtendedView,
};

use crate::accessibility::{model_accessible, page_accessible};
use crate::adapter::{AccessibleNode, BackendAdapter};
use crate::capability::{BackendCapabilities, Capability, CapabilitySupport};
use crate::error::{error, UiError, UiErrorKind};
use crate::events::{convert_extended_kind, UserEvent, UserEventKind};
use crate::ids::{NodeId, Revision, SurfaceId, ViewId, WindowId};
use crate::metrics::TextMetrics;
use crate::model::{LayoutAxis, LayoutDirection, LayoutSpec, ViewModel, ViewNode};
use crate::page::{
    FocusTarget, Heading, HeadingRole, LiveField, LiveFieldInput, PageModel, PageNode, Text,
};
use crate::presentation::{
    CompositingState, ContrastMode, PresentationValue, ResolvedPresentation, ThemeVariant,
};
use crate::runtime::WindowSpec;

#[link(name = "pangocairo-1.0")]
extern "C" {
    fn pango_cairo_font_map_get_default() -> *mut pango::ffi::PangoFontMap;
}

thread_local! {
    static PANGO_CONTEXT: pango::Context = {
        // GTK ships PangoCairo; its default font map resolves the fontconfig
        // fallback chain without requiring GTK or display initialization.
        let font_map: pango::FontMap = unsafe { from_glib_none(pango_cairo_font_map_get_default()) };
        let context = font_map.create_context();
        // Match GTK label shaping so the reported minimum width is not rounded
        // below the width an unbreakable label actually requires.
        context.set_round_glyph_positions(false);
        context
    };
}

pub(crate) fn measure_text_width(text: &str, metrics: &TextMetrics) -> u32 {
    text.split_whitespace()
        .map(|token| measure_token_width(token, metrics))
        .max()
        .unwrap_or(0)
}

fn measure_token_width(token: &str, metrics: &TextMetrics) -> u32 {
    if token.is_empty() {
        return 0;
    }
    let width =
        measure_token_layout(token, metrics, false).max(measure_token_layout(token, metrics, true));
    width.div_ceil(pango::SCALE as u64).min(u64::from(u32::MAX)) as u32
}

fn measure_token_layout(token: &str, metrics: &TextMetrics, round_positions: bool) -> u64 {
    let family = format!("{}, {}", metrics.font_family, metrics.fallback_family);
    let absolute_size = f64::from(metrics.font_size) * f64::from(metrics.scale_percent) / 100.0
        * f64::from(pango::SCALE);
    PANGO_CONTEXT.with(|context| {
        context.set_round_glyph_positions(round_positions);
        let mut description = pango::FontDescription::new();
        description.set_family(&family);
        description.set_absolute_size(absolute_size);
        let layout = pango::Layout::new(context);
        layout.set_font_description(Some(&description));
        layout.set_text(token);
        layout.size().0.max(0) as u64
    })
}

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
    page: Option<PageModel>,
    entries: Vec<NodeBinding>,
    node_widgets: HashMap<NodeId, gtk4::Widget>,
    scrolls: HashMap<NodeId, gtk4::ScrolledWindow>,
    focus_widgets: Vec<(FocusTarget, gtk4::Widget)>,
}

/// GTK 4 backend adapter. It is private to the SDK: applications never see
/// native widgets, only neutral models and handles (C-76).
pub(crate) struct GtkAdapter {
    windows: HashMap<u64, AdapterWindow>,
    views: HashMap<u64, AdapterView>,
    live_inputs: Arc<Mutex<Vec<(u64, NodeId, LiveFieldInput)>>>,
    pending_events: Arc<Mutex<Vec<(u64, UserEvent)>>>,
    css_provider: Option<CssProvider>,
    text_metrics: Option<TextMetrics>,
    focus_inputs: Arc<Mutex<Vec<(u64, usize)>>>,
    #[cfg(test)]
    activation_request: Option<Arc<AtomicBool>>,
}

impl GtkAdapter {
    pub(crate) fn new() -> Self {
        Self {
            windows: HashMap::new(),
            views: HashMap::new(),
            live_inputs: Arc::new(Mutex::new(Vec::new())),
            pending_events: Arc::new(Mutex::new(Vec::new())),
            css_provider: None,
            text_metrics: None,
            focus_inputs: Arc::new(Mutex::new(Vec::new())),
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

    #[cfg(test)]
    pub(crate) fn live_field_entry(&self, view: ViewId, node: &NodeId) -> Option<gtk4::Entry> {
        let entry = self.views.get(&view.value)?;
        let widget = entry.node_widgets.get(node)?;
        find_live_entry(widget)
    }

    #[cfg(test)]
    pub(crate) fn committed_text_metrics(&self) -> Option<TextMetrics> {
        self.text_metrics.clone()
    }

    #[cfg(test)]
    pub(crate) fn label_layout_width_px(&self, view: ViewId, node: &NodeId) -> Option<u32> {
        let widget = self.views.get(&view.value)?.node_widgets.get(node)?;
        let label = match widget.clone().downcast::<gtk4::Label>() {
            Ok(label) => label,
            Err(widget) => find_first_label(&widget)?,
        };
        let width = label.layout().size().0.max(0) as u64;
        Some(width.div_ceil(pango::SCALE as u64) as u32)
    }

    #[cfg(test)]
    pub(crate) fn first_label_layout_width_px(&self, view: ViewId) -> Option<u32> {
        let entry = self.views.get(&view.value)?;
        let window = self.windows.get(&entry.window.value)?;
        let content: gtk4::Widget = window.content.clone().upcast();
        let label = find_first_label(&content)?;
        let width = label.layout().size().0.max(0) as u64;
        Some(width.div_ceil(pango::SCALE as u64) as u32)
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

    fn sync_text_metrics(&mut self) {
        if !gtk4::is_initialized() {
            return;
        }
        let Some(metrics) = host_text_metrics() else {
            return;
        };
        if self.text_metrics.as_ref() == Some(&metrics) && self.css_provider.is_some() {
            return;
        }
        self.install_css_provider();
        if let Some(provider) = &self.css_provider {
            provider.load_from_data(&content_css(&metrics));
        }
        self.text_metrics = Some(metrics);
    }

    fn install_css_provider(&mut self) {
        if self.css_provider.is_some() {
            return;
        }
        let Some(display) = gtk4::gdk::Display::default() else {
            return;
        };
        let provider = CssProvider::new();
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        self.css_provider = Some(provider);
    }

    fn focused_marker_for_window(&self, window: WindowId) -> Option<String> {
        let window = self.windows.get(&window.value)?;
        focused_marker(&window.window)
    }

    fn restore_focus_marker(&self, window: WindowId, marker: Option<&str>) -> bool {
        let Some(window) = self.windows.get(&window.value) else {
            return false;
        };
        let Some(marker) = marker else {
            return false;
        };
        let root: gtk4::Widget = window.content.clone().upcast();
        let Some(widget) = find_named_widget(&root, marker) else {
            return false;
        };
        widget.grab_focus()
    }

    fn focused_target_for_window(&self, window: WindowId) -> Option<FocusTarget> {
        let window = self.windows.get(&window.value)?;
        let focused = focused_widget(&window.window)?;
        let identity = widget_identity(&focused);
        self.views
            .values()
            .filter(|view| view.window.value == window.id.value)
            .find_map(|view| {
                view.focus_widgets
                    .iter()
                    .find(|(_, widget)| widget_identity(widget) == identity)
                    .map(|(target, _)| target.clone())
            })
    }

    fn restore_focus_target(&self, view: ViewId, target: Option<&FocusTarget>) -> bool {
        let Some(target) = target else {
            return false;
        };
        let Some(entry) = self.views.get(&view.value) else {
            return false;
        };
        let Some((_, widget)) = entry
            .focus_widgets
            .iter()
            .find(|(candidate, _)| candidate == target)
        else {
            return false;
        };
        widget.grab_focus()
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

    fn text_width(&self, text: &str, metrics: &TextMetrics) -> u32 {
        measure_text_width(text, metrics)
    }

    fn initialize(&mut self) -> Result<(), UiError> {
        if !gtk4::is_initialized() {
            gtk4::init().map_err(|_| error("initialize", UiErrorKind::BackendFailure))?;
        }
        self.sync_text_metrics();
        Ok(())
    }

    fn shutdown(&mut self) {
        self.views.clear();
        for (_, window) in self.windows.drain() {
            window.window.destroy();
        }
        if let (Some(display), Some(provider)) =
            (gtk4::gdk::Display::default(), self.css_provider.take())
        {
            gtk4::style_context_remove_provider_for_display(&display, &provider);
        }
        self.text_metrics = None;
    }

    fn initial_surface_presentation(&mut self, _surface: SurfaceId) -> ResolvedPresentation {
        Self::platform_presentation()
    }

    fn create_window(&mut self, window: WindowId, spec: &WindowSpec) -> Result<(), UiError> {
        if !gtk4::is_initialized() {
            return Err(error("create_window", UiErrorKind::BackendFailure));
        }
        self.sync_text_metrics();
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
        let focus_inputs = Arc::clone(&self.focus_inputs);
        let window_key = window.value;
        native.connect_focus_widget_notify(move |window| {
            if let Some(widget) = focused_widget(window) {
                if let Ok(mut queue) = focus_inputs.lock() {
                    queue.push((window_key, widget_identity(&widget)));
                }
            }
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
        self.sync_text_metrics();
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
        let previous_focus = self.focused_marker_for_window(window);
        let previous_target = self.focused_target_for_window(window);
        let mut bindings = Vec::new();
        let root = build_node(
            model,
            &model.root,
            revision,
            tokens,
            accessibility,
            &mut bindings,
        )?;
        if let Some(entry) = self.windows.get(&window.value) {
            gtk4::prelude::GtkWindowExt::set_focus(&entry.window, None::<&gtk4::Widget>);
        }
        clear_children(&content);
        content.append(&root);
        self.views.insert(
            view.value,
            AdapterView {
                window,
                model: model.clone(),
                page: None,
                entries: bindings,
                node_widgets: HashMap::new(),
                scrolls: HashMap::new(),
                focus_widgets: Vec::new(),
            },
        );
        if !self.restore_focus_target(view, previous_target.as_ref()) {
            self.restore_focus_marker(window, previous_focus.as_deref());
        }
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
        let previous_focus = self.focused_marker_for_window(window_id);
        let previous_target = self.focused_target_for_window(window_id);
        let mut bindings = Vec::new();
        let root = build_node(
            model,
            &model.root,
            revision,
            tokens,
            accessibility,
            &mut bindings,
        )?;
        if let Some(entry) = self.windows.get(&window_id.value) {
            gtk4::prelude::GtkWindowExt::set_focus(&entry.window, None::<&gtk4::Widget>);
        }
        clear_children(&content);
        content.append(&root);
        self.views.insert(
            view.value,
            AdapterView {
                window: window_id,
                model: model.clone(),
                page: None,
                entries: bindings,
                node_widgets: HashMap::new(),
                scrolls: HashMap::new(),
                focus_widgets: Vec::new(),
            },
        );
        if !self.restore_focus_target(view, previous_target.as_ref()) {
            self.restore_focus_marker(window_id, previous_focus.as_deref());
        }
        Ok(())
    }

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
        let content = match self.windows.get(&window.value) {
            Some(entry) => entry.content.clone(),
            None => return Err(error("set_root", UiErrorKind::BackendFailure)),
        };
        let previous_focus = self.focused_marker_for_window(window);
        let previous_target = self.focused_target_for_window(window);
        let built = build_page_tree(
            page,
            view,
            revision,
            tokens,
            accessibility,
            live,
            Arc::clone(&self.live_inputs),
            Arc::clone(&self.pending_events),
        )?;
        let focus_widgets = page_focus_widgets(page, &built.node_widgets);
        if let Some(entry) = self.windows.get(&window.value) {
            gtk4::prelude::GtkWindowExt::set_focus(&entry.window, None::<&gtk4::Widget>);
        }
        clear_children(&content);
        content.append(&built.root);
        self.views.insert(
            view.value,
            AdapterView {
                window,
                model: page.legacy_view_model(),
                page: Some(page.clone()),
                entries: built.bindings,
                node_widgets: built.node_widgets,
                scrolls: built.scrolls,
                focus_widgets,
            },
        );
        apply_scroll_offsets(&self.views, view, scroll);
        if !self.restore_focus_target(view, previous_target.as_ref()) {
            self.restore_focus_marker(window, previous_focus.as_deref());
        }
        Ok(())
    }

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
        let Some(window_id) = self.views.get(&view.value).map(|entry| entry.window) else {
            return Ok(());
        };
        let content = match self.windows.get(&window_id.value) {
            Some(window) => window.content.clone(),
            None => return Ok(()),
        };
        let previous_focus = self.focused_marker_for_window(window_id);
        let previous_target = self.focused_target_for_window(window_id);
        let built = build_page_tree(
            page,
            view,
            revision,
            tokens,
            accessibility,
            live,
            Arc::clone(&self.live_inputs),
            Arc::clone(&self.pending_events),
        )?;
        let focus_widgets = page_focus_widgets(page, &built.node_widgets);
        if let Some(entry) = self.windows.get(&window_id.value) {
            gtk4::prelude::GtkWindowExt::set_focus(&entry.window, None::<&gtk4::Widget>);
        }
        clear_children(&content);
        content.append(&built.root);
        self.views.insert(
            view.value,
            AdapterView {
                window: window_id,
                model: page.legacy_view_model(),
                page: Some(page.clone()),
                entries: built.bindings,
                node_widgets: built.node_widgets,
                scrolls: built.scrolls,
                focus_widgets,
            },
        );
        apply_scroll_offsets(&self.views, view, scroll);
        if !self.restore_focus_target(view, previous_target.as_ref()) {
            self.restore_focus_marker(window_id, previous_focus.as_deref());
        }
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
        let mut events = Vec::new();
        if let Ok(mut pending) = self.pending_events.lock() {
            let mut remaining = Vec::new();
            for (key, event) in pending.drain(..) {
                if key == view.value {
                    events.push(event);
                } else {
                    remaining.push((key, event));
                }
            }
            *pending = remaining;
        }
        let Some(entry) = self.views.get_mut(&view.value) else {
            return Vec::new();
        };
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

    fn take_live_inputs(&mut self, view: ViewId) -> Vec<(NodeId, LiveFieldInput)> {
        let Ok(mut pending) = self.live_inputs.lock() else {
            return Vec::new();
        };
        let mut inputs = Vec::new();
        let mut remaining = Vec::new();
        for (key, node, input) in pending.drain(..) {
            if key == view.value {
                inputs.push((node, input));
            } else {
                remaining.push((key, node, input));
            }
        }
        *pending = remaining;
        inputs
    }

    fn focus_page_target(
        &mut self,
        view: ViewId,
        target: Option<&FocusTarget>,
        scroll: &BTreeMap<NodeId, u32>,
    ) {
        apply_scroll_offsets(&self.views, view, scroll);
        let Some(entry) = self.views.get(&view.value) else {
            return;
        };
        let Some(target) = target else {
            return;
        };
        let Some(root) = entry.node_widgets.get(&target.node_id) else {
            return;
        };
        let widget = if let Some(item) = target.item_id.as_ref() {
            find_named_widget(root, &format!("focus:action:{}", item.as_str()))
        } else {
            match entry
                .page
                .as_ref()
                .and_then(|page| page.node(&target.node_id))
            {
                Some(PageNode::Heading(heading)) => {
                    find_named_widget(root, &format!("focus:heading:{}", heading.id.as_str()))
                }
                Some(PageNode::LiveField(live)) => find_named_widget(
                    root,
                    &format!("focus:action:{}", live.field.action_id.as_str()),
                ),
                _ => find_first_focus_widget(root),
            }
        };
        if let Some(widget) = widget {
            widget.grab_focus();
        }
    }

    fn accessible_state(&mut self, view: ViewId) -> Vec<AccessibleNode> {
        let Some(entry) = self.views.get(&view.value) else {
            return Vec::new();
        };
        match &entry.page {
            Some(page) => page_accessible(page),
            None => model_accessible(&entry.model),
        }
    }

    fn take_presentation_updates(
        &mut self,
    ) -> Vec<(crate::PresentationScope, ResolvedPresentation)> {
        Vec::new()
    }

    fn take_window_size_inputs(&mut self) -> Vec<(WindowId, u32, u32)> {
        self.windows
            .values()
            .filter_map(|entry| {
                // Before mapping GTK reports a placeholder allocation, not the window content area.
                if !entry.content.is_mapped() {
                    return None;
                }
                let width = entry.content.width();
                let height = entry.content.height();
                (width > 0 && height > 0).then_some((entry.id, width as u32, height as u32))
            })
            .collect()
    }

    fn take_text_metric_inputs(&mut self) -> Vec<(WindowId, TextMetrics)> {
        if self.windows.is_empty() || !gtk4::is_initialized() {
            return Vec::new();
        }
        self.sync_text_metrics();
        let Some(metrics) = self.text_metrics.clone() else {
            return Vec::new();
        };
        self.windows
            .values()
            .map(|entry| (entry.id, metrics.clone()))
            .collect()
    }

    fn take_page_focus_inputs(&mut self) -> Vec<(ViewId, FocusTarget)> {
        let pending = match self.focus_inputs.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => return Vec::new(),
        };
        let mut inputs = Vec::new();
        for (window_key, identity) in pending {
            for (&view_key, view) in &self.views {
                if view.window.value != window_key || view.page.is_none() {
                    continue;
                }
                if let Some((target, _)) = view
                    .focus_widgets
                    .iter()
                    .find(|(_, widget)| widget_identity(widget) == identity)
                {
                    inputs.push((
                        ViewId {
                            runtime_id: view.window.runtime_id,
                            value: view_key,
                        },
                        target.clone(),
                    ));
                    break;
                }
            }
        }
        inputs
    }

    fn has_native_focus(&mut self, view: ViewId) -> bool {
        self.views
            .get(&view.value)
            .and_then(|entry| self.focused_target_for_window(entry.window))
            .is_some()
    }

    #[cfg(test)]
    fn rendered_label_width(&self, view: ViewId, node: &NodeId) -> Option<u32> {
        self.label_layout_width_px(view, node)
    }

    #[cfg(test)]
    fn focused_widget_name(&self, view: ViewId) -> Option<String> {
        let entry = self.views.get(&view.value)?;
        let window = self.windows.get(&entry.window.value)?;
        let mut current = gtk4::prelude::GtkWindowExt::focus(&window.window);
        while let Some(widget) = current {
            let name = widget.widget_name();
            if name.starts_with("focus:") {
                return Some(name.to_string());
            }
            current = widget.parent();
        }
        None
    }

    #[cfg(test)]
    fn live_field_text(&self, view: ViewId, node: &NodeId) -> Option<String> {
        self.live_field_entry(view, node)
            .map(|entry| entry.text().to_string())
    }

    #[cfg(test)]
    fn focused_widget_matches_node(&self, view: ViewId, node: &NodeId) -> bool {
        let Some(entry) = self.views.get(&view.value) else {
            return false;
        };
        let Some(window) = self.windows.get(&entry.window.value) else {
            return false;
        };
        let Some(focused) = focused_widget(&window.window) else {
            return false;
        };
        let Some(root) = entry.node_widgets.get(node) else {
            return false;
        };
        let Some(widget) = find_first_focus_widget(root) else {
            return false;
        };
        widget_identity(&focused) == widget_identity(&widget)
    }
}

fn host_text_metrics() -> Option<TextMetrics> {
    let settings = gtk4::Settings::default()?;
    let description = settings
        .gtk_font_name()
        .map(|name| pango::FontDescription::from_string(name.as_str()))
        .unwrap_or_else(|| pango::FontDescription::from_string("Sans 11"));
    let font_family = description
        .family()
        .map(|family| family.to_string())
        .filter(|family| !family.is_empty())
        .unwrap_or_else(|| "Sans".to_string());
    let font_size = if description.size() > 0 {
        (f64::from(description.size()) / f64::from(pango::SCALE) * 96.0 / 72.0)
            .round()
            .max(1.0) as u32
    } else {
        TextMetrics::default().font_size
    };
    let dpi = settings.gtk_xft_dpi();
    let scale_percent = if dpi > 0 {
        (f64::from(dpi) / (96.0 * 1024.0) * 100.0)
            .round()
            .clamp(1.0, 100_000.0) as u32
    } else {
        100
    };
    let metrics = TextMetrics {
        font_family,
        fallback_family: "sans-serif".to_string(),
        font_size,
        scale_percent,
    };
    metrics.validate().ok().map(|()| metrics)
}

fn content_css(metrics: &TextMetrics) -> String {
    let family = css_quoted(&metrics.font_family);
    let fallback = css_quoted(&metrics.fallback_family);
    let effective_size = f64::from(metrics.font_size) * f64::from(metrics.scale_percent) / 100.0;
    let mut size = format!("{effective_size:.3}");
    while size.ends_with('0') {
        size.pop();
    }
    if size.ends_with('.') {
        size.pop();
    }
    format!(
        ".sdk-page, .sdk-page label, .sdk-page entry {{\n  font-family: \"{family}\", \"{fallback}\";\n  font-size: {size}px;\n}}\n"
    )
}

fn css_quoted(value: &str) -> String {
    value
        .chars()
        .flat_map(|character| match character {
            '\\' => "\\\\".chars().collect::<Vec<_>>(),
            '"' => "\\\"".chars().collect(),
            '\n' | '\r' => " ".chars().collect(),
            _ => vec![character],
        })
        .collect()
}

fn clear_children(container: &GtkBox) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

struct BuiltPage {
    root: gtk4::Widget,
    bindings: Vec<NodeBinding>,
    node_widgets: HashMap<NodeId, gtk4::Widget>,
    scrolls: HashMap<NodeId, gtk4::ScrolledWindow>,
}

struct PageBuildCtx<'a> {
    page: &'a PageModel,
    view: ViewId,
    revision: Revision,
    tokens: &'a DisplayTokens,
    accessibility: &'a AccessibilityPreferences,
    live: &'a BTreeMap<NodeId, String>,
    live_inputs: Arc<Mutex<Vec<(u64, NodeId, LiveFieldInput)>>>,
    pending_events: Arc<Mutex<Vec<(u64, UserEvent)>>>,
    bindings: Vec<NodeBinding>,
    node_widgets: HashMap<NodeId, gtk4::Widget>,
    scrolls: HashMap<NodeId, gtk4::ScrolledWindow>,
}

#[allow(clippy::too_many_arguments)]
fn build_page_tree(
    page: &PageModel,
    view: ViewId,
    revision: Revision,
    tokens: &DisplayTokens,
    accessibility: &AccessibilityPreferences,
    live: &BTreeMap<NodeId, String>,
    live_inputs: Arc<Mutex<Vec<(u64, NodeId, LiveFieldInput)>>>,
    pending_events: Arc<Mutex<Vec<(u64, UserEvent)>>>,
) -> Result<BuiltPage, UiError> {
    let mut ctx = PageBuildCtx {
        page,
        view,
        revision,
        tokens,
        accessibility,
        live,
        live_inputs,
        pending_events,
        bindings: Vec::new(),
        node_widgets: HashMap::new(),
        scrolls: HashMap::new(),
    };
    let root = ctx.build(&page.root)?;
    // Keep the measured font policy scoped to extended pages so legacy roots
    // continue to inherit the GTK theme font.
    root.add_css_class("sdk-page");
    Ok(BuiltPage {
        root,
        bindings: ctx.bindings,
        node_widgets: ctx.node_widgets,
        scrolls: ctx.scrolls,
    })
}

impl PageBuildCtx<'_> {
    fn build(&mut self, id: &NodeId) -> Result<gtk4::Widget, UiError> {
        let node = self
            .page
            .node(id)
            .ok_or_else(|| error("render", UiErrorKind::InvalidArgument))?;
        let widget: gtk4::Widget = match node {
            PageNode::Existing(ViewNode::Container(container)) => {
                let widget = build_container_widget(&container.layout);
                for child in &container.children {
                    let child_widget = self.build(child)?;
                    widget.append(&child_widget);
                }
                widget.upcast()
            }
            PageNode::Existing(ViewNode::Control(control)) => {
                let view = ControlsControl::bind_extended(
                    ExtendedControlModel::Existing(control.clone()),
                    self.tokens.clone(),
                    self.accessibility.clone(),
                    self.revision,
                )
                .map_err(|_| error("render", UiErrorKind::BackendFailure))?;
                let stream = view.user_events();
                let widget = view.widget().clone();
                self.bindings.push(NodeBinding {
                    _view: view,
                    stream,
                });
                widget
            }
            PageNode::Existing(ViewNode::Extended(control)) => {
                let view = ControlsControl::bind_extended(
                    control.clone(),
                    self.tokens.clone(),
                    self.accessibility.clone(),
                    self.revision,
                )
                .map_err(|_| error("render", UiErrorKind::BackendFailure))?;
                let stream = view.user_events();
                let widget = view.widget().clone();
                self.bindings.push(NodeBinding {
                    _view: view,
                    stream,
                });
                widget
            }
            PageNode::Heading(heading) => build_heading(heading).upcast(),
            PageNode::Text(text) => build_text(text).upcast(),
            PageNode::Card(card) => {
                let card_widget = GtkBox::new(Orientation::Vertical, 8);
                card_widget.set_margin_top(12);
                card_widget.set_margin_bottom(12);
                card_widget.set_margin_start(12);
                card_widget.set_margin_end(12);
                card_widget.add_css_class(&format!("sdk-card-{}", card.role.label()));
                for child in &card.children {
                    let child_widget = self.build(child)?;
                    card_widget.append(&child_widget);
                }
                if card.preview.is_some() {
                    let preview = GtkBox::new(Orientation::Vertical, 0);
                    preview.add_css_class("sdk-resource-preview");
                    preview.set_hexpand(true);
                    card_widget.append(&preview);
                }
                card_widget.upcast()
            }
            PageNode::VerticalScroll(scroll) => {
                let scrolled = gtk4::ScrolledWindow::new();
                scrolled.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
                scrolled.set_propagate_natural_height(false);
                scrolled.set_min_content_height(0);
                scrolled.set_hexpand(true);
                scrolled.set_vexpand(true);
                let content = GtkBox::new(Orientation::Vertical, 8);
                for child in &scroll.children {
                    let child_widget = self.build(child)?;
                    content.append(&child_widget);
                }
                scrolled.set_child(Some(&content));
                self.scrolls.insert(id.clone(), scrolled.clone());
                scrolled.upcast()
            }
            PageNode::LiveField(live) => self.build_live_field(id, live)?,
        };
        self.node_widgets.insert(id.clone(), widget.clone());
        Ok(widget)
    }

    fn build_live_field(
        &mut self,
        node_id: &NodeId,
        live: &LiveField,
    ) -> Result<gtk4::Widget, UiError> {
        let wrapper = GtkBox::new(Orientation::Vertical, 4);
        wrapper.add_css_class("sdk-live-field");
        let label = gtk4::Label::new(Some(&live.field.name));
        label.set_xalign(0.0);
        label.set_widget_name("live-field-label");
        wrapper.append(&label);

        let editable = matches!(live.field.availability, Availability::Enabled);
        let initial = self
            .live
            .get(node_id)
            .cloned()
            .unwrap_or_else(|| live.field.value.clone().unwrap_or_default());
        let entry = gtk4::Entry::new();
        entry.set_text(&initial);
        entry.set_editable(editable);
        entry.set_sensitive(editable);
        entry.set_widget_name(&format!("focus:action:{}", live.field.action_id.as_str()));
        entry.set_hexpand(true);

        let last = Arc::new(Mutex::new(initial));
        let live_inputs = Arc::clone(&self.live_inputs);
        let view = self.view;
        let input_node = node_id.clone();
        entry.connect_changed(move |entry| {
            let text = entry.text().to_string();
            let Ok(mut last_text) = last.lock() else {
                return;
            };
            if *last_text == text {
                return;
            }
            *last_text = text.clone();
            drop(last_text);
            if let Ok(mut queue) = live_inputs.lock() {
                queue.push((
                    view.value,
                    input_node.clone(),
                    LiveFieldInput::Replace(text),
                ));
            }
        });

        let pending_events = Arc::clone(&self.pending_events);
        let control_id = live.field.control_id.clone();
        let action_id = live.field.action_id.clone();
        let revision = self.revision;
        entry.connect_activate(move |entry| {
            let event = UserEvent {
                view_id: view,
                control_id: control_id.clone(),
                action_id: action_id.clone(),
                revision,
                kind: UserEventKind::FieldEditRequested {
                    value: entry.text().to_string(),
                },
            };
            if let Ok(mut queue) = pending_events.lock() {
                queue.push((view.value, event));
            }
        });
        wrapper.append(&entry);
        if let Some(helper) = &live.field.helper_text {
            let help = gtk4::Label::new(Some(helper));
            help.set_xalign(0.0);
            help.set_wrap(true);
            help.add_css_class("sdk-helper-text");
            wrapper.append(&help);
        }
        if !editable {
            wrapper.add_css_class("sdk-live-field-disabled");
        }
        Ok(wrapper.upcast())
    }
}

fn build_heading(heading: &Heading) -> gtk4::Widget {
    let wrapper = GtkBox::new(Orientation::Vertical, 0);
    wrapper.set_focusable(true);
    wrapper.set_can_focus(true);
    wrapper.set_widget_name(&format!("focus:heading:{}", heading.id.as_str()));
    let label = gtk4::Label::new(Some(&heading.text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_accessible_role(gtk4::AccessibleRole::Heading);
    label.add_css_class("sdk-heading");
    label.add_css_class(match heading.role {
        HeadingRole::Page => "sdk-heading-page",
        HeadingRole::Dialog => "sdk-heading-dialog",
        HeadingRole::Group => "sdk-heading-group",
    });
    wrapper.append(&label);
    wrapper.upcast()
}

fn build_text(text: &Text) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("sdk-text");
    label.add_css_class(&format!("sdk-text-{}", text.role.label()));
    label.add_css_class(&format!("sdk-tone-{}", text.tone.label()));
    label
}

fn apply_scroll_offsets(
    views: &HashMap<u64, AdapterView>,
    view: ViewId,
    scroll: &BTreeMap<NodeId, u32>,
) {
    let Some(entry) = views.get(&view.value) else {
        return;
    };
    for (node, offset) in scroll {
        if let Some(scrolled) = entry.scrolls.get(node) {
            scrolled.vadjustment().set_value(*offset as f64);
        }
    }
}

fn find_named_widget(root: &gtk4::Widget, name: &str) -> Option<gtk4::Widget> {
    if root.widget_name().as_str() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(current) = child {
        if let Some(found) = find_named_widget(&current, name) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

fn widget_identity(widget: &gtk4::Widget) -> usize {
    widget.as_ptr() as usize
}

fn focused_widget(window: &gtk4::Window) -> Option<gtk4::Widget> {
    let mut current = gtk4::prelude::GtkWindowExt::focus(window);
    while let Some(widget) = current {
        let name = widget.widget_name();
        if name.starts_with("focus:") {
            return Some(widget);
        }
        current = widget.parent();
    }
    None
}

fn focused_marker(window: &gtk4::Window) -> Option<String> {
    focused_widget(window).map(|widget| widget.widget_name().to_string())
}

fn page_focus_widgets(
    page: &PageModel,
    node_widgets: &HashMap<NodeId, gtk4::Widget>,
) -> Vec<(FocusTarget, gtk4::Widget)> {
    let Ok(map) = page.focus_map() else {
        return Vec::new();
    };
    let mut focus_widgets = Vec::new();
    for entry in map.entries {
        if !entry.focusable {
            continue;
        }
        let Some(root) = node_widgets.get(&entry.target.node_id) else {
            continue;
        };
        let widget = if let Some(item) = &entry.target.item_id {
            find_named_widget(root, &format!("focus:action:{}", item.as_str()))
        } else {
            match page.node(&entry.target.node_id) {
                Some(PageNode::Heading(heading)) => {
                    find_named_widget(root, &format!("focus:heading:{}", heading.id.as_str()))
                }
                Some(PageNode::LiveField(live)) => find_named_widget(
                    root,
                    &format!("focus:action:{}", live.field.action_id.as_str()),
                ),
                _ => find_first_focus_widget(root),
            }
        };
        if let Some(widget) = widget {
            focus_widgets.push((entry.target, widget));
        }
    }
    focus_widgets
}

#[cfg(test)]
fn find_live_entry(root: &gtk4::Widget) -> Option<gtk4::Entry> {
    if let Some(entry) = root.downcast_ref::<gtk4::Entry>() {
        return Some(entry.clone());
    }
    let mut child = root.first_child();
    while let Some(current) = child {
        if let Some(found) = find_live_entry(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

#[cfg(test)]
fn find_first_label(root: &gtk4::Widget) -> Option<gtk4::Label> {
    if let Some(label) = root.downcast_ref::<gtk4::Label>() {
        return Some(label.clone());
    }
    let mut child = root.first_child();
    while let Some(current) = child {
        if let Some(found) = find_first_label(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

fn find_first_focus_widget(root: &gtk4::Widget) -> Option<gtk4::Widget> {
    if root.widget_name().starts_with("focus:") {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(current) = child {
        if let Some(found) = find_first_focus_widget(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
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
