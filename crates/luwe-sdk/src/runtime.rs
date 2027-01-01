use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, ControlId, DisplayTokens, PasswordError, PasswordErrorCode,
    PasswordModel, PasswordState, PasswordSubmission, SecretValue, Theme,
};

use crate::adapter::BackendAdapter;
use crate::capability::{negotiate, Capability, CapabilityProfile, CapabilityRequest};
use crate::error::{error, error_for, UiError, UiErrorKind};
use crate::events::{queue_stream, view_closed_event_error, EventQueue, EventStream, UserEvent};
use crate::gtk_adapter::GtkAdapter;
use crate::ids::{
    NodeId, PresentationRevision, ResourceHandle, ResourceId, Revision, RuntimeId, SurfaceHandle,
    SurfaceId, ViewId, WindowHandle, WindowId,
};
use crate::layout::{clamped_scroll_offsets, layout_page, min_content_width, reveal_target};
use crate::metrics::{TextMetrics, WindowMetrics, WindowMetricsChanged, WindowMetricsEventStream};
use crate::model::{ViewModel, ViewNode};
use crate::page::{
    FocusHandle, FocusIntent, FocusTarget, LiveFieldInput, PageEvent, PageEventStream, PageModel,
    PageSnapshot,
};
use crate::presentation::{
    resolve_window, ContrastMode, PresentationChanged, PresentationEventStream, PresentationIntent,
    PresentationScope, PresentationSnapshot, PresentationValue, ResolvedPresentation, ThemeVariant,
};

const MAX_TITLE_BYTES: usize = 512;
const MAX_ROLE_BYTES: usize = 128;
const MAX_RESOURCE_BYTES: usize = 4 * 1024 * 1024;
const MAX_SECRET_BYTES: usize = 4096;

/// Semantic surface creation metadata. It carries no toolkit handles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceSpec {
    pub role: String,
}

impl SurfaceSpec {
    pub fn new(role: impl Into<String>) -> Self {
        Self { role: role.into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeConstraints {
    pub min_width: u32,
    pub min_height: u32,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
}

impl Default for SizeConstraints {
    fn default() -> Self {
        Self {
            min_width: 320,
            min_height: 240,
            max_width: None,
            max_height: None,
        }
    }
}

/// Semantic window description. The window binds to exactly one open surface
/// and may narrow presentation with a partial intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSpec {
    pub title: String,
    pub title_resource: Option<ResourceId>,
    pub role: String,
    pub size: SizeConstraints,
    pub modality: Option<WindowId>,
    pub surface_id: SurfaceId,
    pub presentation: PresentationIntent,
}

impl WindowSpec {
    pub fn new(title: impl Into<String>, surface_id: SurfaceId) -> Self {
        Self {
            title: title.into(),
            title_resource: None,
            role: "application".to_string(),
            size: SizeConstraints::default(),
            modality: None,
            surface_id,
            presentation: PresentationIntent::default(),
        }
    }

    pub fn with_role(mut self, role: impl Into<String>) -> Self {
        self.role = role.into();
        self
    }

    pub fn with_title_resource(mut self, resource: ResourceId) -> Self {
        self.title_resource = Some(resource);
        self
    }

    pub fn with_size(mut self, size: SizeConstraints) -> Self {
        self.size = size;
        self
    }

    pub fn with_modality(mut self, parent: WindowId) -> Self {
        self.modality = Some(parent);
        self
    }

    pub fn with_presentation(mut self, presentation: PresentationIntent) -> Self {
        self.presentation = presentation;
        self
    }
}

/// Runtime-neutral resource payload registered with a runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceDescriptor {
    pub id: ResourceId,
    pub media_type: String,
    pub data: Vec<u8>,
}

impl ResourceDescriptor {
    pub fn new(id: ResourceId, media_type: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            id,
            media_type: media_type.into(),
            data,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitStatus {
    Success,
}

impl ExitStatus {
    pub fn success() -> Self {
        ExitStatus::Success
    }

    pub fn is_success(&self) -> bool {
        matches!(self, ExitStatus::Success)
    }
}

/// Startup configuration: identity plus declared capability requirements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationConfig {
    pub application_id: String,
    pub requirements: Vec<CapabilityRequest>,
}

impl ApplicationConfig {
    pub fn new(application_id: impl Into<String>) -> Self {
        Self {
            application_id: application_id.into(),
            requirements: Vec::new(),
        }
    }

    pub fn require(mut self, capability: Capability) -> Self {
        self.requirements
            .push(CapabilityRequest::required(capability));
        self
    }

    pub fn optional(
        mut self,
        capability: Capability,
        fallback: crate::capability::CapabilityFallback,
    ) -> Self {
        self.requirements
            .push(CapabilityRequest::optional(capability, fallback));
        self
    }
}

impl Default for ApplicationConfig {
    fn default() -> Self {
        Self::new("dev.luwe.application")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowLifecycle {
    Open,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewLifecycle {
    Bound,
    Updated,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewSnapshot {
    pub model: ViewModel,
    pub revision: Revision,
    pub lifecycle: ViewLifecycle,
}

/// Deterministic snapshot of one window's committed runtime state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSnapshot {
    pub window_id: WindowId,
    pub surface_id: SurfaceId,
    pub lifecycle: WindowLifecycle,
    pub view: Option<ViewSnapshot>,
    pub focus: Option<NodeId>,
    pub presentation: PresentationSnapshot,
    pub surface_presentation: PresentationSnapshot,
    pub pending_events: Vec<UserEvent>,
}

/// Graphical application entry point. The runtime owns the adapter and closes
/// every surface and window when the handler returns.
pub struct Application;

impl Application {
    pub fn run(
        config: ApplicationConfig,
        handler: impl FnOnce(&ApplicationContext) -> Result<ExitStatus, UiError>,
    ) -> Result<ExitStatus, UiError> {
        Self::run_with_adapter(config, Box::new(GtkAdapter::new()), handler)
    }

    pub(crate) fn run_with_adapter(
        config: ApplicationConfig,
        adapter: Box<dyn BackendAdapter>,
        handler: impl FnOnce(&ApplicationContext) -> Result<ExitStatus, UiError>,
    ) -> Result<ExitStatus, UiError> {
        let mut requests = config.requirements.clone();
        requests.push(CapabilityRequest::required(
            Capability::WindowContainersLayout,
        ));
        let shared = RuntimeShared::start(adapter, &requests)?;
        let context = ApplicationContext {
            shared: Arc::clone(&shared),
        };
        let result = handler(&context);
        shared.shutdown();
        result
    }
}

/// Application-facing runtime context. All mutations are serialized by the
/// runtime and validated against runtime-scoped identifiers.
#[derive(Clone)]
pub struct ApplicationContext {
    shared: Arc<RuntimeShared>,
}

impl ApplicationContext {
    pub fn runtime_id(&self) -> RuntimeId {
        self.shared.runtime_id()
    }

    pub fn capabilities(&self) -> &CapabilityProfile {
        self.shared.capabilities()
    }

    pub fn create_surface(&self, spec: SurfaceSpec) -> Result<SurfaceHandle, UiError> {
        self.shared.create_surface(spec)
    }

    pub fn get_surface(&self, id: SurfaceId) -> Result<SurfaceHandle, UiError> {
        self.shared.get_surface(id)
    }

    pub fn open_window(&self, spec: WindowSpec) -> Result<WindowHandle, UiError> {
        self.shared.open_window(spec)
    }

    pub fn presentation(&self, scope: PresentationScope) -> Result<PresentationSnapshot, UiError> {
        self.shared.presentation(scope)
    }

    pub fn presentation_events(
        &self,
        scope: PresentationScope,
    ) -> Result<PresentationEventStream, UiError> {
        self.shared.presentation_events(scope)
    }

    pub fn register_resource(
        &self,
        descriptor: ResourceDescriptor,
    ) -> Result<ResourceHandle, UiError> {
        self.shared.register_resource(descriptor)
    }

    pub fn resolve_resource(&self, handle: &ResourceHandle) -> Result<ResourceDescriptor, UiError> {
        self.shared.resolve_resource(handle)
    }

    pub fn snapshot(&self, window: &WindowHandle) -> Result<RuntimeSnapshot, UiError> {
        self.shared.snapshot(window)
    }

    pub fn update_window_presentation(
        &self,
        window: WindowId,
        intent: PresentationIntent,
    ) -> Result<PresentationSnapshot, UiError> {
        self.shared.update_window_presentation(window, intent)
    }

    pub fn request_focus(&self, handle: &FocusHandle) -> Result<(), UiError> {
        self.shared.focus_handle_request(handle)
    }

    pub fn measure_page(&self, window: &WindowHandle, page: &PageModel) -> Result<u32, UiError> {
        self.shared.measure_page(window.id, window.generation, page)
    }

    pub fn window_metrics(&self, window: WindowId) -> Result<Option<WindowMetrics>, UiError> {
        self.shared.window_metrics(window)
    }

    pub fn observe_metrics(
        &self,
        window: WindowId,
    ) -> Result<(Option<WindowMetrics>, WindowMetricsEventStream), UiError> {
        self.shared.observe_metrics(window)
    }

    pub fn accessible_state(&self, view: &ViewHandle) -> Vec<crate::adapter::AccessibleNode> {
        match view.id() {
            Some(id) => self.shared.accessible_state(id),
            None => Vec::new(),
        }
    }

    /// Runs one non-blocking turn of the backend event loop and delivers any
    /// events or window closures it produced.
    pub fn pump_events(&self) {
        self.shared.pump_events();
    }
}

/// Handle to a view bound either to a runtime window or to a standalone
/// controls binding.
#[derive(Clone)]
pub struct ViewHandle {
    inner: ViewHandleInner,
}

#[derive(Clone)]
pub(crate) enum ViewHandleInner {
    Runtime {
        shared: Arc<RuntimeShared>,
        window: WindowId,
        id: ViewId,
        generation: u64,
    },
    Controls(Arc<Mutex<crate::controls::ControlsViewHandle>>),
}

impl ViewHandle {
    pub(crate) fn runtime(
        shared: Arc<RuntimeShared>,
        window: WindowId,
        id: ViewId,
        generation: u64,
    ) -> Self {
        Self {
            inner: ViewHandleInner::Runtime {
                shared,
                window,
                id,
                generation,
            },
        }
    }

    pub(crate) fn controls(handle: Arc<Mutex<crate::controls::ControlsViewHandle>>) -> Self {
        Self {
            inner: ViewHandleInner::Controls(handle),
        }
    }

    pub fn id(&self) -> Option<ViewId> {
        match &self.inner {
            ViewHandleInner::Runtime { id, .. } => Some(*id),
            ViewHandleInner::Controls(handle) => {
                Some(handle.lock().unwrap_or_else(|p| p.into_inner()).view_id())
            }
        }
    }

    pub fn window_id(&self) -> Option<WindowId> {
        match &self.inner {
            ViewHandleInner::Runtime { window, .. } => Some(*window),
            ViewHandleInner::Controls(_) => None,
        }
    }

    pub fn update(&self, model: ViewModel, revision: Revision) -> Result<(), UiError> {
        match &self.inner {
            ViewHandleInner::Runtime {
                shared,
                id,
                generation,
                ..
            } => shared.update_view(*id, *generation, model, revision),
            ViewHandleInner::Controls(handle) => handle
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .update(model, revision),
        }
    }

    pub fn events(&self) -> EventStream<UserEvent> {
        match &self.inner {
            ViewHandleInner::Runtime {
                shared,
                id,
                generation,
                ..
            } => shared.view_events(*id, *generation),
            ViewHandleInner::Controls(handle) => {
                handle.lock().unwrap_or_else(|p| p.into_inner()).events()
            }
        }
    }
}

impl fmt::Debug for ViewHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.inner {
            ViewHandleInner::Runtime { id, window, .. } => formatter
                .debug_struct("ViewHandle")
                .field("view_id", id)
                .field("window_id", window)
                .finish(),
            ViewHandleInner::Controls(handle) => formatter
                .debug_struct("ViewHandle")
                .field(
                    "view_id",
                    &handle.lock().unwrap_or_else(|p| p.into_inner()).view_id(),
                )
                .finish(),
        }
    }
}

/// Handle to a committed page view. Unlike the legacy control view it also
/// carries focus identity, page events and layout-affecting scroll state.
#[derive(Clone)]
pub struct PageViewHandle {
    shared: Arc<RuntimeShared>,
    window: WindowId,
    id: ViewId,
    generation: u64,
}

impl PageViewHandle {
    pub fn id(&self) -> ViewId {
        self.id
    }

    pub fn window_id(&self) -> WindowId {
        self.window
    }

