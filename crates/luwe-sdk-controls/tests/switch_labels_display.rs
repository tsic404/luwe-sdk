use std::ffi::CStr;
use std::fs;
use std::os::raw::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, Availability, BusinessStatus, Control, ControlId,
    ControlModel, Direction, DisplayTokens, ErrorCode, EventStream, Switch, SwitchStateLabels,
    Theme, UserEvent, UserEventKind, View,
};

const SWITCH_NAME: &str = "focus:action:quiet.toggle";
const STATE_ZH_ON: &str = "开";
const STATE_ZH_OFF: &str = "关";
const STATE_EN_ON: &str = "On";
const STATE_EN_OFF: &str = "Off";

fn tokens() -> DisplayTokens {
    DisplayTokens {
        theme: Theme::Light,
    }
}

fn accessibility() -> AccessibilityPreferences {
    AccessibilityPreferences::default()
}

fn chinese_labels() -> Option<SwitchStateLabels> {
    Some(SwitchStateLabels {
        on: STATE_ZH_ON.into(),
        off: STATE_ZH_OFF.into(),
    })
}

fn english_labels() -> Option<SwitchStateLabels> {
    Some(SwitchStateLabels {
        on: STATE_EN_ON.into(),
        off: STATE_EN_OFF.into(),
    })
}

fn switch(checked: bool, status: BusinessStatus) -> Switch {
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

fn display_ready() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("GTK 4 display is required for the switch state labels integration test");
    }
    eprintln!(
        "skipping switch state labels integration test: no display (set LUWE_SDK_REQUIRE_DISPLAY=1 to require one)"
    );
    false
}

