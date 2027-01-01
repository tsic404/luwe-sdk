use std::collections::HashMap;
use std::sync::Arc;

use luwe_sdk_controls::{
    AccessibilityPreferences, DisplayTokens, PasswordError, PasswordModel, PasswordSubmission,
};

use crate::accessibility::model_accessible;
use crate::adapter::{AccessibleNode, BackendAdapter};
use crate::capability::{
    BackendCapabilities, Capability, CapabilityProfile, CapabilityRequest, CapabilitySupport,
};
use crate::controls::PasswordBinding;
use crate::error::UiError;
use crate::events::UserEvent;
use crate::ids::{
    ResourceHandle, Revision, RuntimeId, SurfaceHandle, SurfaceId, ViewId, WindowHandle, WindowId,
};
use crate::model::ViewModel;
use crate::presentation::{
    PresentationEventStream, PresentationScope, PresentationSnapshot, ResolvedPresentation,
};
use crate::runtime::{
    ResourceDescriptor, RuntimeShared, RuntimeSnapshot, SurfaceSpec, ViewHandle, WindowSpec,
};

/// Headless backend adapter: no display, no GTK, deterministic virtual state.
struct HeadlessAdapter {
    accessible: HashMap<u64, Vec<AccessibleNode>>,
}

impl HeadlessAdapter {
    fn new() -> Self {
        Self {
            accessible: HashMap::new(),
        }
    }
}

impl BackendAdapter for HeadlessAdapter {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities::new(1)
            .with(
                Capability::WindowContainersLayout,
                CapabilitySupport::unsupported(),
            )
            .with(Capability::Accessibility, CapabilitySupport::unsupported())
            .with(Capability::Ime, CapabilitySupport::unsupported())
            .with(Capability::Clipboard, CapabilitySupport::unsupported())
            .with(Capability::DragDrop, CapabilitySupport::unsupported())
            .with(Capability::CustomCanvas, CapabilitySupport::unsupported())
            .with(
                Capability::SystemIntegration,
                CapabilitySupport::unsupported(),
            )
            .with(
                Capability::ThemesResources,
                CapabilitySupport::unsupported(),
            )
            .with(Capability::ProtectedInput, CapabilitySupport::supported(1))
    }

    fn initial_surface_presentation(&mut self, _surface: SurfaceId) -> ResolvedPresentation {
        ResolvedPresentation::uniform_unavailable(
            "headless runtime has no platform presentation inputs",
        )
    }

    fn create_window(&mut self, _window: WindowId, _spec: &WindowSpec) -> Result<(), UiError> {
        Ok(())
    }

    fn close_window(&mut self, _window: WindowId) {}

    fn close_surface(&mut self, _surface: SurfaceId) {}

    fn set_root(
        &mut self,
        _window: WindowId,
        view: ViewId,
        model: &ViewModel,
        _revision: Revision,
        _tokens: &DisplayTokens,
        _accessibility: &AccessibilityPreferences,
    ) -> Result<(), UiError> {
        self.accessible.insert(view.value, model_accessible(model));
        Ok(())
    }

    fn update_view(
        &mut self,
        view: ViewId,
        model: &ViewModel,
        _revision: Revision,
        _tokens: &DisplayTokens,
        _accessibility: &AccessibilityPreferences,
    ) -> Result<(), UiError> {
        self.accessible.insert(view.value, model_accessible(model));
        Ok(())
    }

    fn close_view(&mut self, view: ViewId) {
        self.accessible.remove(&view.value);
    }

    fn take_events(&mut self, _view: ViewId) -> Vec<UserEvent> {
        Vec::new()
    }

    fn accessible_state(&mut self, view: ViewId) -> Vec<AccessibleNode> {
        self.accessible
            .get(&view.value)
            .cloned()
            .unwrap_or_default()
    }
}

/// Backend-neutral runtime without a display server or toolkit
/// initialization. It exercises the same lifecycle, revision, event,
/// resource, capability and presentation rules as the graphical runtime.
pub struct HeadlessRuntime {
    shared: Arc<RuntimeShared>,
}

impl HeadlessRuntime {
    pub fn new() -> Result<Self, UiError> {
        Self::with_requirements(&[])
    }

    pub fn with_requirements(requests: &[CapabilityRequest]) -> Result<Self, UiError> {
        let shared = RuntimeShared::start(Box::new(HeadlessAdapter::new()), requests)?;
        Ok(Self { shared })
    }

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

    /// Injects one normalized user event into a bound view. The revision must
    /// match the view committed revision and the control must exist.
    pub fn inject(&self, event: UserEvent) -> Result<(), UiError> {
        self.shared.inject(event)
    }

    /// Installs a complete effective presentation result for one surface or
    /// window. Window injection is a test-only seam isolated from surface
    /// propagation, matching the headless runtime contract.
    pub fn inject_presentation(
        &self,
        scope: PresentationScope,
        value: ResolvedPresentation,
    ) -> Result<(), UiError> {
        self.shared.inject_presentation(scope, value)
    }

    pub fn snapshot(&self, window: &WindowHandle) -> Result<RuntimeSnapshot, UiError> {
        self.shared.snapshot(window)
    }

    pub fn accessible_state(&self, view: &ViewHandle) -> Vec<AccessibleNode> {
        match view.id() {
            Some(id) => self.shared.accessible_state(id),
            None => Vec::new(),
        }
    }

    pub fn bind_password(
        &self,
        model: PasswordModel,
        revision: Revision,
        submit_handler: impl Fn(PasswordSubmission) + 'static,
    ) -> Result<PasswordBinding, PasswordError> {
        self.shared
            .bind_password(model, revision, Box::new(submit_handler))
    }

    pub fn inject_secure_text(
        &self,
        binding: &PasswordBinding,
        text: &str,
    ) -> Result<(), PasswordError> {
        let handle = binding.handle();
        self.shared
            .password_inject_text(handle.view_id.value, handle.generation, text)
    }

    pub fn submit_password(&self, binding: &PasswordBinding) -> Result<(), PasswordError> {
        let handle = binding.handle();
        self.shared
            .password_submit(handle.view_id.value, handle.generation)
    }

    /// Simulates adapter-side loss of the protected-input lease. Active secret
    /// input is discarded immediately and the binding reports
    /// SecureInputUnavailable until a new valid binding is created.
    pub fn revoke_protected_input_lease(&self) {
        self.shared.revoke_protected_input();
    }

    pub fn restore_protected_input_lease(&self) {
        self.shared.restore_protected_input();
    }

    pub fn shutdown(&self) {
        self.shared.shutdown();
    }
}

impl Default for HeadlessRuntime {
    fn default() -> Self {
        Self::new().expect("headless runtime has no required capabilities")
    }
}
