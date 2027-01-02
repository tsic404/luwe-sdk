//! Headless evidence for AC-77 / TC-tech-77: page structure, focus identity,
//! live field editing, presentation replacement and window metrics.

use luwe_sdk::{
    ActionId, ActionSpec, Availability, BusinessStatus, Button, Card, CardRole, CompositingState,
    ConfirmationDialog, ContainerModel, ContrastMode, ControlId, ControlModel, Direction, Field,
    FocusIntent, FocusTarget, Heading, HeadingRole, HeadlessRuntime, ItemId, LayoutAxis,
    LayoutDirection, LayoutSpec, LiveField, LiveFieldInput, NodeId, PageEvent, PageModel, PageNode,
    PresentationIntent, PresentationScope, PresentationValue, ResolvedPresentation, SurfaceSpec,
    Switch, Text, TextRole, TextTone, ThemeVariant, UserEvent, UserEventKind, VerticalScroll,
    ViewNode, WindowSpec,
};

fn container(
    id: &str,
    axis: LayoutAxis,
    spacing: u16,
    padding: u16,
    children: &[&str],
) -> PageNode {
    PageNode::Existing(ViewNode::Container(ContainerModel {
        id: NodeId::new(id),
        layout: LayoutSpec {
            axis,
            spacing,
            padding,
            direction: LayoutDirection::Ltr,
            ..LayoutSpec::default()
        },
        children: children.iter().map(|child| NodeId::new(*child)).collect(),
    }))
}

fn button_node(id: &str, label: &str, availability: Availability) -> PageNode {
    PageNode::Existing(ViewNode::Control(ControlModel::Button(Button {
        control_id: ControlId::new(id),
        action_id: ActionId::new(id),
        label: label.to_string(),
        availability,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction: Direction::Ltr,
    })))
}

fn switch_node(id: &str, label: &str) -> PageNode {
    PageNode::Existing(ViewNode::Control(ControlModel::Switch(Switch {
        control_id: ControlId::new(id),
        action_id: ActionId::new(id),
        label: label.to_string(),
        checked: true,
        availability: Availability::Enabled,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction: Direction::Ltr,
    })))
}

fn legacy_field_node(id: &str, value: &str) -> PageNode {
    PageNode::Existing(ViewNode::Control(ControlModel::Field(Field {
        control_id: ControlId::new(id),
        action_id: ActionId::new(format!("{id}.edit")),
        name: "Legacy".to_string(),
        unit: None,
        scope: None,
        value: Some(value.to_string()),
        availability: Availability::Enabled,
        helper_text: None,
        direction: Direction::Ltr,
    })))
}

fn live_field_node(
    id: &str,
    value: Option<&str>,
    availability: Availability,
    reset_revision: Option<u64>,
) -> PageNode {
    PageNode::LiveField(LiveField {
        field: Field {
            control_id: ControlId::new(id),
            action_id: ActionId::new(format!("{id}.search")),
            name: "Query".to_string(),
            unit: None,
            scope: None,
            value: value.map(str::to_string),
            availability,
            helper_text: None,
            direction: Direction::Ltr,
        },
        reset_revision,
    })
}

fn ordered_page(order: &[&str], labels: &[(&str, &str)]) -> PageModel {
    let mut nodes = vec![container("root", LayoutAxis::Vertical, 8, 0, order)];
    for (id, label) in labels {
        nodes.push(button_node(id, label, Availability::Enabled));
    }
    PageModel::new(NodeId::new("root"), nodes)
}

fn button_page(label: &str) -> PageModel {
    PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["go"]),
            button_node("go", label, Availability::Enabled),
        ],
    )
}

fn open_window(runtime: &HeadlessRuntime) -> luwe_sdk::WindowHandle {
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    runtime
        .open_window(WindowSpec::new("Window", surface.id()))
        .expect("window")
}

fn fixture_widths_page() -> PageModel {
    PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Horizontal, 16, 12, &["left", "right"]),
            container("left", LayoutAxis::Vertical, 0, 40, &["left.heading"]),
            container("right", LayoutAxis::Vertical, 0, 110, &["right.heading"]),
            PageNode::Heading(Heading {
                id: NodeId::new("left.heading"),
                role: HeadingRole::Group,
                text: "LLLLLLLLLLLLLLLLLLLL".to_string(),
            }),
            PageNode::Heading(Heading {
                id: NodeId::new("right.heading"),
                role: HeadingRole::Group,
                text: "RRRRRRRRRRRRRRRRRR".to_string(),
            }),
        ],
    )
}

fn fixture_text_metrics(font_size: u32) -> luwe_sdk::TextMetrics {
    luwe_sdk::TextMetrics {
        font_family: "Adwaita Mono".to_string(),
        fallback_family: "sans-serif".to_string(),
        font_size,
        scale_percent: 100,
    }
}

fn page_fixture(
    theme: ThemeVariant,
    contrast: ContrastMode,
    blur: PresentationValue<bool>,
) -> ResolvedPresentation {
    ResolvedPresentation {
        theme_variant: PresentationValue::Available(theme),
        contrast_mode: PresentationValue::Available(contrast),
        reduced_transparency: PresentationValue::Available(false),
        compositing_state: PresentationValue::Available(CompositingState::Composited),
        material_support: PresentationValue::Available(true),
        blur_support: blur,
        shadow_support: PresentationValue::Available(true),
        corner_radius_support: PresentationValue::Available(true),
        material_contrast: PresentationValue::Available(false),
    }
}

