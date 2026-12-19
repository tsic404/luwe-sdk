use std::cell::RefCell;
use std::ffi::CString;
use std::rc::Rc;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use gtk4::glib::translate::IntoGlib;
use gtk4::prelude::*;
use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus, Button,
    CheckboxModel, CollectionItem, CollectionState, CollectionViewModel, ConfirmationDialog,
    Control, ControlId, ControlModel, Direction, DisplayTokens, ErrorCode, EventStream,
    ExtendedControlModel, ExtendedEventStream, ExtendedUserEvent, ExtendedUserEventKind, Field,
    FieldStateModel, FieldStatus, ItemId, MenuOrigin, MenuTarget, PasswordBinding,
    PasswordErrorCode, PasswordModel, PasswordState, SelectionMode, SliderModel, TextareaModel,
    Theme, ViewMode,
};

const HOST_TITLE: &str = "luwe-extended-controls";

fn tokens() -> DisplayTokens {
    DisplayTokens {
        theme: Theme::Light,
    }
}

fn accessibility() -> AccessibilityPreferences {
    AccessibilityPreferences {
        reduced_motion: false,
    }
}

fn display_ready() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("GTK 4 display is required for the extended controls integration test");
    }
    eprintln!("skipping extended controls integration test: no display");
    false
}

fn keyboard_ready() -> bool {
    let available = std::process::Command::new("xdotool")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if available {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("xdotool is required to drive real GTK input in the extended controls test");
    }
    eprintln!("skipping extended controls integration test: xdotool is not installed");
    false
}

fn drain_main_context() {
    let context = gtk4::glib::MainContext::default();
    for _ in 0..32 {
        if !context.iteration(false) {
            break;
        }
    }
}

