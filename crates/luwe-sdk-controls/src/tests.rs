use crate::extended_model::*;
use crate::extended_view::ExtendedViewCore;
use crate::model::*;
use crate::view::UserEventKind;
use crate::view::{UserEvent, ViewCore, ViewExtras};
use crate::ErrorCode;
use std::sync::mpsc;

fn button(label: &str, availability: Availability) -> ControlModel {
    ControlModel::Button(Button {
        control_id: ControlId::new("save"),
        action_id: ActionId::new("save.action"),
        label: label.into(),
        availability,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction: Direction::Ltr,
    })
}

fn switch_model(checked: bool, status: BusinessStatus) -> Switch {
    Switch {
        control_id: ControlId::new("quiet"),
        action_id: ActionId::new("quiet.toggle"),
        label: "Quiet mode".into(),
        checked,
        availability: Availability::Enabled,
        status,
        helper_text: None,
        direction: Direction::Ltr,
    }
}

fn chinese_labels() -> SwitchStateLabels {
    SwitchStateLabels {
        on: "开".into(),
        off: "关".into(),
    }
}

fn english_labels() -> SwitchStateLabels {
    SwitchStateLabels {
        on: "On".into(),
        off: "Off".into(),
    }
}

#[test]
fn rejects_negative_initial_revision_without_a_view() {
    let (sender, _receiver) = mpsc::channel();
    let error = ViewCore::bind(
        button("A", Availability::Enabled),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        -1,
        sender,
        ViewExtras::None,
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
}

#[test]
fn rejects_equal_or_decreasing_revision_and_keeps_state() {
    let (sender, _receiver) = mpsc::channel();
    let mut core = ViewCore::bind(
        button("A", Availability::Enabled),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        sender,
        ViewExtras::None,
    )
    .unwrap();
    let error = core
        .update(
            button(
                "B",
                Availability::Disabled {
                    reason: "no".into(),
                },
            ),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            10,
            ViewExtras::None,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    let error = core
        .update(
            button(
                "C",
                Availability::Disabled {
                    reason: "no".into(),
                },
            ),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            9,
            ViewExtras::None,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    match core.model() {
        ControlModel::Button(ref model) => {
            assert_eq!(model.label, "A");
            assert_eq!(model.availability, Availability::Enabled);
        }
        _ => panic!("unexpected model"),
    }
    assert_eq!(core.revision(), 10);
}

#[test]
fn emits_one_event_with_bound_revision_and_ignores_disabled_actions() {
    let (sender, receiver) = mpsc::channel();
    let mut core = ViewCore::bind(
        button("A", Availability::Enabled),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        sender,
        ViewExtras::None,
    )
    .unwrap();
    let action = ActionId::new("save.action");
    core.emit(&action, crate::view::UserEventKind::Activated);
    core.update(
        button("B", Availability::Enabled),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        11,
        ViewExtras::None,
    )
    .unwrap();
    let event = receiver.try_recv().unwrap();
    assert_eq!(event.model_revision, 10);
    assert_eq!(event.action_id, action);
    core.emit(&action, crate::view::UserEventKind::Activated);
    let event = receiver.try_recv().unwrap();
    assert_eq!(event.model_revision, 11);
    assert!(receiver.try_recv().is_err());

    let (sender, receiver) = mpsc::channel();
    let core = ViewCore::bind(
        button(
            "A",
            Availability::Disabled {
                reason: "denied".into(),
            },
        ),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        1,
        sender,
        ViewExtras::None,
    )
    .unwrap();
    core.emit(&action, crate::view::UserEventKind::Activated);
    assert!(receiver.try_recv().is_err());

    let (sender, receiver) = mpsc::channel();
    let core = ViewCore::bind(
        button(
            "A",
            Availability::ReadOnly {
                reason: "read".into(),
            },
        ),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        1,
        sender,
        ViewExtras::None,
    )
    .unwrap();
    core.emit(&action, crate::view::UserEventKind::Activated);
    assert!(receiver.try_recv().is_err());
}

fn textarea_model(value: &str, max_bytes: u32, status: FieldStatus) -> ExtendedControlModel {
    ExtendedControlModel::Textarea(TextareaModel {
        control_id: ControlId::new("note"),
        action_id: ActionId::new("note.edit"),
        name: "Note".into(),
        direction: Direction::Ltr,
        availability: Availability::Enabled,
        helper_text: Some("Draft text".into()),
        status,
        value: value.into(),
        max_bytes,
        required: true,
    })
}

fn slider_model(
    actual: i32,
    candidate: i32,
    minimum: i32,
    maximum: i32,
    step: i32,
) -> ExtendedControlModel {
    ExtendedControlModel::Slider(SliderModel {
        control_id: ControlId::new("volume"),
        action_id: ActionId::new("volume.adjust"),
        name: "Volume".into(),
        direction: Direction::Ltr,
        availability: Availability::Enabled,
        helper_text: None,
        status: FieldStatus::Idle,
        actual,
        candidate,
        minimum,
        maximum,
        step,
        unit: "%".into(),
    })
}

fn collection_item(id: &str, availability: Availability) -> CollectionItem {
    CollectionItem {
        item_id: ItemId::new(id),
        name: format!("Item {id}"),
        details: None,
        availability,
    }
}

fn collection_model(
    items: Vec<CollectionItem>,
    selected: &[&str],
    mode: SelectionMode,
    view_mode: ViewMode,
    state: CollectionState,
) -> CollectionViewModel {
    CollectionViewModel {
        control_id: ControlId::new("files"),
        name: "Files".into(),
        direction: Direction::Ltr,
        selection_action_id: ActionId::new("files.select"),
        context_menu_action_id: Some(ActionId::new("files.menu")),
        items,
        selection_mode: mode,
        selected_item_ids: selected.iter().map(|id| ItemId::new(*id)).collect(),
        view_mode,
        sort_label: Some("Name ascending".into()),
        availability: Availability::Enabled,
        state,
    }
}

fn sample_items() -> Vec<CollectionItem> {
    vec![
        collection_item("a", Availability::Enabled),
        collection_item("b", Availability::Enabled),
        collection_item("c", Availability::Enabled),
    ]
}

fn drain_events(receiver: &mpsc::Receiver<crate::extended_model::ExtendedUserEvent>) {
    while receiver.try_recv().is_ok() {}
}

#[test]
fn extended_bind_rejects_negative_revision_and_incomplete_models() {
    let (sender, _receiver) = mpsc::channel();
    let error = ExtendedViewCore::bind(
        textarea_model("", 5, FieldStatus::Idle),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        -1,
        sender,
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);

    let invalid_models = vec![
        {
            let mut model = textarea_model("", 5, FieldStatus::Idle);
            if let ExtendedControlModel::Textarea(textarea) = &mut model {
                textarea.control_id = ControlId::new("");
            }
            model
        },
        {
            let mut model = textarea_model("", 5, FieldStatus::Idle);
            if let ExtendedControlModel::Textarea(textarea) = &mut model {
                textarea.name.clear();
            }
            model
        },
        textarea_model("", 0, FieldStatus::Idle),
        textarea_model("bad\rcarriage", 64, FieldStatus::Idle),
        textarea_model("over", 3, FieldStatus::Idle),
        textarea_model(
            "",
            5,
            FieldStatus::Invalid {
                reason: String::new(),
                correction: "fix".into(),
            },
        ),
        slider_model(40, 40, 0, 100, 0),
        slider_model(40, 40, 0, 98, 5),
        slider_model(101, 40, 0, 100, 5),
        slider_model(40, 42, 0, 100, 5),
        slider_model(40, 40, 100, 100, 5),
        ExtendedControlModel::CollectionView(collection_model(
            vec![
                collection_item("a", Availability::Enabled),
                collection_item("a", Availability::Enabled),
            ],
            &[],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        ExtendedControlModel::CollectionView(collection_model(
            vec![],
            &[],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        ExtendedControlModel::CollectionView(collection_model(
            sample_items(),
            &["a", "b"],
            SelectionMode::Single,
            ViewMode::List,
            CollectionState::Ready,
        )),
        ExtendedControlModel::CollectionView(collection_model(
            sample_items(),
            &["missing"],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        ExtendedControlModel::CollectionView(collection_model(
            vec![
                collection_item(
                    "a",
                    Availability::Disabled {
                        reason: "locked".into(),
                    },
                ),
                collection_item("b", Availability::Enabled),
            ],
            &["a"],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        ExtendedControlModel::CollectionView(collection_model(
            sample_items(),
            &["b", "a"],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        ExtendedControlModel::CollectionView(collection_model(
            sample_items(),
            &[],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Loading {
                text: "Loading".into(),
            },
        )),
    ];
    for model in invalid_models {
        let (sender, _receiver) = mpsc::channel();
        let error = ExtendedViewCore::bind(
            model,
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            1,
            sender,
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
    }
}

#[test]
fn extended_updates_reject_non_increasing_revisions_and_invalid_models_atomically() {
    let (sender, receiver) = mpsc::channel();
    let mut core = ExtendedViewCore::bind(
        textarea_model("a", 5, FieldStatus::Idle),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        sender,
    )
    .expect("valid model binds");
    let action = ActionId::new("note.edit");
    core.emit(
        &action,
        ExtendedUserEventKind::TextEditRequested { value: "a".into() },
    );

    let mut empty_id = textarea_model("a", 5, FieldStatus::Idle);
    if let ExtendedControlModel::Textarea(textarea) = &mut empty_id {
        textarea.control_id = ControlId::new("");
    }
    let invalid_updates = vec![
        (10, textarea_model("b", 5, FieldStatus::Idle)),
        (9, textarea_model("b", 5, FieldStatus::Idle)),
        (11, empty_id),
        (
            11,
            ExtendedControlModel::CollectionView(collection_model(
                vec![
                    collection_item("a", Availability::Enabled),
                    collection_item("a", Availability::Enabled),
                ],
                &[],
                SelectionMode::Multiple,
                ViewMode::List,
                CollectionState::Ready,
            )),
        ),
        (
            11,
            slider_model(40, 40, 0, 100, 5).with_out_of_range_candidate(),
        ),
        (
            11,
            ExtendedControlModel::CollectionView(collection_model(
                sample_items(),
                &["missing"],
                SelectionMode::Multiple,
                ViewMode::List,
                CollectionState::Ready,
            )),
        ),
    ];
    for (revision, model) in invalid_updates {
        let error = core
            .update(
                model,
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                revision,
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(core.revision(), 10);
        match core.model() {
            ExtendedControlModel::Textarea(textarea) => {
                assert_eq!(textarea.value, "a");
                assert_eq!(core.textarea_candidate(), "a");
            }
            _ => panic!("model changed after rejected update"),
        }
    }
    assert_eq!(receiver.try_recv().unwrap().model_revision, 10);
    assert!(receiver.try_recv().is_err());

    core.update(
        textarea_model("a\n", 5, FieldStatus::Idle),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        11,
    )
    .expect("valid revision 11 update");
    assert_eq!(core.revision(), 11);
    assert_eq!(core.textarea_candidate(), "a\n");
    core.emit(
        &action,
        ExtendedUserEventKind::TextEditRequested {
            value: "a\n".into(),
        },
    );
    let event = receiver.try_recv().unwrap();
    assert_eq!(event.model_revision, 11);
    assert_eq!(event.control_id, ControlId::new("note"));
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::TextEditRequested {
            value: "a\n".into()
        }
    );
}

trait OutOfRangeCandidate {
    fn with_out_of_range_candidate(self) -> Self;
}

impl OutOfRangeCandidate for ExtendedControlModel {
    fn with_out_of_range_candidate(mut self) -> Self {
        if let ExtendedControlModel::Slider(slider) = &mut self {
            slider.candidate = 200;
        }
        self
    }
}

fn legacy_model_exhaustive(model: &ControlModel) -> &'static str {
    match model {
        ControlModel::NavigationGroup(_) => "navigation",
        ControlModel::Button(_) => "button",
        ControlModel::SelectionList(_) => "selection",
        ControlModel::Switch(_) => "switch",
        ControlModel::Field(_) => "field",
        ControlModel::MessageBar(_) => "message",
        ControlModel::ConfirmationDialog(_) => "dialog",
    }
}

fn legacy_event_exhaustive(kind: &UserEventKind) -> &'static str {
    match kind {
        UserEventKind::Activated => "activated",
        UserEventKind::SelectionRequested { .. } => "selection",
        UserEventKind::SwitchRequested { .. } => "switch",
        UserEventKind::FieldEditRequested { .. } => "field",
    }
}

#[test]
fn existing_models_wrap_old_events_and_keep_legacy_enums_exhaustive() {
    let legacy = button("Save", Availability::Enabled);
    assert_eq!(legacy_model_exhaustive(&legacy), "button");
    assert_eq!(
        legacy_event_exhaustive(&UserEventKind::Activated),
        "activated"
    );

    let (sender, receiver) = mpsc::channel();
    let core = ExtendedViewCore::bind(
        ExtendedControlModel::Existing(legacy),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        5,
        sender,
    )
    .expect("existing model binds");
    core.emit_existing(&ActionId::new("save.action"), UserEventKind::Activated);
    let event = receiver.try_recv().unwrap();
    assert_eq!(event.model_revision, 5);
    assert_eq!(event.control_id, ControlId::new("save"));
    assert_eq!(event.action_id, ActionId::new("save.action"));
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::Existing(UserEventKind::Activated)
    );

    let field = Field {
        control_id: ControlId::new("field.control"),
        action_id: ActionId::new("field.edit"),
        name: "Name".into(),
        unit: None,
        scope: None,
        value: Some("draft".into()),
        availability: Availability::Enabled,
        helper_text: None,
        direction: Direction::Ltr,
    };
    let (sender, receiver) = mpsc::channel();
    let mut core = ExtendedViewCore::bind(
        ExtendedControlModel::FieldState(FieldStateModel {
            field: field.clone(),
            status: FieldStatus::Idle,
        }),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        1,
        sender,
    )
    .expect("field state binds");
    core.emit_existing(
        &ActionId::new("field.edit"),
        UserEventKind::FieldEditRequested {
            value: "changed".into(),
        },
    );
    let event = receiver.try_recv().unwrap();
    assert_eq!(event.model_revision, 1);
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::Existing(UserEventKind::FieldEditRequested {
            value: "changed".into()
        })
    );

    core.update(
        ExtendedControlModel::FieldState(FieldStateModel {
            field,
            status: FieldStatus::Checking {
                text: "Checking".into(),
            },
        }),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        2,
    )
    .expect("checking update");
    core.emit_existing(
        &ActionId::new("field.edit"),
        UserEventKind::FieldEditRequested {
            value: "locked".into(),
        },
    );
    assert!(receiver.try_recv().is_err());
    drain_events(&receiver);
}

#[test]
fn textarea_normalizes_line_endings_and_enforces_utf8_byte_limit() {
    assert_eq!(normalize_textarea_input("a\r\n月"), "a\n月");
    assert_eq!(normalize_textarea_input("a\rb"), "a\nb");
    assert_eq!(normalize_textarea_input("a\nb"), "a\nb");
    assert_eq!(textarea_rejection("a\n月", 5), None);
    assert_eq!(
        textarea_rejection("a\n月b", 5),
        Some(TextRejection::TooLong)
    );
    assert_eq!(
        textarea_rejection("a\0", 5),
        Some(TextRejection::NullCharacter)
    );
    assert_eq!("a".len(), 1);
    assert_eq!("a\n".len(), 2);
    assert_eq!("a\n月".len(), 5);

    let (sender, receiver) = mpsc::channel();
    let mut core = ExtendedViewCore::bind(
        textarea_model("", 5, FieldStatus::Idle),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        sender,
    )
    .expect("binds");
    let action = ActionId::new("note.edit");
    for value in ["a", "a\n", "a\n月"] {
        let normalized = normalize_textarea_input(value);
        assert!(textarea_rejection(&normalized, 5).is_none());
        core.set_textarea_candidate(normalized.clone());
        core.set_textarea_rejection(None);
        core.emit(
            &action,
            ExtendedUserEventKind::TextEditRequested { value: normalized },
        );
    }
    let mut values = Vec::new();
    while let Ok(event) = receiver.try_recv() {
        match event.kind {
            ExtendedUserEventKind::TextEditRequested { value } => values.push(value),
            other => panic!("unexpected event {other:?}"),
        }
    }
    assert_eq!(values, vec!["a", "a\n", "a\n月"]);
    assert_eq!(values.last().unwrap().len(), 5);

    // A rejected paste keeps the candidate and emits nothing.
    let rejected = normalize_textarea_input("a\n月\r\nb");
    assert_eq!(
        textarea_rejection(&rejected, 5),
        Some(TextRejection::TooLong)
    );
    core.set_textarea_rejection(Some(TextRejection::TooLong));
    assert_eq!(core.textarea_candidate(), "a\n月");
    assert!(receiver.try_recv().is_err());
    assert!(core.textarea_rejection().is_some());

    // The next valid change clears the local rejection.
    core.set_textarea_candidate("a".into());
    core.set_textarea_rejection(None);
    assert!(core.textarea_rejection().is_none());
    assert_eq!(core.textarea_candidate(), "a");
}

#[test]
fn slider_step_pointer_and_validation_rules() {
    assert_eq!(slider_step_value(0, 100, 5, 40, SliderAdjust::Increase), 45);
    assert_eq!(slider_step_value(0, 100, 5, 40, SliderAdjust::Decrease), 35);
    assert_eq!(slider_step_value(0, 100, 5, 0, SliderAdjust::Decrease), 0);
    assert_eq!(
        slider_step_value(0, 100, 5, 100, SliderAdjust::Increase),
        100
    );
    assert_eq!(slider_step_value(0, 100, 5, 40, SliderAdjust::Maximum), 100);
    assert_eq!(slider_step_value(0, 100, 5, 40, SliderAdjust::Minimum), 0);
    assert_eq!(
        slider_step_value(
            -2_000_000_000,
            2_000_000_000,
            5,
            2_000_000_000,
            SliderAdjust::Increase
        ),
        2_000_000_000
    );
    assert_eq!(
        slider_step_value(
            -2_000_000_000,
            2_000_000_000,
            5,
            2_000_000_000,
            SliderAdjust::Decrease
        ),
        1_999_999_995
    );

    assert_eq!(slider_pointer_value(0, 100, 5, 0.425, false), 45);
    assert_eq!(slider_pointer_value(0, 100, 5, 0.424, false), 40);
    assert_eq!(slider_pointer_value(0, 100, 5, -0.5, false), 0);
    assert_eq!(slider_pointer_value(0, 100, 5, 1.5, false), 100);
    assert_eq!(slider_pointer_value(0, 100, 5, 0.425, true), 60);
    assert_eq!(slider_pointer_value(0, 100, 5, 0.0, true), 100);
    assert_eq!(slider_pointer_value(0, 100, 5, 1.0, true), 0);

    let valid = slider_model(42, 40, 0, 100, 5);
    assert!(valid.validate().is_ok());
    assert!(slider_model(40, 40, 0, 100, 0).validate().is_err());
    assert!(slider_model(40, 40, 0, 98, 5).validate().is_err());
    assert!(slider_model(40, 40, 0, 100, 5)
        .with_out_of_range_candidate()
        .validate()
        .is_err());
    assert!(
        slider_model(-2_000_000_000, 0, -2_000_000_000, 2_000_000_000, 5)
            .validate()
            .is_ok()
    );
}

#[test]
fn collection_selection_focus_navigation_and_menu_rules() {
    let items = vec![
        collection_item("a", Availability::Enabled),
        collection_item(
            "b",
            Availability::Disabled {
                reason: "locked".into(),
            },
        ),
        collection_item("c", Availability::Enabled),
    ];
    let model = collection_model(
        items,
        &[],
        SelectionMode::Multiple,
        ViewMode::List,
        CollectionState::Ready,
    );
    let a = ItemId::new("a");
    let b = ItemId::new("b");
    let c = ItemId::new("c");

    assert_eq!(
        collection_selection_proposal(&model, &a, true),
        vec![a.clone()]
    );
    assert_eq!(
        collection_selection_proposal(&model, &b, true),
        Vec::<ItemId>::new()
    );
    let model_ac = collection_model(
        sample_items(),
        &["a", "c"],
        SelectionMode::Multiple,
        ViewMode::List,
        CollectionState::Ready,
    );
    assert_eq!(
        collection_selection_proposal(&model_ac, &b, true),
        vec![a.clone(), b.clone(), c.clone()]
    );
    assert_eq!(
        collection_selection_proposal(&model_ac, &a, true),
        vec![c.clone()]
    );
    let model_single = collection_model(
        sample_items(),
        &["a"],
        SelectionMode::Single,
        ViewMode::List,
        CollectionState::Ready,
    );
    assert_eq!(
        collection_selection_proposal(&model_single, &c, false),
        vec![c.clone()]
    );
    assert_eq!(
        collection_selection_proposal(&model_single, &a, true),
        vec![a.clone()]
    );

    assert_eq!(collection_initial_focus(&model), Some(0));
    let selected_c = collection_model(
        sample_items(),
        &["c"],
        SelectionMode::Multiple,
        ViewMode::List,
        CollectionState::Ready,
    );
    assert_eq!(collection_initial_focus(&selected_c), Some(2));
    let empty = collection_model(
        vec![],
        &[],
        SelectionMode::Multiple,
        ViewMode::List,
        CollectionState::Empty {
            text: "No files".into(),
        },
    );
    assert_eq!(collection_initial_focus(&empty), None);

    assert_eq!(
        collection_list_target(&model, 0, NavigationDirection::Down),
        Some(2)
    );
    assert_eq!(
        collection_list_target(&model, 2, NavigationDirection::Up),
        Some(0)
    );
    assert_eq!(
        collection_list_target(&model, 0, NavigationDirection::Up),
        None
    );
    assert_eq!(
        collection_list_target(&model, 2, NavigationDirection::Down),
        None
    );

    let grid = collection_model(
        sample_items(),
        &[],
        SelectionMode::Multiple,
        ViewMode::Grid,
        CollectionState::Ready,
    );
    let positions = vec![(0.0, 0.0), (100.0, 0.0), (0.0, 100.0)];
    assert_eq!(
        collection_grid_target(&grid, &positions, 0, NavigationDirection::Right),
        Some(1)
    );
    assert_eq!(
        collection_grid_target(&grid, &positions, 0, NavigationDirection::Down),
        Some(2)
    );
    assert_eq!(
        collection_grid_target(&grid, &positions, 1, NavigationDirection::Down),
        Some(2)
    );
    assert_eq!(
        collection_grid_target(&grid, &positions, 2, NavigationDirection::Up),
        Some(0)
    );
    assert_eq!(
        collection_grid_target(&grid, &positions, 0, NavigationDirection::Left),
        None
    );

    let selected_ab = collection_model(
        sample_items(),
        &["a", "b"],
        SelectionMode::Multiple,
        ViewMode::List,
        CollectionState::Ready,
    );
    assert_eq!(
        collection_menu_request(&selected_ab, Some(&a)),
        Some((
            MenuOrigin::Item(a.clone()),
            MenuTarget::Items(vec![a.clone(), b.clone()])
        ))
    );
    assert_eq!(
        collection_menu_request(&selected_ab, Some(&c)),
        Some((
            MenuOrigin::Item(c.clone()),
            MenuTarget::Items(vec![c.clone()])
        ))
    );
    assert_eq!(
        collection_menu_request(&selected_ab, None),
        Some((MenuOrigin::Collection, MenuTarget::Collection))
    );
    assert_eq!(
        collection_menu_request(&empty, None),
        Some((MenuOrigin::Collection, MenuTarget::Collection))
    );
    let loading = collection_model(
        vec![],
        &[],
        SelectionMode::Multiple,
        ViewMode::List,
        CollectionState::Loading {
            text: "Loading".into(),
        },
    );
    assert_eq!(collection_menu_request(&loading, None), None);
    let failed = collection_model(
        vec![],
        &[],
        SelectionMode::Multiple,
        ViewMode::List,
        CollectionState::Failed {
            reason: "Failed".into(),
        },
    );
    assert_eq!(collection_menu_request(&failed, None), None);
    let mut no_menu = selected_ab.clone();
    no_menu.context_menu_action_id = None;
    assert_eq!(collection_menu_request(&no_menu, None), None);
    let mut disabled = selected_ab.clone();
    disabled.availability = Availability::Disabled {
        reason: "unavailable".into(),
    };
    assert_eq!(collection_menu_request(&disabled, None), None);
}

#[test]
fn collection_grid_navigation_skips_fully_disabled_rows() {
    let items = vec![
        collection_item("a", Availability::Enabled),
        collection_item("b", Availability::Enabled),
        collection_item(
            "c",
            Availability::Disabled {
                reason: "locked".into(),
            },
        ),
        collection_item(
            "d",
            Availability::Disabled {
                reason: "locked".into(),
            },
        ),
        collection_item("e", Availability::Enabled),
        collection_item("f", Availability::Enabled),
    ];
    let model = collection_model(
        items,
        &[],
        SelectionMode::Multiple,
        ViewMode::Grid,
        CollectionState::Ready,
    );
    let positions = vec![
        (0.0, 0.0),
        (100.0, 0.0),
        (0.0, 100.0),
        (100.0, 100.0),
        (0.0, 200.0),
        (100.0, 200.0),
    ];

    assert_eq!(
        collection_grid_target(&model, &positions, 0, NavigationDirection::Down),
        Some(4)
    );
    assert_eq!(
        collection_grid_target(&model, &positions, 1, NavigationDirection::Down),
        Some(5)
    );
    assert_eq!(
        collection_grid_target(&model, &positions, 4, NavigationDirection::Up),
        Some(0)
    );
    assert_eq!(
        collection_grid_target(&model, &positions, 5, NavigationDirection::Up),
        Some(1)
    );

    let same_column_disabled = collection_model(
        vec![
            collection_item("a", Availability::Enabled),
            collection_item(
                "b",
                Availability::Disabled {
                    reason: "locked".into(),
                },
            ),
            collection_item("c", Availability::Enabled),
        ],
        &[],
        SelectionMode::Multiple,
        ViewMode::Grid,
        CollectionState::Ready,
    );
    let positions = vec![(0.0, 0.0), (0.0, 100.0), (100.0, 100.0)];
    assert_eq!(
        collection_grid_target(
            &same_column_disabled,
            &positions,
            0,
            NavigationDirection::Down
        ),
        Some(2)
    );

    let trailing_disabled = collection_model(
        vec![
            collection_item("a", Availability::Enabled),
            collection_item(
                "b",
                Availability::Disabled {
                    reason: "locked".into(),
                },
            ),
        ],
        &[],
        SelectionMode::Multiple,
        ViewMode::Grid,
        CollectionState::Ready,
    );
    let positions = vec![(0.0, 0.0), (0.0, 100.0)];
    assert_eq!(
        collection_grid_target(&trailing_disabled, &positions, 0, NavigationDirection::Down),
        None
    );
}

#[test]
fn switch_state_label_uses_host_pair_or_defaults_to_english() {
    use crate::view::switch_state_label;

    let chinese = chinese_labels();
    let english = english_labels();
    assert_eq!(switch_state_label(false, Some(&chinese)), "关");
    assert_eq!(switch_state_label(true, Some(&chinese)), "开");
    assert_eq!(switch_state_label(false, Some(&english)), "Off");
    assert_eq!(switch_state_label(true, Some(&english)), "On");
    assert_eq!(switch_state_label(false, None), "Off");
    assert_eq!(switch_state_label(true, None), "On");
}

#[test]
fn switch_bind_and_update_validate_label_pairs_atomically() {
    let (sender, receiver) = mpsc::channel();
    let invalid_pairs = [
        SwitchStateLabels {
            on: " \t".into(),
            off: "关".into(),
        },
        SwitchStateLabels {
            on: "secret\0on".into(),
            off: "关".into(),
        },
        SwitchStateLabels {
            on: "开".into(),
            off: "\n".into(),
        },
        SwitchStateLabels {
            on: "开".into(),
            off: "hide\0off".into(),
        },
    ];
    for labels in &invalid_pairs {
        let error = ViewCore::bind(
            ControlModel::Switch(switch_model(false, BusinessStatus::Idle)),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            0,
            sender.clone(),
            ViewExtras::SwitchLabels(Some(labels.clone())),
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert!(!error.diagnostic.contains("secret"));
        assert!(!error.diagnostic.contains("hide"));
    }

    let mut core = ViewCore::bind(
        ControlModel::Switch(switch_model(false, BusinessStatus::Idle)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        sender,
        ViewExtras::SwitchLabels(Some(chinese_labels())),
    )
    .expect("valid label pair binds");
    assert_eq!(core.revision(), 10);
    assert_eq!(core.visible_switch_label(), Some("关"));

    for labels in [
        SwitchStateLabels {
            on: "   ".into(),
            off: "关".into(),
        },
        SwitchStateLabels {
            on: "开".into(),
            off: "bad\0text".into(),
        },
    ] {
        let error = core
            .update(
                ControlModel::Switch(switch_model(true, BusinessStatus::Idle)),
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                11,
                ViewExtras::SwitchLabels(Some(labels)),
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(core.revision(), 10);
        assert_eq!(core.visible_switch_label(), Some("关"));
        match core.model() {
            ControlModel::Switch(model) => assert!(!model.checked),
            _ => panic!("switch model must stay bound"),
        }
        assert!(receiver.try_recv().is_err());
    }

    // A rejected update leaves its revision unused and the next valid pair
    // replaces the whole label set.
    core.update(
        ControlModel::Switch(switch_model(true, BusinessStatus::Confirmed)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        11,
        ViewExtras::SwitchLabels(Some(english_labels())),
    )
    .expect("rejected revision is reusable after correcting the labels");
    assert_eq!(core.revision(), 11);
    assert_eq!(core.visible_switch_label(), Some("On"));
    assert!(receiver.try_recv().is_err());
}

#[test]
fn switch_label_updates_keep_state_and_clear_on_none_or_legacy_entry() {
    if !switch_view_display_ready() {
        return;
    }
    let mut view = crate::Control::bind_switch(
        switch_model(false, BusinessStatus::Loading),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        Some(chinese_labels()),
    )
    .expect("switch binds with labels");
    let events = view.user_events();
    assert_eq!(visible_switch_label(view.widget()), "关");
    assert_eq!(view.model_revision(), 10);

    view.update_switch(
        switch_model(false, BusinessStatus::Confirmed),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        11,
        Some(chinese_labels()),
    )
    .expect("chinese update applies");
    assert_eq!(visible_switch_label(view.widget()), "关");
    assert_eq!(view.model_revision(), 11);
    assert!(events.try_recv().is_err());

    // The legacy entry carries no label pair and must fall back to On/Off
    // rather than retaining the distinct Chinese pair bound above.
    view.update(
        ControlModel::Switch(switch_model(false, BusinessStatus::Confirmed)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        12,
    )
    .expect("legacy update applies");
    assert_eq!(visible_switch_label(view.widget()), "Off");
    assert_eq!(view.model_revision(), 12);
    match view.model() {
        ControlModel::Switch(model) => {
            assert!(!model.checked);
            assert_eq!(model.status, BusinessStatus::Confirmed);
        }
        _ => panic!("switch model must remain bound"),
    }
    assert!(events.try_recv().is_err());

    view.update_switch(
        switch_model(false, BusinessStatus::Confirmed),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        13,
        Some(chinese_labels()),
    )
    .expect("chinese rebind applies");
    assert_eq!(visible_switch_label(view.widget()), "关");
    assert_eq!(view.model_revision(), 13);

    view.update_switch(
        switch_model(false, BusinessStatus::Confirmed),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        14,
        None,
    )
    .expect("update without labels applies");
    assert_eq!(visible_switch_label(view.widget()), "Off");
    assert_eq!(view.model_revision(), 14);

    view.update_switch(
        switch_model(true, BusinessStatus::Confirmed),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        15,
        Some(chinese_labels()),
    )
    .expect("chinese on labels apply");
    assert_eq!(visible_switch_label(view.widget()), "开");

    view.update_switch(
        switch_model(true, BusinessStatus::Confirmed),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        16,
        None,
    )
    .expect("on update without labels applies");
    assert_eq!(visible_switch_label(view.widget()), "On");

    view.update_switch(
        switch_model(true, BusinessStatus::Confirmed),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        17,
        Some(chinese_labels()),
    )
    .expect("chinese on labels rebind");
    assert_eq!(visible_switch_label(view.widget()), "开");

    view.update(
        ControlModel::Switch(switch_model(true, BusinessStatus::Confirmed)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        18,
    )
    .expect("legacy on update applies");
    assert_eq!(visible_switch_label(view.widget()), "On");
    assert_eq!(view.model_revision(), 18);
    assert!(events.try_recv().is_err());
}

fn switch_view_display_ready() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("GTK 4 display is required for the switch legacy-entry unit test");
    }
    eprintln!(
        "skipping switch legacy-entry unit test: no display (set LUWE_SDK_REQUIRE_DISPLAY=1 to require one)"
    );
    false
}

fn visible_switch_label(root: &gtk4::Widget) -> String {
    use gtk4::prelude::*;

    fn find_named(root: &gtk4::Widget, name: &str) -> Option<gtk4::Widget> {
        if root.widget_name() == name {
            return Some(root.clone());
        }
        let mut child = root.first_child();
        while let Some(candidate) = child {
            if let Some(found) = find_named(&candidate, name) {
                return Some(found);
            }
            child = candidate.next_sibling();
        }
        None
    }

    let button = find_named(root, "focus:action:quiet.toggle")
        .expect("switch button exists")
        .downcast::<gtk4::Button>()
        .expect("switch control is a button");
    let content = button
        .first_child()
        .expect("switch has content")
        .downcast::<gtk4::Box>()
        .expect("switch content is a box");
    let mut labels = Vec::new();
    let mut child = content.first_child();
    while let Some(widget) = child {
        if let Ok(label) = widget.clone().downcast::<gtk4::Label>() {
            labels.push(label.text().to_string());
        }
        child = widget.next_sibling();
    }
    assert!(
        labels.len() >= 2,
        "switch needs a model label and a state label, got {labels:?}"
    );
    labels[1].clone()
}

#[test]
fn switch_status_copy_is_independent_of_state_labels() {
    use crate::view::status_text;

    let (sender, receiver) = mpsc::channel();
    let mut core = ViewCore::bind(
        ControlModel::Switch(switch_model(false, BusinessStatus::Loading)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        sender,
        ViewExtras::SwitchLabels(Some(chinese_labels())),
    )
    .expect("switch binds with labels");
    assert_eq!(core.visible_switch_label(), Some("关"));
    assert_eq!(
        status_text(&BusinessStatus::Loading),
        Some("Loading\u{2026}".into())
    );

    core.update(
        ControlModel::Switch(switch_model(true, BusinessStatus::Confirmed)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        11,
        ViewExtras::SwitchLabels(Some(chinese_labels())),
    )
    .expect("confirmed update applies");
    assert_eq!(core.visible_switch_label(), Some("开"));
    assert_eq!(
        status_text(&BusinessStatus::Confirmed),
        Some("Confirmed".into())
    );
    assert!(receiver.try_recv().is_err());
}

#[test]
fn switch_knob_moves_to_the_expected_track_end() {
    use crate::view::{switch_knob_end, switch_knob_offset, SwitchKnobEnd};

    let cases = [
        (Direction::Ltr, false, SwitchKnobEnd::Start, 0.0),
        (Direction::Ltr, true, SwitchKnobEnd::End, 20.0),
        (Direction::Rtl, false, SwitchKnobEnd::End, 20.0),
        (Direction::Rtl, true, SwitchKnobEnd::Start, 0.0),
    ];
    for (direction, checked, expected_end, expected_offset) in cases {
        assert_eq!(
            switch_knob_end(direction, checked),
            expected_end,
            "{direction:?}/{checked} knob end"
        );
        assert_eq!(
            switch_knob_offset(direction, checked),
            expected_offset,
            "{direction:?}/{checked} knob offset"
        );
    }
}

#[test]
fn switch_palette_selects_26h2_tokens_for_theme_and_state() {
    use crate::view::{switch_palette, SwitchColor, SwitchPalette};

    let token = SwitchColor::Token;
    let system = SwitchColor::System;
    let cases = [
        (
            Theme::Light,
            false,
            SwitchPalette {
                border: token([0xD7, 0xDC, 0xE8]),
                track: token([0xFF, 0xFF, 0xFF]),
                knob: token([0x5D, 0x64, 0x70]),
            },
        ),
        (
            Theme::Light,
            true,
            SwitchPalette {
                border: token([0x00, 0x67, 0xC0]),
                track: token([0x00, 0x67, 0xC0]),
                knob: token([0xFF, 0xFF, 0xFF]),
            },
        ),
        (
            Theme::Dark,
            false,
            SwitchPalette {
                border: token([0x4A, 0x4D, 0x54]),
                track: token([0x2B, 0x2D, 0x31]),
                knob: token([0xC4, 0xC7, 0xCC]),
            },
        ),
        (
            Theme::Dark,
            true,
            SwitchPalette {
                border: token([0x8A, 0xB4, 0xF8]),
                track: token([0x8A, 0xB4, 0xF8]),
                knob: token([0x14, 0x24, 0x3A]),
            },
        ),
        (
            Theme::HighContrast,
            false,
            SwitchPalette {
                border: system(crate::view::SystemColor::CanvasText),
                track: system(crate::view::SystemColor::Canvas),
                knob: system(crate::view::SystemColor::CanvasText),
            },
        ),
        (
            Theme::HighContrast,
            true,
            SwitchPalette {
                border: system(crate::view::SystemColor::Highlight),
                track: system(crate::view::SystemColor::Highlight),
                knob: system(crate::view::SystemColor::HighlightText),
            },
        ),
    ];
    for (theme, checked, expected) in cases {
        assert_eq!(
            switch_palette(theme, checked),
            expected,
            "{theme:?}/{checked} switch palette"
        );
    }
}

#[test]
fn switch_css_emits_palette_for_every_theme_and_state() {
    let css = crate::view::switch_css();
    let expected_snippets = [
        ".luwe-light .luwe-switch-track {\n  border-color: #D7DCE8;\n  background-color: #FFFFFF;\n}",
        ".luwe-light .luwe-switch-knob {\n  background-color: #5D6470;\n}",
        ".luwe-light .luwe-on .luwe-switch-track {\n  border-color: #0067C0;\n  background-color: #0067C0;\n}",
        ".luwe-light .luwe-on .luwe-switch-knob {\n  background-color: #FFFFFF;\n}",
        ".luwe-dark .luwe-switch-track {\n  border-color: #4A4D54;\n  background-color: #2B2D31;\n}",
        ".luwe-dark .luwe-switch-knob {\n  background-color: #C4C7CC;\n}",
        ".luwe-dark .luwe-on .luwe-switch-track {\n  border-color: #8AB4F8;\n  background-color: #8AB4F8;\n}",
        ".luwe-dark .luwe-on .luwe-switch-knob {\n  background-color: #14243A;\n}",
        ".luwe-hc .luwe-switch-track {\n  border-color: @theme_fg_color;\n  background-color: @theme_bg_color;\n}",
        ".luwe-hc .luwe-switch-knob {\n  background-color: @theme_fg_color;\n}",
        ".luwe-hc .luwe-on .luwe-switch-track {\n  border-color: @theme_selected_bg_color;\n  background-color: @theme_selected_bg_color;\n}",
        ".luwe-hc .luwe-on .luwe-switch-knob {\n  background-color: @theme_selected_fg_color;\n}",
    ];
    for snippet in expected_snippets {
        assert!(
            css.contains(snippet),
            "switch CSS must emit {snippet:?}, got:\n{css}"
        );
    }
}

fn button_value(label: &str, availability: Availability) -> Button {
    Button {
        control_id: ControlId::new("save"),
        action_id: ActionId::new("save.action"),
        label: label.into(),
        availability,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction: Direction::Ltr,
    }
}

fn navigation_group(items: &[(&str, &str)]) -> NavigationGroup {
    NavigationGroup {
        control_id: ControlId::new("places"),
        name: "Places".into(),
        items: items
            .iter()
            .map(|(id, label)| NavigationItem {
                target_id: ActionId::new(*id),
                label: (*label).into(),
                availability: Availability::Enabled,
            })
            .collect(),
        current: items.first().map(|(id, _)| ActionId::new(*id)),
        direction: Direction::Ltr,
    }
}

#[test]
fn symbolic_icon_names_follow_the_grammar_and_byte_limit() {
    let longest_valid = format!("{}-symbolic", "a".repeat(119));
    assert_eq!(longest_valid.len(), 128);
    for valid in [
        "folder-symbolic",
        "a-symbolic",
        "0-symbolic",
        "folder-2-symbolic",
        "folder--symbolic",
        longest_valid.as_str(),
    ] {
        assert!(
            crate::model::validate_symbolic_icon_name(valid).is_ok(),
            "{valid:?} must be accepted as a symbolic icon name"
        );
    }

    let too_long = format!("{}-symbolic", "a".repeat(120));
    assert_eq!(too_long.len(), 129);
    for invalid in [
        "",
        "-symbolic",
        "folder",
        "folder.symbolic",
        "Folder-symbolic",
        "folder_symbolic",
        "folder-symbolic.svg",
        "folder/symbolic",
        "/usr/share/icons/folder-symbolic",
        "../folder-symbolic",
        "file:///tmp/folder-symbolic",
        "/home/secret/folder-symbolic",
        "folder-symbolic\n",
        "中文-symbolic",
        too_long.as_str(),
    ] {
        let error = crate::model::validate_symbolic_icon_name(invalid)
            .expect_err("invalid symbolic icon names must be rejected");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert!(
            !error.diagnostic.contains("secret") && !error.diagnostic.contains("folder"),
            "diagnostic must not echo the rejected icon name: {}",
            error.diagnostic
        );
    }
}

#[test]
fn button_icon_bindings_validate_and_replace_atomically() {
    let (sender, receiver) = mpsc::channel();
    let queued_sender = sender.clone();
    let mut core = ViewCore::bind(
        ControlModel::Button(button_value("New folder", Availability::Enabled)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        sender,
        ViewExtras::ButtonIcon(Some(ButtonIcon {
            name: "folder-symbolic".into(),
        })),
    )
    .expect("button binds with a symbolic icon");
    assert_eq!(core.revision(), 10);
    assert_eq!(core.visible_button_icon(), Some("folder-symbolic"));

    let mut rejected = 0;
    let too_long = "a".repeat(129);
    for invalid in [
        "/usr/share/icons/folder-symbolic",
        "folder",
        too_long.as_str(),
    ] {
        queued_sender
            .send(UserEvent {
                model_revision: 10,
                action_id: ActionId::new("save.action"),
                kind: UserEventKind::Activated,
            })
            .expect("queue one unread original event");
        let error = core
            .update(
                ControlModel::Button(button_value(
                    "Different candidate",
                    Availability::Disabled {
                        reason: "candidate disabled".into(),
                    },
                )),
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                11,
                ViewExtras::ButtonIcon(Some(ButtonIcon {
                    name: invalid.into(),
                })),
            )
            .expect_err("invalid icon names reject the whole update");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(core.revision(), 10);
        assert_eq!(core.visible_button_icon(), Some("folder-symbolic"));
        match core.model() {
            ControlModel::Button(model) => assert_eq!(model.label, "New folder"),
            _ => panic!("button model must stay bound"),
        }
        let queued = receiver
            .try_recv()
            .expect("rejected update keeps the unread original event");
        assert_eq!(queued.model_revision, 10);
        assert_eq!(queued.action_id, ActionId::new("save.action"));
        assert_eq!(queued.kind, UserEventKind::Activated);
        assert!(receiver.try_recv().is_err());
        rejected += 1;
    }
    assert_eq!(rejected, 3);

    for (label, icon, context) in [
        (
            "New folder",
            Some(ButtonIcon {
                name: "/usr/share/icons/folder-symbolic".into(),
            }),
            "invalid name",
        ),
        (
            "New folder",
            Some(ButtonIcon {
                name: too_long.as_str().into(),
            }),
            "too long name",
        ),
        (
            "New folder",
            Some(ButtonIcon {
                name: "folder".into(),
            }),
            "missing suffix",
        ),
    ] {
        let (sender, _receiver) = mpsc::channel();
        let error = ViewCore::bind(
            ControlModel::Button(button_value(label, Availability::Enabled)),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            10,
            sender,
            ViewExtras::ButtonIcon(icon),
        )
        .expect_err("invalid icon names reject the initial bind");
        assert_eq!(error.code, ErrorCode::InvalidArgument, "{context}");
    }

    let longest_valid = format!("{}-symbolic", "b".repeat(119));
    core.update(
        ControlModel::Button(button_value("New folder", Availability::Enabled)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        11,
        ViewExtras::ButtonIcon(Some(ButtonIcon {
            name: longest_valid.clone(),
        })),
    )
    .expect("rejected revision is reusable with a 128-byte valid name");
    assert_eq!(core.revision(), 11);
    assert_eq!(core.visible_button_icon(), Some(longest_valid.as_str()));

    core.update(
        ControlModel::Button(button_value("New folder", Availability::Enabled)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        12,
        ViewExtras::ButtonIcon(None),
    )
    .expect("explicit None clears the icon");
    assert_eq!(core.visible_button_icon(), None);

    core.update(
        ControlModel::Button(button_value("New folder", Availability::Enabled)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        13,
        ViewExtras::ButtonIcon(Some(ButtonIcon {
            name: "folder-symbolic".into(),
        })),
    )
    .expect("icon restores on a later update");
    assert_eq!(core.visible_button_icon(), Some("folder-symbolic"));

    core.update(
        ControlModel::Button(button_value("New folder", Availability::Enabled)),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        14,
        ViewExtras::None,
    )
    .expect("legacy entry clears the icon");
    assert_eq!(core.visible_button_icon(), None);
    assert!(receiver.try_recv().is_err());
}

#[test]
fn navigation_item_icons_bind_by_item_id_and_reject_whole_updates() {
    let model = navigation_group(&[("places.home", "Home"), ("places.trash", "Trash")]);
    let icons_for_trash = [NavigationItemIcon {
        target_id: ActionId::new("places.trash"),
        name: "folder-symbolic".into(),
    }];
    let (sender, receiver) = mpsc::channel();
    let queued_sender = sender.clone();
    let mut core = ViewCore::bind(
        ControlModel::NavigationGroup(model.clone()),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        sender,
        ViewExtras::NavigationIcons(icons_for_trash.to_vec()),
    )
    .expect("navigation group binds with one item icon");
    assert_eq!(
        core.visible_navigation_icon(&ActionId::new("places.home")),
        None
    );
    assert_eq!(
        core.visible_navigation_icon(&ActionId::new("places.trash")),
        Some("folder-symbolic")
    );

    let candidate_with_other_id = navigation_group(&[
        ("places.other", "Different"),
        ("places.trash", "Candidate trash"),
    ]);
    // All candidate IDs exist and are unique, so only the invalid name can
    // reject this round; label, order and current all differ observably.
    let candidate_with_invalid_name = navigation_group(&[
        ("places.trash", "Candidate trash"),
        ("places.home", "Candidate home"),
    ]);
    for (candidate, icons, context) in [
        (
            candidate_with_other_id.clone(),
            vec![NavigationItemIcon {
                target_id: ActionId::new("places.unknown"),
                name: "folder-symbolic".into(),
            }],
            "unknown item id",
        ),
        (
            candidate_with_other_id.clone(),
            vec![
                NavigationItemIcon {
                    target_id: ActionId::new("places.trash"),
                    name: "folder-symbolic".into(),
                },
                NavigationItemIcon {
                    target_id: ActionId::new("places.trash"),
                    name: "other-symbolic".into(),
                },
            ],
            "duplicate item id",
        ),
        (
            candidate_with_invalid_name.clone(),
            vec![
                NavigationItemIcon {
                    target_id: ActionId::new("places.home"),
                    name: "folder-symbolic".into(),
                },
                NavigationItemIcon {
                    target_id: ActionId::new("places.trash"),
                    name: "no-suffix".into(),
                },
            ],
            "invalid icon name",
        ),
    ] {
        queued_sender
            .send(UserEvent {
                model_revision: 10,
                action_id: ActionId::new("places.trash"),
                kind: UserEventKind::Activated,
            })
            .expect("queue one unread original event");
        let error = core
            .update(
                ControlModel::NavigationGroup(candidate),
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                11,
                ViewExtras::NavigationIcons(icons),
            )
            .expect_err("invalid navigation icon associations reject the whole update");
        assert_eq!(error.code, ErrorCode::InvalidArgument, "{context}");
        assert_eq!(core.revision(), 10, "{context}");
        match core.model() {
            ControlModel::NavigationGroup(bound) => {
                assert_eq!(
                    bound
                        .items
                        .iter()
                        .map(|item| (item.target_id.as_str(), item.label.as_str()))
                        .collect::<Vec<_>>(),
                    vec![("places.home", "Home"), ("places.trash", "Trash")],
                    "{context}"
                );
                assert_eq!(
                    bound.current.as_ref().map(ActionId::as_str),
                    Some("places.home"),
                    "{context}"
                );
            }
            _ => panic!("{context}: navigation group model must stay bound"),
        }
        assert_eq!(
            core.visible_navigation_icon(&ActionId::new("places.home")),
            None,
            "{context}"
        );
        assert_eq!(
            core.visible_navigation_icon(&ActionId::new("places.trash")),
            Some("folder-symbolic"),
            "{context}"
        );
        let queued = receiver
            .try_recv()
            .expect("rejected navigation update keeps the unread original event");
        assert_eq!(queued.model_revision, 10, "{context}");
        assert_eq!(queued.action_id, ActionId::new("places.trash"), "{context}");
        assert_eq!(queued.kind, UserEventKind::Activated, "{context}");
        assert!(receiver.try_recv().is_err(), "{context}");
    }

    // The invalid-name candidate itself is acceptable with valid names, so
    // the rejection above can only come from name validation.
    let (probe_sender, _probe_receiver) = mpsc::channel();
    ViewCore::bind(
        ControlModel::NavigationGroup(candidate_with_invalid_name.clone()),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        10,
        probe_sender,
        ViewExtras::NavigationIcons(vec![
            NavigationItemIcon {
                target_id: ActionId::new("places.home"),
                name: "folder-symbolic".into(),
            },
            NavigationItemIcon {
                target_id: ActionId::new("places.trash"),
                name: "other-symbolic".into(),
            },
        ]),
    )
    .expect("the invalid-name candidate is valid once the icon name is valid");

    for (icons, context) in [
        (
            vec![NavigationItemIcon {
                target_id: ActionId::new("places.trash"),
                name: "folder".into(),
            }],
            "invalid name",
        ),
        (
            vec![NavigationItemIcon {
                target_id: ActionId::new("places.unknown"),
                name: "folder-symbolic".into(),
            }],
            "unknown item id",
        ),
        (
            vec![
                NavigationItemIcon {
                    target_id: ActionId::new("places.trash"),
                    name: "folder-symbolic".into(),
                },
                NavigationItemIcon {
                    target_id: ActionId::new("places.trash"),
                    name: "other-symbolic".into(),
                },
            ],
            "duplicate item id",
        ),
    ] {
        let (sender, _receiver) = mpsc::channel();
        let error = ViewCore::bind(
            ControlModel::NavigationGroup(model.clone()),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            10,
            sender,
            ViewExtras::NavigationIcons(icons),
        )
        .expect_err("invalid navigation icon associations reject the initial bind");
        assert_eq!(error.code, ErrorCode::InvalidArgument, "{context}");
    }

    // The rejected revision is reusable; reordering items keeps the icon on
    // the named item instead of moving it by position.
    let reordered = navigation_group(&[("places.trash", "Trash"), ("places.home", "Home")]);
    core.update(
        ControlModel::NavigationGroup(reordered),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        11,
        ViewExtras::NavigationIcons(icons_for_trash.to_vec()),
    )
    .expect("rejected revision is reusable after correcting the associations");
    assert_eq!(core.revision(), 11);
    assert_eq!(
        core.visible_navigation_icon(&ActionId::new("places.home")),
        None
    );
    assert_eq!(
        core.visible_navigation_icon(&ActionId::new("places.trash")),
        Some("folder-symbolic")
    );

    core.update(
        ControlModel::NavigationGroup(model.clone()),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        12,
        ViewExtras::NavigationIcons(Vec::new()),
    )
    .expect("empty association list clears the icons");
    assert_eq!(
        core.visible_navigation_icon(&ActionId::new("places.trash")),
        None
    );

    core.update(
        ControlModel::NavigationGroup(model.clone()),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        13,
        ViewExtras::NavigationIcons(icons_for_trash.to_vec()),
    )
    .expect("icon restores on a later update");
    assert_eq!(
        core.visible_navigation_icon(&ActionId::new("places.trash")),
        Some("folder-symbolic")
    );

    core.update(
        ControlModel::NavigationGroup(model),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        14,
        ViewExtras::None,
    )
    .expect("legacy entry clears the icons");
    assert_eq!(
        core.visible_navigation_icon(&ActionId::new("places.trash")),
        None
    );
    assert!(receiver.try_recv().is_err());
}

#[test]
fn legacy_button_and_navigation_structs_keep_their_original_fields() {
    let item = NavigationItem {
        target_id: ActionId::new("nav.home"),
        label: "Home".into(),
        availability: Availability::Enabled,
    };
    let group = NavigationGroup {
        control_id: ControlId::new("nav"),
        name: "Navigation".into(),
        items: vec![item],
        current: Some(ActionId::new("nav.home")),
        direction: Direction::Ltr,
    };
    let button = Button {
        control_id: ControlId::new("save"),
        action_id: ActionId::new("save.action"),
        label: "Save".into(),
        availability: Availability::Enabled,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction: Direction::Ltr,
    };

    assert_eq!(
        legacy_model_exhaustive(&ControlModel::NavigationGroup(group)),
        "navigation"
    );
    assert_eq!(
        legacy_model_exhaustive(&ControlModel::Button(button)),
        "button"
    );
    assert_eq!(
        legacy_event_exhaustive(&UserEventKind::Activated),
        "activated"
    );
    assert_eq!(
        legacy_event_exhaustive(&UserEventKind::SwitchRequested { desired: true }),
        "switch"
    );
}