#[test]
fn focus_identity_survives_revisions_and_rejects_stale_handles() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window = open_window(&runtime);
    let second = FocusTarget::node(NodeId::new("second"));
    let first_page = ordered_page(
        &["first", "second", "third"],
        &[("first", "First"), ("second", "Second"), ("third", "Third")],
    );
    let view = window
        .set_page_root(
            first_page,
            0,
            FocusIntent::MoveTo {
                target: second.clone(),
            },
        )
        .expect("page root");
    assert_eq!(view.focus_target().unwrap(), Some(second.clone()));
    let second_handle = view.focus_handle(&second).expect("second handle");

    let reordered = ordered_page(
        &["third", "second", "first"],
        &[
            ("first", "Renamed"),
            ("second", "Second"),
            ("third", "Third"),
        ],
    );
    view.update(reordered, 1, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("preserve focus");
    assert_eq!(view.focus_target().unwrap(), Some(second.clone()));
    runtime
        .request_focus(&second_handle)
        .expect("handle continues");
    assert!(view.events().try_next().unwrap().is_none());

    let switched = PageModel::new(
        NodeId::new("root"),
        vec![
            container(
                "root",
                LayoutAxis::Vertical,
                8,
                0,
                &["first", "second", "third"],
            ),
            button_node("first", "First", Availability::Enabled),
            switch_node("second", "Second"),
            button_node("third", "Third", Availability::Enabled),
        ],
    );
    view.update(switched, 2, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("role change keeps focus");
    assert_eq!(view.focus_target().unwrap(), Some(second.clone()));
    assert_eq!(
        runtime.request_focus(&second_handle).unwrap_err().code(),
        "StaleHandle"
    );
    let replaced_handle = view.focus_handle(&second).expect("new handle");
    assert_ne!(replaced_handle, second_handle);
    runtime.request_focus(&replaced_handle).expect("new handle");

    let without_second = ordered_page(
        &["first", "third"],
        &[("first", "First"), ("third", "Third")],
    );
    view.update(
        without_second,
        3,
        FocusIntent::Preserve {
            fallbacks: vec![second.clone(), FocusTarget::node(NodeId::new("third"))],
        },
    )
    .expect("fallback focus");
    assert_eq!(
        view.focus_target().unwrap(),
        Some(FocusTarget::node(NodeId::new("third")))
    );
    assert_eq!(
        runtime.request_focus(&replaced_handle).unwrap_err().code(),
        "StaleHandle"
    );

    let readded = ordered_page(
        &["first", "second", "third"],
        &[("first", "First"), ("second", "Second"), ("third", "Third")],
    );
    view.update(readded, 4, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("re-add");
    let fresh_handle = view.focus_handle(&second).expect("fresh handle");
    assert_ne!(fresh_handle, replaced_handle);
    assert_eq!(
        runtime.request_focus(&replaced_handle).unwrap_err().code(),
        "StaleHandle"
    );

    let other = HeadlessRuntime::new().expect("other runtime");
    assert_eq!(
        other.request_focus(&fresh_handle).unwrap_err().code(),
        "WrongRuntime"
    );
    assert_eq!(
        view.focus_handle(&FocusTarget::item(NodeId::new("missing"), ItemId::new("x")))
            .unwrap_err()
            .code(),
        "InvalidArgument"
    );
    runtime.shutdown();
    other.shutdown();
}

#[test]
fn modal_scope_rejects_background_focus_and_keeps_failed_updates_atomic() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window = open_window(&runtime);
    let background = FocusTarget::node(NodeId::new("go"));
    let view = window
        .set_page_root(
            button_page("Background"),
            0,
            FocusIntent::MoveTo {
                target: background.clone(),
            },
        )
        .expect("page root");
    let view_id = view.id();
    let event = UserEvent {
        view_id,
        control_id: ControlId::new("go"),
        action_id: ActionId::new("go"),
        revision: 0,
        kind: UserEventKind::Activated,
    };
    runtime.inject(event.clone()).expect("inject");
    let before = view.snapshot().unwrap();

    let with_dialog = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["go", "dialog"]),
            button_node("go", "Background", Availability::Enabled),
            PageNode::Existing(ViewNode::Control(ControlModel::ConfirmationDialog(
                ConfirmationDialog {
                    control_id: ControlId::new("dialog"),
                    title: "Delete".to_string(),
                    body: "Permanently?".to_string(),
                    confirm_action: ActionSpec {
                        id: ActionId::new("dialog.confirm"),
                        label: "Delete".to_string(),
                        primary: true,
                        availability: Availability::Enabled,
                    },
                    cancel_action: ActionSpec {
                        id: ActionId::new("dialog.cancel"),
                        label: "Cancel".to_string(),
                        primary: false,
                        availability: Availability::Enabled,
                    },
                    confirm_enabled: true,
                    direction: Direction::Ltr,
                },
            ))),
        ],
    );
    assert_eq!(
        view.update(
            with_dialog.clone(),
            1,
            FocusIntent::MoveTo {
                target: background.clone(),
            }
        )
        .unwrap_err()
        .code(),
        "InvalidArgument"
    );
    let after = view.snapshot().unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.model, before.model);
    assert_eq!(after.focus, before.focus);
    assert_eq!(after.pending_events, vec![PageEvent::User(event.clone())]);

    view.update(
        with_dialog,
        1,
        FocusIntent::Preserve {
            fallbacks: vec![background.clone()],
        },
    )
    .expect("reuse rejected revision");
    let dialog_focus = view.focus_target().unwrap().unwrap();
    assert!(dialog_focus.node_id.as_str() == "dialog");
    assert!(dialog_focus.item_id.is_some());
    assert_eq!(
        view.request_focus(&background).unwrap_err().code(),
        "InvalidArgument"
    );
    assert_eq!(view.snapshot().unwrap().revision, 1);
    assert_eq!(
        view.events().try_next().unwrap(),
        Some(PageEvent::User(event))
    );
    assert!(view.events().try_next().unwrap().is_none());
    runtime.shutdown();
}

