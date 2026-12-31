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
use crate::model::{ViewModel, ViewNode};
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

impl WindowHandle {
    pub fn id(&self) -> WindowId {
        self.id
    }

    pub fn set_root(&self, model: ViewModel, revision: Revision) -> Result<ViewHandle, UiError> {
        self.shared
            .set_root(self.id, self.generation, model, revision)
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
}

struct ViewEntry {
    #[allow(dead_code)]
    window: WindowId,
    model: ViewModel,
    revision: Revision,
    lifecycle: ViewLifecycle,
    events: Arc<EventQueue<UserEvent>>,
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
                events,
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
        let queue = Arc::clone(
            &inner
                .state
                .views
                .get(&view_id.value)
                .expect("view checked above")
                .events,
        );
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
        entry.events.push(event);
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
                        entry.events.pending(),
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
    let updates = {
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
            if events.is_empty() {
                continue;
            }
            if let Some(view) = state.views.get(&key) {
                for mut event in events {
                    event.view_id = view_id;
                    view.events.push(event);
                }
            }
        }
        adapter.take_presentation_updates()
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
            if let Some(view) = inner.state.views.get(&view_key) {
                let view_id = ViewId {
                    runtime_id: *runtime_id,
                    value: view_key,
                };
                let _ = inner.adapter.update_view(
                    view_id,
                    &view.model,
                    view.revision,
                    &tokens,
                    &accessibility,
                );
            }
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
        if let Some(view) = inner.state.views.get(&view_key) {
            let view_id = ViewId {
                runtime_id: *runtime_id,
                value: view_key,
            };
            let _ = inner.adapter.update_view(
                view_id,
                &view.model,
                view.revision,
                &tokens,
                &accessibility,
            );
        }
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

    struct FailingAdapter {
        fail_set_root: Arc<AtomicBool>,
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
}