fn pump_until(deadline: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + deadline;
    loop {
        drain_main_context();
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn pump_short() {
    pump_until(Duration::from_millis(120), || false);
}

fn wait_event(events: &ExtendedEventStream, expected: &str) -> ExtendedUserEvent {
    let mut received = None;
    assert!(
        pump_until(Duration::from_secs(3), || match events.try_recv() {
            Ok(event) => {
                received = Some(event);
                true
            }
            Err(_) => false,
        }),
        "timed out waiting for {expected}"
    );
    received.expect("event was received")
}

fn wait_legacy_event(events: &EventStream, expected: &str) -> luwe_sdk_controls::UserEvent {
    let mut received = None;
    assert!(
        pump_until(Duration::from_secs(3), || match events.try_recv() {
            Ok(event) => {
                received = Some(event);
                true
            }
            Err(_) => false,
        }),
        "timed out waiting for {expected}"
    );
    received.expect("event was received")
}

fn xdotool(args: &[&str]) -> String {
    let output = std::process::Command::new("xdotool")
        .args(args)
        .output()
        .expect("xdotool is required for the real input integration test");
    assert!(
        output.status.success(),
        "xdotool {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn regex_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if "\\.+*?()|[]{}^$".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn window_id(window: &gtk4::Window, title: &str) -> String {
    window.set_title(Some(title));
    let pattern = format!("^{}$", regex_escape(title));
    let ids = xdotool(&["search", "--sync", "--onlyvisible", "--name", &pattern]);
    ids.lines()
        .next()
        .expect("xdotool reported the window")
        .to_string()
}

fn focus_window(window: &gtk4::Window) {
    let title = window.title().expect("test window has a title").to_string();
    let pattern = format!("^{}$", regex_escape(&title));
    let id = xdotool(&["search", "--sync", "--onlyvisible", "--name", &pattern]);
    let id = id.lines().next().expect("xdotool reported the test window");
    xdotool(&["windowfocus", "--sync", id]);
}

fn send_key(window: &gtk4::Window, keys: &str) {
    focus_window(window);
    xdotool(&["key", "--clearmodifiers", keys]);
}

fn click_widget(window: &gtk4::Window, widget: &gtk4::Widget) {
    click_widget_with_button(window, widget, "1", false);
}

fn right_click_widget(window: &gtk4::Window, widget: &gtk4::Widget) {
    click_widget_with_button(window, widget, "3", false);
}

fn ctrl_click_widget(window: &gtk4::Window, widget: &gtk4::Widget) {
    click_widget_with_button(window, widget, "1", true);
}

fn live_bounds(window: &gtk4::Window, widget: &gtk4::Widget) -> gtk4::graphene::Rect {
    // Model updates rebuild the GTK tree, so let one frame allocate the new
    // widgets before reading their bounds for a real pointer click.
    pump_short();
    let mut latest = None;
    let ready = pump_until(Duration::from_secs(2), || {
        latest = widget.compute_bounds(window);
        latest
            .as_ref()
            .map(|bounds| bounds.width() > 0.0 && bounds.height() > 0.0)
            .unwrap_or(false)
    });
    assert!(ready, "widget has non-empty bounds in the window");
    latest.expect("widget has bounds in the window")
}

fn click_widget_with_button(
    window: &gtk4::Window,
    widget: &gtk4::Widget,
    button: &str,
    ctrl: bool,
) {
    let bounds = live_bounds(window, widget);
    let x = (bounds.x() + bounds.width() / 2.0) as i32;
    let y = (bounds.y() + bounds.height() / 2.0) as i32;
    let title = window.title().unwrap_or_default().to_string();
    let id = window_id(window, &title);
    xdotool(&["mousemove", "--window", &id, &x.to_string(), &y.to_string()]);
    if ctrl {
        xdotool(&["keydown", "ctrl"]);
    }
    xdotool(&["click", button]);
    if ctrl {
        xdotool(&["keyup", "ctrl"]);
    }
}

fn click_widget_relative_x(window: &gtk4::Window, widget: &gtk4::Widget, x_offset: f64) {
    let bounds = live_bounds(window, widget);
    let x = bounds.x() + x_offset as f32;
    let y = bounds.y() + bounds.height() / 2.0;
    let title = window.title().unwrap_or_default().to_string();
    let id = window_id(window, &title);
    xdotool(&["mousemove", "--window", &id, &x.to_string(), &y.to_string()]);
    xdotool(&["click", "1"]);
}

fn find_by_name(widget: &gtk4::Widget, name: &str) -> Option<gtk4::Widget> {
    if widget.widget_name() == name {
        return Some(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        if let Some(found) = find_by_name(&candidate, name) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

fn named_widget(root: &gtk4::Widget, name: &str) -> gtk4::Widget {
    find_by_name(root, name).unwrap_or_else(|| panic!("missing widget {name}"))
}

fn count_by_name_prefix(widget: &gtk4::Widget, prefix: &str) -> usize {
    let mut count = usize::from(widget.widget_name().starts_with(prefix));
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        count += count_by_name_prefix(&candidate, prefix);
        child = candidate.next_sibling();
    }
    count
}

fn contains_label(widget: &gtk4::Widget, needle: &str) -> bool {
    if let Ok(label) = widget.clone().downcast::<gtk4::Label>() {
        if label.text().contains(needle) {
            return true;
        }
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        if contains_label(&candidate, needle) {
            return true;
        }
        child = candidate.next_sibling();
    }
    false
}

fn focus_name(window: &gtk4::Window) -> Option<String> {
    gtk4::prelude::GtkWindowExt::focus(window).map(|widget| widget.widget_name().to_string())
}

fn focused_name_under(root: &gtk4::Widget) -> Option<String> {
    if root.has_focus() {
        return Some(root.widget_name().to_string());
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        if let Some(found) = focused_name_under(&candidate) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

fn focus_within(widget: &gtk4::Widget) -> bool {
    if widget.has_focus() {
        return true;
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        if focus_within(&candidate) {
            return true;
        }
        child = candidate.next_sibling();
    }
    false
}

fn accessible_has_role(widget: &gtk4::Widget, role: gtk4::AccessibleRole) -> bool {
    unsafe {
        gtk4::ffi::gtk_test_accessible_has_role(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            role.into_glib(),
        ) != 0
    }
}

fn accessible_has_property(
    widget: &gtk4::Widget,
    property: gtk4::ffi::GtkAccessibleProperty,
) -> bool {
    unsafe {
        gtk4::ffi::gtk_test_accessible_has_property(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            property,
        ) != 0
    }
}

fn accessible_boolean_property_is(
    widget: &gtk4::Widget,
    property: gtk4::ffi::GtkAccessibleProperty,
    expected: bool,
) -> bool {
    let value = i32::from(expected);
    unsafe {
        let message = gtk4::ffi::gtk_test_accessible_check_property(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            property,
            value,
        );
        if message.is_null() {
            true
        } else {
            gtk4::glib::ffi::g_free(message as *mut _);
            false
        }
    }
}

fn accessible_state_is(
    widget: &gtk4::Widget,
    state: gtk4::ffi::GtkAccessibleState,
    value: i32,
) -> bool {
    unsafe {
        let message = gtk4::ffi::gtk_test_accessible_check_state(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            state,
            value,
        );
        if message.is_null() {
            true
        } else {
            gtk4::glib::ffi::g_free(message as *mut _);
            false
        }
    }
}

fn accessible_description_matches(widget: &gtk4::Widget, expected: &str) -> bool {
    let expected = CString::new(expected).expect("description has no NUL byte");
    unsafe {
        let message = gtk4::ffi::gtk_test_accessible_check_property(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_DESCRIPTION,
            expected.as_ptr(),
        );
        if message.is_null() {
            true
        } else {
            gtk4::glib::ffi::g_free(message as *mut _);
            false
        }
    }
}

fn modal_dialog(host: &gtk4::Window) -> Option<gtk4::Window> {
    gtk4::Window::list_toplevels()
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk4::Window>().ok())
        .find(|candidate| {
            candidate.is_modal()
                && candidate
                    .transient_for()
                    .map(|parent| parent == *host)
                    .unwrap_or(false)
        })
}

fn button_model(
    control: &str,
    action: &str,
    label: &str,
    availability: Availability,
) -> ControlModel {
    ControlModel::Button(Button {
        control_id: ControlId::new(control),
        action_id: ActionId::new(action),
        label: label.into(),
        availability,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction: Direction::Ltr,
    })
}

fn textarea_model(value: &str, max_bytes: u32, status: FieldStatus) -> TextareaModel {
    TextareaModel {
        control_id: ControlId::new("textarea.control"),
        action_id: ActionId::new("textarea.edit"),
        name: "Message".into(),
        direction: Direction::Ltr,
        availability: Availability::Enabled,
        helper_text: Some("Draft only".into()),
        status,
        value: value.into(),
        max_bytes,
        required: true,
    }
}

fn checkbox_model(checked: bool, availability: Availability) -> CheckboxModel {
    CheckboxModel {
        control_id: ControlId::new("checkbox.control"),
        action_id: ActionId::new("checkbox.toggle"),
        name: "Include details".into(),
        direction: Direction::Ltr,
        availability,
        helper_text: Some("Shown in the summary".into()),
        status: FieldStatus::Idle,
        checked,
    }
}

fn slider_model(
    actual: i32,
    candidate: i32,
    direction: Direction,
    availability: Availability,
) -> SliderModel {
    SliderModel {
        control_id: ControlId::new("slider.control"),
        action_id: ActionId::new("slider.adjust"),
        name: "Volume".into(),
        direction,
        availability,
        helper_text: None,
        status: FieldStatus::Idle,
        actual,
        candidate,
        minimum: 0,
        maximum: 100,
        step: 5,
        unit: "%".into(),
    }
}

fn collection_items(ids: &[(&str, &str)]) -> Vec<CollectionItem> {
    ids.iter()
        .map(|(id, name)| CollectionItem {
            item_id: ItemId::new(*id),
            name: (*name).into(),
            details: Some("Text document".into()),
            availability: Availability::Enabled,
        })
        .collect()
}

fn collection_model(
    items: Vec<CollectionItem>,
    selected: &[&str],
    mode: SelectionMode,
    view_mode: ViewMode,
    state: CollectionState,
) -> CollectionViewModel {
    CollectionViewModel {
        control_id: ControlId::new("collection.control"),
        name: "Files".into(),
        direction: Direction::Ltr,
        selection_action_id: ActionId::new("collection.select"),
        context_menu_action_id: Some(ActionId::new("collection.menu")),
        items,
        selection_mode: mode,
        selected_item_ids: selected.iter().map(|id| ItemId::new(*id)).collect(),
        view_mode,
        sort_label: Some("Name ascending".into()),
        availability: Availability::Enabled,
        state,
    }
}

#[test]
fn extended_controls_display_scenarios() {
    if !display_ready() || !keyboard_ready() {
        return;
    }
    legacy_and_existing_scenario();
    textarea_scenario();
    checkbox_scenario();
    slider_scenario();
    collection_scenario();
    combination_scenario();
    password_scenario();
}

fn legacy_and_existing_scenario() {
    let window = gtk4::Window::new();
    window.set_title(Some(HOST_TITLE));
    window.set_default_size(520, 360);
    let legacy = Control::bind(
        button_model("legacy", "legacy.save", "Save", Availability::Enabled),
        tokens(),
        accessibility(),
        1,
    )
    .expect("legacy button binds");
    let legacy_events = legacy.user_events();
    window.set_child(Some(legacy.widget()));
    window.present();
    assert!(pump_until(Duration::from_secs(3), || window.is_mapped()));
    let button = named_widget(legacy.widget(), "focus:action:legacy.save")
        .downcast::<gtk4::Button>()
        .expect("button");
    button.emit_clicked();
    let event = wait_legacy_event(&legacy_events, "legacy event");
    assert_eq!(event.model_revision, 1);
    assert_eq!(event.action_id, ActionId::new("legacy.save"));
    assert_eq!(event.kind, luwe_sdk_controls::UserEventKind::Activated);
    legacy.destroy();

    let mut view = Control::bind_extended(
        ExtendedControlModel::Existing(button_model(
            "legacy",
            "legacy.save",
            "Save",
            Availability::Enabled,
        )),
        tokens(),
        accessibility(),
        10,
    )
    .expect("existing button binds through extended entry");
    let events = view.user_events();
    window.set_child(Some(view.widget()));
    drain_main_context();
    let error = view
        .update(
            ExtendedControlModel::Existing(button_model(
                "legacy",
                "legacy.save",
                "Changed",
                Availability::Disabled {
                    reason: "Nope".into(),
                },
            )),
            tokens(),
            accessibility(),
            10,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(view.model_revision(), 10);
    let button = named_widget(view.widget(), "focus:action:legacy.save")
        .downcast::<gtk4::Button>()
        .expect("button");
    assert_eq!(button.label().as_deref(), Some("Save"));
    button.emit_clicked();
    let event = wait_event(&events, "extended existing event");
    assert_eq!(event.model_revision, 10);
    assert_eq!(event.control_id, ControlId::new("legacy"));
    assert_eq!(event.action_id, ActionId::new("legacy.save"));
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::Existing(luwe_sdk_controls::UserEventKind::Activated)
    );
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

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
    let field_view = Control::bind_extended(
        ExtendedControlModel::FieldState(FieldStateModel {
            field,
            status: FieldStatus::Idle,
        }),
        tokens(),
        accessibility(),
        3,
    )
    .expect("field state binds");
    let field_events = field_view.user_events();
    window.set_child(Some(field_view.widget()));
    drain_main_context();
    let entry = named_widget(field_view.widget(), "focus:action:field.edit")
        .downcast::<gtk4::Entry>()
        .expect("entry");
    entry.set_text("changed");
    entry.emit_activate();
    let event = wait_event(&field_events, "field state event");
    assert_eq!(event.model_revision, 3);
    assert_eq!(event.control_id, ControlId::new("field.control"));
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::Existing(luwe_sdk_controls::UserEventKind::FieldEditRequested {
            value: "changed".into()
        })
    );
    field_view.destroy();
    view.destroy();
    window.destroy();
}

fn textarea_scenario() {
    let window = gtk4::Window::new();
    window.set_title(Some(HOST_TITLE));
    window.set_default_size(560, 420);
    let mut view = Control::bind_extended(
        ExtendedControlModel::Textarea(textarea_model("", 5, FieldStatus::Idle)),
        tokens(),
        accessibility(),
        1,
    )
    .expect("textarea binds");
    let events = view.user_events();
    window.set_child(Some(view.widget()));
    window.present();
    assert!(pump_until(Duration::from_secs(3), || window.is_mapped()));

    let text_view = named_widget(view.widget(), "focus:action:textarea.edit")
        .downcast::<gtk4::TextView>()
        .expect("textarea view");
    assert!(!text_view.accepts_tab());
    assert!(text_view.is_editable());
    assert!(text_view.is_sensitive());
    assert!(accessible_has_role(
        text_view.upcast_ref(),
        gtk4::AccessibleRole::TextBox
    ));
    assert!(accessible_has_property(
        text_view.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_MULTI_LINE
    ));
    assert!(accessible_boolean_property_is(
        text_view.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_REQUIRED,
        true
    ));
    let buffer = text_view.buffer();

    text_view.grab_focus();
    drain_main_context();
    focus_window(&window);
    xdotool(&["type", "--delay", "15", "a"]);
    let event = wait_event(&events, "first textarea event");
    assert_eq!(event.model_revision, 1);
    assert_eq!(event.action_id, ActionId::new("textarea.edit"));
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::TextEditRequested { value: "a".into() }
    );

    send_key(&window, "Return");
    let event = wait_event(&events, "newline event");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::TextEditRequested {
            value: "a\n".into()
        }
    );

    let mut end = buffer.end_iter();
    buffer.insert(&mut end, "月");
    let event = wait_event(&events, "multibyte event");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::TextEditRequested {
            value: "a\n月".into()
        }
    );
    let final_value = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    assert_eq!(final_value.len(), 5);

    // Pasted CRLF that normalizes to the current value produces no event.
    buffer.set_text("a\r\n月");
    pump_short();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    let normalized = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    assert_eq!(normalized, "a\n月");

    // One more byte or a rejected character is rejected as a whole edit.
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, "b");
    pump_short();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    let explanation = named_widget(view.widget(), "textarea-rejection");
    assert!(explanation.get_visible());
    assert!(contains_label(&explanation, "5 UTF-8 bytes"));
    assert!(contains_label(&explanation, "previous text is unchanged"));
    let restored = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    assert_eq!(restored, "a\n月");
    assert!(focused_name_under(view.widget()).is_some());

    // A valid edit clears the local explanation.
    buffer.set_text("a");
    pump_short();
    let event = wait_event(&events, "valid edit after rejection");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::TextEditRequested { value: "a".into() }
    );
    assert!(!named_widget(view.widget(), "textarea-rejection").get_visible());

    // Clearing moves focus back to the input and leaves no clear control.
    buffer.set_text("a\n");
    wait_event(&events, "buffer change before clear");
    send_key(&window, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:clear:textarea.control")
    }));
    send_key(&window, "Return");
    let event = wait_event(&events, "clear event");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::TextEditRequested {
            value: String::new()
        }
    );
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:action:textarea.edit")
    }));
    let clear = named_widget(view.widget(), "focus:clear:textarea.control")
        .downcast::<gtk4::Button>()
        .expect("clear button");
    assert!(!clear.is_sensitive());
    assert!(!clear.is_focusable());

    // Checking freezes the candidate and moves focus to the status heading.
    let text_view_widget = named_widget(view.widget(), "focus:action:textarea.edit");
    text_view_widget.grab_focus();
    drain_main_context();
    view.update(
        ExtendedControlModel::Textarea(textarea_model(
            "a",
            5,
            FieldStatus::Checking {
                text: "Validating draft".into(),
            },
        )),
        tokens(),
        accessibility(),
        2,
    )
    .expect("checking update");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:status")
    }));
    assert!(find_by_name(view.widget(), "focus:action:textarea.edit").is_none());
    assert!(find_by_name(view.widget(), "focus:clear:textarea.control").is_none());
    assert!(contains_label(view.widget(), "Checking: Validating draft"));

    // Invalid keeps the host error while allowing new edits.
    view.update(
        ExtendedControlModel::Textarea(textarea_model(
            "a",
            5,
            FieldStatus::Invalid {
                reason: "Too short".into(),
                correction: "Add more detail".into(),
            },
        )),
        tokens(),
        accessibility(),
        3,
    )
    .expect("invalid update");
    let text_view = named_widget(view.widget(), "focus:action:textarea.edit")
        .downcast::<gtk4::TextView>()
        .expect("textarea view");
    assert!(text_view.is_editable());
    assert!(contains_label(
        view.widget(),
        "Invalid: Too short. Add more detail"
    ));
    let buffer = text_view.buffer();
    buffer.set_text("ab");
    let event = wait_event(&events, "edit under host error");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::TextEditRequested { value: "ab".into() }
    );
    assert!(contains_label(
        view.widget(),
        "Invalid: Too short. Add more detail"
    ));

    // Validated is a host confirmation only, not an application action.
    view.update(
        ExtendedControlModel::Textarea(textarea_model(
            "ab",
            5,
            FieldStatus::Validated {
                text: "Looks good".into(),
            },
        )),
        tokens(),
        accessibility(),
        4,
    )
    .expect("validated update");
    assert!(contains_label(view.widget(), "Validated: Looks good"));
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Read-only and disabled show the value without an edit surface.
    for (revision, availability, expected_reason) in [
        (
            5,
            Availability::ReadOnly {
                reason: "Locked by host".into(),
            },
            "Read-only: Locked by host",
        ),
        (
            6,
            Availability::Disabled {
                reason: "Offline".into(),
            },
            "Unavailable: Offline",
        ),
    ] {
        let mut disabled = textarea_model("ab", 5, FieldStatus::Idle);
        disabled.availability = availability;
        view.update(
            ExtendedControlModel::Textarea(disabled),
            tokens(),
            accessibility(),
            revision,
        )
        .expect("availability update");
        assert!(find_by_name(view.widget(), "focus:action:textarea.edit").is_none());
        assert!(find_by_name(view.widget(), "focus:clear:textarea.control").is_none());
        assert!(contains_label(view.widget(), expected_reason));
        assert!(contains_label(view.widget(), "ab"));
    }
    view.destroy();

    // A fresh empty draft normalizes pasted CRLF into one event.
    let crlf_view = Control::bind_extended(
        ExtendedControlModel::Textarea(textarea_model("", 5, FieldStatus::Idle)),
        tokens(),
        accessibility(),
        1,
    )
    .expect("crlf textarea binds");
    let crlf_events = crlf_view.user_events();
    window.set_child(Some(crlf_view.widget()));
    drain_main_context();
    let text_view = named_widget(crlf_view.widget(), "focus:action:textarea.edit")
        .downcast::<gtk4::TextView>()
        .expect("textarea view");
    text_view.buffer().set_text("a\r\n月");
    let event = wait_event(&crlf_events, "normalized paste event");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::TextEditRequested {
            value: "a\n月".into()
        }
    );
    assert!(matches!(crlf_events.try_recv(), Err(TryRecvError::Empty)));
    crlf_view.destroy();
    window.destroy();
}