#[test]
fn headings_are_focusable_headings_without_being_tab_stops() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window = open_window(&runtime);
    let page = PageModel::new(
        NodeId::new("root"),
        vec![
            container(
                "root",
                LayoutAxis::Vertical,
                8,
                0,
                &["title", "sample", "go"],
            ),
            PageNode::Heading(Heading {
                id: NodeId::new("title"),
                role: HeadingRole::Page,
                text: "Section".to_string(),
            }),
            PageNode::Card(Card {
                id: NodeId::new("sample"),
                role: CardRole::Sample,
                children: vec![NodeId::new("badge")],
                preview: None,
            }),
            PageNode::Text(Text {
                id: NodeId::new("badge"),
                role: TextRole::Badge,
                tone: TextTone::Info,
                text: "Preview".to_string(),
            }),
            button_node("go", "Go", Availability::Enabled),
        ],
    );
    let view = window
        .set_page_root(page, 0, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("page root");
    assert_eq!(
        view.focus_target().unwrap(),
        Some(FocusTarget::node(NodeId::new("go"))),
        "sample card text is not a tab stop"
    );
    view.request_focus(&FocusTarget::node(NodeId::new("title")))
        .expect("heading focus");
    view.focus_next().expect("next tab stop");
    assert_eq!(
        view.focus_target().unwrap(),
        Some(FocusTarget::node(NodeId::new("go")))
    );

    let accessible = view.accessible_state();
    assert_eq!(
        accessible[0].role,
        luwe_sdk::AccessibleRole::Other("heading".into())
    );
    assert_eq!(accessible[0].name, "Section");
    assert!(accessible.iter().any(|node| {
        node.role == luwe_sdk::AccessibleRole::Other("badge".into()) && node.name == "Preview"
    }));

    let invalid_heading = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["title"]),
            PageNode::Heading(Heading {
                id: NodeId::new("title"),
                role: HeadingRole::Group,
                text: String::new(),
            }),
        ],
    );
    assert_eq!(
        view.update(
            invalid_heading,
            1,
            FocusIntent::Preserve { fallbacks: vec![] }
        )
        .unwrap_err()
        .code(),
        "InvalidArgument"
    );
    let invalid_sample = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["sample"]),
            PageNode::Card(Card {
                id: NodeId::new("sample"),
                role: CardRole::Sample,
                children: vec![NodeId::new("go")],
                preview: None,
            }),
            button_node("go", "Go", Availability::Enabled),
        ],
    );
    assert_eq!(
        view.update(
            invalid_sample,
            1,
            FocusIntent::Preserve { fallbacks: vec![] }
        )
        .unwrap_err()
        .code(),
        "InvalidArgument"
    );
    runtime.shutdown();
}