fn pump_until(deadline: Instant, mut condition: impl FnMut() -> bool) -> bool {
    let context = gtk4::glib::MainContext::default();
    while Instant::now() < deadline {
        while context.pending() {
            context.iteration(false);
        }
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    condition()
}

fn drain_main_context() {
    let context = gtk4::glib::MainContext::default();
    for _ in 0..32 {
        while context.pending() {
            context.iteration(false);
        }
    }
}

fn pump_short() {
    let context = gtk4::glib::MainContext::default();
    for _ in 0..20 {
        while context.pending() {
            context.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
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

fn find_with_class(root: &gtk4::Widget, class: &str) -> Option<gtk4::Widget> {
    if root.has_css_class(class) {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        if let Some(found) = find_with_class(&candidate, class) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

fn contains_label(root: &gtk4::Widget, text: &str) -> bool {
    if let Ok(label) = root.clone().downcast::<gtk4::Label>() {
        if label.text() == text {
            return true;
        }
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        if contains_label(&candidate, text) {
            return true;
        }
        child = candidate.next_sibling();
    }
    false
}

fn switch_button(root: &gtk4::Widget) -> gtk4::Button {
    find_named(root, SWITCH_NAME)
        .expect("switch button exists")
        .downcast::<gtk4::Button>()
        .expect("switch control is a button")
}

fn state_label_text(root: &gtk4::Widget) -> String {
    let button = switch_button(root);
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

fn assert_state_label(view: &View, expected: &str, context: &str) {
    let root = view.widget();
    assert_eq!(
        state_label_text(root),
        expected,
        "{context}: visible state label"
    );
    for absent in [STATE_ZH_ON, STATE_ZH_OFF, STATE_EN_ON, STATE_EN_OFF] {
        if absent != expected {
            assert!(
                !contains_label(root, absent),
                "{context}: stale label {absent:?} remains alongside {expected:?}"
            );
        }
    }
}

fn accessible_state_matches(widget: &gtk4::Widget, value: i32) -> bool {
    unsafe {
        let message = gtk4::ffi::gtk_test_accessible_check_state(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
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

fn assert_accessible_state(view: &View, checked: bool, context: &str) {
    let button = switch_button(view.widget());
    let expected = if checked { 1 } else { 0 };
    assert!(
        accessible_state_matches(button.upcast_ref(), expected),
        "{context}: accessible checked must be {checked}"
    );
    assert!(
        !accessible_state_matches(button.upcast_ref(), 1 - expected),
        "{context}: accessible checked must not also report {}",
        !checked
    );
}

fn assert_switch_layout(view: &View, checked: bool, context: &str) {
    pump_short();
    let root = view.widget();
    let button = switch_button(root);
    assert_eq!(
        button.has_css_class("luwe-on"),
        checked,
        "{context}: checked CSS class"
    );
    let track = find_with_class(root, "luwe-switch-track").expect("switch track");
    let knob = find_with_class(root, "luwe-switch-knob").expect("switch knob");
    let track_bounds = track.compute_bounds(root).expect("track bounds");
    let knob_bounds = knob.compute_bounds(root).expect("knob bounds");
    let expected_offset = if checked { 23.0 } else { 3.0 };
    assert!(
        ((knob_bounds.x() - track_bounds.x()) - expected_offset).abs() <= 1.0,
        "{context}: knob must sit at the {} end of the track (offset {}, expected {})",
        if checked { "checked" } else { "unchecked" },
        knob_bounds.x() - track_bounds.x(),
        expected_offset
    );
}

fn assert_no_events(events: &EventStream, context: &str) {
    assert!(
        events.try_recv().is_err(),
        "{context}: no user event should be emitted"
    );
}

fn focus_name(window: &gtk4::Window) -> Option<String> {
    gtk4::prelude::GtkWindowExt::focus(window).map(|widget| widget.widget_name().to_string())
}

fn present_view(window: &gtk4::Window, view: &View, title: &str) {
    window.set_title(Some(title));
    window.set_default_size(280, 96);
    window.set_child(Some(view.widget()));
    window.present();
    assert!(
        pump_until(Instant::now() + Duration::from_secs(3), || window
            .is_mapped()),
        "switch host window maps"
    );
    drain_main_context();
}

fn focus_switch(window: &gtk4::Window, root: &gtk4::Widget, context: &str) {
    let button = switch_button(root);
    assert!(button.grab_focus(), "{context}: switch accepts focus");
    assert!(
        pump_until(Instant::now() + Duration::from_secs(2), || {
            button.has_focus() && focus_name(window).as_deref() == Some(SWITCH_NAME)
        }),
        "{context}: switch holds keyboard focus"
    );
}

fn assert_focus_kept(window: &gtk4::Window, context: &str) {
    assert!(
        pump_until(Instant::now() + Duration::from_secs(2), || {
            focus_name(window).as_deref() == Some(SWITCH_NAME)
        }),
        "{context}: switch keeps focus after update"
    );
}

fn xdotool(args: &[&str]) -> String {
    let output = std::process::Command::new("xdotool")
        .args(args)
        .output()
        .expect("xdotool is required for the keyboard switch test");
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
        panic!("xdotool is required to drive real GTK keyboard input in the switch label test");
    }
    eprintln!("skipping real Space key assertion: xdotool is not installed");
    false
}

fn focus_window(window: &gtk4::Window) {
    let title = window.title().expect("test window has a title").to_string();
    let pattern = format!("^{title}$");
    let id = xdotool(&["search", "--sync", "--onlyvisible", "--name", &pattern]);
    let id = id.lines().next().expect("xdotool reported the test window");
    xdotool(&["windowfocus", "--sync", id]);
}

fn recv_event(events: &EventStream, deadline: Instant) -> Option<UserEvent> {
    let mut received = None;
    pump_until(deadline, || match events.try_recv() {
        Ok(event) => {
            received = Some(event);
            true
        }
        Err(_) => false,
    });
    received
}

const LC_ALL: c_int = 6;

extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
}

fn normalize_locale(value: &str) -> String {
    value.to_ascii_lowercase().replace('-', "")
}

fn apply_process_locale_from_env() -> String {
    let applied = unsafe { setlocale(LC_ALL, c"".as_ptr()) };
    assert!(
        !applied.is_null(),
        "setlocale(LC_ALL, \"\") must accept the configured process locale"
    );
    let current = unsafe { setlocale(LC_ALL, std::ptr::null()) };
    assert!(!current.is_null(), "setlocale query must succeed");
    unsafe { CStr::from_ptr(current) }
        .to_string_lossy()
        .into_owned()
}

struct LocaleEnv {
    locpath: Option<PathBuf>,
    staging: Option<PathBuf>,
}

impl Drop for LocaleEnv {
    fn drop(&mut self) {
        if let Some(path) = &self.staging {
            let _ = fs::remove_dir_all(path);
        }
    }
}

impl LocaleEnv {
    fn apply(&self, command: &mut std::process::Command) {
        if let Some(path) = &self.locpath {
            command.env("LOCPATH", path);
        }
    }
}

fn copy_dir(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap_or_else(|error| {
        panic!(
            "create staged locale directory {}: {error}",
            destination.display()
        )
    });
    for entry in fs::read_dir(source)
        .unwrap_or_else(|error| panic!("read locale source {}: {error}", source.display()))
    {
        let entry = entry.expect("locale entry");
        let file_type = entry.file_type().expect("locale entry type");
        let target = destination.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy locale file");
        }
    }
}

fn process_locale_env() -> LocaleEnv {
    let available: Vec<String> = std::process::Command::new("locale")
        .arg("-a")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(normalize_locale)
                .collect()
        })
        .unwrap_or_default();
    let missing = ["en_US.UTF-8", "zh_CN.UTF-8"]
        .iter()
        .any(|locale| !available.contains(&normalize_locale(locale)));
    if !missing {
        return LocaleEnv {
            locpath: None,
            staging: None,
        };
    }
    let source = Path::new("/usr/lib/locale/C.utf8");
    assert!(
        source.is_dir(),
        "C.utf8 locale data is required to stage test process locales"
    );
    let base = option_env!("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("luwe-sdk-switch-locales-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    for locale in ["en_US.UTF-8", "zh_CN.UTF-8"] {
        copy_dir(source, &base.join(locale));
    }
    LocaleEnv {
        locpath: Some(base.clone()),
        staging: Some(base),
    }
}

fn assert_bound_view_labels(view: &View, expected: &str, checked: bool, context: &str) {
    let window = gtk4::Window::new();
    present_view(&window, view, "luwe-switch-locale-child");
    assert_state_label(view, expected, context);
    assert_accessible_state(view, checked, context);
    window.destroy();
    drain_main_context();
}

fn interleaved_views_keep_their_own_labels() {
    let mut chinese = Control::bind_switch(
        switch(false, BusinessStatus::Idle),
        tokens(),
        accessibility(),
        0,
        chinese_labels(),
    )
    .expect("chinese view binds");
    let mut english = Control::bind_switch(
        switch(false, BusinessStatus::Idle),
        tokens(),
        accessibility(),
        0,
        english_labels(),
    )
    .expect("english view binds");
    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    container.append(chinese.widget());
    container.append(english.widget());
    let window = gtk4::Window::new();
    window.set_title(Some("luwe-switch-labels"));
    window.set_default_size(280, 160);
    window.set_child(Some(&container));
    window.present();
    assert!(
        pump_until(Instant::now() + Duration::from_secs(3), || window
            .is_mapped()),
        "interleaved switch host maps"
    );
    drain_main_context();

    assert_state_label(&chinese, STATE_ZH_OFF, "initial chinese off");
    assert_state_label(&english, STATE_EN_OFF, "initial english off");

    chinese
        .update_switch(
            switch(true, BusinessStatus::Idle),
            tokens(),
            accessibility(),
            1,
            chinese_labels(),
        )
        .expect("chinese update applies");
    assert_state_label(&chinese, STATE_ZH_ON, "chinese on");
    assert_state_label(&english, STATE_EN_OFF, "english unchanged");
    assert_accessible_state(&chinese, true, "chinese on");
    assert_accessible_state(&english, false, "english unchanged");

    english
        .update_switch(
            switch(true, BusinessStatus::Idle),
            tokens(),
            accessibility(),
            1,
            english_labels(),
        )
        .expect("english update applies");
    assert_state_label(&chinese, STATE_ZH_ON, "chinese unchanged");
    assert_state_label(&english, STATE_EN_ON, "english on");

    chinese
        .update_switch(
            switch(false, BusinessStatus::Idle),
            tokens(),
            accessibility(),
            2,
            chinese_labels(),
        )
        .expect("chinese off update applies");
    assert_state_label(&chinese, STATE_ZH_OFF, "chinese off");
    assert_state_label(&english, STATE_EN_ON, "english still on");

    english
        .update_switch(
            switch(false, BusinessStatus::Idle),
            tokens(),
            accessibility(),
            2,
            english_labels(),
        )
        .expect("english off update applies");
    assert_state_label(&chinese, STATE_ZH_OFF, "chinese still off");
    assert_state_label(&english, STATE_EN_OFF, "english off");

    window.destroy();
    drain_main_context();
}

fn labels_render_verbatim() {
    let labels = Some(SwitchStateLabels {
        on: "<b>开</b>".into(),
        off: "{off}".into(),
    });
    let mut view = Control::bind_switch(
        switch(false, BusinessStatus::Idle),
        tokens(),
        accessibility(),
        0,
        labels.clone(),
    )
    .expect("verbatim labels bind");
    assert_eq!(
        state_label_text(view.widget()),
        "{off}",
        "off label is shown as literal text"
    );
    view.update_switch(
        switch(true, BusinessStatus::Idle),
        tokens(),
        accessibility(),
        1,
        labels,
    )
    .expect("verbatim update applies");
    assert_eq!(
        state_label_text(view.widget()),
        "<b>开</b>",
        "on label is not parsed as markup"
    );
}

fn invalid_labels_reject_atomically_and_allow_revision_reuse() {
    let error = Control::bind_switch(
        switch(false, BusinessStatus::Idle),
        tokens(),
        accessibility(),
        0,
        Some(SwitchStateLabels {
            on: "On\0hidden".into(),
            off: STATE_ZH_OFF.into(),
        }),
    )
    .err()
    .expect("bind with a NUL label must fail");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(!error.diagnostic.contains("hidden"));

    let error = Control::bind_switch(
        switch(false, BusinessStatus::Idle),
        tokens(),
        accessibility(),
        0,
        Some(SwitchStateLabels {
            on: STATE_ZH_ON.into(),
            off: "   ".into(),
        }),
    )
    .err()
    .expect("bind with a blank label must fail");
    assert_eq!(error.code, ErrorCode::InvalidArgument);

    let mut view = Control::bind_switch(
        switch(false, BusinessStatus::Idle),
        tokens(),
        accessibility(),
        10,
        chinese_labels(),
    )
    .expect("switch binds with chinese labels");
    let window = gtk4::Window::new();
    present_view(&window, &view, "luwe-switch-labels");
    assert_state_label(&view, STATE_ZH_OFF, "revision 10 bound off");
    assert_accessible_state(&view, false, "revision 10 bound off");
    assert_switch_layout(&view, false, "revision 10 bound off");

    focus_switch(&window, view.widget(), "revision 10");
    assert!(keyboard_ready(), "xdotool is required for real Space input");
    focus_window(&window);
    let events = view.user_events();
    xdotool(&["key", "--clearmodifiers", "space"]);
    let event = recv_event(&events, Instant::now() + Duration::from_secs(2))
        .expect("Space requests a switch change");
    assert_eq!(event.model_revision, 10);
    assert_eq!(event.action_id, ActionId::new("quiet.toggle"));
    assert_eq!(event.kind, UserEventKind::SwitchRequested { desired: true });
    assert_no_events(&events, "after first activation");
    assert_eq!(view.model_revision(), 10);
    match view.model() {
        ControlModel::Switch(model) => assert!(
            !model.checked,
            "Space must not rewrite the host-confirmed checked value"
        ),
        _ => panic!("switch model must remain bound"),
    }
    assert_state_label(&view, STATE_ZH_OFF, "after Space before host readback");
    assert_accessible_state(&view, false, "after Space before host readback");
    assert_switch_layout(&view, false, "after Space before host readback");

    view.update_switch(
        switch(false, BusinessStatus::Loading),
        tokens(),
        accessibility(),
        11,
        chinese_labels(),
    )
    .expect("loading update applies");
    assert_focus_kept(&window, "revision 11 loading");
    assert_state_label(&view, STATE_ZH_OFF, "revision 11 loading");
    assert_accessible_state(&view, false, "revision 11 loading");
    assert_switch_layout(&view, false, "revision 11 loading");
    assert!(contains_label(view.widget(), "Loading\u{2026}"));
    assert_no_events(&events, "revision 11 loading");

    view.update_switch(
        switch(
            false,
            BusinessStatus::Failed {
                reason: "readback rejected".into(),
            },
        ),
        tokens(),
        accessibility(),
        12,
        chinese_labels(),
    )
    .expect("failed update applies");
    assert_focus_kept(&window, "revision 12 failed");
    assert_state_label(&view, STATE_ZH_OFF, "revision 12 failed");
    assert_accessible_state(&view, false, "revision 12 failed");
    assert_switch_layout(&view, false, "revision 12 failed");
    assert!(contains_label(view.widget(), "Failed: readback rejected"));
    assert_no_events(&events, "revision 12 failed");

    view.update_switch(
        switch(true, BusinessStatus::Confirmed),
        tokens(),
        accessibility(),
        13,
        chinese_labels(),
    )
    .expect("confirmed update applies");
    assert_focus_kept(&window, "revision 13 confirmed");
    assert_state_label(&view, STATE_ZH_ON, "revision 13 confirmed");
    assert_accessible_state(&view, true, "revision 13 confirmed");
    assert_switch_layout(&view, true, "revision 13 confirmed");
    assert!(contains_label(view.widget(), "Confirmed"));
    assert_no_events(&events, "revision 13 confirmed");

    for revision in [13, 12] {
        let error = view
            .update_switch(
                switch(true, BusinessStatus::Confirmed),
                tokens(),
                accessibility(),
                revision,
                english_labels(),
            )
            .expect_err("equal or lower revisions must be rejected");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(view.model_revision(), 13);
        assert_focus_kept(&window, &format!("rejected revision {revision}"));
        assert_state_label(&view, STATE_ZH_ON, &format!("rejected revision {revision}"));
        assert_accessible_state(&view, true, &format!("rejected revision {revision}"));
        assert_no_events(&events, &format!("rejected revision {revision}"));
    }

    for labels in [
        SwitchStateLabels {
            on: " \t".into(),
            off: STATE_ZH_OFF.into(),
        },
        SwitchStateLabels {
            on: STATE_ZH_ON.into(),
            off: "bad\0text".into(),
        },
    ] {
        let error = view
            .update_switch(
                switch(true, BusinessStatus::Confirmed),
                tokens(),
                accessibility(),
                14,
                Some(labels),
            )
            .expect_err("invalid label pairs must be rejected");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(view.model_revision(), 13);
        assert_focus_kept(&window, "rejected revision 14");
        assert_state_label(&view, STATE_ZH_ON, "rejected revision 14");
        assert_accessible_state(&view, true, "rejected revision 14");
        assert_no_events(&events, "rejected revision 14");
    }

    view.update_switch(
        switch(true, BusinessStatus::Confirmed),
        tokens(),
        accessibility(),
        14,
        english_labels(),
    )
    .expect("rejected revision 14 is reusable with valid labels");
    assert_eq!(view.model_revision(), 14);
    assert_focus_kept(&window, "revision 14 english");
    assert_state_label(&view, STATE_EN_ON, "revision 14 english");
    assert_accessible_state(&view, true, "revision 14 english");
    assert_switch_layout(&view, true, "revision 14 english");
    assert_no_events(&events, "revision 14 english");

    view.update_switch(
        switch(true, BusinessStatus::Confirmed),
        tokens(),
        accessibility(),
        15,
        chinese_labels(),
    )
    .expect("revision 15 chinese applies");
    assert_state_label(&view, STATE_ZH_ON, "revision 15 chinese");

    view.update(
        ControlModel::Switch(switch(false, BusinessStatus::Confirmed)),
        tokens(),
        accessibility(),
        16,
    )
    .expect("legacy update applies");
    assert_focus_kept(&window, "revision 16 legacy");
    assert_state_label(&view, STATE_EN_OFF, "revision 16 legacy");
    assert_accessible_state(&view, false, "revision 16 legacy");

    view.update_switch(
        switch(false, BusinessStatus::Confirmed),
        tokens(),
        accessibility(),
        17,
        chinese_labels(),
    )
    .expect("revision 17 chinese applies");
    assert_state_label(&view, STATE_ZH_OFF, "revision 17 chinese");

    view.update_switch(
        switch(false, BusinessStatus::Confirmed),
        tokens(),
        accessibility(),
        18,
        None,
    )
    .expect("revision 18 without labels applies");
    assert_state_label(&view, STATE_EN_OFF, "revision 18 default");
    assert_no_events(&events, "end of label sequence");

    window.destroy();
    drain_main_context();
}

fn status_copy_stays_independent_of_labels() {
    let mut legacy = Control::bind(
        ControlModel::Switch(switch(false, BusinessStatus::Loading)),
        tokens(),
        accessibility(),
        0,
    )
    .expect("legacy switch binds");
    assert_state_label(&legacy, STATE_EN_OFF, "legacy loading off");
    assert!(contains_label(legacy.widget(), "Loading\u{2026}"));
    assert!(!contains_label(legacy.widget(), STATE_ZH_OFF));
    legacy
        .update(
            ControlModel::Switch(switch(true, BusinessStatus::Confirmed)),
            tokens(),
            accessibility(),
            1,
        )
        .expect("legacy confirmed update applies");
    assert_state_label(&legacy, STATE_EN_ON, "legacy confirmed on");
    assert!(contains_label(legacy.widget(), "Confirmed"));

    let mut labelled = Control::bind_switch(
        switch(false, BusinessStatus::Loading),
        tokens(),
        accessibility(),
        0,
        chinese_labels(),
    )
    .expect("labelled switch binds");
    assert_state_label(&labelled, STATE_ZH_OFF, "labelled loading off");
    assert!(contains_label(labelled.widget(), "Loading\u{2026}"));
    labelled
        .update_switch(
            switch(true, BusinessStatus::Confirmed),
            tokens(),
            accessibility(),
            1,
            chinese_labels(),
        )
        .expect("labelled confirmed update applies");
    assert_state_label(&labelled, STATE_ZH_ON, "labelled confirmed on");
    assert!(contains_label(labelled.widget(), "Confirmed"));
}

#[test]
fn renders_switch_state_labels_from_host_input() {
    if !display_ready() {
        return;
    }
    interleaved_views_keep_their_own_labels();
    labels_ignore_process_locale();
    labels_render_verbatim();
    invalid_labels_reject_atomically_and_allow_revision_reuse();
    status_copy_stays_independent_of_labels();
}

fn labels_ignore_process_locale() {
    let locale_env = process_locale_env();
    let executable = std::env::current_exe().expect("test executable path");
    for locale in ["en_US.UTF-8", "zh_CN.UTF-8"] {
        let mut command = std::process::Command::new(&executable);
        command
            .args([
                "--ignored",
                "--exact",
                "process_locale_child_checks_labels",
                "--nocapture",
            ])
            .env("LUWE_SWITCH_LABEL_PROCESS_LOCALE", locale)
            .env("LC_ALL", locale)
            .env("LANG", locale);
        locale_env.apply(&mut command);
        let output = command
            .output()
            .unwrap_or_else(|error| panic!("spawn process-locale child for {locale}: {error}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "process-locale child {locale} failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(
            stderr.contains("effective_process_locale="),
            "process-locale child {locale} did not report its effective locale\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        eprintln!("process-locale child {locale}: {stderr}");
    }
}

#[test]
#[ignore]
fn process_locale_child_checks_labels() {
    let expected = std::env::var("LUWE_SWITCH_LABEL_PROCESS_LOCALE")
        .expect("child test needs LUWE_SWITCH_LABEL_PROCESS_LOCALE");
    assert!(
        !gtk4::is_initialized(),
        "process locale must be verified before GTK initializes"
    );
    let effective = apply_process_locale_from_env();
    assert_eq!(
        normalize_locale(&effective),
        normalize_locale(&expected),
        "process locale must actually be in effect before GTK starts"
    );
    eprintln!("effective_process_locale={effective}");
    if !display_ready() {
        return;
    }

    for checked in [false, true] {
        let expected_default = if checked { STATE_EN_ON } else { STATE_EN_OFF };
        let expected_chinese = if checked { STATE_ZH_ON } else { STATE_ZH_OFF };

        let legacy = Control::bind(
            ControlModel::Switch(switch(checked, BusinessStatus::Idle)),
            tokens(),
            accessibility(),
            0,
        )
        .expect("legacy switch binds");
        assert_bound_view_labels(
            &legacy,
            expected_default,
            checked,
            &format!("{effective} legacy checked={checked}"),
        );

        let unlabelled = Control::bind_switch(
            switch(checked, BusinessStatus::Idle),
            tokens(),
            accessibility(),
            0,
            None,
        )
        .expect("unlabelled switch binds");
        assert_bound_view_labels(
            &unlabelled,
            expected_default,
            checked,
            &format!("{effective} none checked={checked}"),
        );

        let chinese = Control::bind_switch(
            switch(checked, BusinessStatus::Idle),
            tokens(),
            accessibility(),
            0,
            chinese_labels(),
        )
        .expect("chinese switch binds");
        assert_bound_view_labels(
            &chinese,
            expected_chinese,
            checked,
            &format!("{effective} chinese checked={checked}"),
        );

        let english = Control::bind_switch(
            switch(checked, BusinessStatus::Idle),
            tokens(),
            accessibility(),
            0,
            english_labels(),
        )
        .expect("english switch binds");
        assert_bound_view_labels(
            &english,
            expected_default,
            checked,
            &format!("{effective} english checked={checked}"),
        );
    }
}