fn checkbox_scenario() {
    let window = gtk4::Window::new();
    window.set_title(Some(HOST_TITLE));
    window.set_default_size(520, 360);
    let mut view = Control::bind_extended(
        ExtendedControlModel::Checkbox(checkbox_model(false, Availability::Enabled)),
        tokens(),
        accessibility(),
        1,
    )
    .expect("checkbox binds");
    let events = view.user_events();
    window.set_child(Some(view.widget()));
    window.present();
    assert!(pump_until(Duration::from_secs(3), || window.is_mapped()));

    let check = named_widget(view.widget(), "focus:action:checkbox.toggle")
        .downcast::<gtk4::CheckButton>()
        .expect("check button");
    assert!(accessible_has_role(
        check.upcast_ref(),
        gtk4::AccessibleRole::Checkbox
    ));
    assert!(accessible_state_is(
        check.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
        0
    ));
    assert!(accessible_description_matches(
        check.upcast_ref(),
        "Shown in the summary"
    ));
    assert!(check.is_sensitive());
    assert!(check.is_focusable());

    check.grab_focus();
    drain_main_context();
    focus_window(&window);
    xdotool(&["keydown", "space"]);
    pump_until(Duration::from_millis(700), || false);
    xdotool(&["keyup", "space"]);
    drain_main_context();
    let event = wait_event(&events, "space toggle event");
    assert_eq!(event.model_revision, 1);
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CheckRequested { desired: true }
    );
    pump_short();
    assert!(
        matches!(events.try_recv(), Err(TryRecvError::Empty)),
        "auto-repeat must not toggle more than once"
    );

    // A pointer activation after release toggles back to false.
    click_widget(&window, check.upcast_ref());
    let event = wait_event(&events, "pointer toggle event");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CheckRequested { desired: false }
    );
    pump_short();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Host writeback updates the visible candidate without emitting an event.
    view.update(
        ExtendedControlModel::Checkbox(checkbox_model(true, Availability::Enabled)),
        tokens(),
        accessibility(),
        2,
    )
    .expect("checked writeback");
    let check = named_widget(view.widget(), "focus:action:checkbox.toggle")
        .downcast::<gtk4::CheckButton>()
        .expect("check button");
    assert!(check.is_active());
    assert!(accessible_state_is(
        check.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
        1
    ));
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Explicit apply is a separate B1 intention, not a checkbox write.
    let apply = Control::bind(
        button_model("apply", "apply.commit", "Apply", Availability::Enabled),
        tokens(),
        accessibility(),
        1,
    )
    .expect("apply button binds");
    let apply_events = apply.user_events();
    let apply_button = named_widget(apply.widget(), "focus:action:apply.commit")
        .downcast::<gtk4::Button>()
        .expect("apply button");
    apply_button.emit_clicked();
    let event = wait_legacy_event(&apply_events, "apply event");
    assert_eq!(event.kind, luwe_sdk_controls::UserEventKind::Activated);
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    apply.destroy();

    for (revision, availability, expected) in [
        (
            3,
            Availability::ReadOnly {
                reason: "Locked".into(),
            },
            "Read-only: Locked",
        ),
        (
            4,
            Availability::Disabled {
                reason: "Offline".into(),
            },
            "Unavailable: Offline",
        ),
    ] {
        view.update(
            ExtendedControlModel::Checkbox(checkbox_model(true, availability)),
            tokens(),
            accessibility(),
            revision,
        )
        .expect("availability update");
        let check = named_widget(view.widget(), "focus:action:checkbox.toggle")
            .downcast::<gtk4::CheckButton>()
            .expect("check button");
        assert!(!check.is_sensitive());
        assert!(!check.is_focusable());
        assert!(contains_label(view.widget(), expected));
        assert!(accessible_description_matches(
            check.upcast_ref(),
            &format!("Shown in the summary {expected}")
        ));
        check.set_active(false);
        pump_short();
        assert!(
            check.is_active(),
            "non-editable checkbox must revert writes"
        );
        assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    }
    view.destroy();
    window.destroy();
}