#[test]
fn layout_measurement_uses_committed_text_metrics_without_attaching() {
    let runtime = HeadlessRuntime::with_layout().expect("layout runtime");
    let window = open_window(&runtime);
    let page = fixture_widths_page();
    runtime
        .inject_text_metrics(&window, fixture_text_metrics(16))
        .expect("old text metrics");
    assert_eq!(runtime.measure_page(&window, &page).unwrap(), 720);
    let view = window
        .set_page_root(page.clone(), 0, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("page root");
    let before = view.snapshot().unwrap();
    assert!(before.focus.is_none());
    assert!(before.pending_events.is_empty());
    assert_eq!(runtime.measure_page(&window, &page).unwrap(), 720);
    assert_eq!(view.snapshot().unwrap(), before);
    assert!(view.events().try_next().unwrap().is_none());
    runtime
        .inject_text_metrics(&window, fixture_text_metrics(33))
        .expect("text metrics");
    assert_eq!(runtime.measure_page(&window, &page).unwrap(), 1100);

    let default_runtime = HeadlessRuntime::new().expect("default runtime");
    let default_window = open_window(&default_runtime);
    assert_eq!(
        default_runtime
            .measure_page(&default_window, &page)
            .unwrap_err()
            .code(),
        "UnsupportedCapability"
    );
    runtime.shutdown();
    default_runtime.shutdown();
}

#[test]
fn layout_measurement_uses_committed_font_family_fallback_and_glyph_widths() {
    let runtime = HeadlessRuntime::with_layout().expect("layout runtime");
    let window = open_window(&runtime);
    let page_with_text = |text: &str| {
        PageModel::new(
            NodeId::new("root"),
            vec![
                container("root", LayoutAxis::Vertical, 0, 0, &["heading"]),
                PageNode::Heading(Heading {
                    id: NodeId::new("heading"),
                    role: HeadingRole::Group,
                    text: text.to_string(),
                }),
            ],
        )
    };
    let wide = page_with_text("WWWW");
    let narrow = page_with_text("iiii");
    let measure = |font_family: &str, fallback_family: &str, page: &PageModel| {
        runtime
            .inject_text_metrics(
                &window,
                luwe_sdk::TextMetrics {
                    font_family: font_family.to_string(),
                    fallback_family: fallback_family.to_string(),
                    font_size: 20,
                    scale_percent: 100,
                },
            )
            .expect("text metrics");
        runtime.measure_page(&window, page).expect("measure page")
    };

    assert_eq!(measure("Adwaita Sans", "sans-serif", &wide), 81);
    assert_eq!(measure("Adwaita Sans", "sans-serif", &narrow), 20);
    assert_eq!(measure("Adwaita Mono", "sans-serif", &wide), 48);
    assert_eq!(measure("Adwaita Mono", "sans-serif", &narrow), 48);
    assert_eq!(measure("LUWE Missing Family", "Adwaita Sans", &wide), 81);
    assert_eq!(measure("LUWE Missing Family", "Adwaita Mono", &wide), 48);
    runtime.shutdown();
}

#[test]
fn live_field_emits_only_real_candidate_changes_and_respects_reset_and_failure_rules() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window = open_window(&runtime);
    let page = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["q", "legacy"]),
            live_field_node("q", None, Availability::Enabled, None),
            legacy_field_node("legacy", "manual"),
        ],
    );
    let view = window
        .set_page_root(page, 0, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("page root");
    let q = NodeId::new("q");
    let events = view.events();
    let action = ActionId::new("q.search");
    let edited = |revision: i64, text: &str| PageEvent::FieldEdited {
        node_id: q.clone(),
        action_id: action.clone(),
        revision,
        text: text.to_string(),
    };

    view.input_live_field(q.clone(), LiveFieldInput::Insert("a".to_string()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(0, "a")));
    view.input_live_field(q.clone(), LiveFieldInput::Paste("b".to_string()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(0, "ab")));
    view.input_live_field(q.clone(), LiveFieldInput::DeleteBackward)
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(0, "a")));
    view.input_live_field(q.clone(), LiveFieldInput::ImePreedit("月".to_string()))
        .unwrap();
    assert!(events.try_next().unwrap().is_none());
    view.input_live_field(q.clone(), LiveFieldInput::ImeCancel)
        .unwrap();
    assert!(events.try_next().unwrap().is_none());
    view.input_live_field(q.clone(), LiveFieldInput::ImeCommit("月".to_string()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(0, "a月")));

    let reordered = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["legacy", "q"]),
            live_field_node("q", None, Availability::Enabled, None),
            legacy_field_node("legacy", "manual"),
        ],
    );
    view.update(reordered, 1, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("pure reorder keeps candidate");
    assert!(events.try_next().unwrap().is_none());
    view.input_live_field(q.clone(), LiveFieldInput::Insert("!".to_string()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(1, "a月!")));

    let reset = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["q", "legacy"]),
            live_field_node("q", None, Availability::Enabled, Some(2)),
            legacy_field_node("legacy", "manual"),
        ],
    );
    view.update(reset, 2, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("reset candidate");
    assert!(
        events.try_next().unwrap().is_none(),
        "reset never emits an edit"
    );
    view.input_live_field(q.clone(), LiveFieldInput::Insert("x".to_string()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(2, "x")));

    let host_change = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["q", "legacy"]),
            live_field_node("q", Some("host"), Availability::Enabled, Some(3)),
            legacy_field_node("legacy", "manual"),
        ],
    );
    view.update(host_change, 3, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("host change replaces candidate");
    assert!(events.try_next().unwrap().is_none());
    view.input_live_field(q.clone(), LiveFieldInput::Insert("y".to_string()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(3, "hosty")));

    let pending_before = view.snapshot().unwrap();
    let lower_reset = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["q", "legacy"]),
            live_field_node("q", Some("b"), Availability::Enabled, Some(2)),
            legacy_field_node("legacy", "manual"),
        ],
    );
    assert_eq!(
        view.update(
            lower_reset,
            4,
            FocusIntent::MoveTo {
                target: FocusTarget::node(NodeId::new("legacy")),
            }
        )
        .unwrap_err()
        .code(),
        "InvalidArgument"
    );
    assert_eq!(view.snapshot().unwrap(), pending_before);
    let accepted = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["q", "legacy"]),
            live_field_node("q", Some("b"), Availability::Enabled, Some(4)),
            legacy_field_node("legacy", "manual"),
        ],
    );
    view.update(accepted, 4, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("revision reusable after rejection");
    assert!(events.try_next().unwrap().is_none());
    view.input_live_field(q.clone(), LiveFieldInput::Insert("c".to_string()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(4, "bc")));

    let legacy = UserEvent {
        view_id: view.id(),
        control_id: ControlId::new("legacy"),
        action_id: ActionId::new("legacy.edit"),
        revision: 4,
        kind: UserEventKind::FieldEditRequested {
            value: "submitted".to_string(),
        },
    };
    runtime.inject(legacy.clone()).expect("inject legacy field");
    assert_eq!(events.try_next().unwrap(), Some(PageEvent::User(legacy)));
    assert_eq!(
        view.input_live_field(
            NodeId::new("legacy"),
            LiveFieldInput::Insert("z".to_string())
        )
        .unwrap_err()
        .code(),
        "InvalidArgument"
    );
    assert!(
        events.try_next().unwrap().is_none(),
        "old Field emits no live edit"
    );
    runtime.shutdown();
}