    pub fn update(
        &self,
        page: PageModel,
        revision: Revision,
        focus: FocusIntent,
    ) -> Result<(), UiError> {
        self.shared
            .update_page(self.id, self.generation, page, revision, focus)
    }

    pub fn events(&self) -> PageEventStream {
        self.shared.page_view_events(self.id, self.generation)
    }

    pub fn snapshot(&self) -> Result<PageSnapshot, UiError> {
        self.shared.page_snapshot(self.id, self.generation)
    }

    pub fn focus_target(&self) -> Result<Option<FocusTarget>, UiError> {
        self.shared.page_focus(self.id, self.generation)
    }

    pub fn focus_handle(&self, target: &FocusTarget) -> Result<FocusHandle, UiError> {
        self.shared
            .page_focus_handle(self.id, self.generation, target)
    }

    pub fn request_focus(&self, target: &FocusTarget) -> Result<(), UiError> {
        self.shared
            .request_page_focus(self.id, self.generation, target)
    }

    pub fn request_focus_handle(&self, handle: &FocusHandle) -> Result<(), UiError> {
        self.shared
            .focus_handle_request_on_view(self.id, self.generation, handle)
    }

    pub fn focus_next(&self) -> Result<(), UiError> {
        self.shared.page_focus_step(self.id, self.generation, true)
    }

    pub fn focus_previous(&self) -> Result<(), UiError> {
        self.shared.page_focus_step(self.id, self.generation, false)
    }

    pub fn input_live_field(&self, node_id: NodeId, input: LiveFieldInput) -> Result<(), UiError> {
        self.shared
            .input_live_field(self.id, self.generation, node_id, input)
    }

    pub fn accessible_state(&self) -> Vec<crate::adapter::AccessibleNode> {
        self.shared.page_accessible_state(self.id, self.generation)
    }
}

impl fmt::Debug for PageViewHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PageViewHandle")
            .field("view_id", &self.id)
            .field("window_id", &self.window)
            .finish()
    }
}

impl WindowHandle {
    pub fn id(&self) -> WindowId {
        self.id
    }

    pub fn set_root(&self, model: ViewModel, revision: Revision) -> Result<ViewHandle, UiError> {
        self.shared
            .set_root(self.id, self.generation, model, revision)
    }

    pub fn set_page_root(
        &self,
        page: PageModel,
        revision: Revision,
        focus: FocusIntent,
    ) -> Result<PageViewHandle, UiError> {
        self.shared
            .set_page_root(self.id, self.generation, page, revision, focus)
    }

    pub fn measure_page(&self, page: &PageModel) -> Result<u32, UiError> {
        self.shared.measure_page(self.id, self.generation, page)
    }

    pub fn close(&self) -> Result<(), UiError> {
        self.shared.close_window(self.id, self.generation)
    }
}

impl SurfaceHandle {
    pub fn id(&self) -> SurfaceId {
        self.id
    }

    pub fn close(&self) -> Result<(), UiError> {
        self.shared.close_surface(self.id, self.generation)
    }
}

pub(crate) struct RuntimeShared {
    runtime_id: RuntimeId,
    generation: u64,
    capabilities: CapabilityProfile,
    inner: Mutex<RuntimeInner>,
}

struct RuntimeInner {
    adapter: Box<dyn BackendAdapter>,
    state: RuntimeState,
}

struct RuntimeState {
    shutdown: bool,
    surfaces: HashMap<u64, SurfaceEntry>,
    windows: HashMap<u64, WindowEntry>,
    views: HashMap<u64, ViewEntry>,
    passwords: HashMap<u64, RuntimePassword>,
    resources: BTreeMap<String, ResourceEntry>,
    next_surface: u64,
    next_window: u64,
    next_view: u64,
    next_password: u64,
    next_resource_generation: u64,
    protected_input_revoked: bool,
}

struct SurfaceEntry {
    #[allow(dead_code)]
    role: String,
    open: bool,
    base: ResolvedPresentation,
    revision: PresentationRevision,
    subscribers: Vec<Arc<EventQueue<PresentationChanged>>>,
}

struct WindowEntry {
    surface: SurfaceId,
    #[allow(dead_code)]
    title: String,
    #[allow(dead_code)]
    role: String,
    intent: PresentationIntent,
    effective: ResolvedPresentation,
    revision: PresentationRevision,
    overridden: bool,
    open: bool,
    subscribers: Vec<Arc<EventQueue<PresentationChanged>>>,
    view: Option<u64>,
    tokens: DisplayTokens,
    accessibility: AccessibilityPreferences,
    focus: Option<NodeId>,
    text_metrics: TextMetrics,
    metrics: Option<WindowMetrics>,
    metrics_revision: u64,
    metrics_subscribers: Vec<Arc<EventQueue<WindowMetricsChanged>>>,
}

struct ViewEntry {
    #[allow(dead_code)]
    window: WindowId,
    model: ViewModel,
    revision: Revision,
    lifecycle: ViewLifecycle,
    events: ViewEvents,
    page: Option<PageState>,
}

enum ViewEvents {
    Legacy(Arc<EventQueue<UserEvent>>),
    Page(Arc<EventQueue<PageEvent>>),
}

impl ViewEvents {
    fn push_user(&self, event: UserEvent) {
        match self {
            ViewEvents::Legacy(queue) => queue.push(event),
            ViewEvents::Page(queue) => queue.push(PageEvent::User(event)),
        }
    }

    fn push_page(&self, event: PageEvent) {
        if let ViewEvents::Page(queue) = self {
            queue.push(event);
        }
    }

    fn pending_user(&self) -> Vec<UserEvent> {
        match self {
            ViewEvents::Legacy(queue) => queue.pending(),
            ViewEvents::Page(queue) => queue
                .pending()
                .into_iter()
                .filter_map(|event| match event {
                    PageEvent::User(event) => Some(event),
                    PageEvent::FieldEdited { .. } => None,
                })
                .collect(),
        }
    }

    fn pending_page(&self) -> Vec<PageEvent> {
        match self {
            ViewEvents::Legacy(_) => Vec::new(),
            ViewEvents::Page(queue) => queue.pending(),
        }
    }

    fn terminate_cancelling(&self, error: UiError) {
        match self {
            ViewEvents::Legacy(queue) => queue.terminate_cancelling(error),
            ViewEvents::Page(queue) => queue.terminate_cancelling(error),
        }
    }
}

struct PageState {
    page: PageModel,
    focus: Option<FocusTarget>,
    identities: HashMap<FocusTarget, (u64, String)>,
    next_identity_generation: u64,
    live_bindings: HashMap<(NodeId, ActionId), LiveBinding>,
    scroll_offsets: BTreeMap<NodeId, u32>,
}

struct LiveBinding {
    reset_revision: u64,
    candidate: String,
}

struct RuntimePassword {
    view_id: ViewId,
    model: PasswordModel,
    revision: Revision,
    tokens: DisplayTokens,
    accessibility: AccessibilityPreferences,
    candidate: Vec<u8>,
    unavailable: bool,
    submitted: bool,
    submit_handler: Arc<dyn Fn(PasswordSubmission)>,
    closed: bool,
}

struct ResourceEntry {
    media_type: String,
    data: Vec<u8>,
    generation: u64,
}

impl RuntimeShared {
    pub(crate) fn start(
        mut adapter: Box<dyn BackendAdapter>,
        requests: &[CapabilityRequest],
    ) -> Result<Arc<Self>, UiError> {
        let capabilities = negotiate(&adapter.capabilities(), requests)?;
        adapter.initialize()?;
        Ok(Arc::new(Self {
            runtime_id: RuntimeId::allocate(),
            generation: 1,
            capabilities,
            inner: Mutex::new(RuntimeInner {
                adapter,
                state: RuntimeState {
                    shutdown: false,
                    surfaces: HashMap::new(),
                    windows: HashMap::new(),
                    views: HashMap::new(),
                    passwords: HashMap::new(),
                    resources: BTreeMap::new(),
                    next_surface: 1,
                    next_window: 1,
                    next_view: 1,
                    next_password: 1,
                    next_resource_generation: 1,
                    protected_input_revoked: false,
                },
            }),
        }))
    }

    pub(crate) fn runtime_id(&self) -> RuntimeId {
        self.runtime_id
    }

    #[cfg(test)]
    pub(crate) fn rendered_label_width(&self, view_id: ViewId, node: &NodeId) -> Option<u32> {
        self.lock().adapter.rendered_label_width(view_id, node)
    }

    #[cfg(test)]
    pub(crate) fn focused_widget_name(&self, view_id: ViewId) -> Option<String> {
        self.lock().adapter.focused_widget_name(view_id)
    }

    #[cfg(test)]
    pub(crate) fn live_field_text(&self, view_id: ViewId, node: &NodeId) -> Option<String> {
        self.lock().adapter.live_field_text(view_id, node)
    }

    #[cfg(test)]
    pub(crate) fn focused_widget_matches_node(&self, view_id: ViewId, node: &NodeId) -> bool {
        self.lock()
            .adapter
            .focused_widget_matches_node(view_id, node)
    }

    pub(crate) fn capabilities(&self) -> &CapabilityProfile {
        &self.capabilities
    }

    fn lock(&self) -> MutexGuard<'_, RuntimeInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub(crate) fn create_surface(
        self: &Arc<Self>,
        spec: SurfaceSpec,
    ) -> Result<SurfaceHandle, UiError> {
        validate_surface_spec(&spec)?;
        let mut inner = self.lock();
        if inner.state.shutdown {
            return Err(error("create_surface", UiErrorKind::Cancelled));
        }
        let value = inner.state.next_surface;
        inner.state.next_surface += 1;
        let id = SurfaceId {
            runtime_id: self.runtime_id,
            value,
        };
        let base = inner.adapter.initial_surface_presentation(id);
        inner.state.surfaces.insert(
            value,
            SurfaceEntry {
                role: spec.role,
                open: true,
                base,
                revision: 0,
                subscribers: Vec::new(),
            },
        );
        Ok(SurfaceHandle {
            shared: Arc::clone(self),
            id,
            generation: self.generation,
        })
    }

    pub(crate) fn get_surface(self: &Arc<Self>, id: SurfaceId) -> Result<SurfaceHandle, UiError> {
        let inner = self.lock();
        check_surface(&inner.state, self.runtime_id, id, "get_surface")?;
        Ok(SurfaceHandle {
            shared: Arc::clone(self),
            id,
            generation: self.generation,
        })
    }

