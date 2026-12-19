use crate::extended_model::*;
use crate::extended_view::ExtendedViewCore;
use crate::model::*;
use crate::view::UserEventKind;
use crate::view::ViewCore;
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

#[test]
fn rejects_negative_initial_revision_without_a_view() {
    let (sender, _receiver) = mpsc::channel();
    let error = ViewCore::bind(
        button("A", Availability::Enabled),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        -1,
        sender,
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
    )
    .unwrap();
    let action = ActionId::new("save.action");
    core.emit(&action, crate::view::UserEventKind::Activated);
    core.update(
        button("B", Availability::Enabled),
        DisplayTokens::default(),
        AccessibilityPreferences::default(),
        11,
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
fn switch_state_label_follows_checked_state() {
    use crate::view::switch_state_label;

    assert_eq!(switch_state_label(false), "Off");
    assert_eq!(switch_state_label(true), "On");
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
