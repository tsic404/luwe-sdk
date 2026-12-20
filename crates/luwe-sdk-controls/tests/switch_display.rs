use std::ffi::CString;
use std::time::{Duration, Instant};

use gtk4::gdk::prelude::*;
use gtk4::prelude::*;
use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, Availability, BusinessStatus, Control, ControlId,
    ControlModel, Direction, DisplayTokens, EventStream, Switch, Theme, UserEvent, UserEventKind,
    View,
};

const TRACK_WIDTH: i32 = 40;
const TRACK_HEIGHT: i32 = 20;
const KNOB_SIZE: i32 = 14;
const KNOB_INSET: i32 = 3;
const TARGET_SIZE: i32 = 48;

const LIGHT_BORDER: [u8; 3] = [0xD7, 0xDC, 0xE8];
const LIGHT_TRACK: [u8; 3] = [0xFF, 0xFF, 0xFF];
const LIGHT_KNOB: [u8; 3] = [0x5D, 0x64, 0x70];
const LIGHT_ON_TRACK: [u8; 3] = [0x00, 0x67, 0xC0];
const LIGHT_ON_KNOB: [u8; 3] = [0xFF, 0xFF, 0xFF];

const DARK_BORDER: [u8; 3] = [0x4A, 0x4D, 0x54];
const DARK_TRACK: [u8; 3] = [0x2B, 0x2D, 0x31];
const DARK_KNOB: [u8; 3] = [0xC4, 0xC7, 0xCC];
const DARK_ON_TRACK: [u8; 3] = [0x8A, 0xB4, 0xF8];
const DARK_ON_KNOB: [u8; 3] = [0x14, 0x24, 0x3A];

