#[path = "../examples/controls_showcase/fixtures/mod.rs"]
mod fixtures;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fixtures::files::FilesFixture;
use fixtures::settings::SettingsFixture;
use fixtures::shell::{ProgressItem, ProgressSnapshot, ShellFixture};
use fixtures::{apply_text_scale, ShowcaseFixture, ShowcaseOptions, Viewport};
use gtk4::gio::prelude::ListModelExt;
use gtk4::prelude::*;
use gtk4::{Button as GtkButton, DrawingArea, ScrolledWindow, Window};
use luwe_sdk_controls::{ActionId, Direction, MessageSeverity, Theme, ViewMode};

fn display_ready() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("GTK 4 display is required for the showcase integration test");
    }
    eprintln!("skipping showcase integration test: no display");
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
        panic!("xdotool is required to drive real GTK input in the showcase test");
    }
    eprintln!("skipping showcase integration test: xdotool is not installed");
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

fn xdotool(args: &[&str]) -> String {
    let output = std::process::Command::new("xdotool")
        .args(args)
        .output()
        .expect("xdotool is required for the real input showcase test");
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

fn window_id(window: &Window, title: &str) -> String {
    window.set_title(Some(title));
    let pattern = format!("^{}$", regex_escape(title));
    let ids = xdotool(&["search", "--sync", "--onlyvisible", "--name", &pattern]);
    ids.lines()
        .next()
        .expect("xdotool reported the window")
        .to_string()
}

fn focus_window(window: &Window) {
    let title = window.title().expect("test window has a title").to_string();
    let pattern = format!("^{}$", regex_escape(&title));
    let id = xdotool(&["search", "--sync", "--onlyvisible", "--name", &pattern]);
    let id = id.lines().next().expect("xdotool reported the test window");
    xdotool(&["windowfocus", "--sync", id]);
}

fn send_key(window: &Window, keys: &str) {
    focus_window(window);
    xdotool(&["key", "--clearmodifiers", keys]);
}

fn live_bounds(window: &Window, widget: &gtk4::Widget) -> gtk4::graphene::Rect {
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

fn click_widget_with_button(window: &Window, widget: &gtk4::Widget, button: &str, ctrl: bool) {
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

fn click_widget(window: &Window, widget: &gtk4::Widget) {
    click_widget_with_button(window, widget, "1", false);
}

fn right_click_widget(window: &Window, widget: &gtk4::Widget) {
    click_widget_with_button(window, widget, "3", false);
}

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

fn find_list_box(root: &gtk4::Widget) -> Option<gtk4::ListBox> {
    if let Ok(list) = root.clone().downcast::<gtk4::ListBox>() {
        return Some(list);
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        if let Some(found) = find_list_box(&candidate) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

fn click_gesture_buttons(widget: &gtk4::Widget) -> Vec<u32> {
    let controllers = widget.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .filter_map(|controller| controller.downcast::<gtk4::GestureClick>().ok())
        .map(|gesture| gesture.button())
        .collect()
}

fn named_widget(root: &gtk4::Widget, name: &str) -> gtk4::Widget {
    find_named(root, name).unwrap_or_else(|| panic!("missing widget {name}"))
}

fn collect_named(root: &gtk4::Widget, name: &str, out: &mut Vec<gtk4::Widget>) {
    if root.widget_name() == name {
        out.push(root.clone());
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        collect_named(&candidate, name, out);
        child = candidate.next_sibling();
    }
}

fn contains_label<W: IsA<gtk4::Widget>>(widget: &W, needle: &str) -> bool {
    let widget = widget.upcast_ref::<gtk4::Widget>();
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

fn focus_name(window: &Window) -> Option<String> {
    gtk4::prelude::GtkWindowExt::focus(window).map(|widget| widget.widget_name().to_string())
}

fn focused_name_under(root: &gtk4::Widget) -> Option<String> {
    if root.has_focus() {
        let name = root.widget_name().to_string();
        if !name.is_empty() {
            return Some(name);
        }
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

fn has_focusable_action(widget: &gtk4::Widget) -> bool {
    if widget.is_focusable() && widget.widget_name().starts_with("focus:action:") {
        return true;
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        if has_focusable_action(&candidate) {
            return true;
        }
        child = candidate.next_sibling();
    }
    false
}

fn button_named(root: &gtk4::Widget, name: &str) -> GtkButton {
    named_widget(root, name)
        .downcast::<GtkButton>()
        .unwrap_or_else(|_| panic!("{name} is a button"))
}

fn present_fixture<T: ShowcaseFixture>(
    fixture: &T,
    title: &str,
    options: &ShowcaseOptions,
) -> Window {
    apply_text_scale(options.text_scale);
    let window = Window::new();
    window.set_title(Some(title));
    let (width, height) = options.viewport.size();
    window.set_default_size(width, height);
    window.set_child(Some(fixture.stage()));
    window.present();
    assert!(
        pump_until(Duration::from_secs(3), || window.is_mapped()),
        "{title} mapped"
    );
    pump_short();
    window
}

fn reveal(scroll: &ScrolledWindow, window: &Window, widget: &gtk4::Widget) {
    for _ in 0..8 {
        drain_main_context();
        let Some(bounds) = widget.compute_bounds(window) else {
            pump_short();
            continue;
        };
        let viewport_height = f64::from(window.height());
        let top = f64::from(bounds.y());
        let bottom = top + f64::from(bounds.height());
        let mut delta = 0.0;
        if top < 16.0 {
            delta = top - 16.0;
        } else if bottom > viewport_height - 16.0 {
            delta = bottom - viewport_height + 16.0;
        }
        if delta.abs() < 1.0 {
            return;
        }
        let adjustment = scroll.vadjustment();
        let maximum = (adjustment.upper() - adjustment.page_size()).max(adjustment.lower());
        adjustment.set_value((adjustment.value() + delta).clamp(adjustment.lower(), maximum));
        pump_short();
    }
}

fn click_in_page(
    window: &Window,
    scroll: &ScrolledWindow,
    widget: &gtk4::Widget,
    options: &ShowcaseOptions,
) {
    apply_text_scale(options.text_scale);
    if widget.is_sensitive() && widget.is_focusable() {
        widget.grab_focus();
        drain_main_context();
        pump_short();
    }
    reveal(scroll, window, widget);
    pump_short();
    click_widget(window, widget);
}

fn right_click_in_page(
    window: &Window,
    scroll: &ScrolledWindow,
    widget: &gtk4::Widget,
    options: &ShowcaseOptions,
) {
    apply_text_scale(options.text_scale);
    reveal(scroll, window, widget);
    pump_short();
    right_click_widget(window, widget);
}

fn progress_snapshot() -> ProgressSnapshot {
    ProgressSnapshot {
        stage: "Copying 3 items to Archive".into(),
        detail: "2 copied, 1 pending host readback.".into(),
        percent: Some(37),
        items: vec![
            ProgressItem {
                name: "monthly-report.pdf".into(),
                state: "copied".into(),
            },
            ProgressItem {
                name: "monthly-summary.txt".into(),
                state: "copied".into(),
            },
            ProgressItem {
                name: "monthly-plan.txt".into(),
                state: "waiting".into(),
            },
        ],
        cancel_reason: None,
    }
}

fn shell_composition_scenario() {
    let options = ShowcaseOptions::default();
    let mut fixture = ShellFixture::new(&options);
    fixture.populate_default_snapshot();
    let window = present_fixture(&fixture, "luwe-showcase-shell", &options);

    // N7: a host-provided 0..=100 percentage renders exactly; unknown renders no number.
    assert!(fixture.progress.percent_label.is_visible());
    assert_eq!(fixture.progress.percent_label.text(), "37%");
    assert!(fixture.progress.progress.is_visible());
    assert!((fixture.progress.progress.fraction() - 0.37).abs() < 0.001);
    assert!(contains_label(
        &fixture.progress.items_box,
        "monthly-plan.txt: waiting"
    ));
    let base_announcements = fixture.progress.announcement_count;

    let unknown = ProgressSnapshot {
        percent: None,
        ..progress_snapshot()
    };
    fixture.progress.update(&unknown, &options);
    assert!(!fixture.progress.percent_label.is_visible());
    assert_eq!(fixture.progress.percent_label.text(), "");
    assert!(!fixture.progress.progress.is_visible());
    assert_eq!(
        fixture.progress.announcement_count, base_announcements,
        "an unchanged stage is not re-announced"
    );

    // 100% with pending host confirmation is shown as 100%, not as success.
    let pending_confirmation = ProgressSnapshot {
        detail: "All items copied; host confirmation pending.".into(),
        percent: Some(100),
        ..progress_snapshot()
    };
    fixture.progress.update(&pending_confirmation, &options);
    assert_eq!(fixture.progress.percent_label.text(), "100%");
    assert!(fixture.progress.progress.is_visible());
    assert_eq!(fixture.progress.last_severity, Some(MessageSeverity::Info));
    assert!(contains_label(
        fixture.progress.stage_view.widget(),
        "host confirmation pending"
    ));
    assert_eq!(fixture.progress.announcement_count, base_announcements + 1);
    let cancel = button_named(
        fixture.progress.cancel_view.widget(),
        "focus:action:task.cancel",
    );
    assert!(
        cancel.is_sensitive(),
        "100% does not finish or uncancel a task"
    );
    fixture.progress.update(&pending_confirmation, &options);
    assert_eq!(
        fixture.progress.announcement_count,
        base_announcements + 1,
        "a repeated snapshot is announced once"
    );

    // Out-of-range values are never clamped or fabricated; partial failure is readable.
    let partial_failure = ProgressSnapshot {
        detail: "One item failed; copy stopped.".into(),
        percent: Some(140),
        items: vec![
            ProgressItem {
                name: "monthly-report.pdf".into(),
                state: "copied".into(),
            },
            ProgressItem {
                name: "monthly-summary.txt".into(),
                state: "copied".into(),
            },
            ProgressItem {
                name: "monthly-plan.txt".into(),
                state: "failed: no permission".into(),
            },
        ],
        cancel_reason: None,
        ..progress_snapshot()
    };
    fixture.progress.update(&partial_failure, &options);
    assert!(!fixture.progress.percent_label.is_visible());
    assert_eq!(fixture.progress.percent_label.text(), "");
    assert!(!fixture.progress.progress.is_visible());
    assert_eq!(fixture.progress.last_severity, Some(MessageSeverity::Error));
    assert!(contains_label(
        &fixture.progress.items_box,
        "failed: no permission"
    ));
    assert_eq!(fixture.progress.announcement_count, base_announcements + 2);

    // Cancel is a host intention: one activation requests cancellation; a disabled
    // control keeps its reason and emits nothing.
    fixture.progress.update(&unknown, &options);
    fixture.handle_pending_events();
    let cancel = button_named(
        fixture.progress.cancel_view.widget(),
        "focus:action:task.cancel",
    );
    click_in_page(&window, &fixture.page.scroll, cancel.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.progress.cancel_request_count == 1
    }));
    fixture.progress.update(
        &ProgressSnapshot {
            cancel_reason: Some("Task already finished".into()),
            ..progress_snapshot()
        },
        &options,
    );
    fixture.handle_pending_events();
    let cancel = button_named(
        fixture.progress.cancel_view.widget(),
        "focus:action:task.cancel",
    );
    assert!(!cancel.is_sensitive());
    assert!(contains_label(
        fixture.progress.cancel_view.widget(),
        "Task already finished"
    ));
    click_in_page(&window, &fixture.page.scroll, cancel.upcast_ref(), &options);
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(fixture.progress.cancel_request_count, 1);

    // Reduced motion keeps stage text without animation.
    let reduced = ShowcaseOptions {
        reduced_motion: true,
        ..ShowcaseOptions::default()
    };
    let mut reduced_fixture = ShellFixture::new(&reduced);
    assert!(!reduced_fixture.progress.spinner.is_visible());
    assert!(!reduced_fixture.progress.spinner.is_spinning());
    reduced_fixture.progress.update(&unknown, &reduced);
    assert!(contains_label(
        reduced_fixture.progress.stage_view.widget(),
        "Copying 3 items to Archive"
    ));
    assert_eq!(reduced_fixture.progress.announcement_count, 1);
    reduced_fixture.progress.update(&unknown, &reduced);
    assert_eq!(
        reduced_fixture.progress.announcement_count, 1,
        "repeated snapshots are silent under reduced motion too"
    );
    drop(reduced_fixture);

    // N8: status has no extra focus or events and only announces on actual change.
    assert!(
        !has_focusable_action(fixture.status.container.upcast_ref()),
        "inline status adds no focusable action"
    );
    let status_before = fixture.status.announcement_count;
    let degraded_body = "Degraded: host service unreachable.";
    fixture.status.update(
        "!",
        "Degraded",
        degraded_body,
        MessageSeverity::Warning,
        &options,
    );
    assert_eq!(fixture.status.announcement_count, status_before + 1);
    assert!(contains_label(fixture.status.view.widget(), "! Degraded"));
    assert!(contains_label(fixture.status.view.widget(), degraded_body));
    fixture.status.update(
        "!",
        "Degraded",
        degraded_body,
        MessageSeverity::Warning,
        &options,
    );
    assert_eq!(fixture.status.announcement_count, status_before + 1);
    assert!(matches!(
        fixture.status.events.try_recv(),
        Err(TryRecvError::Empty)
    ));

    // N9: dismissing a toast hides the banner but leaves the notification card,
    // its read state and the host-owned task result untouched.
    assert!(fixture.toast.visible());
    assert!(contains_label(
        &fixture.toast.container,
        "2 items copied to Archive."
    ));
    let dismiss = button_named(
        fixture.toast.dismiss_view.widget(),
        "focus:action:toast.dismiss",
    );
    click_in_page(
        &window,
        &fixture.page.scroll,
        dismiss.upcast_ref(),
        &options,
    );
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.toast.dismiss_count == 1
    }));
    assert!(!fixture.toast.visible());
    assert!(!fixture.notification.read);
    assert_eq!(fixture.notification.request_count, 0);
    assert!(contains_label(
        fixture.notification.view.widget(),
        "Backup finished"
    ));

    // N9: mark-read is requested once; pending disables the write action with a
    // reason until the host confirms; the read-only card drops the write action.
    let mark_read = button_named(
        fixture.notification.view.widget(),
        "focus:action:notify.mark-read",
    );
    click_in_page(
        &window,
        &fixture.page.scroll,
        mark_read.upcast_ref(),
        &options,
    );
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.notification.request_count == 1
    }));
    assert!(fixture.notification.pending);
    assert!(!fixture.notification.read);
    let mark_read = button_named(
        fixture.notification.view.widget(),
        "focus:action:notify.mark-read",
    );
    assert!(!mark_read.is_sensitive());
    assert!(contains_label(
        fixture.notification.view.widget(),
        "waiting for host readback"
    ));
    click_in_page(
        &window,
        &fixture.page.scroll,
        mark_read.upcast_ref(),
        &options,
    );
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(fixture.notification.request_count, 1);
    fixture.notification.host_confirm_read(&options);
    fixture.handle_pending_events();
    assert!(fixture.notification.read);
    assert!(contains_label(
        fixture.notification.view.widget(),
        "Read state confirmed by the host"
    ));
    assert!(
        find_named(
            fixture.notification.view.widget(),
            "focus:action:notify.mark-read"
        )
        .is_none(),
        "read-only card hides the write action"
    );
    assert_eq!(fixture.notification.request_count, 1);

    // B3 composition: the host confirms the effective value after the request.
    let quiet = button_named(fixture.quiet_view.widget(), "focus:action:quiet.toggle");
    click_in_page(&window, &fixture.page.scroll, quiet.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.quiet_toggle_count == 1
    }));
    assert!(fixture.quiet.checked);
    let quiet = button_named(fixture.quiet_view.widget(), "focus:action:quiet.toggle");
    assert!(quiet.has_css_class("luwe-on"));
    assert!(contains_label(fixture.quiet_view.widget(), "Quiet mode"));
    assert!(contains_label(fixture.quiet_view.widget(), "On"));

    window.destroy();
    pump_short();
}