fn slider_scenario() {
    let window = gtk4::Window::new();
    window.set_title(Some(HOST_TITLE));
    // With 12px track insets this leaves a 520px track, so the 42.5% tied
    // position lands on an exact integer pixel for the real X pointer click.
    window.set_default_size(544, 420);
    let mut view = Control::bind_extended(
        ExtendedControlModel::Slider(slider_model(40, 40, Direction::Ltr, Availability::Enabled)),
        tokens(),
        accessibility(),
        1,
    )
    .expect("slider binds");
    let events = view.user_events();
    window.set_child(Some(view.widget()));
    window.present();
    assert!(pump_until(Duration::from_secs(3), || window.is_mapped()));

    let area = named_widget(view.widget(), "focus:action:slider.adjust")
        .downcast::<gtk4::DrawingArea>()
        .expect("slider area");
    assert!(accessible_has_role(
        area.upcast_ref(),
        gtk4::AccessibleRole::Slider
    ));
    assert!(accessible_has_property(
        area.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_VALUE_MIN
    ));
    assert!(accessible_has_property(
        area.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_VALUE_MAX
    ));
    assert!(accessible_has_property(
        area.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_VALUE_NOW
    ));
    let candidate_label = named_widget(view.widget(), "slider-candidate-readout")
        .downcast::<gtk4::Label>()
        .expect("candidate readout");
    let actual_label = named_widget(view.widget(), "slider-actual-readout")
        .downcast::<gtk4::Label>()
        .expect("actual readout");
    assert_eq!(candidate_label.text(), "Candidate: 40 %");
    assert_eq!(actual_label.text(), "Actual: 40 %");
    assert!(contains_label(view.widget(), "Range: 0–100 %, step 5"));

    area.grab_focus();
    drain_main_context();
    send_key(&window, "Up");
    let event = wait_event(&events, "slider up event");
    assert_eq!(event.model_revision, 1);
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::SliderValueRequested { value: 45 }
    );
    assert_eq!(candidate_label.text(), "Candidate: 45 %");
    assert_eq!(actual_label.text(), "Actual: 40 %");

    send_key(&window, "End");
    assert_eq!(
        wait_event(&events, "slider end event").kind,
        ExtendedUserEventKind::SliderValueRequested { value: 100 }
    );
    send_key(&window, "End");
    pump_short();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    send_key(&window, "Home");
    assert_eq!(
        wait_event(&events, "slider home event").kind,
        ExtendedUserEventKind::SliderValueRequested { value: 0 }
    );
    send_key(&window, "Right");
    assert_eq!(
        wait_event(&events, "slider right event").kind,
        ExtendedUserEventKind::SliderValueRequested { value: 5 }
    );

    // Pointer release at 42.5% takes the larger tied step.
    let bounds = live_bounds(&window, area.upcast_ref());
    let track = f64::from(bounds.width()) - 24.0;
    click_widget_relative_x(&window, area.upcast_ref(), 12.0 + track * 0.425);
    let event = wait_event(&events, "slider pointer event");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::SliderValueRequested { value: 45 }
    );
    assert_eq!(candidate_label.text(), "Candidate: 45 %");

    // RTL mirrors the track direction for keys and pointer mapping.
    view.update(
        ExtendedControlModel::Slider(slider_model(45, 0, Direction::Rtl, Availability::Enabled)),
        tokens(),
        accessibility(),
        2,
    )
    .expect("rtl update");
    let area = named_widget(view.widget(), "focus:action:slider.adjust")
        .downcast::<gtk4::DrawingArea>()
        .expect("slider area");
    area.grab_focus();
    drain_main_context();
    send_key(&window, "Left");
    assert_eq!(
        wait_event(&events, "rtl slider left event").kind,
        ExtendedUserEventKind::SliderValueRequested { value: 5 }
    );
    send_key(&window, "Right");
    assert_eq!(
        wait_event(&events, "rtl slider right event").kind,
        ExtendedUserEventKind::SliderValueRequested { value: 0 }
    );
    let bounds = live_bounds(&window, area.upcast_ref());
    let track = f64::from(bounds.width()) - 24.0;
    click_widget_relative_x(&window, area.upcast_ref(), 12.0 + track * 0.425);
    let event = wait_event(&events, "rtl pointer event");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::SliderValueRequested { value: 60 }
    );

    for (revision, bad_model) in [
        (
            3,
            SliderModel {
                step: 0,
                ..slider_model(45, 60, Direction::Ltr, Availability::Enabled)
            },
        ),
        (
            4,
            SliderModel {
                maximum: 98,
                ..slider_model(45, 60, Direction::Ltr, Availability::Enabled)
            },
        ),
    ] {
        let error = view
            .update(
                ExtendedControlModel::Slider(bad_model),
                tokens(),
                accessibility(),
                revision,
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(view.model_revision(), 2);
        assert_eq!(
            named_widget(view.widget(), "slider-candidate-readout")
                .downcast::<gtk4::Label>()
                .unwrap()
                .text(),
            "Candidate: 60 %"
        );
        assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    }

    for (revision, availability, expected) in [
        (
            3,
            Availability::ReadOnly {
                reason: "Locked".into(),
            },
            "Read-only: Locked",
        ),
        (
            4,
            Availability::Disabled {
                reason: "Offline".into(),
            },
            "Unavailable: Offline",
        ),
    ] {
        view.update(
            ExtendedControlModel::Slider(slider_model(45, 60, Direction::Ltr, availability)),
            tokens(),
            accessibility(),
            revision,
        )
        .expect("slider availability update");
        let area = named_widget(view.widget(), "focus:action:slider.adjust")
            .downcast::<gtk4::DrawingArea>()
            .expect("slider area");
        assert!(!area.is_sensitive());
        assert!(!area.is_focusable());
        assert!(contains_label(view.widget(), expected));
        let bounds = live_bounds(&window, area.upcast_ref());
        let track = f64::from(bounds.width()) - 24.0;
        click_widget_relative_x(&window, area.upcast_ref(), 12.0 + track * 0.8);
        pump_short();
        assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    }
    view.destroy();
    window.destroy();
}