#[test]
fn live_field_replace_emits_one_complete_candidate_event() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window = open_window(&runtime);
    let page = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["q"]),
            live_field_node("q", None, Availability::Enabled, None),
        ],
    );
    let view = window
        .set_page_root(page, 0, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("page root");
    let q = NodeId::new("q");
    let events = view.events();
    let action = ActionId::new("q.search");
    let edited = |revision: i64, text: &str| PageEvent::FieldEdited {
        node_id: q.clone(),
        action_id: action.clone(),
        revision,
        text: text.to_string(),
    };

    view.input_live_field(q.clone(), LiveFieldInput::Replace("aXb".to_string()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(0, "aXb")));
    assert!(events.try_next().unwrap().is_none());

    view.input_live_field(q.clone(), LiveFieldInput::Replace("aXb".to_string()))
        .unwrap();
    assert!(events.try_next().unwrap().is_none());

    view.input_live_field(q.clone(), LiveFieldInput::Replace(String::new()))
        .unwrap();
    assert_eq!(events.try_next().unwrap(), Some(edited(0, "")));
    runtime.shutdown();
}

#[test]
fn live_field_binding_removal_disable_and_readd_starts_fresh() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window = open_window(&runtime);
    let q = NodeId::new("q");
    let make = |keep: bool, availability: Availability, value: Option<&str>| {
        let mut nodes = vec![container(
            "root",
            LayoutAxis::Vertical,
            8,
            0,
            if keep { &["q"][..] } else { &[][..] },
        )];
        if keep {
            nodes.push(live_field_node("q", value, availability, Some(2)));
        }
        PageModel::new(NodeId::new("root"), nodes)
    };
    let view = window
        .set_page_root(
            make(true, Availability::Enabled, None),
            0,
            FocusIntent::Preserve { fallbacks: vec![] },
        )
        .expect("page root");
    let events = view.events();
    view.input_live_field(q.clone(), LiveFieldInput::Insert("a".to_string()))
        .unwrap();
    assert_eq!(
        events.try_next().unwrap(),
        Some(PageEvent::FieldEdited {
            node_id: q.clone(),
            action_id: ActionId::new("q.search"),
            revision: 0,
            text: "a".to_string(),
        })
    );

    view.update(
        make(false, Availability::Enabled, None),
        1,
        FocusIntent::Preserve { fallbacks: vec![] },
    )
    .expect("remove field");
    let restored = |value: &str| {
        PageModel::new(
            NodeId::new("root"),
            vec![
                container("root", LayoutAxis::Vertical, 8, 0, &["q"]),
                PageNode::LiveField(LiveField {
                    field: Field {
                        control_id: ControlId::new("q"),
                        action_id: ActionId::new("q.search"),
                        name: "Query".to_string(),
                        unit: None,
                        scope: None,
                        value: Some(value.to_string()),
                        availability: Availability::Enabled,
                        helper_text: None,
                        direction: Direction::Ltr,
                    },
                    reset_revision: None,
                }),
            ],
        )
    };
    view.update(
        restored("b"),
        2,
        FocusIntent::Preserve { fallbacks: vec![] },
    )
    .expect("readd is fresh binding");
    assert!(events.try_next().unwrap().is_none());
    view.input_live_field(q.clone(), LiveFieldInput::Insert("!".to_string()))
        .unwrap();
    assert_eq!(
        events.try_next().unwrap(),
        Some(PageEvent::FieldEdited {
            node_id: q.clone(),
            action_id: ActionId::new("q.search"),
            revision: 2,
            text: "b!".to_string(),
        })
    );

    view.update(
        make(
            true,
            Availability::Disabled {
                reason: "Busy".to_string(),
            },
            Some("b"),
        ),
        3,
        FocusIntent::Preserve { fallbacks: vec![] },
    )
    .expect("disable field");
    assert_eq!(
        view.input_live_field(q.clone(), LiveFieldInput::Insert("z".to_string()))
            .unwrap_err()
            .code(),
        "InvalidArgument"
    );
    assert!(events.try_next().unwrap().is_none());
    runtime.shutdown();
}

#[test]
fn live_field_rejected_combined_removal_and_focus_preserves_comparison() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window = open_window(&runtime);
    let q = NodeId::new("q");
    let with_field = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["q"]),
            live_field_node("q", None, Availability::Enabled, Some(2)),
        ],
    );
    let view = window
        .set_page_root(with_field, 0, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("page root");
    let events = view.events();
    view.input_live_field(q.clone(), LiveFieldInput::Insert("a".to_string()))
        .unwrap();
    assert_eq!(
        events.try_next().unwrap(),
        Some(PageEvent::FieldEdited {
            node_id: q.clone(),
            action_id: ActionId::new("q.search"),
            revision: 0,
            text: "a".to_string(),
        })
    );
    let removed = PageModel::new(
        NodeId::new("root"),
        vec![container("root", LayoutAxis::Vertical, 8, 0, &[])],
    );
    assert_eq!(
        view.update(
            removed,
            1,
            FocusIntent::MoveTo {
                target: FocusTarget::node(q.clone()),
            }
        )
        .unwrap_err()
        .code(),
        "InvalidArgument"
    );
    let lowered = PageModel::new(
        NodeId::new("root"),
        vec![
            container("root", LayoutAxis::Vertical, 8, 0, &["q"]),
            live_field_node("q", Some("b"), Availability::Enabled, Some(0)),
        ],
    );
    assert_eq!(
        view.update(lowered, 1, FocusIntent::Preserve { fallbacks: vec![] })
            .unwrap_err()
            .code(),
        "InvalidArgument"
    );
    assert!(events.try_next().unwrap().is_none());
    view.input_live_field(q, LiveFieldInput::Insert("!".to_string()))
        .unwrap();
    assert_eq!(
        events.try_next().unwrap(),
        Some(PageEvent::FieldEdited {
            node_id: NodeId::new("q"),
            action_id: ActionId::new("q.search"),
            revision: 0,
            text: "a!".to_string(),
        })
    );
    runtime.shutdown();
}