fn settings_readback_scenario() {
    let options = ShowcaseOptions::default();
    let mut fixture = SettingsFixture::new(&options);
    let window = present_fixture(&fixture, "luwe-showcase-settings", &options);

    // N1: a slider change stages only the candidate; the actual value is unchanged.
    let slider = named_widget(
        fixture.page.stage.upcast_ref(),
        "focus:action:display-scale.adjust",
    )
    .downcast::<DrawingArea>()
    .expect("display scale slider");
    reveal(&fixture.page.scroll, &window, slider.upcast_ref());
    slider.grab_focus();
    drain_main_context();
    pump_short();
    send_key(&window, "End");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.slider.candidate == 200
    }));
    assert_eq!(fixture.slider.actual, 100);
    assert!(contains_label(&fixture.actual_label, "Actual: 100%"));
    assert!(contains_label(&fixture.candidate_label, "Candidate: 200%"));

    // Applying only requests host readback; the actual value stays at 100%.
    let apply = button_named(fixture.apply_view.widget(), "focus:action:display.try");
    click_in_page(&window, &fixture.page.scroll, apply.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.apply_count == 1
    }));
    assert!(fixture.pending);
    assert_eq!(fixture.slider.actual, 100);
    assert!(contains_label(
        &fixture.requested_label,
        "Requested: 200% (waiting for readback)"
    ));
    let apply = button_named(fixture.apply_view.widget(), "focus:action:display.try");
    assert!(!apply.is_sensitive());
    assert!(contains_label(
        fixture.apply_view.widget(),
        "Waiting for host readback"
    ));
    click_in_page(&window, &fixture.page.scroll, apply.upcast_ref(), &options);
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(fixture.apply_count, 1);

    // Host readback updates the actual value and clears the pending state.
    fixture.host_confirm_readback();
    fixture.handle_pending_events();
    assert_eq!(fixture.slider.actual, 200);
    assert_eq!(fixture.readback_count, 1);
    assert!(!fixture.pending);
    assert!(contains_label(
        &fixture.actual_label,
        "Actual: 200% (host-confirmed)"
    ));
    assert!(contains_label(fixture.status_view.widget(), "Applied"));
    assert!(contains_label(
        fixture.status_view.widget(),
        "Host read back 200%"
    ));
    let apply = button_named(fixture.apply_view.widget(), "focus:action:display.try");
    assert!(apply.is_sensitive());

    // Failure leaves actual unchanged and exposes a retry action.
    let slider = named_widget(
        fixture.page.stage.upcast_ref(),
        "focus:action:display-scale.adjust",
    )
    .downcast::<DrawingArea>()
    .expect("display scale slider");
    reveal(&fixture.page.scroll, &window, slider.upcast_ref());
    slider.grab_focus();
    drain_main_context();
    pump_short();
    send_key(&window, "Home");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.slider.candidate == 50
    }));
    let apply = button_named(fixture.apply_view.widget(), "focus:action:display.try");
    click_in_page(&window, &fixture.page.scroll, apply.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.apply_count == 2
    }));
    fixture.host_fail_readback("Display service unavailable");
    fixture.handle_pending_events();
    assert_eq!(fixture.slider.actual, 200);
    assert!(fixture.failed);
    assert!(contains_label(
        fixture.status_view.widget(),
        "Display service unavailable"
    ));
    let retry = button_named(fixture.status_view.widget(), "focus:action:display.retry");
    click_in_page(&window, &fixture.page.scroll, retry.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.apply_count == 3
    }));
    assert!(fixture.pending);
    fixture.host_confirm_readback();
    fixture.handle_pending_events();
    assert_eq!(fixture.slider.actual, 50);
    assert_eq!(fixture.readback_count, 2);
    assert!(!fixture.failed);

    // B6 composition: disabled categories keep their reason and stay put.
    let navigation_list =
        find_list_box(fixture.navigation_view.widget()).expect("navigation ListBox");
    assert!(
        !navigation_list.activates_on_single_click(),
        "navigation ListBox must disable default single-click activation"
    );
    let network = named_widget(
        fixture.navigation_view.widget(),
        "focus:action:category.network",
    );
    assert!(!network.is_sensitive());
    assert_eq!(
        network.tooltip_text().as_deref(),
        Some("This seat has no network permission")
    );
    assert!(!network.grab_focus());
    click_in_page(
        &window,
        &fixture.page.scroll,
        network.upcast_ref(),
        &options,
    );
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(fixture.current, "category.display");
    assert_eq!(fixture.navigation_event_count, 0);
    assert!(matches!(
        fixture.navigation_events.try_recv(),
        Err(TryRecvError::Empty)
    ));
    let sound = named_widget(
        fixture.navigation_view.widget(),
        "focus:action:category.sound",
    );
    assert_eq!(
        click_gesture_buttons(&sound),
        vec![1],
        "navigation row must own exactly one primary click gesture"
    );
    if let Some(row_content) = sound.first_child() {
        assert!(
            click_gesture_buttons(&row_content).is_empty(),
            "row content must not add a second pointer activation path"
        );
    }
    click_in_page(&window, &fixture.page.scroll, sound.upcast_ref(), &options);
    pump_short();
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.current == "category.sound"
    }));
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(
        fixture.navigation_event_count, 1,
        "one pointer click emits exactly one legacy Activated event"
    );
    assert!(matches!(
        fixture.navigation_events.try_recv(),
        Err(TryRecvError::Empty)
    ));

    window.destroy();
    pump_short();
}