    pub(crate) fn close_surface(
        self: &Arc<Self>,
        id: SurfaceId,
        generation: u64,
    ) -> Result<(), UiError> {
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            id.runtime_id,
            generation,
            self.generation,
            "close_surface",
        )?;
        check_surface(&inner.state, self.runtime_id, id, "close_surface")?;
        if inner.state.shutdown {
            return Err(error("close_surface", UiErrorKind::Cancelled));
        }
        let in_use = inner
            .state
            .windows
            .values()
            .any(|window| window.open && window.surface == id);
        if in_use {
            return Err(error_for(
                "close_surface",
                &surface_subject(id),
                UiErrorKind::SurfaceInUse,
            ));
        }
        if let Some(surface) = inner.state.surfaces.get_mut(&id.value) {
            surface.open = false;
            for subscriber in surface.subscribers.drain(..) {
                subscriber.terminate(error_for(
                    "presentation_events",
                    &surface_subject(id),
                    UiErrorKind::SurfaceClosed,
                ));
            }
        }
        inner.adapter.close_surface(id);
        Ok(())
    }

    pub(crate) fn open_window(self: &Arc<Self>, spec: WindowSpec) -> Result<WindowHandle, UiError> {
        validate_window_spec(&spec)?;
        let mut inner = self.lock();
        if inner.state.shutdown {
            return Err(error("open_window", UiErrorKind::Cancelled));
        }
        check_surface(
            &inner.state,
            self.runtime_id,
            spec.surface_id,
            "open_window",
        )?;
        if let Some(parent) = spec.modality {
            check_window(&inner.state, self.runtime_id, parent, "open_window")?;
        }
        let value = inner.state.next_window;
        let id = WindowId {
            runtime_id: self.runtime_id,
            value,
        };
        let surface_base = inner
            .state
            .surfaces
            .get(&spec.surface_id.value)
            .map(|surface| surface.base.clone())
            .ok_or_else(|| {
                error_for(
                    "open_window",
                    &surface_subject(spec.surface_id),
                    UiErrorKind::SurfaceNotFound,
                )
            })?;
        let effective = resolve_window(&spec.presentation, &surface_base);
        let (tokens, accessibility) = tokens_for(&effective);
        inner.adapter.create_window(id, &spec)?;
        inner.state.next_window += 1;
        inner.state.windows.insert(
            value,
            WindowEntry {
                surface: spec.surface_id,
                title: spec.title,
                role: spec.role,
                intent: spec.presentation,
                effective,
                revision: 0,
                overridden: false,
                open: true,
                subscribers: Vec::new(),
                view: None,
                tokens,
                accessibility,
                focus: None,
                text_metrics: TextMetrics::default(),
                metrics: None,
                metrics_revision: 0,
                metrics_subscribers: Vec::new(),
            },
        );
        Ok(WindowHandle {
            shared: Arc::clone(self),
            id,
            generation: self.generation,
        })
    }

    pub(crate) fn close_window(
        self: &Arc<Self>,
        id: WindowId,
        generation: u64,
    ) -> Result<(), UiError> {
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            id.runtime_id,
            generation,
            self.generation,
            "close_window",
        )?;
        check_window(&inner.state, self.runtime_id, id, "close_window")?;
        if inner.state.shutdown {
            return Err(error("close_window", UiErrorKind::Cancelled));
        }
        if inner
            .state
            .windows
            .get(&id.value)
            .map(|window| window.open)
            .unwrap_or(false)
        {
            self.close_window_locked(&mut inner, id);
        }
        Ok(())
    }

    fn close_window_locked(self: &Arc<Self>, inner: &mut RuntimeInner, id: WindowId) {
        let view = inner.state.windows.get_mut(&id.value).and_then(|window| {
            window.open = false;
            for subscriber in window.subscribers.drain(..) {
                subscriber.terminate(error_for(
                    "presentation_events",
                    &window_subject(id),
                    UiErrorKind::WindowClosed,
                ));
            }
            for subscriber in window.metrics_subscribers.drain(..) {
                subscriber.terminate(error_for(
                    "metrics_events",
                    &window_subject(id),
                    UiErrorKind::WindowClosed,
                ));
            }
            window.view.take()
        });
        if let Some(view_key) = view {
            close_view_entry(inner, id, view_key);
        }
        inner.adapter.close_window(id);
    }

    pub(crate) fn set_root(
        self: &Arc<Self>,
        window_id: WindowId,
        generation: u64,
        model: ViewModel,
        revision: Revision,
    ) -> Result<ViewHandle, UiError> {
        model.validate()?;
        check_revision("set_root", revision)?;
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            window_id.runtime_id,
            generation,
            self.generation,
            "set_root",
        )?;
        check_window(&inner.state, self.runtime_id, window_id, "set_root")?;
        if inner.state.shutdown {
            return Err(error("set_root", UiErrorKind::Cancelled));
        }
        let (tokens, accessibility, previous_view) = {
            let window = inner
                .state
                .windows
                .get_mut(&window_id.value)
                .expect("window checked above");
            (
                window.tokens.clone(),
                window.accessibility.clone(),
                window.view,
            )
        };
        let value = inner.state.next_view;
        let view_id = ViewId {
            runtime_id: self.runtime_id,
            value,
        };
        // Adapter failure must leave the previously committed view, model and
        // event queue intact, so commit the replacement only after it succeeds.
        inner.adapter.set_root(
            window_id,
            view_id,
            &model,
            revision,
            &tokens,
            &accessibility,
        )?;
        if let Some(previous) = previous_view {
            close_view_entry(&mut inner, window_id, previous);
        }
        inner.state.next_view += 1;
        let root = model.root.clone();
        let events = EventQueue::new();
        inner.state.views.insert(
            value,
            ViewEntry {
                window: window_id,
                model,
                revision,
                lifecycle: ViewLifecycle::Bound,
                events: ViewEvents::Legacy(events),
                page: None,
            },
        );
        if let Some(window) = inner.state.windows.get_mut(&window_id.value) {
            window.view = Some(value);
            window.focus = Some(root);
        }
        Ok(ViewHandle::runtime(
            Arc::clone(self),
            window_id,
            view_id,
            self.generation,
        ))
    }

    pub(crate) fn update_view(
        &self,
        view_id: ViewId,
        generation: u64,
        model: ViewModel,
        revision: Revision,
    ) -> Result<(), UiError> {
        check_revision("update_view", revision)?;
        model.validate()?;
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            view_id.runtime_id,
            generation,
            self.generation,
            "update_view",
        )?;
        let entry = inner.state.views.get(&view_id.value);
        let entry = match entry {
            None => {
                return Err(error_for(
                    "update_view",
                    &view_subject(view_id),
                    UiErrorKind::StaleHandle,
                ))
            }
            Some(entry) if entry.lifecycle == ViewLifecycle::Closed => {
                return Err(error_for(
                    "update_view",
                    &view_subject(view_id),
                    UiErrorKind::StaleHandle,
                ))
            }
            Some(entry) => entry,
        };
        if revision <= entry.revision {
            return Err(error_for(
                "update_view",
                &view_subject(view_id),
                UiErrorKind::InvalidArgument,
            ));
        }
        if inner.state.shutdown {
            return Err(error("update_view", UiErrorKind::Cancelled));
        }
        let window_id = entry.window;
        let (tokens, accessibility) = match inner.state.windows.get(&window_id.value) {
            Some(window) if window.open => (window.tokens.clone(), window.accessibility.clone()),
            Some(_) => {
                return Err(error_for(
                    "update_view",
                    &window_subject(window_id),
                    UiErrorKind::WindowClosed,
                ))
            }
            None => {
                return Err(error_for(
                    "update_view",
                    &window_subject(window_id),
                    UiErrorKind::WindowNotFound,
                ))
            }
        };
        inner
            .adapter
            .update_view(view_id, &model, revision, &tokens, &accessibility)?;
        let root = model.root.clone();
        if let Some(entry) = inner.state.views.get_mut(&view_id.value) {
            entry.model = model;
            entry.revision = revision;
            entry.lifecycle = ViewLifecycle::Updated;
        }
        if let Some(window) = inner.state.windows.get_mut(&window_id.value) {
            window.focus = Some(root);
        }
        Ok(())
    }

    pub(crate) fn set_page_root(
        self: &Arc<Self>,
        window_id: WindowId,
        generation: u64,
        page: PageModel,
        revision: Revision,
        focus: FocusIntent,
    ) -> Result<PageViewHandle, UiError> {
        page.validate()?;
        check_revision("set_root", revision)?;
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            window_id.runtime_id,
            generation,
            self.generation,
            "set_root",
        )?;
        check_window(&inner.state, self.runtime_id, window_id, "set_root")?;
        if inner.state.shutdown {
            return Err(error("set_root", UiErrorKind::Cancelled));
        }
        let (tokens, accessibility, previous_view, text_metrics, window_height) = {
            let window = inner
                .state
                .windows
                .get(&window_id.value)
                .expect("window checked above");
            (
                window.tokens.clone(),
                window.accessibility.clone(),
                window.view,
                window.text_metrics.clone(),
                window.metrics.as_ref().map(|metrics| metrics.height),
            )
        };
        let state = {
            let measure =
                |text: &str, metrics: &TextMetrics| inner.adapter.text_width(text, metrics);
            resolve_page_state(&page, &focus, None, window_height, &text_metrics, &measure)?
        };
        let value = inner.state.next_view;
        let view_id = ViewId {
            runtime_id: self.runtime_id,
            value,
        };
        let live = live_candidates(&state);
        inner.adapter.set_page_root(
            window_id,
            view_id,
            &page,
            revision,
            &tokens,
            &accessibility,
            &live,
            &state.scroll_offsets,
        )?;
        if let Some(previous) = previous_view {
            close_view_entry(&mut inner, window_id, previous);
        }
        inner.state.next_view += 1;
        let root = page.root.clone();
        let model = page.legacy_view_model();
        let page_focus = state.focus.clone();
        let scroll = state.scroll_offsets.clone();
        inner.state.views.insert(
            value,
            ViewEntry {
                window: window_id,
                model,
                revision,
                lifecycle: ViewLifecycle::Bound,
                events: ViewEvents::Page(EventQueue::new()),
                page: Some(state),
            },
        );
        if let Some(window) = inner.state.windows.get_mut(&window_id.value) {
            window.view = Some(value);
            window.focus = Some(root);
        }
        inner
            .adapter
            .focus_page_target(view_id, page_focus.as_ref(), &scroll);
        Ok(PageViewHandle {
            shared: Arc::clone(self),
            window: window_id,
            id: view_id,
            generation: self.generation,
        })
    }

    pub(crate) fn update_page(
        &self,
        view_id: ViewId,
        generation: u64,
        page: PageModel,
        revision: Revision,
        focus: FocusIntent,
    ) -> Result<(), UiError> {
        page.validate()?;
        check_revision("update_view", revision)?;
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            view_id.runtime_id,
            generation,
            self.generation,
            "update_view",
        )?;
        let (window_id, previous_revision) = {
            let entry = inner.state.views.get(&view_id.value);
            match entry {
                Some(entry) if entry.lifecycle != ViewLifecycle::Closed => {
                    (entry.window, entry.revision)
                }
                _ => {
                    return Err(error_for(
                        "update_view",
                        &view_subject(view_id),
                        UiErrorKind::StaleHandle,
                    ))
                }
            }
        };
        if revision <= previous_revision {
            return Err(error_for(
                "update_view",
                &view_subject(view_id),
                UiErrorKind::InvalidArgument,
            ));
        }
        if inner.state.shutdown {
            return Err(error("update_view", UiErrorKind::Cancelled));
        }
        let (tokens, accessibility, text_metrics, window_height) =
            match inner.state.windows.get(&window_id.value) {
                Some(window) if window.open => (
                    window.tokens.clone(),
                    window.accessibility.clone(),
                    window.text_metrics.clone(),
                    window.metrics.as_ref().map(|metrics| metrics.height),
                ),
                Some(_) => {
                    return Err(error_for(
                        "update_view",
                        &window_subject(window_id),
                        UiErrorKind::WindowClosed,
                    ))
                }
                None => {
                    return Err(error_for(
                        "update_view",
                        &window_subject(window_id),
                        UiErrorKind::WindowNotFound,
                    ))
                }
            };
        let state = {
            let entry = inner
                .state
                .views
                .get(&view_id.value)
                .expect("view checked above");
            let previous = entry.page.as_ref();
            let measure =
                |text: &str, metrics: &TextMetrics| inner.adapter.text_width(text, metrics);
            resolve_page_state(
                &page,
                &focus,
                previous,
                window_height,
                &text_metrics,
                &measure,
            )?
        };
        let live = live_candidates(&state);
        inner.adapter.update_page_view(
            view_id,
            &page,
            revision,
            &tokens,
            &accessibility,
            &live,
            &state.scroll_offsets,
        )?;
        let root = page.root.clone();
        let model = page.legacy_view_model();
        let page_focus = state.focus.clone();
        let scroll = state.scroll_offsets.clone();
        if let Some(entry) = inner.state.views.get_mut(&view_id.value) {
            entry.model = model;
            entry.revision = revision;
            entry.lifecycle = ViewLifecycle::Updated;
            entry.page = Some(state);
        }
        if let Some(window) = inner.state.windows.get_mut(&window_id.value) {
            window.focus = Some(root);
        }
        inner
            .adapter
            .focus_page_target(view_id, page_focus.as_ref(), &scroll);
        Ok(())
    }

    fn check_page_view(
        &self,
        inner: &RuntimeState,
        view_id: ViewId,
        generation: u64,
        operation: &'static str,
    ) -> Result<(), UiError> {
        check_generation(
            self.runtime_id,
            view_id.runtime_id,
            generation,
            self.generation,
            operation,
        )?;
        if inner.shutdown {
            return Err(error(operation, UiErrorKind::Cancelled));
        }
        match inner.views.get(&view_id.value) {
            Some(entry) if entry.lifecycle != ViewLifecycle::Closed && entry.page.is_some() => {
                Ok(())
            }
            Some(entry) if entry.lifecycle != ViewLifecycle::Closed => Err(error_for(
                operation,
                &view_subject(view_id),
                UiErrorKind::InvalidArgument,
            )),
            _ => Err(error_for(
                operation,
                &view_subject(view_id),
                UiErrorKind::StaleHandle,
            )),
        }
    }

    pub(crate) fn page_view_events(
        self: &Arc<Self>,
        view_id: ViewId,
        generation: u64,
    ) -> PageEventStream {
        let mut inner = self.lock();
        if let Err(error) = self.check_page_view(&inner.state, view_id, generation, "view_events") {
            return PageEventStream::new(EventStream::terminal(error));
        }
        drain_adapter(&self.runtime_id, &mut inner);
        let queue = match &inner
            .state
            .views
            .get(&view_id.value)
            .expect("view checked above")
            .events
        {
            ViewEvents::Page(queue) => Arc::clone(queue),
            ViewEvents::Legacy(_) => {
                return PageEventStream::new(EventStream::terminal(error_for(
                    "view_events",
                    &view_subject(view_id),
                    UiErrorKind::InvalidArgument,
                )))
            }
        };
        PageEventStream::new(queue_stream(queue, Some(shared_pump(Arc::downgrade(self)))))
    }

    pub(crate) fn page_snapshot(
        &self,
        view_id: ViewId,
        generation: u64,
    ) -> Result<PageSnapshot, UiError> {
        let mut inner = self.lock();
        self.check_page_view(&inner.state, view_id, generation, "snapshot")?;
        drain_adapter(&self.runtime_id, &mut inner);
        let entry = inner
            .state
            .views
            .get(&view_id.value)
            .expect("view checked above");
        let page = entry.page.as_ref().expect("page view checked above");
        Ok(PageSnapshot {
            view_id,
            revision: entry.revision,
            lifecycle: entry.lifecycle,
            model: page.page.clone(),
            focus: page.focus.clone(),
            pending_events: entry.events.pending_page(),
            scroll_offsets: page.scroll_offsets.clone(),
        })
    }

    pub(crate) fn page_focus(
        &self,
        view_id: ViewId,
        generation: u64,
    ) -> Result<Option<FocusTarget>, UiError> {
        let inner = self.lock();
        self.check_page_view(&inner.state, view_id, generation, "focus")?;
        Ok(inner
            .state
            .views
            .get(&view_id.value)
            .and_then(|entry| entry.page.as_ref())
            .and_then(|page| page.focus.clone()))
    }

    pub(crate) fn page_focus_handle(
        &self,
        view_id: ViewId,
        generation: u64,
        target: &FocusTarget,
    ) -> Result<FocusHandle, UiError> {
        let inner = self.lock();
        self.check_page_view(&inner.state, view_id, generation, "focus_handle")?;
        let page = inner
            .state
            .views
            .get(&view_id.value)
            .and_then(|entry| entry.page.as_ref())
            .expect("page view checked above");
        let Some((generation, _)) = page.identities.get(target) else {
            return Err(error_for(
                "focus_handle",
                target.node_id.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        };
        Ok(FocusHandle {
            runtime_id: self.runtime_id,
            view_id,
            target: target.clone(),
            generation: *generation,
            handle_generation: self.generation,
        })
    }

    pub(crate) fn focus_handle_request(&self, handle: &FocusHandle) -> Result<(), UiError> {
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            handle.runtime_id,
            handle.handle_generation,
            self.generation,
            "request_focus",
        )?;
        self.focus_handle_request_locked(&mut inner, handle)
    }

    pub(crate) fn focus_handle_request_on_view(
        &self,
        view_id: ViewId,
        generation: u64,
        handle: &FocusHandle,
    ) -> Result<(), UiError> {
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            handle.runtime_id,
            handle.handle_generation,
            self.generation,
            "request_focus",
        )?;
        self.check_page_view(&inner.state, view_id, generation, "request_focus")?;
        if handle.view_id != view_id {
            return Err(error_for(
                "request_focus",
                handle.target.node_id.as_str(),
                UiErrorKind::StaleHandle,
            ));
        }
        self.focus_handle_request_locked(&mut inner, handle)
    }

    fn focus_handle_request_locked(
        &self,
        inner: &mut RuntimeInner,
        handle: &FocusHandle,
    ) -> Result<(), UiError> {
        self.check_page_view(
            &inner.state,
            handle.view_id,
            handle.handle_generation,
            "request_focus",
        )?;
        let valid = inner
            .state
            .views
            .get(&handle.view_id.value)
            .and_then(|entry| entry.page.as_ref())
            .and_then(|page| page.identities.get(&handle.target))
            .map(|(generation, _)| *generation == handle.generation)
            .unwrap_or(false);
        if !valid {
            return Err(error_for(
                "request_focus",
                handle.target.node_id.as_str(),
                UiErrorKind::StaleHandle,
            ));
        }
        self.request_page_focus_locked(
            inner,
            handle.view_id,
            handle.handle_generation,
            &handle.target,
        )
    }

    pub(crate) fn request_page_focus(
        &self,
        view_id: ViewId,
        generation: u64,
        target: &FocusTarget,
    ) -> Result<(), UiError> {
        let mut inner = self.lock();
        self.check_page_view(&inner.state, view_id, generation, "request_focus")?;
        self.request_page_focus_locked(&mut inner, view_id, generation, target)
    }

    fn request_page_focus_locked(
        &self,
        inner: &mut RuntimeInner,
        view_id: ViewId,
        generation: u64,
        target: &FocusTarget,
    ) -> Result<(), UiError> {
        let _ = generation;
        let (window_id, text_metrics, window_height) = {
            let window_id = inner
                .state
                .views
                .get(&view_id.value)
                .expect("view checked above")
                .window;
            let window = inner.state.windows.get(&window_id.value).ok_or_else(|| {
                error_for(
                    "request_focus",
                    &window_subject(window_id),
                    UiErrorKind::WindowNotFound,
                )
            })?;
            if !window.open {
                return Err(error_for(
                    "request_focus",
                    &window_subject(window_id),
                    UiErrorKind::WindowClosed,
                ));
            }
            (
                window_id,
                window.text_metrics.clone(),
                window.metrics.as_ref().map(|metrics| metrics.height),
            )
        };
        let _ = window_id;
        let (new_focus, new_scroll) = {
            let page = inner
                .state
                .views
                .get(&view_id.value)
                .and_then(|entry| entry.page.as_ref())
                .expect("page view checked above");
            let map = page.page.focus_map()?;
            if !map.is_focusable(target) {
                return Err(error_for(
                    "request_focus",
                    target.node_id.as_str(),
                    UiErrorKind::InvalidArgument,
                ));
            }
            let measure =
                |text: &str, metrics: &TextMetrics| inner.adapter.text_width(text, metrics);
            let geometry = layout_page(&page.page, &text_metrics, window_height, &measure);
            let mut scroll = page.scroll_offsets.clone();
            reveal_target(&geometry, &mut scroll, &target.node_id);
            (Some(target.clone()), scroll)
        };
        if let Some(entry) = inner.state.views.get_mut(&view_id.value) {
            if let Some(page) = entry.page.as_mut() {
                page.focus = new_focus.clone();
                page.scroll_offsets = new_scroll.clone();
            }
        }
        inner
            .adapter
            .focus_page_target(view_id, new_focus.as_ref(), &new_scroll);
        Ok(())
    }

    pub(crate) fn page_focus_step(
        &self,
        view_id: ViewId,
        generation: u64,
        forward: bool,
    ) -> Result<(), UiError> {
        let mut inner = self.lock();
        self.check_page_view(&inner.state, view_id, generation, "focus")?;
        let next = {
            let page = inner
                .state
                .views
                .get(&view_id.value)
                .and_then(|entry| entry.page.as_ref())
                .expect("page view checked above");
            let map = page.page.focus_map()?;
            if forward {
                map.next_tab_stop(page.focus.as_ref())
            } else {
                map.previous_tab_stop(page.focus.as_ref())
            }
        };
        let Some(target) = next else {
            return Ok(());
        };
        self.request_page_focus_locked(&mut inner, view_id, generation, &target)
    }

    pub(crate) fn input_live_field(
        &self,
        view_id: ViewId,
        generation: u64,
        node_id: NodeId,
        input: LiveFieldInput,
    ) -> Result<(), UiError> {
        let mut inner = self.lock();
        self.check_page_view(&inner.state, view_id, generation, "input_live_field")?;
        let entry = inner
            .state
            .views
            .get_mut(&view_id.value)
            .expect("view checked above");
        let page = entry.page.as_mut().expect("page view checked above");
        let Some((_, live)) = page
            .page
            .live_fields()
            .into_iter()
            .find(|(id, _)| id == &node_id)
        else {
            return Err(error_for(
                "input_live_field",
                node_id.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        };
        if !live.editable() {
            return Err(error_for(
                "input_live_field",
                node_id.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        }
        let key = (node_id.clone(), live.field.action_id.clone());
        if !page.live_bindings.contains_key(&key) {
            return Err(error_for(
                "input_live_field",
                node_id.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        }
        apply_live_input(page, entry.revision, &node_id, input, &entry.events);
        Ok(())
    }

    pub(crate) fn measure_page(
        &self,
        window_id: WindowId,
        generation: u64,
        page: &PageModel,
    ) -> Result<u32, UiError> {
        page.validate()?;
        let mut inner = self.lock();
        drain_adapter(&self.runtime_id, &mut inner);
        check_generation(
            self.runtime_id,
            window_id.runtime_id,
            generation,
            self.generation,
            "measure_page",
        )?;
        check_window(&inner.state, self.runtime_id, window_id, "measure_page")?;
        if inner.state.shutdown {
            return Err(error("measure_page", UiErrorKind::Cancelled));
        }
        if !self
            .capabilities
            .is_available(Capability::WindowContainersLayout)
        {
            return Err(error("measure_page", UiErrorKind::UnsupportedCapability));
        }
        let window = inner
            .state
            .windows
            .get(&window_id.value)
            .expect("window checked above");
        let measure = |text: &str, metrics: &TextMetrics| inner.adapter.text_width(text, metrics);
        Ok(min_content_width(page, &window.text_metrics, &measure))
    }

    pub(crate) fn update_window_presentation(
        &self,
        window_id: WindowId,
        intent: PresentationIntent,
    ) -> Result<PresentationSnapshot, UiError> {
        let mut inner = self.lock();
        check_window(
            &inner.state,
            self.runtime_id,
            window_id,
            "update_window_presentation",
        )?;
        if inner.state.shutdown {
            return Err(error("update_window_presentation", UiErrorKind::Cancelled));
        }
        let (base, previous_effective, view_key) = {
            let window = inner
                .state
                .windows
                .get(&window_id.value)
                .expect("window checked above");
            let base = inner
                .state
                .surfaces
                .get(&window.surface.value)
                .map(|surface| surface.base.clone())
                .unwrap_or_else(|| window.effective.clone());
            (base, window.effective.clone(), window.view)
        };
        let next = resolve_window(&intent, &base);
        let changed = next != previous_effective;
        let (tokens, accessibility) = tokens_for(&next);
        if changed {
            if let Some(view_key) = view_key {
                render_view_with_presentation(
                    &mut inner,
                    &self.runtime_id,
                    view_key,
                    &tokens,
                    &accessibility,
                )?;
            }
        }
        let window = inner
            .state
            .windows
            .get_mut(&window_id.value)
            .expect("window checked above");
        window.intent = intent.clone();
        if changed {
            window.effective = next.clone();
            window.revision += 1;
            window.tokens = tokens;
            window.accessibility = accessibility;
            let event = PresentationChanged {
                scope: PresentationScope::Window(window_id),
                presentation_revision: window.revision,
                value: next,
            };
            for subscriber in &window.subscribers {
                subscriber.push(event.clone());
            }
        }
        Ok(PresentationSnapshot {
            scope: PresentationScope::Window(window_id),
            revision: window.revision,
            value: window.effective.clone(),
        })
    }

    pub(crate) fn window_metrics(
        &self,
        window_id: WindowId,
    ) -> Result<Option<WindowMetrics>, UiError> {
        let mut inner = self.lock();
        drain_adapter(&self.runtime_id, &mut inner);
        check_window(&inner.state, self.runtime_id, window_id, "window_metrics")?;
        if inner.state.shutdown {
            return Err(error("window_metrics", UiErrorKind::Cancelled));
        }
        Ok(inner
            .state
            .windows
            .get(&window_id.value)
            .and_then(|window| window.metrics.clone()))
    }

    pub(crate) fn observe_metrics(
        self: &Arc<Self>,
        window_id: WindowId,
    ) -> Result<(Option<WindowMetrics>, WindowMetricsEventStream), UiError> {
        let mut inner = self.lock();
        drain_adapter(&self.runtime_id, &mut inner);
        check_window(&inner.state, self.runtime_id, window_id, "observe_metrics")?;
        if inner.state.shutdown {
            return Err(error("observe_metrics", UiErrorKind::Cancelled));
        }
        let current = inner
            .state
            .windows
            .get(&window_id.value)
            .and_then(|window| window.metrics.clone());
        let queue = EventQueue::new();
        if let Some(window) = inner.state.windows.get_mut(&window_id.value) {
            window.metrics_subscribers.push(Arc::clone(&queue));
        }
        Ok((
            current,
            WindowMetricsEventStream::new(queue_stream(
                queue,
                Some(shared_pump(Arc::downgrade(self))),
            )),
        ))
    }

    pub(crate) fn inject_window_size(
        &self,
        handle: &WindowHandle,
        width: u32,
        height: u32,
    ) -> Result<(), UiError> {
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            handle.id.runtime_id,
            handle.generation,
            self.generation,
            "window_metrics",
        )?;
        check_window(&inner.state, self.runtime_id, handle.id, "window_metrics")?;
        if inner.state.shutdown {
            return Err(error("window_metrics", UiErrorKind::Cancelled));
        }
        if width == 0 || height == 0 {
            return Err(error("window_metrics", UiErrorKind::InvalidArgument));
        }
        if apply_window_metrics_locked(
            &self.runtime_id,
            &mut inner,
            handle.id,
            Some((width, height)),
            None,
        ) {
            refresh_page_view_layout(&self.runtime_id, &mut inner, handle.id);
        }
        Ok(())
    }

    pub(crate) fn inject_text_metrics(
        &self,
        handle: &WindowHandle,
        text_metrics: TextMetrics,
    ) -> Result<(), UiError> {
        text_metrics.validate()?;
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            handle.id.runtime_id,
            handle.generation,
            self.generation,
            "text_metrics",
        )?;
        check_window(&inner.state, self.runtime_id, handle.id, "text_metrics")?;
        if inner.state.shutdown {
            return Err(error("text_metrics", UiErrorKind::Cancelled));
        }
        if apply_window_metrics_locked(
            &self.runtime_id,
            &mut inner,
            handle.id,
            None,
            Some(text_metrics),
        ) {
            refresh_page_view_layout(&self.runtime_id, &mut inner, handle.id);
        }
        Ok(())
    }

    pub(crate) fn view_events(
        self: &Arc<Self>,
        view_id: ViewId,
        generation: u64,
    ) -> EventStream<UserEvent> {
        let mut inner = self.lock();
        if view_id.runtime_id != self.runtime_id {
            return EventStream::terminal(error_for(
                "view_events",
                &view_subject(view_id),
                UiErrorKind::WrongRuntime,
            ));
        }
        if generation != self.generation {
            return EventStream::terminal(error_for(
                "view_events",
                &view_subject(view_id),
                UiErrorKind::StaleHandle,
            ));
        }
        let Some(entry) = inner.state.views.get(&view_id.value) else {
            return EventStream::terminal(error_for(
                "view_events",
                &view_subject(view_id),
                UiErrorKind::StaleHandle,
            ));
        };
        if entry.lifecycle == ViewLifecycle::Closed {
            return EventStream::terminal(view_closed_event_error(view_id));
        }
        drain_adapter(&self.runtime_id, &mut inner);
        let queue = match &inner
            .state
            .views
            .get(&view_id.value)
            .expect("view checked above")
            .events
        {
            ViewEvents::Legacy(queue) => Arc::clone(queue),
            ViewEvents::Page(_) => {
                return EventStream::terminal(error_for(
                    "view_events",
                    &view_subject(view_id),
                    UiErrorKind::InvalidArgument,
                ))
            }
        };
        queue_stream(queue, Some(shared_pump(Arc::downgrade(self))))
    }

    pub(crate) fn presentation(
        &self,
        scope: PresentationScope,
    ) -> Result<PresentationSnapshot, UiError> {
        let inner = self.lock();
        match scope {
            PresentationScope::Surface(id) => {
                check_surface(&inner.state, self.runtime_id, id, "presentation")?;
                let surface = inner
                    .state
                    .surfaces
                    .get(&id.value)
                    .expect("surface checked above");
                Ok(PresentationSnapshot {
                    scope,
                    revision: surface.revision,
                    value: surface.base.clone(),
                })
            }
            PresentationScope::Window(id) => {
                check_window(&inner.state, self.runtime_id, id, "presentation")?;
                let window = inner
                    .state
                    .windows
                    .get(&id.value)
                    .expect("window checked above");
                Ok(PresentationSnapshot {
                    scope,
                    revision: window.revision,
                    value: window.effective.clone(),
                })
            }
        }
    }

    pub(crate) fn presentation_events(
        self: &Arc<Self>,
        scope: PresentationScope,
    ) -> Result<PresentationEventStream, UiError> {
        let mut inner = self.lock();
        match scope {
            PresentationScope::Surface(id) => {
                check_surface(&inner.state, self.runtime_id, id, "presentation_events")?;
            }
            PresentationScope::Window(id) => {
                check_window(&inner.state, self.runtime_id, id, "presentation_events")?;
            }
        }
        let queue = EventQueue::new();
        match scope {
            PresentationScope::Surface(id) => {
                if let Some(surface) = inner.state.surfaces.get_mut(&id.value) {
                    surface.subscribers.push(Arc::clone(&queue));
                }
            }
            PresentationScope::Window(id) => {
                if let Some(window) = inner.state.windows.get_mut(&id.value) {
                    window.subscribers.push(Arc::clone(&queue));
                }
            }
        }
        Ok(PresentationEventStream::new(queue_stream(
            queue,
            Some(shared_pump(Arc::downgrade(self))),
        )))
    }

    pub(crate) fn inject_presentation(
        &self,
        scope: PresentationScope,
        value: ResolvedPresentation,
    ) -> Result<(), UiError> {
        let mut inner = self.lock();
        match scope {
            PresentationScope::Surface(id) => {
                check_surface(&inner.state, self.runtime_id, id, "inject_presentation")?;
                apply_surface_update(
                    &self.runtime_id,
                    &mut inner,
                    id,
                    value,
                    "inject_presentation",
                )
            }
            PresentationScope::Window(id) => {
                check_window(&inner.state, self.runtime_id, id, "inject_presentation")?;
                apply_window_update(
                    &self.runtime_id,
                    &mut inner,
                    id,
                    value,
                    "inject_presentation",
                )
            }
        }
    }

    pub(crate) fn register_resource(
        &self,
        descriptor: ResourceDescriptor,
    ) -> Result<ResourceHandle, UiError> {
        descriptor.id.validate()?;
        if descriptor.media_type.is_empty()
            || descriptor.media_type.len() > MAX_ROLE_BYTES
            || descriptor.media_type.contains('\0')
        {
            return Err(error_for(
                "register_resource",
                descriptor.id.as_str(),
                UiErrorKind::ResourceInvalid,
            ));
        }
        if descriptor.data.len() > MAX_RESOURCE_BYTES {
            return Err(error_for(
                "register_resource",
                descriptor.id.as_str(),
                UiErrorKind::ResourceInvalid,
            ));
        }
        let mut inner = self.lock();
        let generation = inner.state.next_resource_generation;
        inner.state.next_resource_generation += 1;
        inner.state.resources.insert(
            descriptor.id.as_str().to_string(),
            ResourceEntry {
                media_type: descriptor.media_type,
                data: descriptor.data,
                generation,
            },
        );
        Ok(ResourceHandle {
            resource_id: descriptor.id,
            generation,
        })
    }

    pub(crate) fn resolve_resource(
        &self,
        handle: &ResourceHandle,
    ) -> Result<ResourceDescriptor, UiError> {
        let inner = self.lock();
        let entry = match inner.state.resources.get(handle.resource_id.as_str()) {
            Some(entry) => entry,
            None => {
                return Err(error_for(
                    "resolve_resource",
                    handle.resource_id.as_str(),
                    UiErrorKind::ResourceNotFound,
                ))
            }
        };
        if entry.generation != handle.generation {
            return Err(error_for(
                "resolve_resource",
                handle.resource_id.as_str(),
                UiErrorKind::StaleHandle,
            ));
        }
        Ok(ResourceDescriptor {
            id: handle.resource_id.clone(),
            media_type: entry.media_type.clone(),
            data: entry.data.clone(),
        })
    }

    pub(crate) fn inject(&self, event: UserEvent) -> Result<(), UiError> {
        if event.view_id.runtime_id != self.runtime_id {
            return Err(error_for(
                "inject",
                &view_subject(event.view_id),
                UiErrorKind::WrongRuntime,
            ));
        }
        if event.revision < 0 {
            return Err(error_for(
                "inject",
                &view_subject(event.view_id),
                UiErrorKind::InvalidArgument,
            ));
        }
        let mut inner = self.lock();
        if inner.state.shutdown {
            return Err(error("inject", UiErrorKind::Cancelled));
        }
        let entry = match inner.state.views.get_mut(&event.view_id.value) {
            Some(entry) if entry.lifecycle != ViewLifecycle::Closed => entry,
            Some(_) => {
                return Err(error_for(
                    "inject",
                    &view_subject(event.view_id),
                    UiErrorKind::ViewClosed,
                ))
            }
            None => {
                return Err(error_for(
                    "inject",
                    &view_subject(event.view_id),
                    UiErrorKind::StaleHandle,
                ))
            }
        };
        if event.revision != entry.revision {
            return Err(error_for(
                "inject",
                &view_subject(event.view_id),
                UiErrorKind::InvalidArgument,
            ));
        }
        let control_exists = entry.model.nodes.iter().any(|node| match node {
            ViewNode::Control(model) => model.control_id() == &event.control_id,
            ViewNode::Extended(model) => crate::model::control_id_of(model) == event.control_id,
            ViewNode::Container(_) => false,
        });
        if !control_exists {
            return Err(error_for(
                "inject",
                event.control_id.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        }
        entry.events.push_user(event);
        Ok(())
    }

    pub(crate) fn snapshot(&self, handle: &WindowHandle) -> Result<RuntimeSnapshot, UiError> {
        if handle.shared.runtime_id != self.runtime_id {
            return Err(error_for(
                "snapshot",
                &window_subject(handle.id),
                UiErrorKind::WrongRuntime,
            ));
        }
        let mut inner = self.lock();
        check_generation(
            self.runtime_id,
            handle.id.runtime_id,
            handle.generation,
            self.generation,
            "snapshot",
        )?;
        check_window(&inner.state, self.runtime_id, handle.id, "snapshot")?;
        if inner.state.shutdown {
            return Err(error("snapshot", UiErrorKind::Cancelled));
        }
        drain_adapter(&self.runtime_id, &mut inner);
        let (surface_id, focus, presentation, view) = {
            let window = inner
                .state
                .windows
                .get(&handle.id.value)
                .expect("window checked above");
            let view = window.view.and_then(|view_key| {
                inner.state.views.get(&view_key).map(|entry| {
                    (
                        ViewSnapshot {
                            model: entry.model.clone(),
                            revision: entry.revision,
                            lifecycle: entry.lifecycle,
                        },
                        entry.events.pending_user(),
                    )
                })
            });
            let surface = inner
                .state
                .surfaces
                .get(&window.surface.value)
                .expect("window surface exists");
            let surface_presentation = PresentationSnapshot {
                scope: PresentationScope::Surface(window.surface),
                revision: surface.revision,
                value: surface.base.clone(),
            };
            let window_presentation = PresentationSnapshot {
                scope: PresentationScope::Window(handle.id),
                revision: window.revision,
                value: window.effective.clone(),
            };
            (
                window.surface,
                window.focus.clone(),
                (window_presentation, surface_presentation),
                view,
            )
        };
        let (view_snapshot, pending_events) = match view {
            Some((snapshot, pending)) => (Some(snapshot), pending),
            None => (None, Vec::new()),
        };
        Ok(RuntimeSnapshot {
            window_id: handle.id,
            surface_id,
            lifecycle: WindowLifecycle::Open,
            view: view_snapshot,
            focus,
            presentation: presentation.0,
            surface_presentation: presentation.1,
            pending_events,
        })
    }

    pub(crate) fn accessible_state(&self, view_id: ViewId) -> Vec<crate::adapter::AccessibleNode> {
        let mut inner = self.lock();
        drain_adapter(&self.runtime_id, &mut inner);
        inner.adapter.accessible_state(view_id)
    }

    pub(crate) fn page_accessible_state(
        &self,
        view_id: ViewId,
        generation: u64,
    ) -> Vec<crate::adapter::AccessibleNode> {
        let mut inner = self.lock();
        if check_generation(
            self.runtime_id,
            view_id.runtime_id,
            generation,
            self.generation,
            "accessible_state",
        )
        .is_err()
        {
            return Vec::new();
        }
        if self
            .check_page_view(&inner.state, view_id, generation, "accessible_state")
            .is_err()
        {
            return Vec::new();
        }
        drain_adapter(&self.runtime_id, &mut inner);
        inner
            .state
            .views
            .get(&view_id.value)
            .and_then(|view| view.page.as_ref())
            .map(|page| crate::accessibility::page_accessible(&page.page))
            .unwrap_or_default()
    }

    pub(crate) fn bind_password(
        self: &Arc<Self>,
        model: PasswordModel,
        revision: Revision,
        submit_handler: Box<dyn Fn(PasswordSubmission)>,
    ) -> Result<crate::controls::PasswordBinding, PasswordError> {
        if revision < 0 {
            return Err(password_invalid(
                "initial model_revision must be a non-negative integer",
            ));
        }
        model.validate().map_err(|error| PasswordError {
            code: PasswordErrorCode::InvalidArgument,
            diagnostic: error.diagnostic,
        })?;
        let mut inner = self.lock();
        if inner.state.shutdown {
            return Err(password_secure_unavailable("runtime has shut down"));
        }
        if !self.capabilities.is_available(Capability::ProtectedInput) {
            return Err(password_secure_unavailable(
                "protected password input is unavailable",
            ));
        }
        let lease_active =
            inner.adapter.protected_input_lease_active() && !inner.state.protected_input_revoked;
        if !lease_active {
            return Err(password_secure_unavailable(
                "protected password input lease is revoked",
            ));
        }
        let value = inner.state.next_password;
        inner.state.next_password += 1;
        let view_id = ViewId {
            runtime_id: self.runtime_id,
            value,
        };
        let tokens = DisplayTokens::default();
        let accessibility = AccessibilityPreferences::default();
        let field_id = model.field_id.clone();
        inner.state.passwords.insert(
            value,
            RuntimePassword {
                view_id,
                model,
                revision,
                tokens,
                accessibility,
                candidate: Vec::new(),
                unavailable: false,
                submitted: false,
                submit_handler: Arc::from(submit_handler),
                closed: false,
            },
        );
        Ok(crate::controls::PasswordBinding::runtime(
            Arc::clone(self),
            value,
            view_id,
            field_id,
            self.generation,
        ))
    }

    pub(crate) fn password_revision(&self, password_id: u64) -> Option<Revision> {
        let inner = self.lock();
        inner
            .state
            .passwords
            .get(&password_id)
            .map(|entry| entry.revision)
    }

    pub(crate) fn update_password(
        &self,
        password_id: u64,
        generation: u64,
        model: PasswordModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        revision: Revision,
    ) -> Result<(), PasswordError> {
        let mut inner = self.lock();
        if generation != self.generation {
            return Err(password_invalid("password binding handle is stale"));
        }
        let lease_active =
            inner.adapter.protected_input_lease_active() && !inner.state.protected_input_revoked;
        let entry = match inner.state.passwords.get_mut(&password_id) {
            Some(entry) if !entry.closed => entry,
            _ => return Err(password_invalid("password binding handle is stale")),
        };
        if revision < 0 || revision <= entry.revision {
            return Err(password_invalid("model_revision must strictly increase"));
        }
        if let Err(error) = model.validate() {
            return Err(password_invalid(error.diagnostic));
        }
        if !lease_active || entry.unavailable {
            wipe_vec(&mut entry.candidate);
            entry.unavailable = true;
            return Err(password_secure_unavailable(
                "protected password input is unavailable",
            ));
        }
        entry.model = model;
        entry.tokens = tokens;
        entry.accessibility = accessibility;
        entry.revision = revision;
        entry.submitted = false;
        wipe_vec(&mut entry.candidate);
        Ok(())
    }

    pub(crate) fn password_inject_text(
        &self,
        password_id: u64,
        generation: u64,
        text: &str,
    ) -> Result<(), PasswordError> {
        let mut inner = self.lock();
        if generation != self.generation {
            return Err(password_invalid("password binding handle is stale"));
        }
        let lease_active =
            inner.adapter.protected_input_lease_active() && !inner.state.protected_input_revoked;
        let entry = match inner.state.passwords.get_mut(&password_id) {
            Some(entry) if !entry.closed => entry,
            _ => return Err(password_invalid("password binding handle is stale")),
        };
        if !lease_active || entry.unavailable {
            wipe_vec(&mut entry.candidate);
            entry.unavailable = true;
            return Err(password_secure_unavailable(
                "protected password input is unavailable",
            ));
        }
        let editable = matches!(
            entry.model.state,
            PasswordState::Editable | PasswordState::Error { .. }
        ) && !entry.submitted;
        if !editable {
            return Err(password_invalid("password field is not editable"));
        }
        if !valid_secret_text(text) {
            return Err(password_invalid("secret text is not allowed"));
        }
        wipe_vec(&mut entry.candidate);
        entry.candidate.extend_from_slice(text.as_bytes());
        Ok(())
    }

    pub(crate) fn password_submit(
        &self,
        password_id: u64,
        generation: u64,
    ) -> Result<(), PasswordError> {
        let (handler, submission) = {
            let mut inner = self.lock();
            if generation != self.generation {
                return Err(password_invalid("password binding handle is stale"));
            }
            let lease_active = inner.adapter.protected_input_lease_active()
                && !inner.state.protected_input_revoked;
            let entry = match inner.state.passwords.get_mut(&password_id) {
                Some(entry) if !entry.closed => entry,
                _ => return Err(password_invalid("password binding handle is stale")),
            };
            if !lease_active || entry.unavailable {
                wipe_vec(&mut entry.candidate);
                entry.unavailable = true;
                return Err(password_secure_unavailable(
                    "protected password input is unavailable",
                ));
            }
            let editable = matches!(
                entry.model.state,
                PasswordState::Editable | PasswordState::Error { .. }
            ) && !entry.submitted;
            if !editable || entry.candidate.is_empty() {
                return Err(password_invalid("password field cannot be submitted"));
            }
            let submission = PasswordSubmission {
                view_id: entry.view_id.value,
                field_id: entry.model.field_id.clone(),
                submit_action_id: entry.model.submit_action_id.clone(),
                model_revision: entry.revision,
                secret: SecretValue::from_bytes(std::mem::take(&mut entry.candidate)),
            };
            entry.submitted = true;
            (Arc::clone(&entry.submit_handler), submission)
        };
        handler(submission);
        Ok(())
    }

    pub(crate) fn close_password(&self, password_id: u64) {
        let mut inner = self.lock();
        if let Some(entry) = inner.state.passwords.get_mut(&password_id) {
            entry.closed = true;
            wipe_vec(&mut entry.candidate);
        }
    }

    pub(crate) fn revoke_protected_input(&self) {
        let mut inner = self.lock();
        inner.state.protected_input_revoked = true;
        for entry in inner.state.passwords.values_mut() {
            wipe_vec(&mut entry.candidate);
            entry.unavailable = true;
        }
    }

    pub(crate) fn restore_protected_input(&self) {
        let mut inner = self.lock();
        inner.state.protected_input_revoked = false;
    }

    pub(crate) fn pump_events(self: &Arc<Self>) {
        let mut inner = self.lock();
        if inner.state.shutdown {
            return;
        }
        drain_adapter(&self.runtime_id, &mut inner);
        inner.adapter.pump();
        drain_adapter(&self.runtime_id, &mut inner);
        let closed = inner.adapter.take_closed_windows();
        for id in closed {
            if id.runtime_id != self.runtime_id {
                continue;
            }
            let open = inner
                .state
                .windows
                .get(&id.value)
                .map(|window| window.open)
                .unwrap_or(false);
            if open {
                self.close_window_locked(&mut inner, id);
            }
        }
    }

    pub(crate) fn shutdown(&self) {
        let mut inner = self.lock();
        if inner.state.shutdown {
            return;
        }
        inner.state.shutdown = true;
        let cancelled = error("shutdown", UiErrorKind::Cancelled);
        for surface in inner.state.surfaces.values_mut() {
            surface.open = false;
            for subscriber in surface.subscribers.drain(..) {
                subscriber.terminate(cancelled.clone());
            }
        }
        for window in inner.state.windows.values_mut() {
            window.open = false;
            for subscriber in window.subscribers.drain(..) {
                subscriber.terminate(cancelled.clone());
            }
            for subscriber in window.metrics_subscribers.drain(..) {
                subscriber.terminate(cancelled.clone());
            }
            window.view = None;
        }
        for view in inner.state.views.values_mut() {
            view.lifecycle = ViewLifecycle::Closed;
            view.events.terminate_cancelling(cancelled.clone());
        }
        for password in inner.state.passwords.values_mut() {
            wipe_vec(&mut password.candidate);
            password.closed = true;
        }
        inner.adapter.shutdown();
    }
}

fn shared_pump(weak: Weak<RuntimeShared>) -> Arc<dyn Fn()> {
    Arc::new(move || {
        if let Some(shared) = weak.upgrade() {
            let mut inner = shared.lock();
            drain_adapter(&shared.runtime_id, &mut inner);
        }
    })
}

fn drain_adapter(runtime_id: &RuntimeId, inner: &mut RuntimeInner) {
    let (updates, size_inputs, text_inputs, focus_inputs) = {
        let RuntimeInner { adapter, state } = &mut *inner;
        let keys: Vec<u64> = state
            .views
            .iter()
            .filter(|(_, view)| view.lifecycle != ViewLifecycle::Closed)
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            let view_id = ViewId {
                runtime_id: *runtime_id,
                value: key,
            };
            let events = adapter.take_events(view_id);
            let live_inputs = adapter.take_live_inputs(view_id);
            if let Some(view) = state.views.get_mut(&key) {
                let ViewEntry {
                    revision,
                    events: queue,
                    page,
                    ..
                } = view;
                for mut event in events {
                    event.view_id = view_id;
                    queue.push_user(event);
                }
                if let Some(page) = page.as_mut() {
                    for (node_id, input) in live_inputs {
                        apply_live_input(page, *revision, &node_id, input, queue);
                    }
                }
            }
        }
        (
            adapter.take_presentation_updates(),
            adapter.take_window_size_inputs(),
            adapter.take_text_metric_inputs(),
            adapter.take_page_focus_inputs(),
        )
    };
    for (scope, value) in updates {
        match scope {
            PresentationScope::Surface(id) => {
                let allowed = {
                    let RuntimeInner { state, .. } = &*inner;
                    check_surface(state, *runtime_id, id, "adapter_presentation").is_ok()
                };
                if allowed {
                    let _ =
                        apply_surface_update(runtime_id, inner, id, value, "adapter_presentation");
                }
            }
            PresentationScope::Window(id) => {
                let allowed = {
                    let RuntimeInner { state, .. } = &*inner;
                    check_window(state, *runtime_id, id, "adapter_presentation").is_ok()
                };
                if allowed {
                    let _ =
                        apply_window_update(runtime_id, inner, id, value, "adapter_presentation");
                }
            }
        }
    }
    for (view_id, target) in focus_inputs {
        if view_id.runtime_id != *runtime_id {
            continue;
        }
        let Some(view) = inner.state.views.get_mut(&view_id.value) else {
            continue;
        };
        if view.lifecycle == ViewLifecycle::Closed {
            continue;
        }
        let Some(page) = view.page.as_mut() else {
            continue;
        };
        let Ok(map) = page.page.focus_map() else {
            continue;
        };
        let Some(entry) = map.entries.iter().find(|entry| entry.target == target) else {
            continue;
        };
        if !entry.focusable || !entry.in_scope {
            continue;
        }
        page.focus = Some(target);
    }
    type PendingMetrics = (Option<(u32, u32)>, Option<TextMetrics>);
    let mut by_window: BTreeMap<u64, PendingMetrics> = BTreeMap::new();
    for (id, width, height) in size_inputs {
        if id.runtime_id != *runtime_id {
            continue;
        }
        by_window.entry(id.value).or_default().0 = Some((width, height));
    }
    for (id, metrics) in text_inputs {
        if id.runtime_id != *runtime_id {
            continue;
        }
        by_window.entry(id.value).or_default().1 = Some(metrics);
    }
    for (key, (size, text)) in by_window {
        let id = WindowId {
            runtime_id: *runtime_id,
            value: key,
        };
        if apply_window_metrics_locked(runtime_id, inner, id, size, text) {
            refresh_page_view_layout(runtime_id, inner, id);
        }
    }
}

fn apply_surface_update(
    runtime_id: &RuntimeId,
    inner: &mut RuntimeInner,
    surface_id: SurfaceId,
    value: ResolvedPresentation,
    operation: &'static str,
) -> Result<(), UiError> {
    let base = {
        let surface = inner
            .state
            .surfaces
            .get_mut(&surface_id.value)
            .expect("surface checked");
        if surface.base == value {
            return Ok(());
        }
        surface.base = value.clone();
        surface.revision += 1;
        let event = PresentationChanged {
            scope: PresentationScope::Surface(surface_id),
            presentation_revision: surface.revision,
            value: value.clone(),
        };
        for subscriber in &surface.subscribers {
            subscriber.push(event.clone());
        }
        value
    };
    let mut window_keys: Vec<u64> = inner
        .state
        .windows
        .iter()
        .filter(|(_, window)| window.open && window.surface == surface_id && !window.overridden)
        .map(|(key, _)| *key)
        .collect();
    window_keys.sort_unstable();
    for key in window_keys {
        let update = {
            let Some(window) = inner.state.windows.get_mut(&key) else {
                continue;
            };
            let next = resolve_window(&window.intent, &base);
            if next == window.effective {
                continue;
            }
            window.effective = next.clone();
            window.revision += 1;
            let (tokens, accessibility) = tokens_for(&next);
            window.tokens = tokens.clone();
            window.accessibility = accessibility.clone();
            let event = PresentationChanged {
                scope: PresentationScope::Window(WindowId {
                    runtime_id: *runtime_id,
                    value: key,
                }),
                presentation_revision: window.revision,
                value: next,
            };
            for subscriber in &window.subscribers {
                subscriber.push(event.clone());
            }
            window.view.map(|view| (view, tokens, accessibility))
        };
        if let Some((view_key, tokens, accessibility)) = update {
            let _ =
                render_view_with_presentation(inner, runtime_id, view_key, &tokens, &accessibility);
        }
    }
    let _ = operation;
    Ok(())
}

fn apply_window_update(
    runtime_id: &RuntimeId,
    inner: &mut RuntimeInner,
    window_id: WindowId,
    value: ResolvedPresentation,
    operation: &'static str,
) -> Result<(), UiError> {
    let update = {
        let window = inner
            .state
            .windows
            .get_mut(&window_id.value)
            .expect("window checked");
        if window.effective == value {
            return Ok(());
        }
        window.effective = value.clone();
        window.overridden = true;
        window.revision += 1;
        let (tokens, accessibility) = tokens_for(&value);
        window.tokens = tokens.clone();
        window.accessibility = accessibility.clone();
        let event = PresentationChanged {
            scope: PresentationScope::Window(window_id),
            presentation_revision: window.revision,
            value,
        };
        for subscriber in &window.subscribers {
            subscriber.push(event.clone());
        }
        window.view.map(|view| (view, tokens, accessibility))
    };
    if let Some((view_key, tokens, accessibility)) = update {
        let _ = render_view_with_presentation(inner, runtime_id, view_key, &tokens, &accessibility);
    }
    let _ = operation;
    Ok(())
}

fn close_view_entry(inner: &mut RuntimeInner, window_id: WindowId, view_key: u64) {
    if let Some(entry) = inner.state.views.get_mut(&view_key) {
        entry.lifecycle = ViewLifecycle::Closed;
        entry
            .events
            .terminate_cancelling(view_closed_event_error(ViewId {
                runtime_id: window_id.runtime_id,
                value: view_key,
            }));
    }
    let view_id = ViewId {
        runtime_id: window_id.runtime_id,
        value: view_key,
    };
    inner.adapter.close_view(view_id);
}

fn resolve_page_state(
    page: &PageModel,
    intent: &FocusIntent,
    previous: Option<&PageState>,
    window_height: Option<u32>,
    text_metrics: &TextMetrics,
    measure: crate::layout::TextMeasure<'_>,
) -> Result<PageState, UiError> {
    let map = page.focus_map()?;
    let (mut next_identity_generation, previous_identities) = match previous {
        Some(previous) => (
            previous.next_identity_generation,
            previous.identities.clone(),
        ),
        None => (0, HashMap::new()),
    };
    let mut identities = HashMap::new();
    for (target, role) in page.identity_targets()? {
        let generation = match previous_identities.get(&target) {
            Some((generation, previous_role)) if previous_role == &role => *generation,
            _ => {
                let generation = next_identity_generation;
                next_identity_generation += 1;
                generation
            }
        };
        identities.insert(target, (generation, role));
    }
    let previous_focus = previous.and_then(|page| page.focus.as_ref());
    let focus = map.resolve(previous_focus, intent)?;
    let mut live_bindings = HashMap::new();
    for (node_id, live) in page.live_fields() {
        if !live.editable() {
            continue;
        }
        let key = (node_id.clone(), live.field.action_id.clone());
        let value = live.field.value.clone().unwrap_or_default();
        let reset = live.accepted_reset();
        if let Some(previous) = previous {
            if let Some(old) = previous.live_bindings.get(&key) {
                if reset < old.reset_revision {
                    return Err(error_for(
                        "update_view",
                        node_id.as_str(),
                        UiErrorKind::InvalidArgument,
                    ));
                }
                let old_value = previous_live_value(&previous.page, &node_id).unwrap_or_default();
                let candidate = if old_value != value || reset > old.reset_revision {
                    value
                } else {
                    old.candidate.clone()
                };
                live_bindings.insert(
                    key,
                    LiveBinding {
                        reset_revision: reset,
                        candidate,
                    },
                );
                continue;
            }
        }
        live_bindings.insert(
            key,
            LiveBinding {
                reset_revision: reset,
                candidate: value,
            },
        );
    }
    let geometry = layout_page(page, text_metrics, window_height, measure);
    let mut scroll_offsets = match previous {
        Some(previous) => clamped_scroll_offsets(&geometry, &previous.scroll_offsets),
        None => BTreeMap::new(),
    };
    if let Some(target) = &focus {
        reveal_target(&geometry, &mut scroll_offsets, &target.node_id);
    }
    Ok(PageState {
        page: page.clone(),
        focus,
        identities,
        next_identity_generation,
        live_bindings,
        scroll_offsets,
    })
}

fn previous_live_value(page: &PageModel, node_id: &NodeId) -> Option<String> {
    page.live_fields()
        .into_iter()
        .find(|(id, _)| id == node_id)
        .map(|(_, live)| live.field.value.clone().unwrap_or_default())
}

fn live_candidates(state: &PageState) -> BTreeMap<NodeId, String> {
    state
        .live_bindings
        .iter()
        .map(|((node, _), binding)| (node.clone(), binding.candidate.clone()))
        .collect()
}

fn apply_live_input(
    page: &mut PageState,
    revision: Revision,
    node_id: &NodeId,
    input: LiveFieldInput,
    events: &ViewEvents,
) -> bool {
    let Some((action_id, editable)) = page
        .page
        .live_fields()
        .into_iter()
        .find(|(id, _)| id == node_id)
        .map(|(_, live)| (live.field.action_id.clone(), live.editable()))
    else {
        return false;
    };
    if !editable {
        return false;
    }
    let key = (node_id.clone(), action_id.clone());
    let Some(binding) = page.live_bindings.get_mut(&key) else {
        return false;
    };
    let changed = match input {
        LiveFieldInput::Insert(text)
        | LiveFieldInput::Paste(text)
        | LiveFieldInput::ImeCommit(text) => {
            if text.is_empty() {
                false
            } else {
                binding.candidate.push_str(&text);
                true
            }
        }
        LiveFieldInput::DeleteBackward => binding.candidate.pop().is_some(),
        LiveFieldInput::Replace(text) => {
            if binding.candidate == text {
                false
            } else {
                binding.candidate = text;
                true
            }
        }
        LiveFieldInput::ImePreedit(_) | LiveFieldInput::ImeCancel => false,
    };
    if changed {
        events.push_page(PageEvent::FieldEdited {
            node_id: node_id.clone(),
            action_id,
            revision,
            text: binding.candidate.clone(),
        });
    }
    changed
}

fn render_view_with_presentation(
    inner: &mut RuntimeInner,
    runtime_id: &RuntimeId,
    view_key: u64,
    tokens: &DisplayTokens,
    accessibility: &AccessibilityPreferences,
) -> Result<(), UiError> {
    let Some(view) = inner.state.views.get(&view_key) else {
        return Ok(());
    };
    let view_id = ViewId {
        runtime_id: *runtime_id,
        value: view_key,
    };
    let revision = view.revision;
    if let Some(page) = &view.page {
        let live = live_candidates(page);
        let scroll = page.scroll_offsets.clone();
        let model = page.page.clone();
        return inner.adapter.update_page_view(
            view_id,
            &model,
            revision,
            tokens,
            accessibility,
            &live,
            &scroll,
        );
    }
    let model = view.model.clone();
    inner
        .adapter
        .update_view(view_id, &model, revision, tokens, accessibility)
}

fn refresh_page_view_layout(runtime_id: &RuntimeId, inner: &mut RuntimeInner, window_id: WindowId) {
    let prepared = {
        let Some(window) = inner.state.windows.get(&window_id.value) else {
            return;
        };
        let Some(view_key) = window.view else {
            return;
        };
        let Some(view) = inner.state.views.get(&view_key) else {
            return;
        };
        let Some(page) = &view.page else {
            return;
        };
        let measure = |text: &str, metrics: &TextMetrics| inner.adapter.text_width(text, metrics);
        let geometry = layout_page(
            &page.page,
            &window.text_metrics,
            window.metrics.as_ref().map(|metrics| metrics.height),
            &measure,
        );
        let mut scroll = clamped_scroll_offsets(&geometry, &page.scroll_offsets);
        if let Some(target) = &page.focus {
            reveal_target(&geometry, &mut scroll, &target.node_id);
        }
        (
            view_key,
            ViewId {
                runtime_id: *runtime_id,
                value: view_key,
            },
            view.revision,
            page.page.clone(),
            page.focus.clone(),
            live_candidates(page),
            scroll,
            window.tokens.clone(),
            window.accessibility.clone(),
        )
    };
    let (view_key, view_id, revision, model, focus, live, scroll, tokens, accessibility) = prepared;
    if inner
        .adapter
        .update_page_view(
            view_id,
            &model,
            revision,
            &tokens,
            &accessibility,
            &live,
            &scroll,
        )
        .is_ok()
    {
        let focus_scroll = scroll.clone();
        if let Some(page) = inner
            .state
            .views
            .get_mut(&view_key)
            .and_then(|view| view.page.as_mut())
        {
            page.scroll_offsets = scroll;
        }
        if !inner.adapter.has_native_focus(view_id) {
            inner
                .adapter
                .focus_page_target(view_id, focus.as_ref(), &focus_scroll);
        }
    }
}

fn apply_window_metrics_locked(
    runtime_id: &RuntimeId,
    inner: &mut RuntimeInner,
    window_id: WindowId,
    size: Option<(u32, u32)>,
    text: Option<TextMetrics>,
) -> bool {
    let Some(window) = inner.state.windows.get_mut(&window_id.value) else {
        return false;
    };
    if !window.open {
        return false;
    }
    let valid_size = size.filter(|(width, height)| *width > 0 && *height > 0);
    let valid_text = text.filter(|metrics| metrics.validate().is_ok());
    if window.metrics.is_none() {
        let mut layout_changed = false;
        if let Some(metrics) = valid_text {
            if metrics != window.text_metrics {
                window.text_metrics = metrics;
                layout_changed = true;
            }
        }
        if let Some((width, height)) = valid_size {
            window.metrics = Some(WindowMetrics {
                window_id,
                revision: 0,
                width,
                height,
            });
            window.metrics_revision = 0;
            let event = WindowMetricsChanged {
                metrics: window.metrics.clone().expect("just set"),
                text_metrics: window.text_metrics.clone(),
            };
            for subscriber in &window.metrics_subscribers {
                subscriber.push(event.clone());
            }
            layout_changed = true;
        }
        return layout_changed;
    }
    let effective_text = valid_text.filter(|metrics| metrics != &window.text_metrics);
    let effective_size = valid_size.filter(|(width, height)| {
        window
            .metrics
            .as_ref()
            .map(|metrics| metrics.width != *width || metrics.height != *height)
            .unwrap_or(true)
    });
    if effective_text.is_none() && effective_size.is_none() {
        return false;
    }
    if let Some(metrics) = &effective_text {
        window.text_metrics = metrics.clone();
    }
    let mut metrics = window.metrics.clone().expect("allocated above");
    if let Some((width, height)) = effective_size {
        metrics.width = width;
        metrics.height = height;
    }
    window.metrics_revision += 1;
    metrics.revision = window.metrics_revision;
    window.metrics = Some(metrics.clone());
    let event = WindowMetricsChanged {
        metrics,
        text_metrics: window.text_metrics.clone(),
    };
    for subscriber in &window.metrics_subscribers {
        subscriber.push(event.clone());
    }
    let _ = runtime_id;
    true
}

fn tokens_for(presentation: &ResolvedPresentation) -> (DisplayTokens, AccessibilityPreferences) {
    let theme = match (&presentation.contrast_mode, &presentation.theme_variant) {
        (PresentationValue::Available(ContrastMode::High), _) => Theme::HighContrast,
        (_, PresentationValue::Available(ThemeVariant::Dark)) => Theme::Dark,
        _ => Theme::Light,
    };
    (DisplayTokens { theme }, AccessibilityPreferences::default())
}

fn check_generation(
    runtime_id: RuntimeId,
    id_runtime: RuntimeId,
    handle_generation: u64,
    current_generation: u64,
    operation: &'static str,
) -> Result<(), UiError> {
    if id_runtime != runtime_id {
        return Err(error(operation, UiErrorKind::WrongRuntime));
    }
    if handle_generation != current_generation {
        return Err(error(operation, UiErrorKind::StaleHandle));
    }
    Ok(())
}

fn check_surface(
    state: &RuntimeState,
    runtime_id: RuntimeId,
    id: SurfaceId,
    operation: &'static str,
) -> Result<(), UiError> {
    if id.runtime_id != runtime_id {
        return Err(error_for(
            operation,
            &surface_subject(id),
            UiErrorKind::WrongRuntime,
        ));
    }
    match state.surfaces.get(&id.value) {
        None => Err(error_for(
            operation,
            &surface_subject(id),
            UiErrorKind::SurfaceNotFound,
        )),
        Some(surface) if !surface.open => Err(error_for(
            operation,
            &surface_subject(id),
            UiErrorKind::SurfaceClosed,
        )),
        Some(_) => Ok(()),
    }
}

fn check_window(
    state: &RuntimeState,
    runtime_id: RuntimeId,
    id: WindowId,
    operation: &'static str,
) -> Result<(), UiError> {
    if id.runtime_id != runtime_id {
        return Err(error_for(
            operation,
            &window_subject(id),
            UiErrorKind::WrongRuntime,
        ));
    }
    match state.windows.get(&id.value) {
        None => Err(error_for(
            operation,
            &window_subject(id),
            UiErrorKind::WindowNotFound,
        )),
        Some(window) if !window.open => Err(error_for(
            operation,
            &window_subject(id),
            UiErrorKind::WindowClosed,
        )),
        Some(_) => Ok(()),
    }
}

fn validate_text(
    operation: &'static str,
    field: &str,
    value: &str,
    max_bytes: usize,
) -> Result<(), UiError> {
    if value.is_empty() || value.len() > max_bytes || value.contains('\0') {
        return Err(error_for(operation, field, UiErrorKind::InvalidArgument));
    }
    Ok(())
}

fn validate_surface_spec(spec: &SurfaceSpec) -> Result<(), UiError> {
    validate_text("create_surface", "role", &spec.role, MAX_ROLE_BYTES)
}

fn validate_window_spec(spec: &WindowSpec) -> Result<(), UiError> {
    validate_text("open_window", "title", &spec.title, MAX_TITLE_BYTES)?;
    validate_text("open_window", "role", &spec.role, MAX_ROLE_BYTES)?;
    if let Some(max_width) = spec.size.max_width {
        if max_width < spec.size.min_width {
            return Err(error("open_window", UiErrorKind::InvalidArgument));
        }
    }
    if let Some(max_height) = spec.size.max_height {
        if max_height < spec.size.min_height {
            return Err(error("open_window", UiErrorKind::InvalidArgument));
        }
    }
    Ok(())
}

fn check_revision(operation: &'static str, revision: Revision) -> Result<(), UiError> {
    if revision < 0 {
        return Err(error(operation, UiErrorKind::InvalidArgument));
    }
    Ok(())
}

fn surface_subject(id: SurfaceId) -> String {
    format!("surface:{}", id.value)
}

fn window_subject(id: WindowId) -> String {
    format!("window:{}", id.value)
}

fn view_subject(id: ViewId) -> String {
    format!("view:{}", id.value)
}

fn valid_secret_text(text: &str) -> bool {
    text.len() <= MAX_SECRET_BYTES
        && !text.contains(['\0', '\r', '\n', '\u{0085}', '\u{2028}', '\u{2029}'])
}

fn password_invalid(diagnostic: impl Into<String>) -> PasswordError {
    PasswordError {
        code: PasswordErrorCode::InvalidArgument,
        diagnostic: diagnostic.into(),
    }
}

fn password_secure_unavailable(diagnostic: impl Into<String>) -> PasswordError {
    PasswordError {
        code: PasswordErrorCode::SecureInputUnavailable,
        diagnostic: diagnostic.into(),
    }
}

fn wipe_vec(buffer: &mut Vec<u8>) {
    for byte in buffer.iter_mut() {
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    buffer.clear();
}

#[allow(dead_code)]
fn _password_submission_type_anchor(_: &PasswordSubmission, _: &ActionId, _: &ControlId) {}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use luwe_sdk_controls::{Availability, BusinessStatus, Button, ControlModel, Direction};

    use super::*;
    use crate::capability::{BackendCapabilities, CapabilitySupport};
    use crate::events::UserEventKind;
    use crate::model::{ContainerModel, LayoutSpec};
    use crate::page::PageNode;

    struct FailingAdapter {
        fail_set_root: Arc<AtomicBool>,
        fail_page: Arc<AtomicBool>,
    }

    impl BackendAdapter for FailingAdapter {
        fn capabilities(&self) -> BackendCapabilities {
            BackendCapabilities::new(1).with(
                Capability::WindowContainersLayout,
                CapabilitySupport::supported(1),
            )
        }

        fn initial_surface_presentation(&mut self, _surface: SurfaceId) -> ResolvedPresentation {
            ResolvedPresentation::uniform_unavailable("failing adapter has no presentation")
        }

        fn create_window(&mut self, _window: WindowId, _spec: &WindowSpec) -> Result<(), UiError> {
            Ok(())
        }

        fn close_window(&mut self, _window: WindowId) {}

        fn close_surface(&mut self, _surface: SurfaceId) {}

        fn set_root(
            &mut self,
            _window: WindowId,
            _view: ViewId,
            _model: &ViewModel,
            _revision: Revision,
            _tokens: &DisplayTokens,
            _accessibility: &AccessibilityPreferences,
        ) -> Result<(), UiError> {
            if self.fail_set_root.load(Ordering::SeqCst) {
                Err(error("set_root", UiErrorKind::BackendFailure))
            } else {
                Ok(())
            }
        }

        fn update_view(
            &mut self,
            _view: ViewId,
            _model: &ViewModel,
            _revision: Revision,
            _tokens: &DisplayTokens,
            _accessibility: &AccessibilityPreferences,
        ) -> Result<(), UiError> {
            Ok(())
        }

        fn set_page_root(
            &mut self,
            _window: WindowId,
            _view: ViewId,
            _page: &PageModel,
            _revision: Revision,
            _tokens: &DisplayTokens,
            _accessibility: &AccessibilityPreferences,
            _live: &std::collections::BTreeMap<NodeId, String>,
            _scroll: &std::collections::BTreeMap<NodeId, u32>,
        ) -> Result<(), UiError> {
            if self.fail_page.load(Ordering::SeqCst) {
                Err(error("set_page_root", UiErrorKind::BackendFailure))
            } else {
                Ok(())
            }
        }

        fn update_page_view(
            &mut self,
            _view: ViewId,
            _page: &PageModel,
            _revision: Revision,
            _tokens: &DisplayTokens,
            _accessibility: &AccessibilityPreferences,
            _live: &std::collections::BTreeMap<NodeId, String>,
            _scroll: &std::collections::BTreeMap<NodeId, u32>,
        ) -> Result<(), UiError> {
            if self.fail_page.load(Ordering::SeqCst) {
                Err(error("update_page_view", UiErrorKind::BackendFailure))
            } else {
                Ok(())
            }
        }

        fn close_view(&mut self, _view: ViewId) {}

        fn take_events(&mut self, _view: ViewId) -> Vec<UserEvent> {
            Vec::new()
        }
    }

    fn button_model(label: &str) -> ViewModel {
        let root = NodeId::new("root");
        let button = NodeId::new("primary.apply");
        ViewModel {
            root: root.clone(),
            nodes: vec![
                ViewNode::Container(ContainerModel {
                    id: root,
                    layout: LayoutSpec::default(),
                    children: vec![button.clone()],
                }),
                ViewNode::Control(ControlModel::Button(Button {
                    control_id: ControlId::new("primary.apply"),
                    action_id: ActionId::new("primary.apply"),
                    label: label.to_string(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: Direction::Ltr,
                })),
            ],
        }
    }

    #[test]
    fn failed_root_replacement_preserves_the_committed_view() {
        let fail_set_root = Arc::new(AtomicBool::new(false));
        let shared = RuntimeShared::start(
            Box::new(FailingAdapter {
                fail_set_root: Arc::clone(&fail_set_root),
                fail_page: Arc::new(AtomicBool::new(false)),
            }),
            &[],
        )
        .expect("runtime");
        let surface = shared
            .create_surface(SurfaceSpec::new("main"))
            .expect("surface");
        let window = shared
            .open_window(WindowSpec::new("Window", surface.id()))
            .expect("window");
        let original = button_model("Apply");
        let view = window.set_root(original.clone(), 0).expect("first root");
        let view_id = view.id().expect("view id");

        let event = UserEvent {
            view_id,
            control_id: ControlId::new("primary.apply"),
            action_id: ActionId::new("primary.apply"),
            revision: 0,
            kind: UserEventKind::Activated,
        };
        shared.inject(event.clone()).expect("inject");

        fail_set_root.store(true, Ordering::SeqCst);
        assert_eq!(
            window
                .set_root(button_model("Replacement"), 1)
                .unwrap_err()
                .code(),
            "BackendFailure"
        );

        assert_eq!(view.id().expect("view id"), view_id);
        let snapshot = shared.snapshot(&window).expect("snapshot");
        assert_eq!(snapshot.focus, Some(original.root.clone()));
        assert_eq!(snapshot.view.as_ref().expect("view").model, original);
        assert_eq!(snapshot.view.as_ref().expect("view").revision, 0);
        assert_eq!(
            snapshot.view.as_ref().expect("view").lifecycle,
            ViewLifecycle::Bound
        );
        assert_eq!(snapshot.pending_events, vec![event]);

        view.update(button_model("Apply"), 2)
            .expect("committed view stays valid");
        fail_set_root.store(false, Ordering::SeqCst);
        let replacement = window
            .set_root(button_model("Replacement"), 1)
            .expect("replacement after failure");
        assert_eq!(replacement.id().expect("view id").value, view_id.value + 1);
        assert_eq!(
            view.update(button_model("Old"), 3).unwrap_err().code(),
            "StaleHandle"
        );
    }

    fn page_with_button(label: &str) -> PageModel {
        let root = NodeId::new("root");
        let button = NodeId::new("primary.apply");
        PageModel::new(
            root.clone(),
            vec![
                PageNode::Existing(ViewNode::Container(ContainerModel {
                    id: root,
                    layout: LayoutSpec::default(),
                    children: vec![button.clone()],
                })),
                PageNode::Existing(ViewNode::Control(ControlModel::Button(Button {
                    control_id: ControlId::new("primary.apply"),
                    action_id: ActionId::new("primary.apply"),
                    label: label.to_string(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: Direction::Ltr,
                }))),
            ],
        )
    }

    #[test]
    fn failed_page_update_keeps_committed_page_and_reuses_revision() {
        let fail_page = Arc::new(AtomicBool::new(false));
        let shared = RuntimeShared::start(
            Box::new(FailingAdapter {
                fail_set_root: Arc::new(AtomicBool::new(false)),
                fail_page: Arc::clone(&fail_page),
            }),
            &[],
        )
        .expect("runtime");
        let surface = shared
            .create_surface(SurfaceSpec::new("main"))
            .expect("surface");
        let window = shared
            .open_window(WindowSpec::new("Window", surface.id()))
            .expect("window");
        let target = FocusTarget::node(NodeId::new("primary.apply"));
        let original = page_with_button("Apply");
        let view = window
            .set_page_root(
                original.clone(),
                0,
                FocusIntent::MoveTo {
                    target: target.clone(),
                },
            )
            .expect("page root");
        let event = UserEvent {
            view_id: view.id(),
            control_id: ControlId::new("primary.apply"),
            action_id: ActionId::new("primary.apply"),
            revision: 0,
            kind: UserEventKind::Activated,
        };
        shared.inject(event.clone()).expect("inject");

        fail_page.store(true, Ordering::SeqCst);
        let replacement = page_with_button("Replacement");
        assert_eq!(
            view.update(
                replacement.clone(),
                1,
                FocusIntent::Preserve { fallbacks: vec![] }
            )
            .unwrap_err()
            .code(),
            "BackendFailure"
        );
        let snapshot = view.snapshot().expect("snapshot");
        assert_eq!(snapshot.model, original);
        assert_eq!(snapshot.revision, 0);
        assert_eq!(snapshot.focus, Some(target));
        assert_eq!(snapshot.pending_events, vec![PageEvent::User(event)]);

        fail_page.store(false, Ordering::SeqCst);
        view.update(
            replacement.clone(),
            1,
            FocusIntent::Preserve { fallbacks: vec![] },
        )
        .expect("reused revision");
        let snapshot = view.snapshot().expect("snapshot");
        assert_eq!(snapshot.model, replacement);
        assert_eq!(snapshot.revision, 1);
        shared.shutdown();
    }
}