#[test]
fn window_presentation_replacement_is_atomic_and_tracks_surface_inheritance() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let light = page_fixture(
        ThemeVariant::Light,
        ContrastMode::Standard,
        PresentationValue::Available(true),
    );
    let mut unknown_blur = light.clone();
    unknown_blur.blur_support = PresentationValue::Unknown("unknown".to_string());
    runtime
        .inject_presentation(
            PresentationScope::Surface(surface.id()),
            unknown_blur.clone(),
        )
        .expect("surface base");
    let a = runtime
        .open_window(WindowSpec::new("A", surface.id()))
        .unwrap();
    let b = runtime
        .open_window(WindowSpec::new("B", surface.id()))
        .unwrap();
    let a_events = runtime
        .presentation_events(PresentationScope::Window(a.id()))
        .unwrap();
    let b_events = runtime
        .presentation_events(PresentationScope::Window(b.id()))
        .unwrap();
    let surface_events = runtime
        .presentation_events(PresentationScope::Surface(surface.id()))
        .unwrap();
    let a0 = runtime
        .presentation(PresentationScope::Window(a.id()))
        .unwrap();
    let b0 = runtime
        .presentation(PresentationScope::Window(b.id()))
        .unwrap();
    let surface_before = runtime
        .presentation(PresentationScope::Surface(surface.id()))
        .unwrap();

    let intent = PresentationIntent {
        theme_variant: Some(ThemeVariant::Dark),
        contrast_mode: Some(ContrastMode::High),
        blur_support: Some(true),
        ..PresentationIntent::default()
    };
    let updated = runtime
        .update_window_presentation(a.id(), intent.clone())
        .unwrap();
    assert_eq!(updated.revision, a0.revision + 1);
    assert_eq!(
        updated.value.theme_variant,
        PresentationValue::Available(ThemeVariant::Dark)
    );
    assert_eq!(
        updated.value.contrast_mode,
        PresentationValue::Available(ContrastMode::High)
    );
    assert_eq!(
        updated.value.blur_support,
        PresentationValue::Unknown("unknown".into())
    );
    let event = a_events.try_next().unwrap().unwrap();
    assert_eq!(event.presentation_revision, updated.revision);
    assert_eq!(event.value, updated.value);
    assert!(a_events.try_next().unwrap().is_none());
    assert!(b_events.try_next().unwrap().is_none());
    assert!(surface_events.try_next().unwrap().is_none());
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(b.id()))
            .unwrap(),
        b0
    );
    assert_eq!(
        runtime
            .presentation(PresentationScope::Surface(surface.id()))
            .unwrap(),
        surface_before
    );

    let same = runtime.update_window_presentation(a.id(), intent).unwrap();
    assert_eq!(same.revision, updated.revision);
    assert!(a_events.try_next().unwrap().is_none());
    let contrast_only = runtime
        .update_window_presentation(
            a.id(),
            PresentationIntent {
                contrast_mode: Some(ContrastMode::High),
                ..PresentationIntent::default()
            },
        )
        .unwrap();
    assert_eq!(contrast_only.revision, updated.revision + 1);
    assert_eq!(
        contrast_only.value.theme_variant,
        PresentationValue::Available(ThemeVariant::Light)
    );
    assert_eq!(
        contrast_only.value.contrast_mode,
        PresentationValue::Available(ContrastMode::High)
    );
    assert!(a_events.try_next().unwrap().is_some());

    let explicit_light = PresentationIntent {
        theme_variant: Some(ThemeVariant::Light),
        ..PresentationIntent::default()
    };
    let before_override = runtime
        .update_window_presentation(a.id(), explicit_light)
        .unwrap();
    assert_eq!(before_override.revision, contrast_only.revision + 1);
    let a_override_revision = before_override.revision;
    assert!(a_events.try_next().unwrap().is_some());
    let mut dark = unknown_blur.clone();
    dark.theme_variant = PresentationValue::Available(ThemeVariant::Dark);
    runtime
        .inject_presentation(PresentationScope::Surface(surface.id()), dark)
        .unwrap();
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(a.id()))
            .unwrap()
            .revision,
        a_override_revision
    );
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(a.id()))
            .unwrap()
            .value
            .theme_variant,
        PresentationValue::Available(ThemeVariant::Light)
    );
    assert!(a_events.try_next().unwrap().is_none());
    let b_after = b_events.try_next().unwrap().expect("B inherits dark");
    assert_eq!(
        b_after.value.theme_variant,
        PresentationValue::Available(ThemeVariant::Dark)
    );
    let b_now = runtime
        .presentation(PresentationScope::Window(b.id()))
        .unwrap();
    assert_eq!(
        b_now.value.theme_variant,
        PresentationValue::Available(ThemeVariant::Dark)
    );
    assert!(b_events.try_next().unwrap().is_none());

    let restored = runtime
        .update_window_presentation(a.id(), PresentationIntent::default())
        .unwrap();
    assert_eq!(restored.revision, a_override_revision + 1);
    assert_eq!(
        restored.value.theme_variant,
        PresentationValue::Available(ThemeVariant::Dark)
    );
    assert_eq!(
        restored.value.contrast_mode,
        PresentationValue::Available(ContrastMode::Standard)
    );
    assert!(a_events.try_next().unwrap().is_some());
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(b.id()))
            .unwrap()
            .revision,
        b_now.revision
    );
    runtime.shutdown();
}

