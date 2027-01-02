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
    use std::time::{Duration, Instant};

    use gtk4::prelude::*;
    use luwe_sdk_controls::{
        AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus, Button,
        ConfirmationDialog, ControlId, ControlModel, Direction, DisplayTokens,
        ExtendedControlModel, Field, MessageBar, MessageSeverity, Switch,
    };
    use luwe_sdk_locale::{Library, MF2_SYNTAX_VERSION};

    use crate::adapter::{AccessibleNode, AccessibleRole, AccessibleState, BackendAdapter};
    use crate::capability::{
        BackendCapabilities, Capability, CapabilityRequest, CapabilitySupport,
    };
    use crate::error::UiError;
    use crate::events::{UserEvent, UserEventKind};
    use crate::ids::{
        NodeId, ResourceHandle, ResourceId, Revision, RuntimeId, SurfaceId, ViewId, WindowId,
    };
    use crate::model::{ContainerModel, LayoutSpec, ViewModel, ViewNode};
    use crate::page::{
        Card, CardRole, FocusIntent, FocusTarget, Heading, HeadingRole, LiveField, LiveFieldInput,
        PageModel, PageNode, Text, TextRole, TextTone, VerticalScroll,
    };
    use crate::presentation::{
        CompositingState, ContrastMode, PresentationIntent, PresentationScope, PresentationValue,
        ResolvedPresentation, ThemeVariant,
    };
    use crate::runtime::{
        ResourceDescriptor, RuntimeShared, SizeConstraints, SurfaceSpec, WindowSpec,
    };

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
        pages: HashMap<u64, PageModel>,
        activation_pending: bool,
    }

    impl AlternativeAdapter {
        fn new() -> Self {
            Self {
                windows: HashMap::new(),
                views: HashMap::new(),
                pages: HashMap::new(),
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
            self.pages.remove(&view.value);
        }

        fn set_page_root(
            &mut self,
            _window: WindowId,
            view: ViewId,
            page: &PageModel,
            _revision: Revision,
            _tokens: &DisplayTokens,
            _accessibility: &AccessibilityPreferences,
            _live: &std::collections::BTreeMap<NodeId, String>,
            _scroll: &std::collections::BTreeMap<NodeId, u32>,
        ) -> Result<(), UiError> {
            self.pages.insert(view.value, page.clone());
            Ok(())
        }

        fn update_page_view(
            &mut self,
            view: ViewId,
            page: &PageModel,
            _revision: Revision,
            _tokens: &DisplayTokens,
            _accessibility: &AccessibilityPreferences,
            _live: &std::collections::BTreeMap<NodeId, String>,
            _scroll: &std::collections::BTreeMap<NodeId, u32>,
        ) -> Result<(), UiError> {
            self.pages.insert(view.value, page.clone());
            Ok(())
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
            if let Some(page) = self.pages.get(&view.value) {
                crate::accessibility::page_accessible(page)
            } else {
                self.views
                    .get(&view.value)
                    .map(|(model, _)| crate::accessibility::model_accessible(model))
                    .unwrap_or_default()
            }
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
        assert_page_accessibility_parity();
        assert_gtk_live_field_edits_are_atomic();
        assert_gtk_graphical_metrics_path();
        assert_gtk_label_rendering_uses_committed_metrics();
        assert_gtk_resize_preserves_native_focus_and_candidate();
        assert_gtk_heading_tab_order();
        assert_gtk_duplicate_action_focus_identity();
        assert_gtk_presentation_rebuild_preserves_focus_and_candidate();
        assert_legacy_root_keeps_font_inheritance();
        assert_locale_contract();
    }

    #[test]
    fn gtk_adapter_capabilities_match_alternative_adapter() {
        let gtk = crate::gtk_adapter::GtkAdapter::new().capabilities();
        let alternative = AlternativeAdapter::new().capabilities();
        assert_eq!(gtk, alternative);
    }

    fn page_fixture() -> PageModel {
        PageModel::new(
            NodeId::new("root"),
            vec![
                PageNode::Existing(ViewNode::Container(ContainerModel {
                    id: NodeId::new("root"),
                    layout: LayoutSpec::default(),
                    children: vec![
                        NodeId::new("title"),
                        NodeId::new("body"),
                        NodeId::new("sample"),
                        NodeId::new("scroll"),
                    ],
                })),
                PageNode::Heading(Heading {
                    id: NodeId::new("title"),
                    role: HeadingRole::Page,
                    text: "Details".to_string(),
                }),
                PageNode::Text(Text {
                    id: NodeId::new("body"),
                    role: TextRole::Body,
                    tone: TextTone::Neutral,
                    text: "Body text".to_string(),
                }),
                PageNode::Card(Card {
                    id: NodeId::new("sample"),
                    role: CardRole::Sample,
                    children: vec![NodeId::new("sample.badge")],
                    preview: None,
                }),
                PageNode::Text(Text {
                    id: NodeId::new("sample.badge"),
                    role: TextRole::Badge,
                    tone: TextTone::Success,
                    text: "Ready".to_string(),
                }),
                PageNode::VerticalScroll(VerticalScroll {
                    id: NodeId::new("scroll"),
                    children: vec![NodeId::new("query"), NodeId::new("go")],
                }),
                PageNode::LiveField(LiveField {
                    field: Field {
                        control_id: ControlId::new("query"),
                        action_id: ActionId::new("query.search"),
                        name: "Query".to_string(),
                        unit: None,
                        scope: None,
                        value: Some("draft".to_string()),
                        availability: Availability::Enabled,
                        helper_text: None,
                        direction: Direction::Ltr,
                    },
                    reset_revision: None,
                }),
                PageNode::Existing(ViewNode::Control(ControlModel::Button(Button {
                    control_id: ControlId::new("go"),
                    action_id: ActionId::new("go"),
                    label: "Go".to_string(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: Direction::Ltr,
                }))),
            ],
        )
    }

    fn duplicate_action_page() -> PageModel {
        PageModel::new(
            NodeId::new("root"),
            vec![
                PageNode::Existing(ViewNode::Container(ContainerModel {
                    id: NodeId::new("root"),
                    layout: LayoutSpec::default(),
                    children: vec![NodeId::new("first.open"), NodeId::new("second.open")],
                })),
                PageNode::Existing(ViewNode::Control(ControlModel::Button(Button {
                    control_id: ControlId::new("first.open"),
                    action_id: ActionId::new("open"),
                    label: "First".to_string(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: Direction::Ltr,
                }))),
                PageNode::Existing(ViewNode::Control(ControlModel::Button(Button {
                    control_id: ControlId::new("second.open"),
                    action_id: ActionId::new("open"),
                    label: "Second".to_string(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: Direction::Ltr,
                }))),
            ],
        )
    }

    fn assert_page_accessibility_parity() {
        if !display_ready() {
            return;
        }
        let flag = Arc::new(AtomicBool::new(false));
        let gtk_shared = RuntimeShared::start(
            Box::new(crate::gtk_adapter::GtkAdapter::with_activation_request(
                flag,
            )),
            &window_requests(),
        )
        .expect("gtk runtime start");
        let gtk_surface = gtk_shared
            .create_surface(SurfaceSpec::new("page"))
            .expect("gtk surface");
        let gtk_window = gtk_shared
            .open_window(WindowSpec::new("Page", gtk_surface.id()))
            .expect("gtk window");
        let gtk_view = gtk_window
            .set_page_root(
                page_fixture(),
                0,
                crate::page::FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("gtk page");
        let gtk_accessible = gtk_shared.accessible_state(gtk_view.id());
        gtk_shared.shutdown();

        let alternative_shared =
            RuntimeShared::start(Box::new(AlternativeAdapter::new()), &window_requests())
                .expect("alternative runtime start");
        let alternative_surface = alternative_shared
            .create_surface(SurfaceSpec::new("page"))
            .expect("alternative surface");
        let alternative_window = alternative_shared
            .open_window(WindowSpec::new("Page", alternative_surface.id()))
            .expect("alternative window");
        let alternative_view = alternative_window
            .set_page_root(
                page_fixture(),
                0,
                crate::page::FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("alternative page");
        let alternative_accessible = alternative_shared.accessible_state(alternative_view.id());
        alternative_shared.shutdown();

        assert_eq!(gtk_accessible, alternative_accessible);
        assert!(gtk_accessible.iter().any(|node| {
            node.role == AccessibleRole::Other("heading".to_string())
                && node.name == "Details"
                && node.states.contains(&AccessibleState::Focusable)
        }));
        assert!(gtk_accessible.iter().any(|node| {
            node.role == AccessibleRole::Other("badge".to_string()) && node.name == "Ready"
        }));
        assert!(gtk_accessible
            .iter()
            .any(|node| { node.role == AccessibleRole::TextBox && node.name == "Query" }));
    }

    fn assert_gtk_live_field_edits_are_atomic() {
        if !display_ready() {
            return;
        }
        let mut adapter = crate::gtk_adapter::GtkAdapter::new();
        adapter.initialize().expect("gtk initialize");
        let runtime_id = RuntimeId::allocate();
        let surface = SurfaceId {
            runtime_id,
            value: 1,
        };
        let window = WindowId {
            runtime_id,
            value: 1,
        };
        let view = ViewId {
            runtime_id,
            value: 1,
        };
        let node = NodeId::new("query");
        adapter
            .create_window(window, &WindowSpec::new("Live edit", surface))
            .expect("gtk window");
        let page = PageModel::new(
            NodeId::new("root"),
            vec![
                PageNode::Existing(ViewNode::Container(ContainerModel {
                    id: NodeId::new("root"),
                    layout: LayoutSpec::default(),
                    children: vec![node.clone()],
                })),
                PageNode::LiveField(LiveField {
                    field: Field {
                        control_id: ControlId::new("query"),
                        action_id: ActionId::new("query.search"),
                        name: "Query".to_string(),
                        unit: None,
                        scope: None,
                        value: Some("ab".to_string()),
                        availability: Availability::Enabled,
                        helper_text: None,
                        direction: Direction::Ltr,
                    },
                    reset_revision: None,
                }),
            ],
        );
        adapter
            .set_page_root(
                window,
                view,
                &page,
                0,
                &DisplayTokens::default(),
                &AccessibilityPreferences::default(),
                &Default::default(),
                &Default::default(),
            )
            .expect("gtk page");
        let entry = adapter
            .live_field_entry(view, &node)
            .expect("live field entry");
        assert_eq!(entry.text().as_str(), "ab");
        assert!(adapter.take_live_inputs(view).is_empty());
        adapter.pump();
        entry.grab_focus();
        adapter.pump();

        let mut position = 1;
        entry.insert_text("X", &mut position);
        assert_eq!(entry.text().as_str(), "aXb");
        assert_eq!(
            adapter.take_live_inputs(view),
            vec![(node.clone(), LiveFieldInput::Replace("aXb".to_string()))]
        );

        entry.delete_text(1, 2);
        assert_eq!(entry.text().as_str(), "ab");
        assert_eq!(
            adapter.take_live_inputs(view),
            vec![(node.clone(), LiveFieldInput::Replace("ab".to_string()))]
        );

        if xdotool_ready() {
            entry.select_region(1, 2);
            let output = std::process::Command::new("xdotool")
                .args(["search", "--sync", "--onlyvisible", "--name", "^Live edit$"])
                .output()
                .expect("xdotool search");
            assert!(output.status.success(), "xdotool search failed");
            let window_id = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .expect("xdotool window id")
                .to_string();
            let output = std::process::Command::new("xdotool")
                .args(["windowfocus", "--sync", &window_id, "key", "Y"])
                .output()
                .expect("xdotool key");
            assert!(output.status.success(), "xdotool key failed");
            let deadline = Instant::now() + Duration::from_secs(2);
            while entry.text().as_str() != "aY" && Instant::now() < deadline {
                adapter.pump();
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(entry.text().as_str(), "aY");
            assert_eq!(
                adapter.take_live_inputs(view),
                vec![(node.clone(), LiveFieldInput::Replace("aY".to_string()))]
            );
        }
        adapter.shutdown();
    }

    fn assert_gtk_graphical_metrics_path() {
        if !display_ready() {
            return;
        }
        let settings = gtk4::Settings::default().expect("gtk settings");
        let original_font = settings.gtk_font_name().map(|font| font.to_string());
        let original_dpi = settings.gtk_xft_dpi();
        let alternate_font = "Adwaita Mono 22";

        let gtk_shared = RuntimeShared::start(
            Box::new(crate::gtk_adapter::GtkAdapter::new()),
            &window_requests(),
        )
        .expect("gtk runtime start");
        let surface = gtk_shared
            .create_surface(SurfaceSpec::new("metrics"))
            .expect("gtk surface");
        let window = gtk_shared
            .open_window(
                WindowSpec::new("Metrics", surface.id()).with_size(SizeConstraints {
                    min_width: 600,
                    min_height: 360,
                    max_width: None,
                    max_height: None,
                }),
            )
            .expect("gtk window");
        let page = page_fixture();
        window
            .set_page_root(
                page.clone(),
                0,
                crate::page::FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("gtk page");

        let (before, stream) = gtk_shared
            .observe_metrics(window.id())
            .expect("gtk observe metrics");
        assert!(
            before.is_none(),
            "window metrics must stay absent before the first positive allocation"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut allocated = None;
        while Instant::now() < deadline {
            gtk_shared.pump_events();
            if let Some(metrics) = gtk_shared
                .window_metrics(window.id())
                .expect("gtk window metrics")
            {
                allocated = Some(metrics);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let allocated = allocated.expect("graphical window allocation must publish metrics");
        assert_eq!((allocated.width, allocated.height), (600, 360));
        assert_eq!(allocated.revision, 0);
        let first = stream
            .try_next()
            .expect("gtk metrics stream")
            .expect("first allocation must emit WindowMetricsChanged");
        assert_eq!(first.metrics, allocated);
        assert!(first.text_metrics.validate().is_ok());

        let measure_page = PageModel::new(
            NodeId::new("measure-root"),
            vec![
                PageNode::Existing(ViewNode::Container(ContainerModel {
                    id: NodeId::new("measure-root"),
                    layout: LayoutSpec::default(),
                    children: vec![NodeId::new("measure-title")],
                })),
                PageNode::Heading(Heading {
                    id: NodeId::new("measure-title"),
                    role: HeadingRole::Page,
                    text: "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW".to_string(),
                }),
            ],
        );
        let initial_measure = window.measure_page(&measure_page).expect("initial measure");
        assert!(
            stream.try_next().expect("gtk metrics stream").is_none(),
            "unchanged metrics must not emit another event"
        );

        settings.set_gtk_font_name(Some(alternate_font));
        let changed_measure = window.measure_page(&measure_page).expect("changed measure");
        assert_ne!(
            changed_measure, initial_measure,
            "graphical measure_page must follow committed text metrics"
        );
        let changed = stream
            .try_next()
            .expect("gtk metrics stream")
            .expect("text metric change must emit WindowMetricsChanged");
        assert_eq!(changed.metrics.revision, 1);
        assert_eq!((changed.metrics.width, changed.metrics.height), (600, 360));
        let alt_description = gtk4::pango::FontDescription::from_string(alternate_font);
        assert_eq!(
            changed.text_metrics.font_family,
            alt_description.family().expect("alternate family").as_str()
        );

        let expected_size =
            (f64::from(alt_description.size()) / f64::from(gtk4::pango::SCALE) * 96.0 / 72.0)
                .round() as u32;
        assert_eq!(changed.text_metrics.font_size, expected_size);

        let details_page = PageModel::new(
            NodeId::new("details-root"),
            vec![
                PageNode::Existing(ViewNode::Container(ContainerModel {
                    id: NodeId::new("details-root"),
                    layout: LayoutSpec::default(),
                    children: vec![NodeId::new("details-title")],
                })),
                PageNode::Heading(Heading {
                    id: NodeId::new("details-title"),
                    role: HeadingRole::Page,
                    text: "Details".to_string(),
                }),
            ],
        );
        let details_view = window
            .set_page_root(
                details_page.clone(),
                0,
                FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("details page");
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut last_width = None;
        let mut stable = 0usize;
        loop {
            gtk_shared.pump_events();
            if let Some(width) =
                gtk_shared.rendered_label_width(details_view.id(), &NodeId::new("details-title"))
            {
                if width > 0 && last_width == Some(width) {
                    stable += 1;
                    if stable >= 3 {
                        break;
                    }
                } else {
                    last_width = Some(width);
                    stable = 0;
                }
            }
            assert!(
                Instant::now() < deadline,
                "details label did not reach a stable layout width"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let rendered = last_width.expect("rendered details label");
        let public_width = window.measure_page(&details_page).expect("details measure");
        assert!(
            public_width >= rendered,
            "measure_page width {public_width} must not underestimate rendered unbreakable label {rendered}"
        );

        settings.set_gtk_font_name(original_font.as_deref());
        settings.set_gtk_xft_dpi(original_dpi);
        let restored_measure = window
            .measure_page(&measure_page)
            .expect("restored measure");
        assert_eq!(restored_measure, initial_measure);
        let restored = stream
            .try_next()
            .expect("gtk metrics stream")
            .expect("restored text metrics must emit WindowMetricsChanged");
        assert_eq!(restored.metrics.revision, 2);
        assert_eq!(
            (restored.metrics.width, restored.metrics.height),
            (600, 360)
        );
        assert_eq!(restored.text_metrics, first.text_metrics);
        gtk_shared.shutdown();
    }

    fn assert_gtk_label_rendering_uses_committed_metrics() {
        if !display_ready() {
            return;
        }
        let settings = gtk4::Settings::default().expect("gtk settings");
        let original_font = settings.gtk_font_name().map(|font| font.to_string());
        let alternate_font = "Adwaita Mono 22";

        let mut adapter = crate::gtk_adapter::GtkAdapter::new();
        adapter.initialize().expect("gtk initialize");
        let runtime_id = RuntimeId::allocate();
        let surface = SurfaceId {
            runtime_id,
            value: 1,
        };
        let window = WindowId {
            runtime_id,
            value: 1,
        };
        let view = ViewId {
            runtime_id,
            value: 1,
        };
        adapter
            .create_window(
                window,
                &WindowSpec::new("Rendered metrics", surface).with_size(SizeConstraints {
                    min_width: 600,
                    min_height: 360,
                    max_width: None,
                    max_height: None,
                }),
            )
            .expect("gtk window");
        let page = page_fixture();
        adapter
            .set_page_root(
                window,
                view,
                &page,
                0,
                &DisplayTokens::default(),
                &AccessibilityPreferences::default(),
                &Default::default(),
                &Default::default(),
            )
            .expect("gtk page");
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            adapter.pump();
            let metrics = adapter
                .committed_text_metrics()
                .expect("committed text metrics");
            let rendered = adapter
                .label_layout_width_px(view, &NodeId::new("title"))
                .expect("title label");
            let measured = crate::gtk_adapter::measure_text_width("Details", &metrics);
            if measured >= rendered {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "measure width {measured} must not underestimate rendered label width {rendered}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(adapter.take_window_size_inputs(), vec![(window, 600, 360)]);

        settings.set_gtk_font_name(Some(alternate_font));
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            adapter.pump();
            let metrics = adapter
                .committed_text_metrics()
                .expect("updated text metrics");
            if metrics.font_family == "Adwaita Mono" {
                let rendered = adapter
                    .label_layout_width_px(view, &NodeId::new("title"))
                    .expect("title label");
                let measured = crate::gtk_adapter::measure_text_width("Details", &metrics);
                if measured >= rendered {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "updated measure width {measured} must not underestimate rendered label width {rendered}"
                );
            } else {
                assert!(
                    Instant::now() < deadline,
                    "graphical adapter must commit updated text metrics"
                );
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        settings.set_gtk_font_name(original_font.as_deref());
        adapter.pump();
        adapter.shutdown();
    }

    fn pump_adapter(adapter: &mut crate::gtk_adapter::GtkAdapter, iterations: usize) {
        for _ in 0..iterations {
            adapter.pump();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_native_focus(shared: &Arc<RuntimeShared>, view: ViewId, expected: &str) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            shared.pump_events();
            if shared.focused_widget_name(view).as_deref() == Some(expected) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "native focus did not become {expected}: {:?}",
                shared.focused_widget_name(view)
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_native_focus_node(shared: &Arc<RuntimeShared>, view: ViewId, node: &NodeId) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            shared.pump_events();
            if shared.focused_widget_matches_node(view, node) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "native focus did not match node {node:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_window_geometry(
        shared: &Arc<RuntimeShared>,
        window: WindowId,
        width: u32,
        height: u32,
        revision: u64,
    ) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            shared.pump_events();
            if let Some(metrics) = shared.window_metrics(window).expect("window metrics") {
                if metrics.revision == revision
                    && (metrics.width, metrics.height) == (width, height)
                {
                    return;
                }
            }
            assert!(
                Instant::now() < deadline,
                "window metrics did not reach {width}x{height} revision {revision}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn xdotool_window_id(title: &str) -> String {
        let output = std::process::Command::new("xdotool")
            .args([
                "search",
                "--sync",
                "--onlyvisible",
                "--name",
                &format!("^{title}$"),
            ])
            .output()
            .expect("xdotool search");
        assert!(output.status.success(), "xdotool search failed");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .expect("xdotool window id")
            .to_string()
    }

    fn press_key(shared: &Arc<RuntimeShared>, title: &str, key: &str) {
        let window_id = xdotool_window_id(title);
        let focused = std::process::Command::new("xdotool")
            .args(["windowfocus", "--sync", &window_id])
            .status()
            .expect("xdotool windowfocus");
        assert!(focused.success(), "xdotool windowfocus failed");
        for _ in 0..5 {
            shared.pump_events();
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = std::process::Command::new("xdotool")
            .args(["key", "--window", &window_id, key])
            .status()
            .expect("xdotool key");
        assert!(status.success(), "xdotool key failed");
    }

    fn resize_window_with_xdotool(title: &str, width: u32, height: u32) {
        let window_id = xdotool_window_id(title);
        let status = std::process::Command::new("xdotool")
            .args([
                "windowsize",
                "--sync",
                &window_id,
                &width.to_string(),
                &height.to_string(),
            ])
            .status()
            .expect("xdotool windowsize");
        assert!(status.success(), "xdotool windowsize failed");
    }

    fn assert_gtk_resize_preserves_native_focus_and_candidate() {
        if !display_ready() || !xdotool_ready() {
            return;
        }
        let gtk_shared = RuntimeShared::start(
            Box::new(crate::gtk_adapter::GtkAdapter::new()),
            &window_requests(),
        )
        .expect("gtk runtime start");
        let surface = gtk_shared
            .create_surface(SurfaceSpec::new("resize-focus"))
            .expect("resize surface");
        let window = gtk_shared
            .open_window(
                WindowSpec::new("Resize focus", surface.id()).with_size(SizeConstraints {
                    min_width: 600,
                    min_height: 360,
                    max_width: None,
                    max_height: None,
                }),
            )
            .expect("resize window");
        let page_view = window
            .set_page_root(
                page_fixture(),
                0,
                FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("resize page");
        let (before, stream) = gtk_shared
            .observe_metrics(window.id())
            .expect("resize observe metrics");
        assert!(before.is_none());
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut allocated = None;
        while Instant::now() < deadline {
            gtk_shared.pump_events();
            if let Some(metrics) = gtk_shared
                .window_metrics(window.id())
                .expect("resize metrics")
            {
                if metrics.revision == 0 {
                    allocated = Some(metrics);
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let allocated = allocated.expect("resize window allocation");
        assert_eq!((allocated.width, allocated.height), (600, 360));
        let first = stream
            .try_next()
            .expect("metrics stream")
            .expect("first allocation event");
        assert_eq!(first.metrics, allocated);

        let query = NodeId::new("query");
        let query_target = FocusTarget::node(query.clone());
        page_view
            .request_focus(&query_target)
            .expect("focus live field");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:query.search");
        page_view
            .input_live_field(
                query.clone(),
                LiveFieldInput::Replace("pending".to_string()),
            )
            .expect("pending candidate");
        press_key(&gtk_shared, "Resize focus", "Tab");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:go");
        let go_target = FocusTarget::node(NodeId::new("go"));
        assert_eq!(
            page_view.snapshot().expect("snapshot").focus,
            Some(go_target.clone()),
            "native Tab must update the committed page focus"
        );

        resize_window_with_xdotool("Resize focus", 520, 320);
        wait_window_geometry(&gtk_shared, window.id(), 520, 320, 1);
        let metrics = gtk_shared
            .window_metrics(window.id())
            .expect("resized metrics")
            .expect("resized metrics present");
        let event = stream
            .try_next()
            .expect("metrics stream")
            .expect("resize metrics event");
        assert_eq!(event.metrics, metrics);
        assert_eq!(
            gtk_shared.focused_widget_name(page_view.id()).as_deref(),
            Some("focus:action:go"),
            "resize rebuild must keep the native Tab focus target"
        );
        assert_eq!(
            gtk_shared
                .live_field_text(page_view.id(), &query)
                .as_deref(),
            Some("pending"),
            "resize rebuild must keep the live field candidate"
        );
        assert_eq!(
            page_view.snapshot().expect("snapshot").focus,
            Some(go_target)
        );
        gtk_shared.pump_events();
        assert!(
            stream.try_next().expect("metrics stream").is_none(),
            "unchanged resize metrics must not emit a duplicate event"
        );

        let title_target = FocusTarget::node(NodeId::new("title"));
        page_view
            .request_focus(&title_target)
            .expect("focus heading");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:heading:title");
        resize_window_with_xdotool("Resize focus", 480, 300);
        wait_window_geometry(&gtk_shared, window.id(), 480, 300, 2);
        let metrics = gtk_shared
            .window_metrics(window.id())
            .expect("resized metrics")
            .expect("resized metrics present");
        let event = stream
            .try_next()
            .expect("metrics stream")
            .expect("second resize metrics event");
        assert_eq!(event.metrics, metrics);
        assert_eq!(
            gtk_shared.focused_widget_name(page_view.id()).as_deref(),
            Some("focus:heading:title"),
            "resize rebuild must keep native focus on the heading"
        );
        assert_eq!(
            gtk_shared
                .live_field_text(page_view.id(), &query)
                .as_deref(),
            Some("pending")
        );
        assert_eq!(
            page_view.snapshot().expect("snapshot").focus,
            Some(title_target)
        );
        gtk_shared.pump_events();
        assert!(stream.try_next().expect("metrics stream").is_none());
        gtk_shared.shutdown();
    }

    fn assert_gtk_heading_tab_order() {
        if !display_ready() || !xdotool_ready() {
            return;
        }
        let gtk_shared = RuntimeShared::start(
            Box::new(crate::gtk_adapter::GtkAdapter::new()),
            &window_requests(),
        )
        .expect("tab runtime start");
        let surface = gtk_shared
            .create_surface(SurfaceSpec::new("heading-tab"))
            .expect("tab surface");
        let window = gtk_shared
            .open_window(
                WindowSpec::new("Heading tab", surface.id()).with_size(SizeConstraints {
                    min_width: 600,
                    min_height: 360,
                    max_width: None,
                    max_height: None,
                }),
            )
            .expect("tab window");
        let page_view = window
            .set_page_root(
                page_fixture(),
                0,
                FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("tab page");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            gtk_shared.pump_events();
            if gtk_shared
                .window_metrics(window.id())
                .expect("tab metrics")
                .is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let title_target = FocusTarget::node(NodeId::new("title"));
        page_view
            .request_focus(&title_target)
            .expect("explicit heading focus");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:heading:title");

        let query_target = FocusTarget::node(NodeId::new("query"));
        let go_target = FocusTarget::node(NodeId::new("go"));
        press_key(&gtk_shared, "Heading tab", "Tab");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:query.search");
        assert_eq!(
            page_view.snapshot().expect("tab snapshot").focus,
            Some(query_target.clone()),
            "Tab from an explicitly focused heading must enter the next control"
        );

        press_key(&gtk_shared, "Heading tab", "Tab");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:go");
        assert_eq!(
            page_view.snapshot().expect("tab snapshot").focus,
            Some(go_target.clone())
        );

        press_key(&gtk_shared, "Heading tab", "Tab");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:query.search");
        assert_eq!(
            page_view.snapshot().expect("tab snapshot").focus,
            Some(query_target.clone())
        );

        press_key(&gtk_shared, "Heading tab", "shift+Tab");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:go");
        assert_eq!(
            page_view.snapshot().expect("tab snapshot").focus,
            Some(go_target)
        );

        press_key(&gtk_shared, "Heading tab", "shift+Tab");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:query.search");
        assert_eq!(
            page_view.snapshot().expect("tab snapshot").focus,
            Some(query_target)
        );
        gtk_shared.shutdown();
    }

    fn assert_gtk_duplicate_action_focus_identity() {
        if !display_ready() || !xdotool_ready() {
            return;
        }
        let gtk_shared = RuntimeShared::start(
            Box::new(crate::gtk_adapter::GtkAdapter::new()),
            &window_requests(),
        )
        .expect("duplicate runtime start");
        let surface = gtk_shared
            .create_surface(SurfaceSpec::new("duplicate-action"))
            .expect("duplicate surface");
        let window = gtk_shared
            .open_window(WindowSpec::new("Duplicate action", surface.id()).with_size(
                SizeConstraints {
                    min_width: 600,
                    min_height: 360,
                    max_width: None,
                    max_height: None,
                },
            ))
            .expect("duplicate window");
        let page_view = window
            .set_page_root(
                duplicate_action_page(),
                0,
                FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("duplicate page");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            gtk_shared.pump_events();
            if gtk_shared
                .window_metrics(window.id())
                .expect("duplicate metrics")
                .is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let first = NodeId::new("first.open");
        let second = NodeId::new("second.open");
        let first_target = FocusTarget::node(first.clone());
        let second_target = FocusTarget::node(second.clone());
        page_view
            .request_focus(&first_target)
            .expect("focus first duplicate action button");
        wait_native_focus_node(&gtk_shared, page_view.id(), &first);
        assert_eq!(
            page_view.snapshot().expect("duplicate snapshot").focus,
            Some(first_target)
        );

        press_key(&gtk_shared, "Duplicate action", "Tab");
        wait_native_focus_node(&gtk_shared, page_view.id(), &second);
        assert_eq!(
            page_view.snapshot().expect("duplicate snapshot").focus,
            Some(second_target.clone()),
            "native Tab to a second node reusing ActionId must report the second FocusTarget"
        );
        assert!(!gtk_shared.focused_widget_matches_node(page_view.id(), &first));

        resize_window_with_xdotool("Duplicate action", 520, 320);
        wait_window_geometry(&gtk_shared, window.id(), 520, 320, 1);
        assert!(
            gtk_shared.focused_widget_matches_node(page_view.id(), &second),
            "resize rebuild must keep the second duplicate-action widget focused"
        );
        assert!(!gtk_shared.focused_widget_matches_node(page_view.id(), &first));
        assert_eq!(
            page_view.snapshot().expect("duplicate snapshot").focus,
            Some(second_target.clone())
        );

        gtk_shared
            .update_window_presentation(
                window.id(),
                PresentationIntent {
                    contrast_mode: Some(ContrastMode::High),
                    ..PresentationIntent::default()
                },
            )
            .expect("duplicate presentation update");
        gtk_shared.pump_events();
        assert!(
            gtk_shared.focused_widget_matches_node(page_view.id(), &second),
            "presentation rebuild must keep the second duplicate-action widget focused"
        );
        assert!(!gtk_shared.focused_widget_matches_node(page_view.id(), &first));
        assert_eq!(
            page_view.snapshot().expect("duplicate snapshot").focus,
            Some(second_target)
        );
        gtk_shared.shutdown();
    }

    fn assert_gtk_presentation_rebuild_preserves_focus_and_candidate() {
        if !display_ready() {
            return;
        }
        let gtk_shared = RuntimeShared::start(
            Box::new(crate::gtk_adapter::GtkAdapter::new()),
            &window_requests(),
        )
        .expect("presentation runtime start");
        let surface = gtk_shared
            .create_surface(SurfaceSpec::new("presentation-focus"))
            .expect("presentation surface");
        let window = gtk_shared
            .open_window(
                WindowSpec::new("Presentation focus", surface.id()).with_size(SizeConstraints {
                    min_width: 600,
                    min_height: 360,
                    max_width: None,
                    max_height: None,
                }),
            )
            .expect("presentation window");
        let page_view = window
            .set_page_root(
                page_fixture(),
                0,
                FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("presentation page");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            gtk_shared.pump_events();
            if gtk_shared
                .window_metrics(window.id())
                .expect("presentation metrics")
                .is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        page_view
            .update(
                page_fixture(),
                1,
                FocusIntent::Preserve { fallbacks: vec![] },
            )
            .expect("presentation page revision");
        let query = NodeId::new("query");
        let query_target = FocusTarget::node(query.clone());
        page_view
            .request_focus(&query_target)
            .expect("presentation field focus");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:query.search");
        page_view
            .input_live_field(
                query.clone(),
                LiveFieldInput::Replace("pending".to_string()),
            )
            .expect("presentation candidate");
        press_key(&gtk_shared, "Presentation focus", "Tab");
        wait_native_focus(&gtk_shared, page_view.id(), "focus:action:go");
        let before = page_view.snapshot().expect("before presentation snapshot");
        assert_eq!(before.focus, Some(FocusTarget::node(NodeId::new("go"))));
        assert_eq!(before.revision, 1);
        let before_metrics = gtk_shared
            .window_metrics(window.id())
            .expect("before presentation metrics");

        gtk_shared
            .update_window_presentation(
                window.id(),
                PresentationIntent {
                    contrast_mode: Some(ContrastMode::High),
                    ..PresentationIntent::default()
                },
            )
            .expect("presentation update");
        gtk_shared.pump_events();
        assert_eq!(
            gtk_shared.focused_widget_name(page_view.id()).as_deref(),
            Some("focus:action:go"),
            "presentation rebuild must keep native focus"
        );
        assert_eq!(
            gtk_shared
                .live_field_text(page_view.id(), &query)
                .as_deref(),
            Some("pending"),
            "presentation rebuild must keep the live field candidate"
        );
        let after = page_view.snapshot().expect("after presentation snapshot");
        assert_eq!(after.focus, before.focus);
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.model, before.model);
        assert_eq!(after.pending_events, before.pending_events);
        assert_eq!(
            gtk_shared
                .window_metrics(window.id())
                .expect("after presentation metrics"),
            before_metrics
        );
        gtk_shared.shutdown();
    }

    fn inherited_label_width(text: &str) -> u32 {
        let window = gtk4::Window::new();
        let label = gtk4::Label::new(Some(text));
        label.set_xalign(0.0);
        window.set_child(Some(&label));
        window.present();
        let context = gtk4::glib::MainContext::default();
        for _ in 0..10 {
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(10));
        }
        let width = label.layout().size().0.max(0) as u64;
        let width = width.div_ceil(gtk4::pango::SCALE as u64) as u32;
        window.destroy();
        width
    }

    fn legacy_font_fixture(label: &str) -> ViewModel {
        ViewModel {
            root: NodeId::new("legacy-root"),
            nodes: vec![
                ViewNode::Container(ContainerModel {
                    id: NodeId::new("legacy-root"),
                    layout: LayoutSpec::default(),
                    children: vec![NodeId::new("legacy.button")],
                }),
                ViewNode::Control(ControlModel::Button(Button {
                    control_id: ControlId::new("legacy.button"),
                    action_id: ActionId::new("legacy.apply"),
                    label: label.to_string(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: Direction::Ltr,
                })),
            ],
        }
    }

    fn assert_legacy_root_keeps_font_inheritance() {
        if !display_ready() {
            return;
        }
        let settings = gtk4::Settings::default().expect("gtk settings");
        let original_font = settings.gtk_font_name().map(|font| font.to_string());
        settings.set_gtk_font_name(Some("Adwaita Sans 11"));
        let legacy_text = "LegacyRootFontInheritanceCheck";
        let reference_width = inherited_label_width(legacy_text);

        let mut adapter = crate::gtk_adapter::GtkAdapter::new();
        adapter.initialize().expect("gtk initialize");
        let runtime_id = RuntimeId::allocate();
        let surface = SurfaceId {
            runtime_id,
            value: 1,
        };
        let window = WindowId {
            runtime_id,
            value: 1,
        };
        adapter
            .create_window(
                window,
                &WindowSpec::new("Legacy font", surface).with_size(SizeConstraints {
                    min_width: 600,
                    min_height: 360,
                    max_width: None,
                    max_height: None,
                }),
            )
            .expect("legacy window");
        let legacy = legacy_font_fixture(legacy_text);
        let tokens = DisplayTokens::default();
        let accessibility = AccessibilityPreferences::default();
        let legacy_view = ViewId {
            runtime_id,
            value: 1,
        };
        adapter
            .set_root(window, legacy_view, &legacy, 0, &tokens, &accessibility)
            .expect("legacy root");
        pump_adapter(&mut adapter, 6);
        let before = adapter
            .first_label_layout_width_px(legacy_view)
            .expect("legacy label width");
        assert_eq!(
            before, reference_width,
            "legacy root must inherit the GTK theme font"
        );

        let page_view = ViewId {
            runtime_id,
            value: 2,
        };
        adapter
            .set_page_root(
                window,
                page_view,
                &page_fixture(),
                0,
                &tokens,
                &accessibility,
                &Default::default(),
                &Default::default(),
            )
            .expect("page root");
        pump_adapter(&mut adapter, 6);
        adapter.close_view(page_view);

        let legacy_after_view = ViewId {
            runtime_id,
            value: 3,
        };
        adapter
            .set_root(
                window,
                legacy_after_view,
                &legacy,
                0,
                &tokens,
                &accessibility,
            )
            .expect("legacy root after page");
        pump_adapter(&mut adapter, 6);
        let after = adapter
            .first_label_layout_width_px(legacy_after_view)
            .expect("legacy label width after page");
        assert_eq!(
            after, reference_width,
            "returning to a legacy root must keep the GTK theme font"
        );
        assert_eq!(after, before);
        settings.set_gtk_font_name(original_font.as_deref());
        adapter.shutdown();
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

    fn xdotool_ready() -> bool {
        let available = std::process::Command::new("xdotool")
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if available {
            return true;
        }
        if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
            panic!("xdotool is required for real selection replacement assertions");
        }
        eprintln!("skipping selection replacement assertion: xdotool is not installed");
        false
    }
}