fn files_wide_scenario() {
    let options = ShowcaseOptions::default();
    let mut fixture = FilesFixture::new(&options);
    let window = present_fixture(&fixture, "luwe-showcase-files", &options);
    let scroll = fixture.page.scroll.clone();

    // N2: arrow keys move focus only; Enter activates the tab once.
    let files_tab = fixture.tabs.button(0);
    reveal(&scroll, &window, files_tab.upcast_ref());
    files_tab.grab_focus();
    drain_main_context();
    pump_short();
    send_key(&window, "Right");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:tab.properties")
    }));
    assert_eq!(fixture.tabs.current, 0);
    assert_eq!(fixture.tabs.activation_count, 0);
    assert!(contains_label(
        &fixture.tabs.current_label,
        "Current panel: Files"
    ));
    assert!(matches!(
        fixture.tabs.events[0].try_recv(),
        Err(TryRecvError::Empty)
    ));
    assert!(matches!(
        fixture.tabs.events[1].try_recv(),
        Err(TryRecvError::Empty)
    ));
    send_key(&window, "Return");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.tabs.activation_count == 1
    }));
    assert_eq!(fixture.tabs.current, 1);
    assert!(contains_label(
        &fixture.tabs.current_label,
        "Current panel: Properties"
    ));
    assert!(contains_label(&fixture.tabs.button(1), "● Properties"));
    assert!(!contains_label(&fixture.tabs.button(0), "●"));

    // N3 wide: ancestor activation navigates once; a disabled ancestor stays inert.
    let home = button_named(
        fixture.breadcrumb.container.upcast_ref(),
        "focus:action:crumb.home",
    );
    click_in_page(&window, &scroll, home.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.breadcrumb.nav_count == 1
    }));
    assert_eq!(
        fixture.breadcrumb.last_nav,
        Some(ActionId::new("crumb.home"))
    );
    let archive = button_named(
        fixture.breadcrumb.container.upcast_ref(),
        "focus:action:crumb.archive",
    );
    assert!(!archive.is_sensitive());
    assert!(contains_label(
        &fixture.breadcrumb.container,
        "No read permission for Archive"
    ));
    click_in_page(&window, &scroll, archive.upcast_ref(), &options);
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(fixture.breadcrumb.nav_count, 1);

    // N6: the tooltip is supplemental, non-focusable text; the error reason is
    // always visible independently of it.
    assert!(!fixture.tooltip_label.is_focusable());
    assert_eq!(
        fixture.tooltip_label.tooltip_text().as_deref(),
        Some("Supplemental hint only; the visible label carries the full meaning.")
    );
    assert!(fixture.error_label.is_visible());
    assert!(contains_label(
        &fixture.error_label,
        "No permission for this location"
    ));

    // N5: Tab leaves the non-modal popover to the next host control; Escape
    // returns to the anchor without a business event.
    let anchor = fixture.popover.anchor_button();
    click_in_page(&window, &scroll, anchor.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.popover.popover.is_visible()
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:view-options.sort-name")
    }));
    send_key(&window, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:view-options.sort-modified")
    }));
    assert!(fixture.popover.popover.is_visible());
    send_key(&window, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        !fixture.popover.popover.is_visible()
            && focus_name(&window).as_deref() == Some("focus:action:files.open-terminal")
    }));
    fixture.handle_pending_events();
    assert_eq!(fixture.popover.activation_count, 0);

    click_in_page(&window, &scroll, anchor.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.popover.popover.is_visible()
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:view-options.sort-name")
    }));
    send_key(&window, "Escape");
    assert!(pump_until(Duration::from_secs(2), || {
        !fixture.popover.popover.is_visible()
            && focus_name(&window).as_deref() == Some("focus:action:view-options.open")
    }));
    fixture.handle_pending_events();
    assert_eq!(fixture.popover.activation_count, 0);

    click_in_page(&window, &scroll, anchor.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.popover.popover.is_visible()
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:view-options.sort-name")
    }));
    send_key(&window, "Return");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.popover.activation_count == 1
    }));
    assert_eq!(
        fixture.popover.last_action,
        Some(ActionId::new("view-options.sort-name"))
    );
    assert!(!fixture.popover.popover.is_visible());
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:view-options.open")
    }));

    // N4: Shift+F10 targets the bound selection; disabled commands are inert
    // with their reason readable; Escape returns to the source without a command.
    let collection = fixture.collection_view.widget().clone();
    reveal(&scroll, &window, collection.upcast_ref());
    assert!(fixture.collection_focus("a"));
    assert!(pump_until(Duration::from_secs(2), || {
        focused_name_under(fixture.collection_view.widget()).as_deref()
            == Some("focus:collection-item:a")
    }));
    send_key(&window, "shift+F10");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture
            .menu
            .popover
            .as_ref()
            .is_some_and(|popover| popover.is_visible())
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:files.copy")
    }));
    let menu_content = fixture
        .menu
        .popover
        .as_ref()
        .and_then(|popover| popover.child())
        .expect("context menu content");
    assert!(contains_label(&menu_content, "2 selected items"));
    let delete_view = fixture
        .menu
        .view_for(&ActionId::new("files.delete"))
        .expect("delete command view");
    let delete_button = button_named(delete_view.widget(), "focus:action:files.delete");
    assert!(!delete_button.is_sensitive());
    assert!(contains_label(
        delete_view.widget(),
        "No permission for this location"
    ));
    assert!(!delete_button.grab_focus());
    delete_button.emit_clicked();
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(fixture.menu.command_count, 0);
    assert_eq!(fixture.command_count, 0);

    send_key(&window, "Down");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:files.move-trash")
    }));
    send_key(&window, "Down");
    pump_short();
    assert_eq!(
        focus_name(&window).as_deref(),
        Some("focus:action:files.move-trash"),
        "there is no enabled command after Move to Trash"
    );
    send_key(&window, "Return");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.command_count == 1
    }));
    assert_eq!(
        fixture.last_command,
        Some(ActionId::new("files.move-trash"))
    );
    assert!(contains_label(
        &fixture.command_caption,
        "Host command count: 1 · last files.move-trash"
    ));
    assert!(pump_until(Duration::from_secs(2), || {
        fixture
            .menu
            .popover
            .as_ref()
            .is_none_or(|popover| !popover.is_visible())
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:collection-item:a")
    }));

    // Right-click on an unselected item targets only that item; Escape restores it.
    let item_c = named_widget(fixture.collection_view.widget(), "focus:collection-item:c");
    right_click_in_page(&window, &scroll, item_c.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture
            .menu
            .popover
            .as_ref()
            .is_some_and(|popover| popover.is_visible())
    }));
    let menu_content = fixture
        .menu
        .popover
        .as_ref()
        .and_then(|popover| popover.child())
        .expect("context menu content");
    assert!(contains_label(&menu_content, "monthly-plan.txt"));
    assert_eq!(
        fixture.collection.selected_item_ids,
        vec![
            luwe_sdk_controls::ItemId::new("a"),
            luwe_sdk_controls::ItemId::new("b")
        ],
        "opening a menu does not change the selection"
    );
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:files.copy")
    }));
    send_key(&window, "Escape");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture
            .menu
            .popover
            .as_ref()
            .is_none_or(|popover| !popover.is_visible())
            && focus_name(&window).as_deref() == Some("focus:collection-item:c")
    }));
    fixture.handle_pending_events();
    assert_eq!(fixture.menu.command_count, 1);
    assert_eq!(fixture.command_count, 1);
    assert_eq!(
        fixture.collection.selected_item_ids,
        vec![
            luwe_sdk_controls::ItemId::new("a"),
            luwe_sdk_controls::ItemId::new("b")
        ]
    );

    // L2 composition: view and sort snapshots preserve the selected IDs and
    // keep the announced count stable.
    let grid = button_named(fixture.grid_view.widget(), "focus:action:files.view-grid");
    click_in_page(&window, &scroll, grid.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.collection.view_mode == ViewMode::Grid
    }));
    assert!(contains_label(fixture.grid_view.widget(), "● Grid"));
    assert!(!contains_label(fixture.list_view.widget(), "●"));
    assert_eq!(fixture.collection.selected_item_ids.len(), 2);
    assert!(contains_label(
        fixture.collection_view.widget(),
        "2 selected"
    ));
    let sort = button_named(fixture.sort_view.widget(), "focus:action:files.sort-toggle");
    click_in_page(&window, &scroll, sort.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture
            .collection
            .sort_label
            .as_deref()
            .is_some_and(|label| label.contains("descending"))
    }));
    let order: Vec<_> = fixture
        .collection
        .items
        .iter()
        .map(|item| item.item_id.as_str().to_string())
        .collect();
    assert_eq!(order, vec!["c", "b", "a"]);
    assert_eq!(fixture.collection.selected_item_ids.len(), 2);
    assert!(contains_label(
        fixture.collection_view.widget(),
        "2 selected"
    ));

    // N10 dialog: a three-action modal conflict dialog keeps the safe action
    // first, traps Tab in its own window, and lets another host window work.
    let dialog_trigger = button_named(
        fixture.dialog_view.widget(),
        "focus:action:files.copy-archive",
    );
    click_in_page(&window, &scroll, dialog_trigger.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(3), || {
        fixture.handle_pending_events();
        fixture
            .conflict
            .window
            .as_ref()
            .is_some_and(|dialog| dialog.is_mapped())
    }));
    let dialog = fixture.conflict.window.clone().expect("dialog window");
    assert!(dialog.is_modal());
    assert!(dialog.transient_for().is_some());
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&dialog).as_deref() == Some("focus:action:conflict.cancel")
    }));
    send_key(&dialog, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&dialog).as_deref() == Some("focus:action:conflict.skip")
    }));
    send_key(&dialog, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&dialog).as_deref() == Some("focus:action:conflict.replace")
    }));
    send_key(&dialog, "Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&dialog).as_deref() == Some("focus:action:conflict.cancel")
    }));
    send_key(&dialog, "shift+Tab");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&dialog).as_deref() == Some("focus:action:conflict.replace")
    }));

    let other_window = Window::new();
    other_window.set_title(Some("luwe-showcase-other-host"));
    other_window.set_default_size(240, 120);
    let other_button = GtkButton::with_label("Other window");
    let other_clicks = Arc::new(AtomicU32::new(0));
    let clicks_for_handler = Arc::clone(&other_clicks);
    other_button.connect_clicked(move |_| {
        clicks_for_handler.fetch_add(1, Ordering::SeqCst);
    });
    other_window.set_child(Some(&other_button));
    other_window.present();
    assert!(pump_until(Duration::from_secs(3), || other_window.is_mapped()));
    focus_window(&other_window);
    pump_short();
    click_widget(&other_window, other_button.upcast_ref());
    assert!(
        pump_until(Duration::from_secs(2), || {
            other_clicks.load(Ordering::SeqCst) == 1
        }),
        "another host window remains usable while the modal dialog is open"
    );
    other_window.destroy();
    pump_short();

    send_key(&dialog, "Escape");
    assert!(pump_until(Duration::from_secs(3), || {
        fixture.handle_pending_events();
        fixture.conflict.window.is_none() && !fixture.conflict.open
    }));
    assert_eq!(fixture.conflict.action_count, 1);
    assert_eq!(
        fixture.conflict.last_action,
        Some(ActionId::new("conflict.cancel"))
    );
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:files.copy-archive")
    }));

    // Target invalidation withdraws the old confirmation: buttons stop working
    // and focus returns to the available trigger or the owning heading.
    let dialog_trigger = button_named(
        fixture.dialog_view.widget(),
        "focus:action:files.copy-archive",
    );
    click_in_page(&window, &scroll, dialog_trigger.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(3), || {
        fixture.handle_pending_events();
        fixture
            .conflict
            .window
            .as_ref()
            .is_some_and(|dialog| dialog.is_mapped())
    }));
    let old_buttons = fixture.conflict.buttons();
    assert_eq!(old_buttons.len(), 3);
    fixture.conflict.invalidate_target();
    fixture.handle_pending_events();
    assert!(!fixture.conflict.valid);
    assert!(!fixture.conflict.open);
    assert!(fixture.conflict.window.is_none());
    assert_eq!(fixture.conflict.invalidations, 1);
    for button in &old_buttons {
        assert!(!button.is_sensitive());
        button.emit_clicked();
    }
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(
        fixture.conflict.action_count, 1,
        "old confirmation buttons execute nothing after invalidation"
    );
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:files.copy-archive")
    }));

    // While invalid, the trigger cannot reopen the stale dialog.
    click_in_page(&window, &scroll, dialog_trigger.upcast_ref(), &options);
    pump_short();
    fixture.handle_pending_events();
    assert!(fixture.conflict.window.is_none());
    assert!(!fixture.conflict.open);

    // Resetting the target allows a fresh confirmation; when the trigger is
    // unavailable, invalidation returns focus to the owning heading.
    fixture.conflict.reset_target();
    click_in_page(&window, &scroll, dialog_trigger.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(3), || {
        fixture.handle_pending_events();
        fixture
            .conflict
            .window
            .as_ref()
            .is_some_and(|dialog| dialog.is_mapped())
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        let dialog = fixture.conflict.window.clone().expect("dialog window");
        focus_name(&dialog).as_deref() == Some("focus:action:conflict.cancel")
    }));
    dialog_trigger.set_sensitive(false);
    fixture.conflict.invalidate_target();
    fixture.handle_pending_events();
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("showcase:page-heading")
    }));
    dialog_trigger.set_sensitive(true);

    window.destroy();
    pump_short();
}

