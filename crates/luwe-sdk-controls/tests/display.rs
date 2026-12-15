use std::cell::Cell;
use std::ffi::CString;
use std::rc::Rc;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use gtk4::glib::translate::IntoGlib;

use gtk4::prelude::*;
use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus, Button,
    ConfirmationDialog, Control, ControlId, ControlModel, Direction, DisplayTokens, ErrorCode,
    EventStream, MessageBar, MessageSeverity, Theme, UserEventKind,
};

fn model_button(label: &str, availability: Availability, direction: Direction) -> ControlModel {
    ControlModel::Button(Button {
        control_id: ControlId::new("primary"),
        action_id: ActionId::new("primary.activate"),
        label: label.into(),
        availability,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction,
    })
}

fn model_named_button(
    control: &str,
    action: &str,
    label: &str,
    availability: Availability,
    direction: Direction,
) -> ControlModel {
    ControlModel::Button(Button {
        control_id: ControlId::new(control),
        action_id: ActionId::new(action),
        label: label.into(),
        availability,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction,
    })
}

fn find_button(widget: &gtk4::Widget) -> Option<gtk4::Button> {
    if let Ok(button) = widget.clone().downcast::<gtk4::Button>() {
        return Some(button);
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        if let Some(found) = find_button(&candidate) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

fn find_list(widget: &gtk4::Widget) -> Option<gtk4::ListBox> {
    if let Ok(list) = widget.clone().downcast::<gtk4::ListBox>() {
        return Some(list);
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        if let Some(found) = find_list(&candidate) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

fn display_ready() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("GTK 4 display is required for the controls integration test");
    }
    eprintln!("skipping controls integration test: no display (set LUWE_SDK_REQUIRE_DISPLAY=1 to require one)");
    false
}

#[test]
fn presents_controls_with_revisioned_events() {
    if !display_ready() {
        return;
    }
    button_scenario();
    selection_message_dialog_scenario();
    confirmation_dialog_is_modal_and_restores_the_trigger_after_close();
    modal_scope_covers_only_the_originating_host();
    confirmation_presents_on_first_map_and_releases_the_view();
    update_preserves_focus_and_renders_disabled_reasons();
}

fn button_scenario() {
    let tokens = DisplayTokens {
        theme: Theme::Light,
    };
    let accessibility = AccessibilityPreferences {
        reduced_motion: false,
    };

    let error = Control::bind(
        model_button("A", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        -1,
    )
    .err()
    .expect("negative revision must fail");
    assert_eq!(error.code, ErrorCode::InvalidArgument);

    let mut view = Control::bind(
        model_button("A", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        10,
    )
    .expect("binding a valid model succeeds");
    assert_eq!(view.model_revision(), 10);
    let events: EventStream = view.user_events();
    let button = find_button(view.widget()).expect("button widget");
    assert_eq!(button.label().as_deref(), Some("A"));
    assert!(button.is_sensitive());

    // Moving focus alone does not emit a business event.
    button.grab_focus();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Equal and decreasing revisions are rejected and leave presentation unchanged.
    for revision in [10, 9] {
        let error = view
            .update(
                model_button(
                    if revision == 10 { "B" } else { "C" },
                    Availability::Disabled {
                        reason: "denied".into(),
                    },
                    Direction::Ltr,
                ),
                tokens.clone(),
                accessibility.clone(),
                revision,
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(view.model_revision(), 10);
        let current = find_button(view.widget()).expect("button widget");
        assert_eq!(current.label().as_deref(), Some("A"));
        assert!(current.is_sensitive());
        assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    }

    // Activation at revision 10 queues an event carrying revision 10 even if
    // the view is updated before the host consumes it.
    button.emit_clicked();
    view.update(
        model_button("A", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        11,
    )
    .unwrap();
    let event = events.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(event.model_revision, 10);
    assert_eq!(event.action_id, ActionId::new("primary.activate"));
    assert_eq!(event.kind, UserEventKind::Activated);

    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // A single activation at revision 11 yields one event with that revision.
    let button = find_button(view.widget()).expect("button widget");
    button.emit_clicked();
    let event = events.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(event.model_revision, 11);
    assert_eq!(event.kind, UserEventKind::Activated);
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Disabled state renders insensitive and suppresses activation events.
    view.update(
        model_button(
            "B",
            Availability::Disabled {
                reason: "unavailable".into(),
            },
            Direction::Ltr,
        ),
        tokens.clone(),
        accessibility.clone(),
        12,
    )
    .unwrap();
    let disabled = find_button(view.widget()).expect("button widget");
    assert_eq!(disabled.label().as_deref(), Some("B"));
    assert!(!disabled.is_sensitive());
    disabled.emit_clicked();
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    // Presentation tokens follow theme, reduced motion and host direction.
    view.update(
        model_button("A", Availability::Enabled, Direction::Rtl),
        DisplayTokens {
            theme: Theme::HighContrast,
        },
        AccessibilityPreferences {
            reduced_motion: true,
        },
        13,
    )
    .unwrap();
    let root = view.widget();
    assert!(root.has_css_class("luwe-hc"));
    assert!(root.has_css_class("luwe-reduced-motion"));
    assert_eq!(root.direction(), gtk4::TextDirection::Rtl);
    view.destroy();
}

fn selection_message_dialog_scenario() {
    let tokens = DisplayTokens::default();
    let accessibility = AccessibilityPreferences::default();

    let selection_model = ControlModel::SelectionList(luwe_sdk_controls::SelectionList {
        control_id: ControlId::new("scale"),
        name: "Candidate".into(),
        action_id: ActionId::new("scale.select"),
        options: vec![
            luwe_sdk_controls::SelectionOption {
                value: "100".into(),
                label: "100%".into(),
                disabled_reason: None,
            },
            luwe_sdk_controls::SelectionOption {
                value: "125".into(),
                label: "125%".into(),
                disabled_reason: None,
            },
        ],
        selected: Some("100".into()),
        availability: Availability::Enabled,
        helper_text: None,
        direction: Direction::Ltr,
    });
    let selection = Control::bind(selection_model, tokens.clone(), accessibility.clone(), 1)
        .expect("selection list binds");
    let events = selection.user_events();
    let list = find_list(selection.widget()).expect("list widget");
    let row = list.row_at_index(1).expect("second row");
    list.select_row(Some(&row));
    let event = events.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(event.model_revision, 1);
    assert_eq!(event.action_id, ActionId::new("scale.select"));
    assert_eq!(
        event.kind,
        UserEventKind::SelectionRequested {
            value: "125".into()
        }
    );

    let message_model = ControlModel::MessageBar(MessageBar {
        control_id: ControlId::new("feedback"),
        status_title: "Failed".into(),
        body: "Retry".into(),
        severity: MessageSeverity::Error,
        action: Some(ActionSpec {
            id: ActionId::new("feedback.retry"),
            label: "Retry".into(),
            primary: false,
            availability: Availability::Enabled,
        }),
        direction: Direction::Ltr,
    });
    let message = Control::bind(message_model, tokens.clone(), accessibility.clone(), 1)
        .expect("message bar binds");
    let message_events = message.user_events();
    let action = find_button(message.widget()).expect("message action button");
    action.emit_clicked();
    assert_eq!(
        message_events
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .action_id,
        ActionId::new("feedback.retry")
    );

    let dialog_model = confirmation_model();
    let host = gtk4::Window::new();
    host.set_title(Some("luwe-sdk-message-dialog"));
    let mut dialog = Control::bind(
        model_button("Apply", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        1,
    )
    .expect("trigger binds");
    host.set_child(Some(dialog.widget()));
    host.present();
    assert!(pump_until(Duration::from_secs(3), || host.is_mapped()));
    dialog
        .update(dialog_model, tokens.clone(), accessibility.clone(), 2)
        .expect("dialog binds");
    let mut modal = None;
    assert!(pump_until(Duration::from_secs(3), || {
        modal = modal_dialog(&host);
        modal.is_some()
    }));
    let dialog_events = dialog.user_events();
    let content = modal
        .expect("modal dialog window")
        .child()
        .expect("dialog content");
    let cancel = find_button(&content).expect("first button is the safe action");
    cancel.emit_clicked();
    let event = dialog_events.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(event.action_id, ActionId::new("confirm.restore"));
    assert_eq!(event.kind, UserEventKind::Activated);
    host.destroy();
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

fn xdotool(args: &[&str]) -> String {
    let output = std::process::Command::new("xdotool")
        .args(args)
        .output()
        .expect("xdotool is required for the real keyboard integration test");
    assert!(
        output.status.success(),
        "xdotool {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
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
        panic!("xdotool is required to drive real GTK keyboard input in the dialog test");
    }
    eprintln!("skipping real keyboard assertions: xdotool is not installed");
    false
}

/// Puts the test window under X input focus so real key events reach it.
fn focus_window(window: &gtk4::Window) {
    let title = window.title().expect("test window has a title").to_string();
    let pattern = format!("^{}$", regex_escape(&title));
    let id = xdotool(&["search", "--sync", "--onlyvisible", "--name", &pattern]);
    let id = id.lines().next().expect("xdotool reported the test window");
    xdotool(&["windowfocus", "--sync", id]);
}

/// Drives real X key events through the X server, GDK and GTK's focus chain
/// instead of emitting an `EventControllerKey` signal directly.
fn send_key(window: &gtk4::Window, keys: &str) {
    focus_window(window);
    xdotool(&["key", "--clearmodifiers", keys]);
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

/// Checks the exact value of a boolean accessible property. `has_property`
/// only reports that GTK exposes the property, so a dialog that stored
/// `Modal(false)` would still pass it.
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

fn find_dialog(widget: &gtk4::Widget) -> Option<gtk4::Widget> {
    if widget.has_css_class("luwe-dialog") {
        return Some(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        if let Some(found) = find_dialog(&candidate) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

/// The real modal window the SDK presents for a confirmation in this host.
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

fn click_widget(window: &gtk4::Window, widget: &gtk4::Widget) {
    let bounds = widget
        .compute_bounds(window)
        .expect("widget has bounds in the window");
    let x = (bounds.x() + bounds.width() / 2.0) as i32;
    let y = (bounds.y() + bounds.height() / 2.0) as i32;
    let id = window_id(window, window.title().unwrap_or_default().as_str());
    xdotool(&["mousemove", "--window", &id, &x.to_string(), &y.to_string()]);
    xdotool(&["click", "1"]);
}

/// Places a test window at an absolute screen position so real pointer input
/// reaches the intended host instead of whichever window happens to be on top.
fn place_window(window: &gtk4::Window, title: &str, x: i32, y: i32) {
    let id = window_id(window, title);
    xdotool(&["windowmove", &id, &x.to_string(), &y.to_string()]);
}

fn window_geometry(window: &gtk4::Window, title: &str) -> (i32, i32, i32, i32) {
    let id = window_id(window, title);
    let output = xdotool(&["getwindowgeometry", "--shell", &id]);
    let (mut x, mut y, mut width, mut height) = (0, 0, 0, 0);
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value: i32 = value.trim().parse().unwrap_or_default();
        match key {
            "X" => x = value,
            "Y" => y = value,
            "WIDTH" => width = value,
            "HEIGHT" => height = value,
            _ => {}
        }
    }
    (x, y, width, height)
}

/// Screen coordinates of a widget's centre, so the same physical point can be
/// clicked before and during the modal dialog.
fn widget_center_on_screen(
    host: &gtk4::Window,
    host_title: &str,
    widget: &impl IsA<gtk4::Widget>,
) -> (i32, i32) {
    let bounds = widget
        .compute_bounds(host)
        .expect("widget has bounds in the host window");
    let (hx, hy, _, _) = window_geometry(host, host_title);
    (
        hx + (bounds.x() + bounds.width() / 2.0) as i32,
        hy + (bounds.y() + bounds.height() / 2.0) as i32,
    )
}

/// Asserts that `point` is still the centre of an enabled background control
/// and is not covered by the dialog window. Without both checks a zero-event
/// result could come from clicking empty space or a covered area instead of a
/// live button.
fn assert_background_point(
    host: &gtk4::Window,
    host_title: &str,
    button: &impl IsA<gtk4::Widget>,
    dialog: &gtk4::Window,
    point: (i32, i32),
) {
    assert!(
        button.is_sensitive(),
        "the background control must still be enabled"
    );
    let bounds = button
        .compute_bounds(host)
        .expect("the background control has bounds in the host");
    let (hx, hy, _, _) = window_geometry(host, host_title);
    let left = hx + bounds.x() as i32;
    let top = hy + bounds.y() as i32;
    let right = left + bounds.width() as i32;
    let bottom = top + bounds.height() as i32;
    assert!(
        point.0 > left && point.0 < right && point.1 > top && point.1 < bottom,
        "the click point {point:?} must stay inside the enabled background control ({left},{top})-({right},{bottom})"
    );
    let dialog_title = dialog.title().unwrap_or_default().to_string();
    let (dx, dy, dw, dh) = window_geometry(dialog, &dialog_title);
    let covered = point.0 >= dx && point.0 < dx + dw && point.1 >= dy && point.1 < dy + dh;
    assert!(
        !covered,
        "the click point {point:?} must not be covered by the dialog at ({dx},{dy}) {dw}x{dh}"
    );
}

fn click_screen_point(x: i32, y: i32) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    xdotool(&["click", "1"]);
}

/// Asserts the action row follows the dialog direction instead of the process
/// default: GTK lays a box out by its own direction, which it resolves from the
/// global default when unset, so an unset row keeps LTR order inside an RTL
/// dialog.
fn assert_action_row_direction(dialog: &gtk4::Window, rtl: bool) {
    let content = dialog.child().expect("dialog content");
    let safe = find_by_name(&content, "focus:action:confirm.restore").expect("safe action");
    let primary = find_by_name(&content, "focus:action:confirm.keep").expect("primary action");
    let safe_x = safe
        .compute_bounds(dialog)
        .expect("safe action has bounds")
        .x();
    let primary_x = primary
        .compute_bounds(dialog)
        .expect("primary action has bounds")
        .x();
    if rtl {
        assert!(
            safe_x > primary_x,
            "in RTL the first action must sit right of the second: safe={safe_x}, primary={primary_x}"
        );
        assert_eq!(
            safe.direction(),
            gtk4::TextDirection::Rtl,
            "the action must carry the dialog direction"
        );
    } else {
        assert!(
            safe_x < primary_x,
            "in LTR the first action must sit left of the second: safe={safe_x}, primary={primary_x}"
        );
        assert_eq!(safe.direction(), gtk4::TextDirection::Ltr);
    }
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

fn confirmation_model() -> ControlModel {
    confirmation_model_with(Direction::Ltr)
}

fn confirmation_model_with(direction: Direction) -> ControlModel {
    confirmation_model_titled("Keep trial layout?", direction)
}

fn confirmation_model_titled(title: &str, direction: Direction) -> ControlModel {
    ControlModel::ConfirmationDialog(ConfirmationDialog {
        control_id: ControlId::new("confirm"),
        title: title.into(),
        body: "Restore after timeout.".into(),
        confirm_action: ActionSpec {
            id: ActionId::new("confirm.keep"),
            label: "Keep".into(),
            primary: true,
            availability: Availability::Enabled,
        },
        cancel_action: ActionSpec {
            id: ActionId::new("confirm.restore"),
            label: "Restore".into(),
            primary: false,
            availability: Availability::Enabled,
        },
        confirm_enabled: true,
        direction,
    })
}

fn selection_model(options: Vec<luwe_sdk_controls::SelectionOption>) -> ControlModel {
    ControlModel::SelectionList(luwe_sdk_controls::SelectionList {
        control_id: ControlId::new("scale"),
        name: "Candidate".into(),
        action_id: ActionId::new("scale.select"),
        options,
        selected: Some("100".into()),
        availability: Availability::Enabled,
        helper_text: None,
        direction: Direction::Ltr,
    })
}

fn scale_options() -> Vec<luwe_sdk_controls::SelectionOption> {
    vec![
        luwe_sdk_controls::SelectionOption {
            value: "100".into(),
            label: "100%".into(),
            disabled_reason: None,
        },
        luwe_sdk_controls::SelectionOption {
            value: "125".into(),
            label: "125%".into(),
            disabled_reason: None,
        },
    ]
}

fn confirmation_dialog_is_modal_and_restores_the_trigger_after_close() {
    if !display_ready() || !keyboard_ready() {
        return;
    }
    const HOST_TITLE: &str = "luwe-sdk-confirmation-dialog";
    let tokens = DisplayTokens::default();
    let accessibility = AccessibilityPreferences::default();
    let host = gtk4::Window::new();
    host.set_title(Some(HOST_TITLE));
    host.set_default_size(520, 480);
    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 4);

    // A second bound control on the host background; clicking it must reach the
    // host's event stream while no dialog is open and reach nothing afterwards.
    let background_view = Control::bind(
        model_named_button(
            "background",
            "background.activate",
            "Background",
            Availability::Enabled,
            Direction::Ltr,
        ),
        tokens.clone(),
        accessibility.clone(),
        1,
    )
    .expect("background control binds");
    let background_events = background_view.user_events();
    container.append(background_view.widget());
    let background_button =
        find_button(background_view.widget()).expect("background button widget");

    // The host path: an ordinary control opens the confirmation from this view.
    let mut view = Control::bind(
        model_button("Apply", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        1,
    )
    .expect("trigger binds");
    container.append(view.widget());
    host.set_child(Some(&container));
    host.present();
    assert!(pump_until(Duration::from_secs(3), || host.is_mapped()));
    place_window(&host, HOST_TITLE, 0, 0);
    focus_window(&host);
    let original_group = host.group();

    // Control for the modality assertion: this exact point dispatches a user
    // event before the dialog exists.
    assert!(background_button.is_sensitive());
    let background_point_before = widget_center_on_screen(&host, HOST_TITLE, &background_button);
    let (hx, hy, hw, hh) = window_geometry(&host, HOST_TITLE);
    assert!(
        background_point_before.0 >= hx
            && background_point_before.0 < hx + hw
            && background_point_before.1 >= hy
            && background_point_before.1 < hy + hh,
        "the background point must lie inside the host window"
    );
    click_screen_point(background_point_before.0, background_point_before.1);
    let mut first = None;
    assert!(pump_until(Duration::from_secs(2), || {
        match background_events.try_recv() {
            Ok(event) => {
                first = Some(event);
                true
            }
            Err(_) => false,
        }
    }));
    let first = first.expect("the background control dispatches while no dialog is open");
    assert_eq!(first.action_id, ActionId::new("background.activate"));
    assert_eq!(first.kind, UserEventKind::Activated);

    let trigger =
        find_by_name(view.widget(), "focus:action:primary.activate").expect("trigger control");
    trigger.grab_focus();
    assert!(pump_until(Duration::from_secs(2), || focus_name(&host)
        .as_deref()
        == Some("focus:action:primary.activate")));
    let trigger_clicks = Rc::new(Cell::new(0u32));
    if let Ok(button) = trigger.clone().downcast::<gtk4::Button>() {
        let clicks = Rc::clone(&trigger_clicks);
        button.connect_clicked(move |_| clicks.set(clicks.get() + 1));
    }
    let events = view.user_events();

    // The confirmation is a real modal window that is transient for the host.
    view.update(
        confirmation_model(),
        tokens.clone(),
        accessibility.clone(),
        2,
    )
    .expect("dialog binds");
    let mut dialog = None;
    assert!(pump_until(Duration::from_secs(3), || {
        dialog = modal_dialog(&host);
        dialog.is_some()
    }));
    let dialog = dialog.expect("confirmation is presented in a modal window");
    assert!(dialog.is_modal());
    assert!(dialog
        .transient_for()
        .map(|parent| parent == host)
        .unwrap_or(false));
    assert!(pump_until(Duration::from_secs(2), || dialog.is_active()));
    // Keep the dialog off the background control so the same point stays a
    // valid target, and assert that relation before relying on it.
    place_window(&dialog, "Keep trial layout?", 600, 0);
    assert_background_point(
        &host,
        HOST_TITLE,
        &background_button,
        &dialog,
        background_point_before,
    );
    assert!(
        host.group() != original_group,
        "the host must be isolated while its dialog is modal"
    );

    // The content keeps the dialog role inside the modal window, and the modal
    // assertion pins the exact property value rather than its mere presence.
    let content = dialog.child().expect("dialog content");
    let content = find_dialog(&content).expect("dialog container");
    assert!(accessible_has_role(&content, gtk4::AccessibleRole::Dialog));
    assert!(
        accessible_boolean_property_is(&content, gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_MODAL, true),
        "the confirmation must be exposed as a modal dialog"
    );
    assert!(!accessible_boolean_property_is(
        &content,
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_MODAL,
        false
    ));

    // C-31: the safe action receives focus when the dialog opens.
    assert!(pump_until(Duration::from_secs(2), || focus_name(&dialog)
        .as_deref()
        == Some("focus:action:confirm.restore")));

    // AC-52: the LTR action row keeps reading order.
    assert_action_row_direction(&dialog, false);

    // Tab and Shift+Tab travel through real GTK keyboard handling and cycle
    // inside the dialog instead of reaching the background controls. Each key
    // is sent through the X server, and the focus is read only after GTK moved
    // it to that key's exact target, so a stale focus cannot satisfy the check.
    send_key_expecting(&dialog, "Tab", "focus:action:confirm.keep");
    assert!(!background_button.has_focus());
    send_key_expecting(&dialog, "Tab", "focus:action:confirm.restore");
    assert!(!background_button.has_focus());
    send_key_expecting(&dialog, "shift+Tab", "focus:action:confirm.keep");
    assert!(!background_button.has_focus());
    send_key_expecting(&dialog, "shift+Tab", "focus:action:confirm.restore");
    assert!(!background_button.has_focus());
    send_key_expecting(&dialog, "Tab", "focus:action:confirm.keep");
    assert!(!background_button.has_focus());

    // Escape is the safe action, dispatched through the real key path.
    send_key(&dialog, "Escape");
    let mut received = None;
    assert!(pump_until(Duration::from_secs(2), || {
        match events.try_recv() {
            Ok(found) => {
                received = Some(found);
                true
            }
            Err(_) => false,
        }
    }));
    let event = received.expect("Escape emits a user event");
    assert_eq!(event.action_id, ActionId::new("confirm.restore"));
    assert_eq!(event.kind, UserEventKind::Activated);

    // The very point that dispatched before the dialog now dispatches nothing,
    // while the dialog keeps the grab and the host stays inactive.
    assert!(
        !host.is_active(),
        "the host window must be inactive while modal"
    );
    let focus_before = focus_name(&dialog);
    click_screen_point(background_point_before.0, background_point_before.1);
    pump_until(Duration::from_millis(500), || false);
    assert!(matches!(
        background_events.try_recv(),
        Err(TryRecvError::Empty)
    ));
    let mut dispatched = Vec::new();
    while let Ok(event) = events.try_recv() {
        dispatched.push(event.action_id);
    }
    assert_eq!(
        trigger_clicks.get(),
        0,
        "the modal dialog must block background clicks"
    );
    assert!(
        dispatched.is_empty(),
        "the modal dialog must not dispatch any host action, got {dispatched:?}"
    );
    assert!(!background_button.has_focus());
    assert!(
        dialog.is_active(),
        "the dialog must keep the input grab while modal"
    );
    assert_eq!(focus_name(&dialog), focus_before);

    // Closing restores the trigger control and the host's original group.
    view.update(
        model_button("Apply", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        3,
    )
    .expect("update after dialog");
    assert!(pump_until(Duration::from_secs(2), || modal_dialog(&host).is_none()));
    assert!(pump_until(Duration::from_secs(2), || focus_name(&host)
        .as_deref()
        == Some("focus:action:primary.activate")));
    assert!(!background_button.has_focus());
    assert!(
        host.group() == original_group,
        "closing must return the host to the group it came from"
    );

    // Reopening keeps the trigger, and the dialog window inherits the host's
    // presentation policy in its own subtree (M-7/C-27, AC-52).
    view.update(
        confirmation_model_with(Direction::Rtl),
        DisplayTokens {
            theme: Theme::HighContrast,
        },
        AccessibilityPreferences {
            reduced_motion: true,
        },
        4,
    )
    .expect("dialog reopens");
    let mut reopened = None;
    assert!(pump_until(Duration::from_secs(3), || {
        reopened = modal_dialog(&host);
        reopened.is_some()
    }));
    let reopened = reopened.expect("confirmation reopens");
    let presented = reopened.child().expect("dialog content root");
    assert!(presented.has_css_class("luwe-hc"));
    assert!(presented.has_css_class("luwe-reduced-motion"));
    assert_eq!(presented.direction(), gtk4::TextDirection::Rtl);
    assert_eq!(
        reopened.direction(),
        gtk4::TextDirection::Rtl,
        "the dialog window must follow the host direction"
    );
    assert!(
        find_dialog(&presented).is_some(),
        "the presented policy must wrap the real confirmation subtree"
    );
    // The action row itself must be RTL, not just the outer container.
    assert_action_row_direction(&reopened, true);
    // Key order stays the declared safe-then-primary cycle in RTL as well.
    assert!(pump_until(Duration::from_secs(2), || focus_name(&reopened)
        .as_deref()
        == Some("focus:action:confirm.restore")));
    send_key_expecting(&reopened, "Tab", "focus:action:confirm.keep");
    send_key_expecting(&reopened, "shift+Tab", "focus:action:confirm.restore");

    // A second confirmation model on the same host refreshes the open dialog
    // and must keep the grab instead of dropping it with a transient-parent
    // re-assignment.
    view.update(
        confirmation_model_titled("Keep the second layout?", Direction::Rtl),
        tokens.clone(),
        accessibility.clone(),
        5,
    )
    .expect("dialog refreshes");
    let mut refreshed = None;
    assert!(pump_until(Duration::from_secs(3), || {
        refreshed = modal_dialog(&host);
        refreshed.is_some()
    }));
    let refreshed = refreshed.expect("the dialog survives a refresh");
    assert_eq!(
        refreshed.title().as_deref(),
        Some("Keep the second layout?")
    );
    // A refresh only swaps the content: it must not request activation, so the
    // window keeps its grab and the safe action keeps focus without waking the
    // window up.
    assert!(pump_until(Duration::from_secs(2), || focus_name(
        &refreshed
    )
    .as_deref()
        == Some("focus:action:confirm.restore")));
    assert!(modal_dialog(&host).is_some());
    place_window(&refreshed, "Keep the second layout?", 600, 0);
    assert_background_point(
        &host,
        HOST_TITLE,
        &background_button,
        &refreshed,
        background_point_before,
    );
    click_screen_point(background_point_before.0, background_point_before.1);
    pump_until(Duration::from_millis(500), || false);
    assert!(
        matches!(background_events.try_recv(), Err(TryRecvError::Empty)),
        "a refreshed dialog must not dispatch the background action"
    );
    assert_eq!(
        trigger_clicks.get(),
        0,
        "a refreshed dialog must still block the background"
    );

    // When the trigger is gone the dialog falls back to the visible heading.
    view.update(
        selection_model(scale_options()),
        tokens.clone(),
        accessibility.clone(),
        6,
    )
    .expect("update after second dialog");
    assert!(pump_until(Duration::from_secs(2), || modal_dialog(&host).is_none()));
    assert!(pump_until(Duration::from_secs(2), || focus_name(&host)
        .as_deref()
        == Some("focus:heading")));
    assert!(
        host.group() == original_group,
        "the host must be back in its original group after the last close"
    );
    view.destroy();
    background_view.destroy();
    host.destroy();
}

fn send_key_expecting(window: &gtk4::Window, keys: &str, expected: &str) {
    send_key(window, keys);
    let reached = pump_until(Duration::from_secs(2), || {
        focus_name(window).as_deref() == Some(expected)
    });
    assert!(
        reached,
        "after {keys}: expected focus {expected}, got {:?}",
        focus_name(window)
    );
}

/// The modal grab must be scoped to the window that opens it. Two hosts in one
/// process share GTK's default window group unless the dialog isolates its own
/// host, so this test fails without per-host grouping.
fn modal_scope_covers_only_the_originating_host() {
    if !display_ready() || !keyboard_ready() {
        return;
    }
    const HOST_A: &str = "luwe-sdk-modal-host-a";
    const HOST_B: &str = "luwe-sdk-modal-host-b";
    let tokens = DisplayTokens::default();
    let accessibility = AccessibilityPreferences::default();

    let host_a = gtk4::Window::new();
    host_a.set_title(Some(HOST_A));
    host_a.set_default_size(520, 480);
    let mut view_a = Control::bind(
        model_button("Apply A", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        1,
    )
    .expect("host a binds");
    host_a.set_child(Some(view_a.widget()));
    host_a.present();
    assert!(pump_until(Duration::from_secs(3), || host_a.is_mapped()));
    place_window(&host_a, HOST_A, 0, 0);

    let host_b = gtk4::Window::new();
    host_b.set_title(Some(HOST_B));
    host_b.set_default_size(520, 480);
    let view_b = Control::bind(
        model_button("Apply B", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        1,
    )
    .expect("host b binds");
    host_b.set_child(Some(view_b.widget()));
    host_b.present();
    assert!(pump_until(Duration::from_secs(3), || host_b.is_mapped()));
    place_window(&host_b, HOST_B, 560, 0);

    let trigger_a =
        find_by_name(view_a.widget(), "focus:action:primary.activate").expect("host a trigger");
    let trigger_b =
        find_by_name(view_b.widget(), "focus:action:primary.activate").expect("host b trigger");
    let clicks_a = Rc::new(Cell::new(0u32));
    let clicks_b = Rc::new(Cell::new(0u32));
    if let Ok(button) = trigger_a.clone().downcast::<gtk4::Button>() {
        let clicks = Rc::clone(&clicks_a);
        button.connect_clicked(move |_| clicks.set(clicks.get() + 1));
    }
    if let Ok(button) = trigger_b.clone().downcast::<gtk4::Button>() {
        let clicks = Rc::clone(&clicks_b);
        button.connect_clicked(move |_| clicks.set(clicks.get() + 1));
    }
    let events_a = view_a.user_events();
    let events_b = view_b.user_events();

    // Both hosts share one application-managed group that is not GTK's default
    // group, so restoring the original group is distinguishable from falling
    // back to the default one.
    let session_group = gtk4::WindowGroup::new();
    session_group.add_window(&host_a);
    session_group.add_window(&host_b);
    let original_a = host_a.group();
    assert!(
        original_a == session_group && host_b.group() == session_group,
        "both hosts must live in the application's own group"
    );
    assert!(trigger_a.is_sensitive(), "host a trigger must be enabled");
    let point_a_before = widget_center_on_screen(&host_a, HOST_A, &trigger_a);

    // Control: this exact point dispatches on host A before the dialog exists.
    focus_window(&host_a);
    assert!(pump_until(Duration::from_secs(2), || host_a.is_active()));
    click_screen_point(point_a_before.0, point_a_before.1);
    let mut first = None;
    assert!(pump_until(Duration::from_secs(2), || {
        match events_a.try_recv() {
            Ok(event) => {
                first = Some(event);
                true
            }
            Err(_) => false,
        }
    }));
    assert_eq!(
        first
            .expect("host a dispatches before its dialog")
            .action_id,
        ActionId::new("primary.activate")
    );
    assert_eq!(clicks_a.get(), 1);

    view_a
        .update(
            confirmation_model(),
            tokens.clone(),
            accessibility.clone(),
            2,
        )
        .expect("dialog opens in host a");
    let mut dialog = None;
    assert!(pump_until(Duration::from_secs(3), || {
        dialog = modal_dialog(&host_a);
        dialog.is_some()
    }));
    let dialog = dialog.expect("confirmation is presented in host a");
    assert!(pump_until(Duration::from_secs(2), || dialog.is_active()));
    assert!(!host_a.is_active());
    // Keep the dialog clear of the trigger and assert the point still lands on
    // that enabled control before using it as the blocked-input probe.
    place_window(&dialog, "Keep trial layout?", 0, 600);
    assert_background_point(&host_a, HOST_A, &trigger_a, &dialog, point_a_before);
    assert!(
        host_a.group() != session_group && host_b.group() == session_group,
        "the dialog must move its host out of the shared group and leave the other host in it"
    );

    // The initiating host's background is dead, exactly like single-host mode.
    let focus_before = focus_name(&dialog);
    click_screen_point(point_a_before.0, point_a_before.1);
    pump_until(Duration::from_millis(500), || false);
    assert_eq!(clicks_a.get(), 1, "host a must stay blocked while modal");
    assert!(matches!(events_a.try_recv(), Err(TryRecvError::Empty)));
    assert!(dialog.is_active());
    assert_eq!(focus_name(&dialog), focus_before);

    // Host B lives outside that group, so it keeps focus and completes its own
    // action while host A's dialog is still open.
    focus_window(&host_b);
    assert!(
        pump_until(Duration::from_secs(2), || host_b.is_active()),
        "an unrelated host must still take focus"
    );
    click_widget(&host_b, &trigger_b);
    let mut received = None;
    assert!(pump_until(Duration::from_secs(2), || {
        match events_b.try_recv() {
            Ok(event) => {
                received = Some(event);
                true
            }
            Err(_) => false,
        }
    }));
    let event = received.expect("host b completes its own action");
    assert_eq!(event.action_id, ActionId::new("primary.activate"));
    assert_eq!(event.kind, UserEventKind::Activated);
    assert_eq!(clicks_b.get(), 1);
    assert!(host_b.is_active());
    assert!(!host_a.is_active());
    assert!(modal_dialog(&host_a).is_some());

    // A second confirmation model on the same host refreshes the open dialog;
    // the grab must survive so host A stays blocked while host B keeps working.
    view_a
        .update(
            confirmation_model_titled("Keep the second layout?", Direction::Ltr),
            tokens.clone(),
            accessibility.clone(),
            3,
        )
        .expect("host a dialog refreshes");
    pump_until(Duration::from_millis(300), || false);
    assert!(modal_dialog(&host_a).is_some(), "the dialog stays open");
    // A refresh may not request activation: host B must keep the keyboard
    // focus it already had, without being focused again by the test.
    assert!(
        host_b.is_active(),
        "a refresh must not take focus from the other host"
    );
    assert_eq!(
        dialog.title().as_deref(),
        Some("Keep the second layout?"),
        "the refresh must swap the dialog content"
    );
    // The blocked-input probe is only meaningful while the point still hits the
    // enabled trigger and is not covered by the dialog.
    place_window(&dialog, "Keep the second layout?", 0, 600);
    assert_background_point(&host_a, HOST_A, &trigger_a, &dialog, point_a_before);
    click_screen_point(point_a_before.0, point_a_before.1);
    pump_until(Duration::from_millis(500), || false);
    assert_eq!(
        clicks_a.get(),
        1,
        "a refreshed dialog must still block its host"
    );
    assert!(
        matches!(events_a.try_recv(), Err(TryRecvError::Empty)),
        "a refreshed dialog must not dispatch host a's action"
    );
    assert!(
        host_b.is_active(),
        "the blocked probe must not move focus away from host b"
    );
    click_widget(&host_b, &trigger_b);
    assert!(pump_until(Duration::from_secs(2), || {
        events_b.try_recv().is_ok()
    }));
    assert_eq!(
        clicks_b.get(),
        2,
        "host b keeps working across host a's refresh without refocusing"
    );

    // Closing host A's dialog restores its trigger and its original group,
    // without touching host B.
    view_a
        .update(
            model_button("Apply A", Availability::Enabled, Direction::Ltr),
            tokens.clone(),
            accessibility.clone(),
            4,
        )
        .expect("host a dialog closes");
    assert!(pump_until(Duration::from_secs(2), || modal_dialog(&host_a).is_none()));
    assert!(pump_until(Duration::from_secs(2), || focus_name(&host_a)
        .as_deref()
        == Some("focus:action:primary.activate")));
    assert!(
        host_a.group() == original_a,
        "closing must return host a to its original group, not the default one"
    );
    assert!(
        host_a.group() == host_b.group(),
        "both hosts are back in the shared application group"
    );
    // The rebuild replaced the trigger widget, so click the new control's own
    // centre: after the dialog is gone the host must be input-live again.
    let restored_trigger =
        find_by_name(view_a.widget(), "focus:action:primary.activate").expect("restored trigger");
    let restored_point = widget_center_on_screen(&host_a, HOST_A, &restored_trigger);
    click_screen_point(restored_point.0, restored_point.1);
    let mut restored_event = None;
    assert!(pump_until(Duration::from_secs(2), || {
        match events_a.try_recv() {
            Ok(event) => {
                restored_event = Some(event);
                true
            }
            Err(_) => false,
        }
    }));
    assert_eq!(
        restored_event
            .expect("the host is input-live after the dialog closes")
            .action_id,
        ActionId::new("primary.activate")
    );

    view_a.destroy();
    view_b.destroy();
    host_a.destroy();
    host_b.destroy();
}

/// A host may switch to a confirmation before the view is mapped; the dialog
/// must still be presented on the first map, and the view tree must be
/// releasable afterwards (the map hook must not keep a strong reference to it).
fn confirmation_presents_on_first_map_and_releases_the_view() {
    if !display_ready() {
        return;
    }
    let tokens = DisplayTokens::default();
    let accessibility = AccessibilityPreferences::default();
    let host = gtk4::Window::new();
    host.set_title(Some("luwe-sdk-premount"));
    host.set_default_size(480, 360);
    let mut view = Control::bind(
        model_button("Apply", Availability::Enabled, Direction::Ltr),
        tokens.clone(),
        accessibility.clone(),
        1,
    )
    .expect("view binds");
    view.update(
        confirmation_model(),
        tokens.clone(),
        accessibility.clone(),
        2,
    )
    .expect("a confirmation binds before the view is mounted");
    assert!(
        modal_dialog(&host).is_none(),
        "an unmounted view must not open a modal window"
    );
    host.set_child(Some(view.widget()));
    host.present();
    assert!(pump_until(Duration::from_secs(3), || host.is_mapped()));
    assert!(
        pump_until(Duration::from_secs(3), || modal_dialog(&host).is_some()),
        "a confirmation chosen before mount must be presented on the first map"
    );
    let released = view.widget().downgrade();
    view.destroy();
    host.destroy();
    // The host binding keeps the GTK window object alive, so the widget tree is
    // only releasable once the test drops its last handle.
    drop(host);
    assert!(
        pump_until(Duration::from_secs(2), || released.upgrade().is_none()),
        "destroying the view must release its widget tree"
    );

    // A view that starts in a confirmation follows the same release path.
    let dialog_host = gtk4::Window::new();
    dialog_host.set_title(Some("luwe-sdk-premount-dialog"));
    dialog_host.set_default_size(480, 360);
    let dialog_view = Control::bind(
        confirmation_model(),
        tokens.clone(),
        accessibility.clone(),
        1,
    )
    .expect("a confirmation view binds");
    dialog_host.set_child(Some(dialog_view.widget()));
    dialog_host.present();
    assert!(
        pump_until(Duration::from_secs(3), || modal_dialog(&dialog_host)
            .is_some()),
        "a view that starts in a confirmation must present its dialog"
    );
    let dialog_released = dialog_view.widget().downgrade();
    dialog_view.destroy();
    dialog_host.destroy();
    drop(dialog_host);
    assert!(
        pump_until(Duration::from_secs(2), || {
            dialog_released.upgrade().is_none()
        }),
        "the dialog owner must be released with the view"
    );
}

fn update_preserves_focus_and_renders_disabled_reasons() {
    if !display_ready() {
        return;
    }
    let tokens = DisplayTokens::default();
    let accessibility = AccessibilityPreferences::default();
    let window = gtk4::Window::new();

    let mut options = scale_options();
    options.push(luwe_sdk_controls::SelectionOption {
        value: "150".into(),
        label: "150%".into(),
        disabled_reason: Some("Unavailable while the session is offline".into()),
    });
    let mut view = Control::bind(
        selection_model(options.clone()),
        tokens.clone(),
        accessibility.clone(),
        1,
    )
    .expect("selection binds");
    window.set_child(Some(view.widget()));
    window.present();
    drain_main_context();

    let list = find_list(view.widget()).expect("list");
    let second = list.row_at_index(1).expect("second row");
    second.grab_focus();
    drain_main_context();
    assert_eq!(focus_name(&window).as_deref(), Some("focus:option:125"));

    // Rebuilding the tree on update must not drop focus.
    view.update(
        selection_model(options),
        tokens.clone(),
        accessibility.clone(),
        2,
    )
    .expect("update keeps the same model kind");
    drain_main_context();
    assert_eq!(focus_name(&window).as_deref(), Some("focus:option:125"));

    // C-29: a disabled option shows its reason in place and exposes it to
    // assistive technology on the same row.
    let list = find_list(view.widget()).expect("list");
    let disabled = list.row_at_index(2).expect("third row");
    assert!(!disabled.is_sensitive());
    assert!(contains_label(
        disabled.upcast_ref(),
        "Unavailable while the session is offline"
    ));
    assert!(accessible_has_property(
        disabled.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_DESCRIPTION
    ));
    assert!(accessible_description_matches(
        disabled.upcast_ref(),
        "Unavailable while the session is offline"
    ));
    view.destroy();
}