#[test]
fn partial_window_intent_recomputes_against_surface_changes() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    runtime
        .inject_presentation(
            PresentationScope::Surface(surface.id()),
            page_fixture(
                ThemeVariant::Light,
                ContrastMode::Standard,
                PresentationValue::Available(true),
            ),
        )
        .expect("surface base");
    let window = runtime
        .open_window(WindowSpec::new("A", surface.id()))
        .expect("window");
    let events = runtime
        .presentation_events(PresentationScope::Window(window.id()))
        .expect("events");
    let before = runtime
        .presentation(PresentationScope::Window(window.id()))
        .expect("presentation");
    let updated = runtime
        .update_window_presentation(
            window.id(),
            PresentationIntent {
                theme_variant: Some(ThemeVariant::Dark),
                ..PresentationIntent::default()
            },
        )
        .expect("theme intent");
    assert_eq!(updated.revision, before.revision + 1);
    assert_eq!(
        updated.value.theme_variant,
        PresentationValue::Available(ThemeVariant::Dark)
    );
    assert_eq!(
        updated.value.contrast_mode,
        PresentationValue::Available(ContrastMode::Standard)
    );
    assert!(events.try_next().unwrap().is_some());

    runtime
        .inject_presentation(
            PresentationScope::Surface(surface.id()),
            page_fixture(
                ThemeVariant::Light,
                ContrastMode::High,
                PresentationValue::Available(true),
            ),
        )
        .expect("surface contrast change");
    let after = runtime
        .presentation(PresentationScope::Window(window.id()))
        .expect("presentation");
    assert_eq!(after.revision, updated.revision + 1);
    assert_eq!(
        after.value.theme_variant,
        PresentationValue::Available(ThemeVariant::Dark)
    );
    assert_eq!(
        after.value.contrast_mode,
        PresentationValue::Available(ContrastMode::High)
    );
    assert_eq!(events.try_next().unwrap().unwrap().value, after.value);
    runtime.shutdown();
}

#[test]
fn focus_handle_cannot_cross_page_views() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window_a = open_window(&runtime);
    let window_b = open_window(&runtime);
    let page_a = ordered_page(&["go", "back"], &[("go", "Go"), ("back", "Back")]);
    let view_a = window_a
        .set_page_root(page_a, 0, FocusIntent::Preserve { fallbacks: vec![] })
        .expect("page a");
    let view_b = window_b
        .set_page_root(
            button_page("B"),
            0,
            FocusIntent::Preserve { fallbacks: vec![] },
        )
        .expect("page b");
    let back = FocusTarget::node(NodeId::new("back"));
    view_a.request_focus(&back).expect("focus back");
    let handle_b = view_b
        .focus_handle(&FocusTarget::node(NodeId::new("go")))
        .expect("handle b");
    assert_eq!(
        view_a.request_focus_handle(&handle_b).unwrap_err().code(),
        "StaleHandle"
    );
    assert_eq!(view_a.focus_target().unwrap(), Some(back));
    assert_eq!(view_b.request_focus_handle(&handle_b), Ok(()));
    runtime.shutdown();
}

fn scrolled_page(count: usize) -> PageModel {
    let root = NodeId::new("root");
    let scroll = NodeId::new("scroll");
    let mut children = Vec::new();
    let mut nodes = vec![
        container("root", LayoutAxis::Vertical, 0, 0, &["scroll"]),
        PageNode::VerticalScroll(VerticalScroll {
            id: scroll,
            children: Vec::new(),
        }),
    ];
    for index in 0..count {
        let id = format!("row.{index}");
        children.push(NodeId::new(&id));
        nodes.push(button_node(
            &id,
            &format!("Row {index}"),
            Availability::Enabled,
        ));
    }
    nodes[1] = PageNode::VerticalScroll(VerticalScroll {
        id: NodeId::new("scroll"),
        children,
    });
    PageModel::new(root, nodes)
}