fn files_narrow_scenario() {
    let options = ShowcaseOptions {
        theme: Theme::Light,
        direction: Direction::Rtl,
        text_scale: 200,
        viewport: Viewport::Narrow,
        reduced_motion: false,
        long_text: true,
    };
    let mut fixture = FilesFixture::new(&options);
    let window = present_fixture(&fixture, "luwe-showcase-files-narrow", &options);
    let scroll = fixture.page.scroll.clone();

    // N3 narrow: More paths folds ancestors in path order, never mirrored in RTL.
    let more_paths = fixture
        .breadcrumb
        .more_paths_button()
        .expect("narrow breadcrumb has More paths");
    click_in_page(&window, &scroll, more_paths.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture
            .breadcrumb
            .path_popover
            .as_ref()
            .is_some_and(|popover| popover.is_visible())
    }));
    let popover = fixture
        .breadcrumb
        .path_popover
        .clone()
        .expect("path popover");
    let content = popover.child().expect("path popover content");
    assert_eq!(
        content.direction(),
        gtk4::TextDirection::Ltr,
        "path names stay in ancestor-to-current order under RTL"
    );
    let content_box = content
        .clone()
        .downcast::<gtk4::Box>()
        .expect("path popover box");
    let mut ordered = Vec::new();
    for (name, key) in [
        ("Home", "focus:action:crumb.home"),
        ("Projects", "focus:action:crumb.projects"),
        ("Archive", "focus:action:crumb.archive"),
    ] {
        let button = button_named(&content, key);
        assert!(contains_label(&button, name));
        let bounds = button
            .compute_bounds(&content_box)
            .expect("path button bounds");
        ordered.push((f64::from(bounds.y()), name));
    }
    let current = named_widget(&content, "showcase:files:path-current");
    let current_bounds = current
        .compute_bounds(&content_box)
        .expect("current path bounds");
    ordered.push((f64::from(current_bounds.y()), "Workspace"));
    ordered.sort_by(|left, right| left.0.total_cmp(&right.0));
    let names: Vec<_> = ordered.iter().map(|(_, name)| *name).collect();
    assert_eq!(names, vec!["Home", "Projects", "Archive", "Workspace"]);
    let archive = button_named(&content, "focus:action:crumb.archive");
    assert!(!archive.is_sensitive());
    assert!(fixture
        .breadcrumb
        .popover_views
        .iter()
        .any(|view| contains_label(view.widget(), "No read permission for Archive")));
    archive.emit_clicked();
    pump_short();
    fixture.handle_pending_events();
    assert_eq!(fixture.breadcrumb.nav_count, 0);

    send_key(&window, "Escape");
    assert!(pump_until(Duration::from_secs(2), || {
        !popover.is_visible() && focus_name(&window).as_deref() == Some("focus:action:crumb.more")
    }));
    fixture.handle_pending_events();
    assert_eq!(fixture.breadcrumb.nav_count, 0);

    click_in_page(&window, &scroll, more_paths.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        popover.is_visible()
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:crumb.home")
    }));
    send_key(&window, "Down");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:crumb.projects")
    }));
    send_key(&window, "Return");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        fixture.breadcrumb.nav_count == 1
    }));
    assert_eq!(
        fixture.breadcrumb.last_nav,
        Some(ActionId::new("crumb.projects"))
    );
    assert!(!popover.is_visible());
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:crumb.more")
    }));

    // L2 accessibility at 200% narrow: selected count and rows remain readable.
    assert!(contains_label(
        fixture.collection_view.widget(),
        "2 selected"
    ));

    // N10 Drawer at 360x640 with 200% text: open focuses the title, header and
    // back action stay visible, body rows form one scrollable wrapped column.
    let details = button_named(fixture.details_view.widget(), "focus:action:files.details");
    click_in_page(&window, &scroll, details.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(3), || {
        fixture.handle_pending_events();
        fixture.drawer.open && fixture.drawer.container.is_visible()
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("showcase:files:drawer-title")
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        let Some(bounds) = fixture.drawer.container.compute_bounds(&window) else {
            return false;
        };
        bounds.y() >= -0.5 && bounds.y() + bounds.height() <= window.height() as f32 + 0.5
    }));
    let close = fixture.drawer.close_button();
    assert!(pump_until(Duration::from_secs(2), || {
        let bounds = fixture.drawer.title.compute_bounds(&window);
        let close_bounds = close.compute_bounds(&window);
        match (bounds, close_bounds) {
            (Some(title), Some(close)) => {
                title.y() >= 0.0
                    && title.y() + title.height() <= window.height() as f32
                    && close.y() >= 0.0
                    && close.y() + close.height() <= window.height() as f32
            }
            _ => false,
        }
    }));
    let mut rows = Vec::new();
    collect_named(
        fixture.drawer.body.upcast_ref(),
        "showcase:files:drawer-row",
        &mut rows,
    );
    assert!(rows.len() >= 7);
    let mut positions = Vec::new();
    for row in &rows {
        let label = row
            .clone()
            .downcast::<gtk4::Label>()
            .expect("drawer row label");
        assert!(label.wraps(), "drawer rows wrap at 200% narrow");
        let bounds = row
            .compute_bounds(fixture.drawer.body.upcast_ref::<gtk4::Widget>())
            .expect("drawer row bounds");
        positions.push((f64::from(bounds.x()), f64::from(bounds.y())));
    }
    let first_x = positions[0].0;
    for (index, (x, y)) in positions.iter().enumerate() {
        assert!((x - first_x).abs() < 1.0, "drawer rows share one column");
        if index > 0 {
            assert!(
                *y > positions[index - 1].1,
                "drawer rows stay in reading order"
            );
        }
    }
    let body_adjustment = fixture.drawer.body_scroll.vadjustment();
    assert!(
        body_adjustment.upper() > body_adjustment.page_size(),
        "drawer body is scrollable at 200% narrow"
    );

    apply_text_scale(options.text_scale);
    let close = fixture.drawer.close_button();
    reveal(&scroll, &window, close.upcast_ref());
    pump_short();
    click_in_page(&window, &scroll, close.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        !fixture.drawer.open && fixture.drawer.close_count == 1
    }));
    assert!(!fixture.drawer.container.is_visible());
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:files.details")
    }));
    assert!(focused_name_under(fixture.drawer.container.upcast_ref()).is_none());

    // Esc uses the same return path from the drawer.
    let details = button_named(fixture.details_view.widget(), "focus:action:files.details");
    click_in_page(&window, &scroll, details.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(3), || {
        fixture.handle_pending_events();
        fixture.drawer.open && fixture.drawer.container.is_visible()
    }));
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("showcase:files:drawer-title")
    }));
    send_key(&window, "Escape");
    assert!(pump_until(Duration::from_secs(2), || {
        fixture.handle_pending_events();
        !fixture.drawer.open && fixture.drawer.close_count == 2
    }));
    assert!(!fixture.drawer.container.is_visible());
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&window).as_deref() == Some("focus:action:files.details")
    }));
    assert!(focused_name_under(fixture.drawer.container.upcast_ref()).is_none());

    // N10 narrow dialog: safe action stays first, actions stack in one column,
    // and Escape still resolves to the safe action.
    let dialog_trigger = button_named(
        fixture.dialog_view.widget(),
        "focus:action:files.copy-archive",
    );
    click_in_page(&window, &scroll, dialog_trigger.upcast_ref(), &options);
    assert!(pump_until(Duration::from_secs(3), || {
        fixture.handle_pending_events();
        fixture
            .conflict
            .window
            .as_ref()
            .is_some_and(|dialog| dialog.is_mapped())
    }));
    let dialog = fixture.conflict.window.clone().expect("narrow dialog");
    assert!(pump_until(Duration::from_secs(2), || {
        focus_name(&dialog).as_deref() == Some("focus:action:conflict.cancel")
    }));
    let cancel = fixture
        .conflict
        .button(&ActionId::new("conflict.cancel"))
        .expect("cancel");
    let skip = fixture
        .conflict
        .button(&ActionId::new("conflict.skip"))
        .expect("skip");
    let replace = fixture
        .conflict
        .button(&ActionId::new("conflict.replace"))
        .expect("replace");
    let content = fixture.conflict.content.clone().expect("dialog content");
    let cancel_bounds = cancel.compute_bounds(&content).expect("cancel bounds");
    let skip_bounds = skip.compute_bounds(&content).expect("skip bounds");
    let replace_bounds = replace.compute_bounds(&content).expect("replace bounds");
    assert!(cancel_bounds.y() < skip_bounds.y());
    assert!(skip_bounds.y() < replace_bounds.y());
    assert!((cancel_bounds.x() - skip_bounds.x()).abs() < 1.0);
    assert!((skip_bounds.x() - replace_bounds.x()).abs() < 1.0);
    send_key(&dialog, "Escape");
    assert!(pump_until(Duration::from_secs(3), || {
        fixture.handle_pending_events();
        fixture.conflict.window.is_none() && !fixture.conflict.open
    }));
    assert_eq!(
        fixture.conflict.last_action,
        Some(ActionId::new("conflict.cancel"))
    );

    apply_text_scale(100);
    window.destroy();
    pump_short();
}

#[test]
fn showcase_composition_scenarios() {
    if !display_ready() || !keyboard_ready() {
        return;
    }
    shell_composition_scenario();
    settings_readback_scenario();
    files_wide_scenario();
    files_narrow_scenario();
}
