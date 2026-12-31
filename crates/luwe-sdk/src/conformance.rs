//! Backend adapter conformance fixtures (TC-tech-76).
//!
//! The GTK adapter and a deterministic alternative adapter run the same model,
//! event, resource, locale and presentation assertions. Adapters must not
//! change the neutral contract the runtime observes.

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use luwe_sdk_controls::{
        AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus, Button,
        ConfirmationDialog, ControlId, ControlModel, Direction, DisplayTokens,
        ExtendedControlModel, MessageBar, MessageSeverity, Switch,
    };
    use luwe_sdk_locale::{Library, MF2_SYNTAX_VERSION};

    use crate::adapter::{AccessibleNode, AccessibleRole, AccessibleState, BackendAdapter};
    use crate::capability::{
        BackendCapabilities, Capability, CapabilityRequest, CapabilitySupport,
    };
    use crate::error::UiError;
    use crate::events::{UserEvent, UserEventKind};
    use crate::ids::{NodeId, ResourceHandle, ResourceId, Revision, SurfaceId, ViewId, WindowId};
    use crate::model::{ContainerModel, LayoutSpec, ViewModel, ViewNode};
    use crate::presentation::{
        CompositingState, ContrastMode, PresentationScope, PresentationValue, ResolvedPresentation,
        ThemeVariant,
    };
    use crate::runtime::{ResourceDescriptor, RuntimeShared, SurfaceSpec, WindowSpec};

    fn base_presentation() -> ResolvedPresentation {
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

    fn fixture_model() -> ViewModel {
        ViewModel {
            root: NodeId::new("root"),
            nodes: vec![
                ViewNode::Container(ContainerModel {
                    id: NodeId::new("root"),
                    layout: LayoutSpec::default(),
                    children: vec![
                        NodeId::new("primary.apply"),
                        NodeId::new("quiet.toggle"),
                        NodeId::new("wrapped.archive"),
                        NodeId::new("wrapped.sync"),
                        NodeId::new("dialog.delete"),
                        NodeId::new("notice.retry"),
                    ],
                }),
                ViewNode::Control(ControlModel::Button(Button {
                    control_id: ControlId::new("primary.apply"),
                    action_id: ActionId::new("apply"),
                    label: "Apply".to_string(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: Direction::Ltr,
                })),
                ViewNode::Control(ControlModel::Switch(Switch {
                    control_id: ControlId::new("quiet.toggle"),
                    action_id: ActionId::new("quiet.toggle"),
                    label: "Quiet".to_string(),
                    checked: true,
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: Direction::Ltr,
                })),
                ViewNode::Extended(ExtendedControlModel::Existing(ControlModel::Button(
                    Button {
                        control_id: ControlId::new("wrapped.archive"),
                        action_id: ActionId::new("archive"),
                        label: "Archive".to_string(),
                        availability: Availability::Enabled,
                        status: BusinessStatus::Idle,
                        helper_text: None,
                        direction: Direction::Ltr,
                    },
                ))),
                ViewNode::Extended(ExtendedControlModel::Existing(ControlModel::Switch(
                    Switch {
                        control_id: ControlId::new("wrapped.sync"),
                        action_id: ActionId::new("sync.toggle"),
                        label: "Auto sync".to_string(),
                        checked: false,
                        availability: Availability::Enabled,
                        status: BusinessStatus::Idle,
                        helper_text: None,
                        direction: Direction::Ltr,
                    },
                ))),
                ViewNode::Control(ControlModel::ConfirmationDialog(ConfirmationDialog {
                    control_id: ControlId::new("dialog.delete"),
                    title: "Delete the file?".to_string(),
                    body: "This removes the file from the working tree.".to_string(),
                    confirm_action: ActionSpec {
                        id: ActionId::new("dialog.confirm"),
                        label: "Delete permanently".to_string(),
                        primary: true,
                        availability: Availability::Enabled,
                    },
                    cancel_action: ActionSpec {
                        id: ActionId::new("dialog.cancel"),
                        label: "Cancel".to_string(),
                        primary: false,
                        availability: Availability::Enabled,
                    },
                    confirm_enabled: false,
                    direction: Direction::Ltr,
                })),
                ViewNode::Control(ControlModel::MessageBar(MessageBar {
                    control_id: ControlId::new("notice.retry"),
                    status_title: "Upload failed".to_string(),
                    body: "The host rejected the upload.".to_string(),
                    severity: MessageSeverity::Error,
                    action: Some(ActionSpec {
                        id: ActionId::new("notice.retry"),
                        label: "Retry".to_string(),
                        primary: false,
                        availability: Availability::Enabled,
                    }),
                    direction: Direction::Ltr,
                })),
            ],
        }
    }

    fn expected_accessible() -> Vec<AccessibleNode> {
        vec![
            AccessibleNode {
                role: AccessibleRole::Button,
                name: "Apply".to_string(),
                states: vec![AccessibleState::Enabled, AccessibleState::Focusable],
                children: Vec::new(),
            },
            AccessibleNode {
                role: AccessibleRole::Switch,
                name: "Quiet".to_string(),
                states: vec![AccessibleState::Enabled, AccessibleState::Checked],
                children: Vec::new(),
            },
            AccessibleNode {
                role: AccessibleRole::Button,
                name: "Archive".to_string(),
                states: vec![AccessibleState::Enabled, AccessibleState::Focusable],
                children: Vec::new(),
            },
            AccessibleNode {
                role: AccessibleRole::Switch,
                name: "Auto sync".to_string(),
                states: vec![AccessibleState::Enabled, AccessibleState::Unchecked],
                children: Vec::new(),
            },
            AccessibleNode {
                role: AccessibleRole::Button,
                name: "Cancel".to_string(),
                states: vec![AccessibleState::Enabled, AccessibleState::Focusable],
                children: Vec::new(),
            },
            AccessibleNode {
                role: AccessibleRole::Button,
                name: "Delete permanently".to_string(),
                states: vec![AccessibleState::Disabled],
                children: Vec::new(),
            },
            AccessibleNode {
                role: AccessibleRole::Button,
                name: "Retry".to_string(),
                states: vec![AccessibleState::Enabled, AccessibleState::Focusable],
                children: Vec::new(),
            },
        ]
    }

    struct Observed {
        event: UserEvent,
        accessible: Vec<AccessibleNode>,
        surface_presentation: ResolvedPresentation,
        window_presentation: ResolvedPresentation,
        resource: ResourceDescriptor,
        view_revision: Revision,
        focus: Option<NodeId>,
    }

    fn observe(shared: &Arc<RuntimeShared>) -> Observed {
        let surface = shared
            .create_surface(SurfaceSpec::new("conformance"))
            .expect("fixture surface");
        let window = shared
            .open_window(WindowSpec::new("Conformance", surface.id()))
            .expect("fixture window");
        let view = window.set_root(fixture_model(), 0).expect("fixture root");
        let view_id = view.id().expect("runtime-backed view");

        let surface_presentation = shared
            .presentation(PresentationScope::Surface(surface.id()))
            .expect("surface presentation")
            .value;
        let window_presentation = shared
            .presentation(PresentationScope::Window(window.id()))
            .expect("window presentation")
            .value;

        assert_eq!(
            view.update(fixture_model(), 0).unwrap_err().code(),
            "InvalidArgument",
            "equal revisions must be rejected atomically"
        );
        view.update(fixture_model(), 1)
            .expect("strictly increasing update");

        let handle = shared
            .register_resource(ResourceDescriptor::new(
                ResourceId::new("conformance-resource"),
                "text/plain",
                b"fixture".to_vec(),
            ))
            .expect("resource register");
        let resource = shared.resolve_resource(&handle).expect("resource resolve");
        let stale = ResourceHandle {
            resource_id: handle.resource_id.clone(),
            generation: handle.generation + 1,
        };
        assert_eq!(
            shared.resolve_resource(&stale).unwrap_err().code(),
            "StaleHandle",
            "resource handles must be generation-scoped"
        );

        let stream = view.events();
        let event = stream
            .try_next()
            .expect("neutral event stream")
            .expect("activation event");
        assert_eq!(event.view_id, view_id);
        assert_eq!(event.control_id, ControlId::new("primary.apply"));
        assert_eq!(event.action_id, ActionId::new("apply"));
        assert_eq!(event.revision, 1);
        assert!(matches!(event.kind, UserEventKind::Activated));

        let accessible = shared.accessible_state(view_id);
        let snapshot = shared.snapshot(&window).expect("runtime snapshot");
        Observed {
            event,
            accessible,
            surface_presentation,
            window_presentation,
            resource,
            view_revision: snapshot.view.expect("committed view").revision,
            focus: snapshot.focus,
        }
    }

    fn assert_locale_contract() {
        let info = Library::version();
        assert_eq!(MF2_SYNTAX_VERSION, "MF2 2.0");
        assert_eq!(info.mf2_syntax_version, "MF2 2.0");
        assert_eq!(info.api_version, "0.1.0");
    }

    /// Alternative backend used to prove the runtime contract does not depend
    /// on the GTK adapter. It projects accessibility from the neutral model and
    /// synthesizes the same normalized activation event on the first drain.
    struct AlternativeAdapter {
        windows: HashMap<u64, ()>,
        views: HashMap<u64, (ViewModel, Revision)>,
        activation_pending: bool,
    }

    impl AlternativeAdapter {
        fn new() -> Self {
            Self {
                windows: HashMap::new(),
                views: HashMap::new(),
                activation_pending: false,
            }
        }
    }

    impl BackendAdapter for AlternativeAdapter {
        fn capabilities(&self) -> BackendCapabilities {
            BackendCapabilities::new(1)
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
                )
                .with(Capability::ProtectedInput, CapabilitySupport::supported(1))
        }

        fn initial_surface_presentation(&mut self, _surface: SurfaceId) -> ResolvedPresentation {
            base_presentation()
        }

        fn create_window(&mut self, window: WindowId, _spec: &WindowSpec) -> Result<(), UiError> {
            self.windows.insert(window.value, ());
            Ok(())
        }

        fn close_window(&mut self, window: WindowId) {
            self.windows.remove(&window.value);
        }

        fn close_surface(&mut self, _surface: SurfaceId) {}

        fn close_view(&mut self, view: ViewId) {
            self.views.remove(&view.value);
        }

        fn set_root(
            &mut self,
            window: WindowId,
            view: ViewId,
            model: &ViewModel,
            revision: Revision,
            _tokens: &DisplayTokens,
            _accessibility: &AccessibilityPreferences,
        ) -> Result<(), UiError> {
            let _ = window;
            self.views.insert(view.value, (model.clone(), revision));
            self.activation_pending = true;
            Ok(())
        }

        fn update_view(
            &mut self,
            view: ViewId,
            model: &ViewModel,
            revision: Revision,
            _tokens: &DisplayTokens,
            _accessibility: &AccessibilityPreferences,
        ) -> Result<(), UiError> {
            self.views.insert(view.value, (model.clone(), revision));
            Ok(())
        }

        fn take_events(&mut self, view: ViewId) -> Vec<UserEvent> {
            if !self.activation_pending {
                return Vec::new();
            }
            self.activation_pending = false;
            let Some((model, revision)) = self.views.get(&view.value) else {
                return Vec::new();
            };
            let Some(button) = model.nodes.iter().find_map(|node| match node {
                ViewNode::Control(ControlModel::Button(button)) => Some(button),
                _ => None,
            }) else {
                return Vec::new();
            };
            vec![UserEvent {
                view_id: view,
                control_id: button.control_id.clone(),
                action_id: button.action_id.clone(),
                revision: *revision,
                kind: UserEventKind::Activated,
            }]
        }

        fn accessible_state(&mut self, view: ViewId) -> Vec<AccessibleNode> {
            self.views
                .get(&view.value)
                .map(|(model, _)| crate::accessibility::model_accessible(model))
                .unwrap_or_default()
        }
    }

    fn window_requests() -> [CapabilityRequest; 1] {
        [CapabilityRequest::required(
            Capability::WindowContainersLayout,
        )]
    }

    #[test]
    fn gtk_and_alternative_adapters_produce_identical_conformance_results() {
        if !display_ready() {
            return;
        }

        let flag = Arc::new(AtomicBool::new(true));
        let gtk_shared = RuntimeShared::start(
            Box::new(crate::gtk_adapter::GtkAdapter::with_activation_request(
                Arc::clone(&flag),
            )),
            &window_requests(),
        )
        .expect("gtk runtime start");
        let gtk = observe(&gtk_shared);
        gtk_shared.shutdown();

        let alternative_shared =
            RuntimeShared::start(Box::new(AlternativeAdapter::new()), &window_requests())
                .expect("alternative runtime start");
        let alternative = observe(&alternative_shared);
        alternative_shared.shutdown();

        assert_eq!(gtk.event.kind, alternative.event.kind);
        assert_eq!(gtk.event.control_id, alternative.event.control_id);
        assert_eq!(gtk.event.action_id, alternative.event.action_id);
        assert_eq!(gtk.event.revision, alternative.event.revision);
        assert_eq!(gtk.accessible, alternative.accessible);
        assert_eq!(gtk.accessible, expected_accessible());
        assert_eq!(gtk.surface_presentation, alternative.surface_presentation);
        assert_eq!(gtk.window_presentation, alternative.window_presentation);
        assert_eq!(gtk.resource, alternative.resource);
        assert_eq!(gtk.view_revision, alternative.view_revision);
        assert_eq!(gtk.focus, alternative.focus);
        assert_locale_contract();
    }

    #[test]
    fn gtk_adapter_capabilities_match_alternative_adapter() {
        let gtk = crate::gtk_adapter::GtkAdapter::new().capabilities();
        let alternative = AlternativeAdapter::new().capabilities();
        assert_eq!(gtk, alternative);
    }

    #[test]
    fn cold_start_negotiates_required_protected_input_before_gtk_initialization() {
        let output =
            std::process::Command::new(std::env::current_exe().expect("current test binary"))
                .arg("--ignored")
                .arg("--exact")
                .arg("conformance::tests::cold_start_required_protected_input_child")
                .arg("--nocapture")
                .output()
                .expect("spawn cold-start child test");
        assert!(
            output.status.success(),
            "cold-start child failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    #[ignore = "asserts a cold GTK process and is spawned by the cold-start test"]
    fn cold_start_required_protected_input_child() {
        assert!(
            !gtk4::is_initialized(),
            "cold-start child must start without GTK initialized"
        );
        let profile = crate::capability::negotiate(
            &crate::gtk_adapter::GtkAdapter::new().capabilities(),
            &[CapabilityRequest::required(Capability::ProtectedInput)],
        )
        .unwrap_or_else(|err| {
            panic!(
                "required ProtectedInput negotiation failed before GTK initialization: {}",
                err.code()
            )
        });
        assert!(profile.is_available(Capability::ProtectedInput));
    }

    fn display_ready() -> bool {
        match gtk4::init() {
            Ok(()) => true,
            Err(_) => {
                if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
                    panic!("GTK 4 display is required for adapter conformance");
                }
                false
            }
        }
    }
}