fn collection_scenario() {
    let window = gtk4::Window::new();
    window.set_title(Some("luwe-extended-collection"));
    window.set_default_size(360, 640);
    let mut view = Control::bind_extended(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("a", "Alpha"), ("b", "Beta"), ("c", "Gamma")]),
            &[],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        1,
    )
    .expect("collection binds");
    let events = view.user_events();
    window.set_child(Some(view.widget()));
    window.present();
    assert!(pump_until(Duration::from_secs(3), || window.is_mapped()));

    let heading = named_widget(view.widget(), "focus:heading");
    heading.grab_focus();
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:a")
    }));
    assert!(accessible_state_is(
        &named_widget(view.widget(), "focus:collection-item:a"),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
        0
    ));
    let count_label = named_widget(view.widget(), "collection-selection-status");
    assert!(contains_label(&count_label, "0 selected"));
    assert!(!accessible_has_role(
        &count_label,
        gtk4::AccessibleRole::Status
    ));

    focus_window(&window);
    xdotool(&["key", "--clearmodifiers", "space"]);
    let event = wait_event(&events, "space selection event");
    assert_eq!(event.model_revision, 1);
    assert_eq!(event.action_id, ActionId::new("collection.select"));
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionSelectionRequested {
            selected_item_ids: vec![ItemId::new("a")],
            item_id: ItemId::new("a"),
        }
    );
    assert_eq!(
        named_widget(view.widget(), "collection-selection-status")
            .downcast::<gtk4::Label>()
            .unwrap()
            .text(),
        "0 selected"
    );

    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("a", "Alpha"), ("b", "Beta"), ("c", "Gamma")]),
            &["a"],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        2,
    )
    .expect("selection writeback");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:a")
    }));
    let count_label = named_widget(view.widget(), "collection-selection-status");
    assert!(contains_label(&count_label, "1 selected"));
    assert!(accessible_has_role(
        &count_label,
        gtk4::AccessibleRole::Status
    ));
    assert!(accessible_state_is(
        &named_widget(view.widget(), "focus:collection-item:a"),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
        1
    ));

    send_key(&window, "Down");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:b")
    }));
    pump_short();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    send_key(&window, "space");
    let event = wait_event(&events, "second space selection");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionSelectionRequested {
            selected_item_ids: vec![ItemId::new("a"), ItemId::new("b")],
            item_id: ItemId::new("b"),
        }
    );
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("a", "Alpha"), ("b", "Beta"), ("c", "Gamma")]),
            &["a", "b"],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        3,
    )
    .expect("two selection writeback");
    assert!(contains_label(
        &named_widget(view.widget(), "collection-selection-status"),
        "2 selected"
    ));

    let row_b = named_widget(view.widget(), "focus:collection-item:b");
    ctrl_click_widget(&window, &row_b);
    let event = wait_event(&events, "ctrl click removes b");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionSelectionRequested {
            selected_item_ids: vec![ItemId::new("a")],
            item_id: ItemId::new("b"),
        }
    );
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("a", "Alpha"), ("b", "Beta"), ("c", "Gamma")]),
            &["a"],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        4,
    )
    .expect("ctrl off writeback");
    let row_b = named_widget(view.widget(), "focus:collection-item:b");
    ctrl_click_widget(&window, &row_b);
    let event = wait_event(&events, "ctrl click adds b");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionSelectionRequested {
            selected_item_ids: vec![ItemId::new("a"), ItemId::new("b")],
            item_id: ItemId::new("b"),
        }
    );
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("a", "Alpha"), ("b", "Beta"), ("c", "Gamma")]),
            &["a", "b"],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        5,
    )
    .expect("ctrl on writeback");

    // A plain click replaces the selection with the hit item.
    let row_c = named_widget(view.widget(), "focus:collection-item:c");
    click_widget(&window, &row_c);
    let event = wait_event(&events, "plain click replaces selection");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionSelectionRequested {
            selected_item_ids: vec![ItemId::new("c")],
            item_id: ItemId::new("c"),
        }
    );
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("a", "Alpha"), ("b", "Beta"), ("c", "Gamma")]),
            &["a", "b"],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        6,
    )
    .expect("restore two selection");
    assert!(contains_label(
        &named_widget(view.widget(), "collection-selection-status"),
        "2 selected"
    ));
    drain_main_context();
    pump_short();

    // Switching to grid keeps both IDs selected and does not re-announce count.
    let row_b = named_widget(view.widget(), "focus:collection-item:b");
    row_b.grab_focus();
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:b")
    }));
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("a", "Alpha"), ("b", "Beta"), ("c", "Gamma")]),
            &["a", "b"],
            SelectionMode::Multiple,
            ViewMode::Grid,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        7,
    )
    .expect("grid update");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:b")
    }));
    let count_label = named_widget(view.widget(), "collection-selection-status");
    assert!(contains_label(&count_label, "2 selected"));
    assert!(!accessible_has_role(
        &count_label,
        gtk4::AccessibleRole::Status
    ));
    assert!(accessible_state_is(
        &named_widget(view.widget(), "focus:collection-item:a"),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
        1
    ));
    assert!(accessible_state_is(
        &named_widget(view.widget(), "focus:collection-item:b"),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
        1
    ));

    send_key(&window, "Left");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:a")
    }));
    send_key(&window, "Right");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:b")
    }));
    send_key(&window, "Down");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:c")
    }));
    send_key(&window, "Down");
    pump_short();
    assert_eq!(
        focused_name_under(view.widget()).as_deref(),
        Some("focus:collection-item:c")
    );
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // A sorted snapshot keeps the focused ID and both selected IDs.
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("c", "Gamma"), ("b", "Beta"), ("a", "Alpha")]),
            &["b", "a"],
            SelectionMode::Multiple,
            ViewMode::Grid,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        8,
    )
    .expect("sorted grid snapshot");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:c")
    }));
    assert!(accessible_state_is(
        &named_widget(view.widget(), "focus:collection-item:b"),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
        1
    ));
    assert!(accessible_state_is(
        &named_widget(view.widget(), "focus:collection-item:a"),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
        1
    ));
    send_key(&window, "Right");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:b")
    }));
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Removing a from the result drops its selection and does not restore it
    // when the same ID reappears.
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("c", "Gamma"), ("b", "Beta")]),
            &["b"],
            SelectionMode::Multiple,
            ViewMode::Grid,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        9,
    )
    .expect("remove item snapshot");
    assert!(find_by_name(view.widget(), "focus:collection-item:a").is_none());
    assert!(contains_label(
        &named_widget(view.widget(), "collection-selection-status"),
        "1 selected"
    ));
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("c", "Gamma"), ("b", "Beta"), ("a", "Alpha")]),
            &["b"],
            SelectionMode::Multiple,
            ViewMode::Grid,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        10,
    )
    .expect("re-add item snapshot");
    assert!(accessible_state_is(
        &named_widget(view.widget(), "focus:collection-item:a"),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
        0
    ));
    assert!(accessible_state_is(
        &named_widget(view.widget(), "focus:collection-item:b"),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
        1
    ));

    // Menu targets: selected item, unselected item, and blank/collection.
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("c", "Gamma"), ("b", "Beta"), ("a", "Alpha")]),
            &["b", "a"],
            SelectionMode::Multiple,
            ViewMode::Grid,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        11,
    )
    .expect("menu snapshot");
    let row_b = named_widget(view.widget(), "focus:collection-item:b");
    right_click_widget(&window, &row_b);
    let event = wait_event(&events, "menu on selected item");
    assert_eq!(event.action_id, ActionId::new("collection.menu"));
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionMenuRequested {
            origin: MenuOrigin::Item(ItemId::new("b")),
            target: MenuTarget::Items(vec![ItemId::new("b"), ItemId::new("a")]),
        }
    );
    assert_eq!(
        focused_name_under(view.widget()).as_deref(),
        Some("focus:collection-item:b")
    );
    let row_c = named_widget(view.widget(), "focus:collection-item:c");
    right_click_widget(&window, &row_c);
    let event = wait_event(&events, "menu on unselected item");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionMenuRequested {
            origin: MenuOrigin::Item(ItemId::new("c")),
            target: MenuTarget::Items(vec![ItemId::new("c")]),
        }
    );
    let heading = named_widget(view.widget(), "focus:heading");
    right_click_widget(&window, &heading);
    let event = wait_event(&events, "menu on blank area");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionMenuRequested {
            origin: MenuOrigin::Collection,
            target: MenuTarget::Collection,
        }
    );

    let row_b = named_widget(view.widget(), "focus:collection-item:b");
    row_b.grab_focus();
    drain_main_context();
    send_key(&window, "shift+F10");
    let event = wait_event(&events, "shift+f10 menu");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionMenuRequested {
            origin: MenuOrigin::Item(ItemId::new("b")),
            target: MenuTarget::Items(vec![ItemId::new("b"), ItemId::new("a")]),
        }
    );
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    heading.grab_focus();
    drain_main_context();
    send_key(&window, "shift+F10");
    let event = wait_event(&events, "title menu");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionMenuRequested {
            origin: MenuOrigin::Collection,
            target: MenuTarget::Collection,
        }
    );
    send_key(&window, "Escape");
    pump_short();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Loading and failed never reuse rows or emit menu events.
    for (revision, state, text) in [
        (
            12,
            CollectionState::Loading {
                text: "Loading files".into(),
            },
            "Loading files",
        ),
        (
            13,
            CollectionState::Failed {
                reason: "Read failed".into(),
            },
            "Read failed",
        ),
    ] {
        view.update(
            ExtendedControlModel::CollectionView(collection_model(
                vec![],
                &[],
                SelectionMode::Multiple,
                ViewMode::List,
                state,
            )),
            tokens(),
            accessibility(),
            revision,
        )
        .expect("non-ready state");
        assert_eq!(
            count_by_name_prefix(view.widget(), "focus:collection-item:"),
            0
        );
        assert!(contains_label(view.widget(), text));
        assert!(pump_until(Duration::from_secs(2), || {
            focused_name_under(view.widget()).as_deref() == Some("focus:heading")
        }));
        send_key(&window, "shift+F10");
        pump_short();
        assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    }

    // An available empty collection still opens the collection menu.
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            vec![],
            &[],
            SelectionMode::Multiple,
            ViewMode::List,
            CollectionState::Empty {
                text: "No matches".into(),
            },
        )),
        tokens(),
        accessibility(),
        14,
    )
    .expect("empty state");
    assert!(contains_label(view.widget(), "No matches"));
    let heading = named_widget(view.widget(), "focus:heading");
    heading.grab_focus();
    drain_main_context();
    send_key(&window, "shift+F10");
    let event = wait_event(&events, "empty collection menu");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionMenuRequested {
            origin: MenuOrigin::Collection,
            target: MenuTarget::Collection,
        }
    );

    // A disabled group renders reasons but emits no selection or menu events.
    let mut disabled = collection_model(
        collection_items(&[("a", "Alpha"), ("b", "Beta")]),
        &[],
        SelectionMode::Multiple,
        ViewMode::List,
        CollectionState::Ready,
    );
    disabled.availability = Availability::Disabled {
        reason: "Offline".into(),
    };
    view.update(
        ExtendedControlModel::CollectionView(disabled),
        tokens(),
        accessibility(),
        15,
    )
    .expect("disabled collection");
    assert!(contains_label(view.widget(), "Unavailable: Offline"));
    let row_a = named_widget(view.widget(), "focus:collection-item:a");
    assert!(!row_a.is_sensitive());
    assert!(!row_a.is_focusable());
    let heading = named_widget(view.widget(), "focus:heading");
    heading.grab_focus();
    drain_main_context();
    send_key(&window, "shift+F10");
    right_click_widget(&window, &row_a);
    pump_short();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Single mode rejects two selected IDs and then accepts one.
    let error = view
        .update(
            ExtendedControlModel::CollectionView(collection_model(
                collection_items(&[("a", "Alpha"), ("b", "Beta")]),
                &["a", "b"],
                SelectionMode::Single,
                ViewMode::List,
                CollectionState::Ready,
            )),
            tokens(),
            accessibility(),
            16,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(view.model_revision(), 15);
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            collection_items(&[("a", "Alpha"), ("b", "Beta")]),
            &["a"],
            SelectionMode::Single,
            ViewMode::List,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        16,
    )
    .expect("single selection accepted");
    pump_short();
    let row_b = named_widget(view.widget(), "focus:collection-item:b");
    row_b.grab_focus();
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:b")
    }));
    send_key(&window, "space");
    let event = wait_event(&events, "single space selection");
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::CollectionSelectionRequested {
            selected_item_ids: vec![ItemId::new("b")],
            item_id: ItemId::new("b"),
        }
    );

    // Grid vertical navigation skips a row where every item is disabled.
    let disabled_row_items = vec![
        CollectionItem {
            item_id: ItemId::new("a"),
            name: "Alpha".into(),
            details: Some("Text document".into()),
            availability: Availability::Enabled,
        },
        CollectionItem {
            item_id: ItemId::new("b"),
            name: "Beta".into(),
            details: Some("Text document".into()),
            availability: Availability::Enabled,
        },
        CollectionItem {
            item_id: ItemId::new("c"),
            name: "Gamma".into(),
            details: Some("Text document".into()),
            availability: Availability::Disabled {
                reason: "Locked".into(),
            },
        },
        CollectionItem {
            item_id: ItemId::new("d"),
            name: "Delta".into(),
            details: Some("Text document".into()),
            availability: Availability::Disabled {
                reason: "Locked".into(),
            },
        },
        CollectionItem {
            item_id: ItemId::new("e"),
            name: "Epsilon".into(),
            details: Some("Text document".into()),
            availability: Availability::Enabled,
        },
        CollectionItem {
            item_id: ItemId::new("f"),
            name: "Zeta".into(),
            details: Some("Text document".into()),
            availability: Availability::Enabled,
        },
    ];
    view.update(
        ExtendedControlModel::CollectionView(collection_model(
            disabled_row_items,
            &[],
            SelectionMode::Multiple,
            ViewMode::Grid,
            CollectionState::Ready,
        )),
        tokens(),
        accessibility(),
        17,
    )
    .expect("grid with fully disabled row");
    pump_short();
    let row_a = named_widget(view.widget(), "focus:collection-item:a");
    row_a.grab_focus();
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:a")
    }));
    send_key(&window, "Down");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:e")
    }));
    send_key(&window, "Up");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:a")
    }));
    send_key(&window, "Right");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:b")
    }));
    send_key(&window, "Down");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:f")
    }));
    send_key(&window, "Up");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(view.widget()).as_deref() == Some("focus:collection-item:b")
    }));
    pump_short();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    view.destroy();
    window.destroy();
}