#[test]
fn scroll_reveals_focused_target_and_clamps_preserved_offset() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let window = open_window(&runtime);
    runtime
        .inject_window_size(&window, 400, 160)
        .expect("window size");
    let last = FocusTarget::node(NodeId::new("row.9"));
    let view = window
        .set_page_root(
            scrolled_page(10),
            0,
            FocusIntent::MoveTo {
                target: last.clone(),
            },
        )
        .expect("scrolled page");
    let first_offset = view
        .snapshot()
        .expect("snapshot")
        .scroll_offsets
        .get(&NodeId::new("scroll"))
        .copied()
        .expect("scroll offset");
    assert!(first_offset > 0);

    view.update(
        scrolled_page(10),
        1,
        FocusIntent::Preserve {
            fallbacks: vec![last],
        },
    )
    .expect("preserve scroll");
    assert_eq!(
        view.snapshot()
            .expect("snapshot")
            .scroll_offsets
            .get(&NodeId::new("scroll")),
        Some(&first_offset)
    );
    view.update(
        scrolled_page(3),
        2,
        FocusIntent::Preserve { fallbacks: vec![] },
    )
    .expect("clamp scroll");
    assert_eq!(
        view.snapshot()
            .expect("snapshot")
            .scroll_offsets
            .get(&NodeId::new("scroll")),
        Some(&0)
    );
    runtime.shutdown();
}

#[test]
fn window_metrics_start_at_zero_and_bump_once_per_effective_change() {
    let runtime = HeadlessRuntime::with_layout().expect("layout runtime");
    let surface = runtime.create_surface(SurfaceSpec::new("main")).unwrap();
    let a = runtime
        .open_window(WindowSpec::new("A", surface.id()))
        .unwrap();
    let b = runtime
        .open_window(WindowSpec::new("B", surface.id()))
        .unwrap();
    let (initial, a_stream) = runtime.observe_metrics(a.id()).unwrap();
    assert!(initial.is_none());
    assert!(runtime.window_metrics(a.id()).unwrap().is_none());

    runtime
        .inject_text_metrics(&a, fixture_text_metrics(16))
        .unwrap();
    assert!(runtime.window_metrics(a.id()).unwrap().is_none());
    assert!(a_stream.try_next().unwrap().is_none());
    runtime.inject_window_size(&a, 1000, 620).unwrap();
    let first = runtime.window_metrics(a.id()).unwrap().unwrap();
    assert_eq!((first.revision, first.width, first.height), (0, 1000, 620));
    let first_event = a_stream.try_next().unwrap().unwrap();
    assert_eq!(first_event.metrics, first);
    runtime.inject_window_size(&a, 1000, 620).unwrap();
    assert!(a_stream.try_next().unwrap().is_none());
    runtime.inject_window_size(&a, 999, 620).unwrap();
    let rev1 = runtime.window_metrics(a.id()).unwrap().unwrap();
    assert_eq!((rev1.revision, rev1.width, rev1.height), (1, 999, 620));
    assert_eq!(a_stream.try_next().unwrap().unwrap().metrics, rev1);
    runtime.inject_window_size(&a, 999, 621).unwrap();
    let rev2 = runtime.window_metrics(a.id()).unwrap().unwrap();
    assert_eq!((rev2.revision, rev2.width, rev2.height), (2, 999, 621));
    assert_eq!(a_stream.try_next().unwrap().unwrap().metrics, rev2);

    assert_eq!(
        runtime.inject_window_size(&a, 0, 620).unwrap_err().code(),
        "InvalidArgument"
    );
    assert!(a_stream.try_next().unwrap().is_none());
    assert_eq!(runtime.window_metrics(a.id()).unwrap().unwrap(), rev2);

    runtime.inject_window_size(&b, 500, 400).unwrap();
    assert_eq!(runtime.window_metrics(a.id()).unwrap().unwrap(), rev2);
    assert!(a_stream.try_next().unwrap().is_none());
    assert_eq!(
        (
            runtime.window_metrics(b.id()).unwrap().unwrap().width,
            runtime.window_metrics(b.id()).unwrap().unwrap().height
        ),
        (500, 400)
    );

    let page = fixture_widths_page();
    assert_eq!(runtime.measure_page(&a, &page).unwrap(), 720);
    runtime
        .inject_text_metrics(&a, fixture_text_metrics(33))
        .unwrap();
    let text_change = runtime.window_metrics(a.id()).unwrap().unwrap();
    assert_eq!(text_change.revision, rev2.revision + 1);
    assert_eq!((text_change.width, text_change.height), (999, 621));
    let event = a_stream.try_next().unwrap().unwrap();
    assert_eq!(event.metrics, text_change);
    assert_eq!(event.text_metrics.font_size, 33);
    assert_eq!(runtime.measure_page(&a, &page).unwrap(), 1100);
    runtime
        .inject_text_metrics(&a, fixture_text_metrics(33))
        .unwrap();
    assert!(a_stream.try_next().unwrap().is_none());

    let c = runtime
        .open_window(WindowSpec::new("C", surface.id()))
        .unwrap();
    runtime
        .inject_text_metrics(&c, fixture_text_metrics(33))
        .unwrap();
    assert!(runtime.window_metrics(c.id()).unwrap().is_none());
    runtime.inject_window_size(&c, 300, 200).unwrap();
    let c_first = runtime.window_metrics(c.id()).unwrap().unwrap();
    assert_eq!(
        (c_first.revision, c_first.width, c_first.height),
        (0, 300, 200)
    );

    a.close().unwrap();
    assert_eq!(a_stream.try_next().unwrap_err().code(), "WindowClosed");
    let (_, c_stream) = runtime.observe_metrics(c.id()).unwrap();
    runtime.shutdown();
    assert_eq!(c_stream.try_next().unwrap_err().code(), "Cancelled");
}
