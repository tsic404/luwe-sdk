use crate::model::*;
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