fn combination_scenario() {
    // N2/N3: existing B1 controls in host tabs and breadcrumb layouts only
    // emit on explicit activation; pure focus movement stays silent.
    let window = gtk4::Window::new();
    window.set_title(Some("luwe-combination-host"));
    window.set_default_size(640, 420);
    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    let tabs = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    let files_tab = Control::bind(
        button_model("tab.files", "tab.files", "Files", Availability::Enabled),
        tokens(),
        accessibility(),
        1,
    )
    .unwrap();
    let props_tab = Control::bind(
        button_model(
            "tab.props",
            "tab.props",
            "Properties",
            Availability::Enabled,
        ),
        tokens(),
        accessibility(),
        1,
    )
    .unwrap();
    let tab_files_events = files_tab.user_events();
    let tab_props_events = props_tab.user_events();
    tabs.append(files_tab.widget());
    tabs.append(props_tab.widget());
    layout.append(&tabs);

    let crumb = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    let ancestor = Control::bind(
        button_model("crumb.home", "crumb.home", "Home", Availability::Enabled),
        tokens(),
        accessibility(),
        1,
    )
    .unwrap();
    let ancestor_events = ancestor.user_events();
    crumb.append(ancestor.widget());
    let current = gtk4::Label::new(Some("Projects"));
    crumb.append(&current);
    layout.append(&crumb);

    let outside = Control::bind(
        button_model("outside", "outside.open", "Outside", Availability::Enabled),
        tokens(),
        accessibility(),
        1,
    )
    .unwrap();
    layout.append(outside.widget());
    window.set_child(Some(&layout));
    window.present();
    assert!(pump_until(Duration::from_secs(3), || window.is_mapped()));

    let files_button = named_widget(files_tab.widget(), "focus:action:tab.files")
        .downcast::<gtk4::Button>()
        .unwrap();
    files_button.grab_focus();
    drain_main_context();
    send_key(&window, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:tab.props")
    }));
    assert!(matches!(
        tab_files_events.try_recv(),
        Err(TryRecvError::Empty)
    ));
    assert!(matches!(
        tab_props_events.try_recv(),
        Err(TryRecvError::Empty)
    ));
    send_key(&window, "Return");
    assert_eq!(
        wait_legacy_event(&tab_props_events, "tab props activation").action_id,
        ActionId::new("tab.props")
    );
    assert!(matches!(
        tab_files_events.try_recv(),
        Err(TryRecvError::Empty)
    ));

    let ancestor_button = named_widget(ancestor.widget(), "focus:action:crumb.home")
        .downcast::<gtk4::Button>()
        .unwrap();
    ancestor_button.grab_focus();
    drain_main_context();
    send_key(&window, "Return");
    assert_eq!(
        wait_legacy_event(&ancestor_events, "ancestor activation").action_id,
        ActionId::new("crumb.home")
    );
    assert!(!current.is_focusable());

    // N4 menu commands in a host popover: disabled commands stay readable
    // and inert; Escape closes with no business event.
    let anchor = Control::bind(
        button_model(
            "anchor",
            "anchor.open",
            "More actions",
            Availability::Enabled,
        ),
        tokens(),
        accessibility(),
        1,
    )
    .unwrap();
    let anchor_events = anchor.user_events();
    layout.append(anchor.widget());
    let copy = Control::bind(
        button_model("cmd.copy", "cmd.copy", "Copy", Availability::Enabled),
        tokens(),
        accessibility(),
        1,
    )
    .unwrap();
    let delete = Control::bind(
        button_model(
            "cmd.delete",
            "cmd.delete",
            "Delete",
            Availability::Disabled {
                reason: "No permission".into(),
            },
        ),
        tokens(),
        accessibility(),
        1,
    )
    .unwrap();
    let copy_events = copy.user_events();
    let delete_events = delete.user_events();
    let popover_content = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    popover_content.append(&gtk4::Label::new(Some("Actions")));
    popover_content.append(copy.widget());
    popover_content.append(delete.widget());
    let popover = gtk4::Popover::new();
    popover.set_autohide(true);
    popover.set_child(Some(&popover_content));
    popover.set_parent(anchor.widget());
    drain_main_context();

    let popover_controller = gtk4::EventControllerKey::new();
    popover_controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let popover_weak = popover.downgrade();
    let anchor_weak = named_widget(anchor.widget(), "focus:action:anchor.open").downgrade();
    popover_controller.connect_key_pressed(move |_, key, _, _| {
        if key == gtk4::gdk::Key::Escape {
            if let Some(popover) = popover_weak.upgrade() {
                popover.popdown();
            }
            if let Some(anchor) = anchor_weak.upgrade() {
                anchor.grab_focus();
            }
            gtk4::glib::Propagation::Stop
        } else {
            gtk4::glib::Propagation::Proceed
        }
    });
    popover.add_controller(popover_controller);

    popover.popup();
    drain_main_context();
    assert!(popover.is_visible());
    assert!(matches!(anchor_events.try_recv(), Err(TryRecvError::Empty)));
    let copy_button = named_widget(copy.widget(), "focus:action:cmd.copy")
        .downcast::<gtk4::Button>()
        .unwrap();
    copy_button.grab_focus();
    drain_main_context();
    let delete_button = named_widget(delete.widget(), "focus:action:cmd.delete")
        .downcast::<gtk4::Button>()
        .unwrap();
    assert!(!delete_button.is_sensitive());
    assert!(
        !delete_button.grab_focus(),
        "a disabled command cannot take focus"
    );
    assert_eq!(
        focus_name(&window).as_deref(),
        Some("focus:action:cmd.copy")
    );
    assert!(contains_label(delete.widget(), "No permission"));
    delete_button.emit_clicked();
    pump_short();
    assert!(matches!(delete_events.try_recv(), Err(TryRecvError::Empty)));
    // Non-modal popover content does not trap focus in the host window.
    let outside_button = named_widget(outside.widget(), "focus:action:outside.open")
        .downcast::<gtk4::Button>()
        .unwrap();
    outside_button.grab_focus();
    drain_main_context();
    assert_eq!(
        focus_name(&window).as_deref(),
        Some("focus:action:outside.open")
    );
    copy_button.grab_focus();
    drain_main_context();
    send_key(&window, "Escape");
    assert!(pump_until(Duration::from_secs(2), || !popover.is_visible()));
    assert_eq!(
        focus_name(&window).as_deref(),
        Some("focus:action:anchor.open")
    );
    assert!(matches!(copy_events.try_recv(), Err(TryRecvError::Empty)));
    assert!(matches!(anchor_events.try_recv(), Err(TryRecvError::Empty)));

    popover.popup();
    drain_main_context();
    let copy_button = named_widget(copy.widget(), "focus:action:cmd.copy")
        .downcast::<gtk4::Button>()
        .unwrap();
    copy_button.grab_focus();
    drain_main_context();
    send_key(&window, "Return");
    assert_eq!(
        wait_legacy_event(&copy_events, "copy command activation").action_id,
        ActionId::new("cmd.copy")
    );
    assert!(matches!(delete_events.try_recv(), Err(TryRecvError::Empty)));
    popover.popdown();
    popover.unparent();
    copy.destroy();
    delete.destroy();
    anchor.destroy();
    outside.destroy();
    ancestor.destroy();
    files_tab.destroy();
    props_tab.destroy();
    window.destroy();

    // N10: an extended Existing confirmation keeps the safe-first modal focus
    // trap, maps Escape to the safe action, and restores the trigger.
    let host = gtk4::Window::new();
    host.set_title(Some("luwe-extended-dialog-host"));
    host.set_default_size(520, 420);
    let mut dialog_view = Control::bind_extended(
        ExtendedControlModel::Existing(button_model(
            "dialog.control",
            "dialog.open",
            "Open dialog",
            Availability::Enabled,
        )),
        tokens(),
        accessibility(),
        1,
    )
    .expect("host trigger binds");
    let dialog_events = dialog_view.user_events();
    host.set_child(Some(dialog_view.widget()));
    host.present();
    assert!(pump_until(Duration::from_secs(3), || host.is_mapped()));
    let trigger = named_widget(dialog_view.widget(), "focus:action:dialog.open")
        .downcast::<gtk4::Button>()
        .unwrap();
    trigger.grab_focus();
    drain_main_context();

    let confirmation = ControlModel::ConfirmationDialog(ConfirmationDialog {
        control_id: ControlId::new("dialog.control"),
        title: "Remove the item?".into(),
        body: "This cannot be undone.".into(),
        confirm_action: ActionSpec {
            id: ActionId::new("dialog.confirm"),
            label: "Remove".into(),
            primary: true,
            availability: Availability::Enabled,
        },
        cancel_action: ActionSpec {
            id: ActionId::new("dialog.cancel"),
            label: "Cancel".into(),
            primary: false,
            availability: Availability::Enabled,
        },
        confirm_enabled: true,
        direction: Direction::Ltr,
    });
    dialog_view
        .update(
            ExtendedControlModel::Existing(confirmation),
            tokens(),
            accessibility(),
            2,
        )
        .expect("confirmation opens");
    let mut modal = None;
    assert!(pump_until(Duration::from_secs(3), || {
        modal = modal_dialog(&host);
        modal.is_some()
    }));
    let modal = modal.expect("modal confirmation");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&modal).as_deref() == Some("focus:action:dialog.cancel")
    }));
    send_key(&modal, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&modal).as_deref() == Some("focus:action:dialog.confirm")
    }));
    send_key(&modal, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&modal).as_deref() == Some("focus:action:dialog.cancel")
    }));
    send_key(&modal, "Escape");
    let event = wait_event(&dialog_events, "escape emits safe action");
    assert_eq!(event.model_revision, 2);
    assert_eq!(event.action_id, ActionId::new("dialog.cancel"));
    assert_eq!(
        event.kind,
        ExtendedUserEventKind::Existing(luwe_sdk_controls::UserEventKind::Activated)
    );
    pump_short();
    assert!(matches!(dialog_events.try_recv(), Err(TryRecvError::Empty)));

    dialog_view
        .update(
            ExtendedControlModel::Existing(button_model(
                "dialog.control",
                "dialog.open",
                "Open dialog",
                Availability::Enabled,
            )),
            tokens(),
            accessibility(),
            3,
        )
        .expect("dialog closes");
    assert!(pump_until(Duration::from_secs(2), || modal_dialog(&host).is_none()));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&host).as_deref() == Some("focus:action:dialog.open")
    }));
    assert!(matches!(dialog_events.try_recv(), Err(TryRecvError::Empty)));
    dialog_view.destroy();
    host.destroy();
}