fn display_ready() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("GTK 4 display is required for the controls integration test");
    }
    eprintln!(
        "skipping controls integration test: no display (set LUWE_SDK_REQUIRE_DISPLAY=1 to require one)"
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

fn pump_short() {
    let context = gtk4::glib::MainContext::default();
    for _ in 0..20 {
        while context.pending() {
            context.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn switch_model(checked: bool, direction: Direction, availability: Availability) -> ControlModel {
    ControlModel::Switch(Switch {
        control_id: ControlId::new("quiet"),
        action_id: ActionId::new("quiet.toggle"),
        label: "Quiet mode".into(),
        checked,
        availability,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction,
    })
}

fn view_for(
    theme: Theme,
    checked: bool,
    direction: Direction,
    availability: Availability,
    revision: i64,
) -> View {
    Control::bind(
        switch_model(checked, direction, availability),
        DisplayTokens { theme },
        AccessibilityPreferences::default(),
        revision,
    )
    .expect("switch binds")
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

fn present(root: &gtk4::Widget) -> gtk4::Window {
    present_titled(root, "luwe-switch-display")
}

fn present_titled(root: &gtk4::Widget, title: &str) -> gtk4::Window {
    let window = gtk4::Window::new();
    window.set_title(Some(title));
    window.set_default_size(280, 96);
    window.set_child(Some(root));
    window.present();
    assert!(
        pump_until(Instant::now() + Duration::from_secs(3), || window
            .is_mapped()),
        "switch host window maps"
    );
    pump_short();
    window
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
        panic!("xdotool is required to drive real GTK keyboard input in the switch test");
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

struct Raster {
    width: i32,
    height: i32,
    pixels: Vec<[u8; 4]>,
}

impl Raster {
    fn at(&self, x: i32, y: i32) -> [u8; 4] {
        assert!(
            x >= 0 && y >= 0 && x < self.width && y < self.height,
            "sample ({x}, {y}) outside raster {}x{}",
            self.width,
            self.height
        );
        self.pixels[(y * self.width + x) as usize]
    }
}

fn rasterize(window: &gtk4::Window, widget: &gtk4::Widget) -> Raster {
    let width = widget.width();
    let height = widget.height();
    assert!(width > 0 && height > 0, "widget has a real allocation");
    let renderer = window
        .native()
        .and_then(|native| native.renderer())
        .expect("realized window exposes a renderer");
    let paintable = gtk4::WidgetPaintable::new(Some(widget));
    let snapshot = gtk4::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
    let node = snapshot.to_node().expect("snapshot produces a render node");
    let bounds = node.bounds();
    assert_eq!(
        (bounds.x(), bounds.y()),
        (0.0, 0.0),
        "snapshot starts at the widget origin"
    );
    let texture = renderer.render_texture(&node, None);
    assert_eq!(texture.width(), width, "texture width matches widget");
    assert!(
        texture.height() > 0 && texture.height() <= height,
        "texture height stays within the widget allocation"
    );
    let stride = texture.width() as usize * 4;
    let mut data = vec![0u8; stride * texture.height() as usize];
    texture.download(&mut data, stride);
    // gdk_texture_download returns Cairo ARGB32: little-endian premultiplied BGRA.
    let pixels = data
        .chunks_exact(4)
        .map(|channel| [channel[2], channel[1], channel[0], channel[3]])
        .collect();
    Raster {
        width: texture.width(),
        height: texture.height(),
        pixels,
    }
}

fn widget_rect(widget: &gtk4::Widget, ancestor: &gtk4::Widget) -> gtk4::graphene::Rect {
    widget
        .compute_bounds(ancestor)
        .expect("widget has bounds relative to the view root")
}

fn rounded_origin(rect: &gtk4::graphene::Rect) -> (i32, i32) {
    (rect.x().round() as i32, rect.y().round() as i32)
}

fn assert_opaque_color(raster: &Raster, x: i32, y: i32, expected: [u8; 3], context: &str) {
    let pixel = raster.at(x, y);
    assert_eq!(
        pixel[3], 255,
        "{context}: pixel ({x}, {y}) must be opaque, got {pixel:?}"
    );
    for channel in 0..3 {
        assert!(
            (i32::from(pixel[channel]) - i32::from(expected[channel])).abs() <= 1,
            "{context}: pixel ({x}, {y}) expected {expected:?}, got {pixel:?}"
        );
    }
}

fn assert_transparent(raster: &Raster, x: i32, y: i32, context: &str) {
    let pixel = raster.at(x, y);
    assert_eq!(
        pixel[3], 0,
        "{context}: pixel ({x}, {y}) must stay transparent, got {pixel:?}"
    );
}

fn assert_geometry(root: &gtk4::Widget, checked: bool, direction: Direction, context: &str) {
    let button = find_named(root, "focus:action:quiet.toggle").expect("switch button");
    let track = find_with_class(root, "luwe-switch-track").expect("switch track");
    let knob = find_with_class(root, "luwe-switch-knob").expect("switch knob");
    let button_rect = widget_rect(&button, root);
    let track_rect = widget_rect(&track, root);
    let knob_rect = widget_rect(&knob, root);

    assert!(
        button_rect.width() >= TARGET_SIZE as f32 && button_rect.height() >= TARGET_SIZE as f32,
        "{context}: keyboard/pointer target must be at least {TARGET_SIZE}x{TARGET_SIZE}, got {}x{}",
        button_rect.width(),
        button_rect.height()
    );
    assert_eq!(
        (
            track_rect.width().round() as i32,
            track_rect.height().round() as i32
        ),
        (TRACK_WIDTH, TRACK_HEIGHT),
        "{context}: track must draw at 40x20"
    );
    assert_eq!(
        (
            knob_rect.width().round() as i32,
            knob_rect.height().round() as i32
        ),
        (KNOB_SIZE, KNOB_SIZE),
        "{context}: knob must draw at 14x14"
    );

    let (button_x, button_y) = rounded_origin(&button_rect);
    let (track_x, track_y) = rounded_origin(&track_rect);
    let (knob_x, knob_y) = rounded_origin(&knob_rect);
    let track_center = track_y * 2 + TRACK_HEIGHT;
    let button_center = button_y * 2 + button_rect.height().round() as i32;
    assert!(
        (track_center - button_center).abs() <= 2,
        "{context}: track must be centered vertically inside the target (track y={track_y}, button y={button_y}, button h={})",
        button_rect.height()
    );
    assert_eq!(
        knob_y - track_y,
        KNOB_INSET,
        "{context}: knob must sit 3px from the track top"
    );

    let expected_offset = match (direction, checked) {
        (Direction::Ltr, false) | (Direction::Rtl, true) => KNOB_INSET,
        (Direction::Ltr, true) | (Direction::Rtl, false) => TRACK_WIDTH - KNOB_SIZE - KNOB_INSET,
    };
    assert_eq!(
        knob_x - track_x,
        expected_offset,
        "{context}: knob must sit at the {} end of the track",
        if checked { "checked" } else { "unchecked" }
    );
    assert!(
        button_x <= track_x
            && track_x + TRACK_WIDTH <= button_x + button_rect.width().round() as i32,
        "{context}: track stays inside the button target"
    );
}

fn resolve_system_color(style: &gtk4::StyleContext, name: &str) -> [u8; 3] {
    let color = style
        .lookup_color(name)
        .unwrap_or_else(|| panic!("GTK theme resolves {name}"));
    [
        (color.red() * 255.0).round() as u8,
        (color.green() * 255.0).round() as u8,
        (color.blue() * 255.0).round() as u8,
    ]
}

fn assert_drawn_pixels(
    window: &gtk4::Window,
    raster: &Raster,
    root: &gtk4::Widget,
    theme: Theme,
    checked: bool,
    context: &str,
) {
    let track = find_with_class(root, "luwe-switch-track").expect("switch track");
    let knob = find_with_class(root, "luwe-switch-knob").expect("switch knob");
    let track_rect = widget_rect(&track, root);
    let knob_rect = widget_rect(&knob, root);
    let (track_x, track_y) = rounded_origin(&track_rect);
    let (knob_x, knob_y) = rounded_origin(&knob_rect);

    let (border, track_fill, knob_fill) = match theme {
        Theme::Light if checked => (LIGHT_ON_TRACK, LIGHT_ON_TRACK, LIGHT_ON_KNOB),
        Theme::Light => (LIGHT_BORDER, LIGHT_TRACK, LIGHT_KNOB),
        Theme::Dark if checked => (DARK_ON_TRACK, DARK_ON_TRACK, DARK_ON_KNOB),
        Theme::Dark => (DARK_BORDER, DARK_TRACK, DARK_KNOB),
        Theme::HighContrast => {
            let style = track.style_context();
            let canvas = resolve_system_color(&style, "theme_bg_color");
            let canvas_text = resolve_system_color(&style, "theme_fg_color");
            let highlight = resolve_system_color(&style, "theme_selected_bg_color");
            let highlight_text = resolve_system_color(&style, "theme_selected_fg_color");
            if checked {
                (highlight, highlight, highlight_text)
            } else {
                (canvas_text, canvas, canvas_text)
            }
        }
    };

    let top_border_y = track_y;
    assert_opaque_color(
        raster,
        track_x + TRACK_WIDTH / 2,
        top_border_y,
        border,
        &format!("{context} top border"),
    );
    assert_opaque_color(
        raster,
        track_x + TRACK_WIDTH / 2,
        track_y + TRACK_HEIGHT / 2,
        track_fill,
        &format!("{context} track fill"),
    );
    assert_opaque_color(
        raster,
        knob_x + KNOB_SIZE / 2,
        knob_y + KNOB_SIZE / 2,
        knob_fill,
        &format!("{context} knob fill"),
    );

    // A 10px radius pill cuts all four corners. Checking both the top and
    // bottom rows catches a too-small radius and a single-sided corner error.
    for (row_y, row) in [(track_y, "top"), (track_y + TRACK_HEIGHT - 1, "bottom")] {
        assert!(
            raster.at(track_x + 6, row_y)[3] < 200,
            "{context}: rx=10 corner must cut into the {row} row at x=6, got {:?}",
            raster.at(track_x + 6, row_y)
        );
        assert!(
            raster.at(track_x + TRACK_WIDTH - 7, row_y)[3] < 200,
            "{context}: rx=10 corner must cut into the {row} row at the right edge, got {:?}",
            raster.at(track_x + TRACK_WIDTH - 7, row_y)
        );
        assert!(
            raster.at(track_x + 8, row_y)[3] >= 245,
            "{context}: {row} border is solid once clear of the 10px corner, got {:?}",
            raster.at(track_x + 8, row_y)
        );
    }
    for (corner, x, y) in [
        ("top-left", track_x + 2, track_y + 2),
        ("top-right", track_x + TRACK_WIDTH - 3, track_y + 2),
        ("bottom-left", track_x + 2, track_y + TRACK_HEIGHT - 3),
        (
            "bottom-right",
            track_x + TRACK_WIDTH - 3,
            track_y + TRACK_HEIGHT - 3,
        ),
    ] {
        assert_transparent(raster, x, y, &format!("{context} rounded {corner} corner"));
    }

    // Snapshot the knob alone so its 7px radius is checked against
    // transparency rather than against the track's theme-dependent backdrop.
    // A square knob fills its bounding-box corners and diagonal inset pixels.
    let knob_raster = rasterize(window, &knob);
    for (corner, x, y) in [
        ("top-left outer", 0, 0),
        ("top-right outer", KNOB_SIZE - 1, 0),
        ("bottom-left outer", 0, KNOB_SIZE - 1),
        ("bottom-right outer", KNOB_SIZE - 1, KNOB_SIZE - 1),
        ("top-left inner", 1, 1),
        ("top-right inner", KNOB_SIZE - 2, 1),
        ("bottom-left inner", 1, KNOB_SIZE - 2),
        ("bottom-right inner", KNOB_SIZE - 2, KNOB_SIZE - 2),
    ] {
        assert_transparent(
            &knob_raster,
            x,
            y,
            &format!("{context} rounded knob {corner}"),
        );
    }
    for (label, x, y) in [
        ("top-left", 3, 3),
        ("top-right", KNOB_SIZE - 4, 3),
        ("bottom-left", 3, KNOB_SIZE - 4),
        ("bottom-right", KNOB_SIZE - 4, KNOB_SIZE - 4),
    ] {
        assert_opaque_color(
            &knob_raster,
            x,
            y,
            knob_fill,
            &format!("{context} circular knob {label}"),
        );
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

fn accessible_property_matches(
    widget: &gtk4::Widget,
    property: gtk4::ffi::GtkAccessibleProperty,
    expected: &str,
) -> bool {
    let expected = CString::new(expected).expect("expected property has no NUL byte");
    unsafe {
        let message = gtk4::ffi::gtk_test_accessible_check_property(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            property,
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

#[test]
fn renders_switch_track_and_knob_with_theme_tokens() {
    if !display_ready() {
        return;
    }

    for theme in [Theme::Light, Theme::Dark, Theme::HighContrast] {
        for checked in [false, true] {
            let view = view_for(theme, checked, Direction::Ltr, Availability::Enabled, 1);
            let root = view.widget().clone();
            let window = present(&root);
            let context = format!("{theme:?}/{}", if checked { "on" } else { "off" });
            assert_geometry(&root, checked, Direction::Ltr, &context);
            let raster = rasterize(&window, &root);
            assert_drawn_pixels(&window, &raster, &root, theme, checked, &context);
            window.destroy();
            pump_short();
        }
    }

    for checked in [false, true] {
        let view = view_for(
            Theme::Light,
            checked,
            Direction::Rtl,
            Availability::Enabled,
            1,
        );
        let root = view.widget().clone();
        let window = present(&root);
        let context = format!("rtl/{}", if checked { "on" } else { "off" });
        assert_geometry(&root, checked, Direction::Rtl, &context);
        window.destroy();
        pump_short();
    }

    let mut view = view_for(
        Theme::Light,
        false,
        Direction::Ltr,
        Availability::Enabled,
        7,
    );
    let root = view.widget().clone();
    let window = present(&root);
    let events = view.user_events();
    let button = find_named(&root, "focus:action:quiet.toggle")
        .expect("switch button")
        .downcast::<gtk4::Button>()
        .expect("switch is a button");
    assert!(button.is_sensitive());
    assert!(button.is_focusable());
    assert!(accessible_has_property(
        button.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL
    ));
    assert!(accessible_property_matches(
        button.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL,
        "Quiet mode"
    ));
    assert!(accessible_state_is(
        button.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
        0
    ));
    assert!(contains_label(&root, "Quiet mode"));
    assert!(contains_label(&root, "Off"));
    assert!(!contains_label(&root, "On"));

    button.emit_clicked();
    let event = events
        .recv_timeout(Duration::from_secs(1))
        .expect("switch click emits a request");
    assert_eq!(event.model_revision, 7);
    assert_eq!(event.action_id, ActionId::new("quiet.toggle"));
    assert_eq!(event.kind, UserEventKind::SwitchRequested { desired: true });

    // Before the host reads back its model the control still shows the bound
    // off state: emitting a request must not pre-render the desired state.
    assert!(!button.has_css_class("luwe-on"));
    assert!(accessible_state_is(
        button.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
        0
    ));
    assert!(contains_label(&root, "Quiet mode"));
    assert!(contains_label(&root, "Off"));
    assert!(!contains_label(&root, "On"));
    assert_geometry(&root, false, Direction::Ltr, "before readback/off");

    view.update(
        switch_model(true, Direction::Ltr, Availability::Enabled),
        DisplayTokens { theme: Theme::Dark },
        AccessibilityPreferences::default(),
        8,
    )
    .expect("checked update applies");
    pump_short();
    let updated_root = view.widget().clone();
    let button = find_named(&updated_root, "focus:action:quiet.toggle")
        .expect("updated switch button")
        .downcast::<gtk4::Button>()
        .expect("updated switch is a button");
    assert!(button.has_css_class("luwe-on"));
    assert!(accessible_state_is(
        button.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
        1
    ));
    assert!(contains_label(&updated_root, "Quiet mode"));
    assert!(contains_label(&updated_root, "On"));
    assert!(!contains_label(&updated_root, "Off"));
    assert_geometry(&updated_root, true, Direction::Ltr, "updated dark/on");
    button.emit_clicked();
    let event = events
        .recv_timeout(Duration::from_secs(1))
        .expect("checked switch click emits a request");
    assert_eq!(event.model_revision, 8);
    assert_eq!(
        event.kind,
        UserEventKind::SwitchRequested { desired: false }
    );
    assert!(events.try_recv().is_err(), "one click emits one request");
    assert!(button.has_css_class("luwe-on"));
    assert!(accessible_state_is(
        button.upcast_ref(),
        gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
        1
    ));
    assert!(contains_label(&updated_root, "Quiet mode"));
    assert!(contains_label(&updated_root, "On"));
    assert!(!contains_label(&updated_root, "Off"));
    assert_geometry(
        &updated_root,
        true,
        Direction::Ltr,
        "before second readback/on",
    );
    window.destroy();
    pump_short();

    let disabled = view_for(
        Theme::Light,
        false,
        Direction::Ltr,
        Availability::Disabled {
            reason: "notification service unavailable".into(),
        },
        1,
    );
    let disabled_root = disabled.widget().clone();
    let window = present(&disabled_root);
    let events = disabled.user_events();
    let button = find_named(&disabled_root, "focus:action:quiet.toggle")
        .expect("disabled switch button")
        .downcast::<gtk4::Button>()
        .expect("disabled switch is a button");
    assert!(!button.is_sensitive());
    button.emit_clicked();
    assert!(
        events.try_recv().is_err(),
        "disabled switch must not emit a request"
    );
    window.destroy();
    pump_short();

    if keyboard_ready() {
        let keyboard_view = view_for(
            Theme::Light,
            false,
            Direction::Ltr,
            Availability::Enabled,
            3,
        );
        let keyboard_root = keyboard_view.widget().clone();
        let window = present_titled(&keyboard_root, "luwe-switch-keyboard");
        let events = keyboard_view.user_events();
        let button = find_named(&keyboard_root, "focus:action:quiet.toggle")
            .expect("keyboard switch button")
            .downcast::<gtk4::Button>()
            .expect("keyboard switch is a button");
        assert!(button.grab_focus(), "switch accepts keyboard focus");
        assert!(
            pump_until(Instant::now() + Duration::from_secs(2), || button
                .has_focus()),
            "switch holds keyboard focus"
        );
        focus_window(&window);
        xdotool(&["key", "--clearmodifiers", "space"]);
        let event = recv_event(&events, Instant::now() + Duration::from_secs(2))
            .expect("Space requests the opposite switch state");
        assert_eq!(event.model_revision, 3);
        assert_eq!(event.action_id, ActionId::new("quiet.toggle"));
        assert_eq!(event.kind, UserEventKind::SwitchRequested { desired: true });
        assert!(
            events.try_recv().is_err(),
            "Space emits exactly one switch request"
        );
        window.destroy();
        pump_short();
    }
}