struct SubmitRecord {
    view_id: u64,
    field_id: ControlId,
    submit_action_id: ActionId,
    revision: i64,
    matched: bool,
}

fn password_model(state: PasswordState) -> PasswordModel {
    PasswordModel {
        field_id: ControlId::new("password.field"),
        submit_action_id: ActionId::new("password.submit"),
        name: "Password".into(),
        help: Some("Used for this sign-in only".into()),
        state,
    }
}

fn password_scenario() {
    let window = gtk4::Window::new();
    window.set_title(Some("luwe-password-host"));
    window.set_default_size(520, 420);

    // Invalid models and revisions are rejected with stable non-secret codes.
    let reject = |model: PasswordModel, revision: i64| {
        PasswordBinding::bind(model, tokens(), accessibility(), revision, |_| {})
            .err()
            .expect("invalid binding must fail")
    };
    assert_eq!(
        reject(password_model(PasswordState::Editable), -1).code,
        PasswordErrorCode::InvalidArgument
    );
    let mut empty_name = password_model(PasswordState::Editable);
    empty_name.name.clear();
    assert_eq!(
        reject(empty_name, 1).code,
        PasswordErrorCode::InvalidArgument
    );
    for state in [
        PasswordState::Checking {
            text: String::new(),
        },
        PasswordState::Error {
            reason: String::new(),
        },
        PasswordState::ReadOnly {
            reason: String::new(),
        },
        PasswordState::Disabled {
            reason: String::new(),
        },
    ] {
        assert_eq!(
            reject(password_model(state), 1).code,
            PasswordErrorCode::InvalidArgument
        );
    }
    let mut echoing = password_model(PasswordState::Editable);
    echoing.name = "TOP-SECRET-NAME".into();
    echoing.state = PasswordState::Checking {
        text: String::new(),
    };
    let error = reject(echoing, 1);
    assert_eq!(error.code, PasswordErrorCode::InvalidArgument);
    assert!(!error.diagnostic.contains("TOP-SECRET-NAME"));

    let expected = Rc::new(RefCell::new(Vec::<u8>::new()));
    let records = Rc::new(RefCell::new(Vec::<SubmitRecord>::new()));
    let expected_in_handler = Rc::clone(&expected);
    let records_in_handler = Rc::clone(&records);
    let mut binding = PasswordBinding::bind(
        password_model(PasswordState::Editable),
        tokens(),
        accessibility(),
        10,
        move |submission| {
            let matched = submission.secret.as_bytes() == expected_in_handler.borrow().as_slice();
            records_in_handler.borrow_mut().push(SubmitRecord {
                view_id: submission.view_id,
                field_id: submission.field_id.clone(),
                submit_action_id: submission.submit_action_id.clone(),
                revision: submission.model_revision,
                matched,
            });
        },
    )
    .expect("valid password binds");
    assert_eq!(binding.model_revision(), 10);
    window.set_child(Some(binding.widget()));
    window.present();
    assert!(pump_until(Duration::from_secs(3), || window.is_mapped()));

    let entry = named_widget(binding.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("password entry");
    assert!(!entry.shows_peek_icon());
    assert!(!entry.activates_default());
    assert!(!entry.enables_undo());
    assert!(accessible_has_role(
        entry.upcast_ref(),
        gtk4::AccessibleRole::TextBox
    ));
    assert!(!accessible_has_property(
        entry.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_VALUE_TEXT
    ));
    assert!(accessible_description_matches(
        entry.upcast_ref(),
        "Used for this sign-in only"
    ));
    let submit = named_widget(binding.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("submit button");
    let clear = named_widget(binding.widget(), "focus:password-clear:password.field")
        .downcast::<gtk4::Button>()
        .expect("clear button");
    assert!(!submit.is_sensitive());
    assert!(!submit.is_focusable());
    assert!(!clear.is_sensitive());
    assert!(!clear.is_focusable());

    entry.grab_focus();
    focus_window(&window);
    xdotool(&["type", "--delay", "15", "Abc 123"]);
    pump_short();
    assert!(records.borrow().is_empty(), "typing must not submit");
    let submit = named_widget(binding.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("submit button");
    let clear = named_widget(binding.widget(), "focus:password-clear:password.field")
        .downcast::<gtk4::Button>()
        .expect("clear button");
    assert!(submit.is_sensitive());
    assert!(submit.is_focusable());
    assert!(clear.is_sensitive());
    assert!(clear.is_focusable());

    // Enter inside the input never submits and never triggers a default action.
    send_key(&window, "Return");
    pump_short();
    assert!(records.borrow().is_empty(), "Enter must not submit");
    let entry = named_widget(binding.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("password entry");
    assert!(entry.is_sensitive());

    // Focus movement alone does not submit or discard.
    send_key(&window, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(binding.widget()).as_deref()
            == Some("focus:password-clear:password.field")
    }));
    assert!(records.borrow().is_empty());

    *expected.borrow_mut() = b"Abc 123".to_vec();
    send_key(&window, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(binding.widget()).as_deref()
            == Some("focus:password-submit:password.field")
    }));
    send_key(&window, "Return");
    assert!(pump_until(Duration::from_secs(2), || {
        !records.borrow().is_empty()
    }));
    {
        let records = records.borrow();
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_ne!(record.view_id, 0);
        assert_eq!(record.field_id, ControlId::new("password.field"));
        assert_eq!(record.submit_action_id, ActionId::new("password.submit"));
        assert_eq!(record.revision, 10);
        assert!(record.matched);
    }
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(binding.widget()).as_deref()
            == Some("focus:password-status:password.field")
    }));
    let entry = named_widget(binding.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("password entry");
    assert!(!entry.is_sensitive());
    assert!(!entry.is_editable());
    assert!(!entry.is_focusable());
    let submit = named_widget(binding.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("submit button");
    assert!(!submit.is_sensitive());
    submit.emit_clicked();
    pump_short();
    assert_eq!(
        records.borrow().len(),
        1,
        "a closed revision cannot submit twice"
    );

    // A higher revision opens a fresh, empty input and discards old candidate.
    binding
        .update(
            password_model(PasswordState::Editable),
            tokens(),
            accessibility(),
            11,
        )
        .expect("editable update");
    let entry = named_widget(binding.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("password entry");
    assert!(entry.is_editable());
    assert_eq!(entry.text().as_str(), "");

    *expected.borrow_mut() = b"next".to_vec();
    entry.set_text("next");
    pump_short();
    let submit = named_widget(binding.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("submit button");
    assert!(submit.is_sensitive());
    submit.emit_clicked();
    assert!(pump_until(Duration::from_secs(2), || {
        records.borrow().len() == 2
    }));
    {
        let records = records.borrow();
        assert_eq!(records[1].revision, 11);
        assert!(records[1].matched);
    }

    // Byte boundaries and forbidden characters reject the whole edit.
    binding
        .update(
            password_model(PasswordState::Editable),
            tokens(),
            accessibility(),
            12,
        )
        .expect("editable update");
    let entry = named_widget(binding.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("password entry");
    let max = "a".repeat(4096);
    entry.set_text(&max);
    pump_short();
    let submit = named_widget(binding.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("submit button");
    assert!(submit.is_sensitive());
    let over = format!("{max}b");
    entry.set_text(&over);
    pump_short();
    assert_eq!(entry.text().as_str(), max);
    let rejection = named_widget(binding.widget(), "password-rejection");
    assert!(rejection.get_visible());
    assert!(contains_label(&rejection, "4096"));
    assert!(contains_label(&rejection, "previous input is unchanged"));
    let submit = named_widget(binding.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("submit button");
    assert!(!submit.is_sensitive());
    assert_eq!(records.borrow().len(), 2);

    entry.set_text("line\nbreak");
    pump_short();
    assert!(contains_label(
        &rejection,
        "line breaks and control characters"
    ));
    assert_eq!(records.borrow().len(), 2);
    entry.set_text("valid");
    pump_short();
    assert!(!named_widget(binding.widget(), "password-rejection").get_visible());

    // Clear drops the candidate, keeps focus in the input and emits nothing.
    let clear = named_widget(binding.widget(), "focus:password-clear:password.field")
        .downcast::<gtk4::Button>()
        .expect("clear button");
    clear.emit_clicked();
    pump_short();
    let entry = named_widget(binding.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("password entry");
    assert_eq!(entry.text().as_str(), "");
    assert!(
        focus_within(entry.upcast_ref())
            || focused_name_under(binding.widget()).as_deref()
                == Some("focus:password-clear:password.field")
    );
    let submit = named_widget(binding.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("submit button");
    assert!(!submit.is_sensitive());
    assert_eq!(records.borrow().len(), 2);

    // Host error state shows the reason, allows retyping, and clear keeps it.
    binding
        .update(
            password_model(PasswordState::Error {
                reason: "Credential not accepted".into(),
            }),
            tokens(),
            accessibility(),
            13,
        )
        .expect("error state");
    assert!(contains_label(
        binding.widget(),
        "Error: Credential not accepted"
    ));
    let entry = named_widget(binding.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("password entry");
    entry.set_text("retry");
    pump_short();
    let clear = named_widget(binding.widget(), "focus:password-clear:password.field")
        .downcast::<gtk4::Button>()
        .expect("clear button");
    clear.emit_clicked();
    pump_short();
    assert!(contains_label(
        binding.widget(),
        "Error: Credential not accepted"
    ));
    assert_eq!(records.borrow().len(), 2);

    *expected.borrow_mut() = b"retry2".to_vec();
    binding
        .update(
            password_model(PasswordState::Error {
                reason: "Credential not accepted".into(),
            }),
            tokens(),
            accessibility(),
            13,
        )
        .ok();
    let entry = named_widget(binding.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("password entry");
    entry.set_text("retry2");
    pump_short();
    let submit = named_widget(binding.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("submit button");
    assert!(submit.is_sensitive());
    submit.emit_clicked();
    assert!(pump_until(Duration::from_secs(2), || {
        records.borrow().len() == 3
    }));
    {
        let records = records.borrow();
        assert_eq!(records[2].revision, 13);
        assert!(records[2].matched);
    }

    // Checking removes input and actions and focuses the status heading.
    binding
        .update(
            password_model(PasswordState::Checking {
                text: "Verifying with host".into(),
            }),
            tokens(),
            accessibility(),
            14,
        )
        .expect("checking state");
    assert!(find_by_name(binding.widget(), "focus:password-entry:password.field").is_none());
    assert!(find_by_name(binding.widget(), "focus:password-submit:password.field").is_none());
    assert!(contains_label(
        binding.widget(),
        "Checking: Verifying with host"
    ));
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(binding.widget()).as_deref()
            == Some("focus:password-status:password.field")
    }));

    // Read-only and disabled expose only reason text and no masked value.
    for (revision, state, expected) in [
        (
            15,
            PasswordState::ReadOnly {
                reason: "Sign-in locked".into(),
            },
            "Read-only: Sign-in locked",
        ),
        (
            16,
            PasswordState::Disabled {
                reason: "Session offline".into(),
            },
            "Unavailable: Session offline",
        ),
    ] {
        binding
            .update(password_model(state), tokens(), accessibility(), revision)
            .expect("availability state");
        assert!(contains_label(binding.widget(), expected));
        assert!(find_by_name(binding.widget(), "focus:password-entry:password.field").is_none());
        assert!(find_by_name(binding.widget(), "focus:password-submit:password.field").is_none());
        assert!(find_by_name(binding.widget(), "focus:password-clear:password.field").is_none());
    }
    let error = binding
        .update(
            password_model(PasswordState::Editable),
            tokens(),
            accessibility(),
            16,
        )
        .unwrap_err();
    assert_eq!(error.code, PasswordErrorCode::InvalidArgument);
    assert_eq!(binding.model_revision(), 16);
    assert!(contains_label(
        binding.widget(),
        "Unavailable: Session offline"
    ));
    binding.destroy();
    window.destroy();

    // A second binding gets a distinct non-reused view identity.
    let window = gtk4::Window::new();
    window.set_title(Some("luwe-password-host-2"));
    window.set_default_size(520, 420);
    let records2 = Rc::new(RefCell::new(Vec::<SubmitRecord>::new()));
    let records2_in_handler = Rc::clone(&records2);
    let binding2 = PasswordBinding::bind(
        password_model(PasswordState::Editable),
        tokens(),
        accessibility(),
        1,
        move |submission| {
            records2_in_handler.borrow_mut().push(SubmitRecord {
                view_id: submission.view_id,
                field_id: submission.field_id.clone(),
                submit_action_id: submission.submit_action_id.clone(),
                revision: submission.model_revision,
                matched: submission.secret.as_bytes() == b"other",
            });
        },
    )
    .expect("second binding");
    window.set_child(Some(binding2.widget()));
    window.present();
    assert!(pump_until(Duration::from_secs(3), || window.is_mapped()));
    let entry = named_widget(binding2.widget(), "focus:password-entry:password.field")
        .downcast::<gtk4::PasswordEntry>()
        .expect("second entry");
    entry.set_text("other");
    pump_short();
    let submit = named_widget(binding2.widget(), "focus:password-submit:password.field")
        .downcast::<gtk4::Button>()
        .expect("second submit");
    submit.emit_clicked();
    assert!(pump_until(Duration::from_secs(2), || {
        !records2.borrow().is_empty()
    }));
    assert!(records2.borrow()[0].matched);
    assert_ne!(records2.borrow()[0].view_id, records.borrow()[0].view_id);
    binding2.destroy();
    window.destroy();
}
