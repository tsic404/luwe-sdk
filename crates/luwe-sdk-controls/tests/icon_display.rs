use std::ffi::CString;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gtk4::glib::translate::{from_glib_full, IntoGlib};
use gtk4::prelude::*;
use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, Availability, BusinessStatus, Button, ButtonIcon, Control,
    ControlId, ControlModel, Direction, DisplayTokens, ErrorCode, EventStream, NavigationGroup,
    NavigationItem, NavigationItemIcon, Theme, UserEvent, UserEventKind, View,
};

// GTK 4.10 added accessible-tree traversal, while the crate supports GTK 4.8;
// resolve these symbols at runtime so the test binary still links on 4.8 and
// the official GTK 4.24 CI exercises the real tree.
type AccessibleChildFn =
    unsafe extern "C" fn(*mut gtk4::ffi::GtkAccessible) -> *mut gtk4::ffi::GtkAccessible;

struct AccessibleTraversal {
    first_child: AccessibleChildFn,
    next_sibling: AccessibleChildFn,
}

fn accessible_traversal() -> Option<AccessibleTraversal> {
    extern "C" {
        fn dlsym(
            handle: *mut std::ffi::c_void,
            symbol: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_void;
    }
    unsafe {
        let first = dlsym(
            std::ptr::null_mut(),
            c"gtk_accessible_get_first_accessible_child".as_ptr(),
        );
        let next = dlsym(
            std::ptr::null_mut(),
            c"gtk_accessible_get_next_accessible_sibling".as_ptr(),
        );
        if first.is_null() || next.is_null() {
            return None;
        }
        Some(AccessibleTraversal {
            first_child: std::mem::transmute::<*mut std::ffi::c_void, AccessibleChildFn>(first),
            next_sibling: std::mem::transmute::<*mut std::ffi::c_void, AccessibleChildFn>(next),
        })
    }
}

const BASE_THEME: &str = "LuweIconBase";
const RESTORED_THEME: &str = "LuweIconRestored";
const REGISTERED_ICON: &str = "folder-symbolic";
const ABSENT_ICON: &str = "luwe-absent-symbolic";
const RESTORED_ICON: &str = "luwe-restored-symbolic";

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn tokens() -> DisplayTokens {
    DisplayTokens {
        theme: Theme::Light,
    }
}

fn accessibility() -> AccessibilityPreferences {
    AccessibilityPreferences::default()
}

fn button_model(
    label: &str,
    availability: Availability,
    status: BusinessStatus,
    direction: Direction,
) -> Button {
    Button {
        control_id: ControlId::new("save"),
        action_id: ActionId::new("save.action"),
        label: label.into(),
        availability,
        status,
        helper_text: None,
        direction,
    }
}

fn navigation_model(
    items: &[(&str, &str, Availability)],
    current: Option<&str>,
    direction: Direction,
) -> NavigationGroup {
    NavigationGroup {
        control_id: ControlId::new("places"),
        name: "Places".into(),
        items: items
            .iter()
            .map(|(id, label, availability)| NavigationItem {
                target_id: ActionId::new(*id),
                label: (*label).into(),
                availability: availability.clone(),
            })
            .collect(),
        current: current.map(ActionId::new),
        direction,
    }
}

struct IconThemeFixture {
    root: PathBuf,
    original_theme: String,
    display: gtk4::gdk::Display,
}

impl IconThemeFixture {
    fn install() -> Self {
        let display = gtk4::gdk::Display::default().expect("tests run with a display");
        let settings = gtk4::Settings::for_display(&display);
        let original_theme = settings
            .gtk_icon_theme_name()
            .map(|name| name.to_string())
            .unwrap_or_else(|| "Adwaita".into());
        let root = std::env::temp_dir().join(format!(
            "luwe-sdk-icon-theme-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create test icon theme directory");
        let fixture = Self {
            root,
            original_theme,
            display,
        };
        let theme = gtk4::IconTheme::for_display(&fixture.display);
        theme.add_search_path(&fixture.root);
        fixture.write_theme(BASE_THEME, &[]);
        let longest_icon = format!("{}-symbolic", "c".repeat(119));
        fixture.write_theme(RESTORED_THEME, &[RESTORED_ICON, longest_icon.as_str()]);
        fixture.activate(BASE_THEME);
        fixture
    }

    fn write_theme(&self, theme_name: &str, icons: &[&str]) {
        let theme_dir = self.root.join(theme_name);
        let apps_dir = theme_dir.join("scalable").join("apps");
        fs::create_dir_all(&apps_dir).expect("create theme apps directory");
        let index = format!(
            "[Icon Theme]\nName={theme_name}\nComment=LUWE control test theme\nInherits=Adwaita,hicolor\nDirectories=scalable/apps\n\n[scalable/apps]\nSize=16\nContext=Apps\nType=Scalable\nMinSize=8\nMaxSize=512\n"
        );
        fs::write(theme_dir.join("index.theme"), index).expect("write index.theme");
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" viewBox=\"0 0 16 16\"><path d=\"M2 2h12v12H2z\"/></svg>";
        for icon in icons {
            fs::write(apps_dir.join(format!("{icon}.svg")), svg).expect("write test icon");
        }
    }

    fn activate(&self, theme_name: &str) {
        let settings = gtk4::Settings::for_display(&self.display);
        settings.set_gtk_icon_theme_name(Some(theme_name));
        drain_main_context();
    }

    fn has_icon(&self, name: &str) -> bool {
        gtk4::IconTheme::for_display(&self.display).has_icon(name)
    }
}

impl Drop for IconThemeFixture {
    fn drop(&mut self) {
        let settings = gtk4::Settings::for_display(&self.display);
        settings.set_gtk_icon_theme_name(Some(&self.original_theme));
        drain_main_context();
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn display_ready() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("GTK 4 display is required for the optional icon integration test");
    }
    eprintln!(
        "skipping optional icon integration test: no display (set LUWE_SDK_REQUIRE_DISPLAY=1 to require one)"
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

fn collect_images(root: &gtk4::Widget, images: &mut Vec<gtk4::Image>) {
    if let Ok(image) = root.clone().downcast::<gtk4::Image>() {
        images.push(image);
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        collect_images(&candidate, images);
        child = candidate.next_sibling();
    }
}

fn images_in(root: &gtk4::Widget) -> Vec<gtk4::Image> {
    let mut images = Vec::new();
    collect_images(root, &mut images);
    images
}

fn find_label_with_text(root: &gtk4::Widget, text: &str) -> Option<gtk4::Label> {
    if let Ok(label) = root.clone().downcast::<gtk4::Label>() {
        if label.text() == text {
            return Some(label);
        }
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        if let Some(found) = find_label_with_text(&candidate, text) {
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

fn contains_label(root: &gtk4::Widget, needle: &str) -> bool {
    if let Ok(label) = root.clone().downcast::<gtk4::Label>() {
        if label.text().contains(needle) {
            return true;
        }
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        if contains_label(&candidate, needle) {
            return true;
        }
        child = candidate.next_sibling();
    }
    false
}

fn assert_no_events(events: &EventStream, context: &str) {
    assert!(
        events.try_recv().is_err(),
        "{context}: no user event should be emitted"
    );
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

fn xdotool(args: &[&str]) -> String {
    let output = std::process::Command::new("xdotool")
        .args(args)
        .output()
        .expect("xdotool is required for real pointer and keyboard input");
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
    let id = window_id(window, &title);
    xdotool(&["windowfocus", "--sync", &id]);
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

fn focus_name(window: &gtk4::Window) -> Option<String> {
    gtk4::prelude::GtkWindowExt::focus(window).map(|widget| widget.widget_name().to_string())
}

fn present_view(window: &gtk4::Window, view: &View, title: &str) {
    window.set_title(Some(title));
    window.set_default_size(420, 360);
    window.set_child(Some(view.widget()));
    window.present();
    assert!(
        pump_until(Instant::now() + Duration::from_secs(3), || window
            .is_mapped()),
        "host window maps"
    );
    drain_main_context();
    pump_short();
}

fn present_view_sized(window: &gtk4::Window, view: &View, title: &str, width: i32, height: i32) {
    window.set_title(Some(title));
    window.set_default_size(width, height);
    window.set_child(Some(view.widget()));
    window.present();
    assert!(
        pump_until(Instant::now() + Duration::from_secs(3), || window
            .is_mapped()),
        "host window maps"
    );
    drain_main_context();
    pump_short();
}

fn assert_target_at_least_48(window: &gtk4::Window, widget: &gtk4::Widget, context: &str) {
    pump_short();
    let bounds = widget
        .compute_bounds(window)
        .unwrap_or_else(|| panic!("{context}: widget has bounds"));
    assert!(
        bounds.width() >= 48.0 && bounds.height() >= 48.0,
        "{context}: hit area must be at least 48x48 logical pixels, got {}x{}",
        bounds.width(),
        bounds.height()
    );
}

fn presented_accessible_role(widget: &gtk4::Widget) -> Option<gtk4::AccessibleRole> {
    let role = widget.accessible_role();
    if !widget.is_visible()
        || matches!(
            role,
            gtk4::AccessibleRole::None | gtk4::AccessibleRole::Presentation
        )
    {
        return None;
    }
    Some(role)
}

fn assert_single_accessible_operation(
    operation: &gtk4::Widget,
    role: gtk4::AccessibleRole,
    label: &str,
    description: Option<&str>,
    context: &str,
) {
    assert_eq!(
        presented_accessible_role(operation),
        Some(role),
        "{context}: the operation itself is presented with the expected role"
    );
    assert!(
        accessible_label_matches(operation, label),
        "{context}: the operation carries its accessible label"
    );
    if let Some(description) = description {
        assert!(
            accessible_description_matches(operation, description),
            "{context}: the operation carries its disabled reason"
        );
    }
    match accessible_traversal() {
        Some(traversal) => {
            let mut presented_children = Vec::new();
            collect_presented_accessible_children(&traversal, operation, &mut presented_children);
            assert!(
                presented_children.is_empty(),
                "{context}: decorative descendants must not be presented, found {:?}",
                presented_children
            );
        }
        None => assert!(
            gtk4::minor_version() < 10,
            "{context}: GTK 4.10+ must expose accessible-tree traversal"
        ),
    }
}

fn collect_presented_accessible_children(
    traversal: &AccessibleTraversal,
    widget: &gtk4::Widget,
    presented: &mut Vec<String>,
) {
    let mut child_ptr =
        unsafe { (traversal.first_child)(widget.as_ptr() as *mut gtk4::ffi::GtkAccessible) };
    while !child_ptr.is_null() {
        let child: gtk4::Widget = unsafe { from_glib_full(child_ptr as *mut gtk4::ffi::GtkWidget) };
        if let Some(role) = presented_accessible_role(&child) {
            presented.push(format!("{role:?} `{}`", child.widget_name()));
            collect_presented_accessible_children(traversal, &child, presented);
        }
        child_ptr =
            unsafe { (traversal.next_sibling)(child.as_ptr() as *mut gtk4::ffi::GtkAccessible) };
    }
}

fn assert_button_accessible_operation(
    button: &gtk4::Widget,
    label: &str,
    description: Option<&str>,
    context: &str,
) {
    assert_single_accessible_operation(
        button,
        gtk4::AccessibleRole::Button,
        label,
        description,
        context,
    );
    let related = unsafe {
        gtk4::ffi::gtk_test_accessible_has_relation(
            button.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            gtk4::ffi::GTK_ACCESSIBLE_RELATION_LABELLED_BY,
        ) != 0
    };
    assert!(
        !related,
        "{context}: no labelled-by relation may point at a decorative label"
    );
}

fn accessible_has_role(widget: &gtk4::Widget, role: gtk4::AccessibleRole) -> bool {
    unsafe {
        gtk4::ffi::gtk_test_accessible_has_role(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            role.into_glib(),
        ) != 0
    }
}

fn accessible_label_matches(widget: &gtk4::Widget, expected: &str) -> bool {
    let expected = CString::new(expected).expect("label has no NUL byte");
    unsafe {
        let message = gtk4::ffi::gtk_test_accessible_check_property(
            widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
            gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL,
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

fn assert_single_presentation_icon(image: &gtk4::Image, name: &str, context: &str) {
    assert_eq!(
        image.icon_name().as_deref(),
        Some(name),
        "{context}: image resolves the bound icon name"
    );
    assert!(
        image.width() > 0 && image.height() > 0,
        "{context}: the resolved icon is laid out ({:?}x{:?})",
        image.width(),
        image.height()
    );
    assert_eq!(
        image.accessible_role(),
        gtk4::AccessibleRole::Presentation,
        "{context}: the decorative icon is not a separate accessible node"
    );
    assert!(
        !image.can_focus(),
        "{context}: the icon must not add a focus stop"
    );
}

fn button_widget(root: &gtk4::Widget, name: &str) -> gtk4::Button {
    find_named(root, name)
        .unwrap_or_else(|| panic!("button {name} exists"))
        .downcast::<gtk4::Button>()
        .expect("control is a button")
}

fn buttons_scenario() {
    let fixture = IconThemeFixture::install();
    assert!(
        fixture.has_icon(REGISTERED_ICON),
        "the active GTK icon theme must provide {REGISTERED_ICON}"
    );
    assert!(
        !fixture.has_icon(ABSENT_ICON),
        "the absent test icon must not be registered"
    );
    assert!(
        !fixture.has_icon(RESTORED_ICON),
        "the restorable test icon must not be registered yet"
    );

    let window = gtk4::Window::new();
    let title = "luwe-button-icons";

    // Legacy entry: no icon, original struct literal and label property stay.
    let legacy = Control::bind(
        ControlModel::Button(button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Idle,
            Direction::Ltr,
        )),
        tokens(),
        accessibility(),
        1,
    )
    .expect("legacy button binds");
    let legacy_events = legacy.user_events();
    present_view(&window, &legacy, title);
    let legacy_button = button_widget(legacy.widget(), "focus:action:save.action");
    assert_eq!(legacy_button.label().as_deref(), Some("New folder"));
    assert!(images_in(legacy.widget()).is_empty());
    assert!(accessible_has_role(
        legacy_button.upcast_ref(),
        gtk4::AccessibleRole::Button
    ));
    assert!(accessible_label_matches(
        legacy_button.upcast_ref(),
        "New folder"
    ));
    assert_button_accessible_operation(
        legacy_button.upcast_ref(),
        "New folder",
        None,
        "legacy button accessible tree",
    );
    assert_target_at_least_48(&window, legacy_button.upcast_ref(), "legacy button");
    legacy_button.grab_focus();
    assert_no_events(&legacy_events, "legacy focus");
    legacy_button.emit_clicked();
    let event = recv_event(&legacy_events, Instant::now() + Duration::from_secs(2))
        .expect("legacy click emits one event");
    assert_eq!(event.model_revision, 1);
    assert_eq!(event.action_id, ActionId::new("save.action"));
    assert_eq!(event.kind, UserEventKind::Activated);
    assert_no_events(&legacy_events, "legacy click");
    window.set_child(None::<&gtk4::Widget>);
    legacy.destroy();
    drain_main_context();

    // Icon entry: resolves the symbolic icon, keeps one hit area and one a11y node.
    let mut view = Control::bind_button(
        button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Idle,
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        10,
        Some(ButtonIcon {
            name: REGISTERED_ICON.into(),
        }),
    )
    .expect("button binds with the registered symbolic icon");
    let events = view.user_events();
    present_view(&window, &view, title);
    let button = button_widget(view.widget(), "focus:action:save.action");
    let images = images_in(button.upcast_ref());
    assert_eq!(images.len(), 1, "exactly one icon is rendered");
    assert_single_presentation_icon(&images[0], REGISTERED_ICON, "button icon");
    assert_eq!(images[0].pixel_size(), 18);
    let plain_view = Control::bind(
        ControlModel::Button(button_model(
            "No icon",
            Availability::Enabled,
            BusinessStatus::Idle,
            Direction::Ltr,
        )),
        tokens(),
        accessibility(),
        1,
    )
    .expect("sibling view without an icon binds");
    assert!(
        images_in(plain_view.widget()).is_empty(),
        "another view's icon does not leak into this view"
    );
    assert_eq!(
        images_in(view.widget()).len(),
        1,
        "the icon-bearing view keeps its icon"
    );
    plain_view.destroy();
    assert!(accessible_has_role(
        button.upcast_ref(),
        gtk4::AccessibleRole::Button
    ));
    assert!(accessible_label_matches(button.upcast_ref(), "New folder"));
    assert_button_accessible_operation(
        button.upcast_ref(),
        "New folder",
        None,
        "icon button accessible tree",
    );
    assert_target_at_least_48(&window, button.upcast_ref(), "icon button");
    let label = find_label_with_text(button.upcast_ref(), "New folder").expect("button label");
    let image_bounds = images[0]
        .compute_bounds(&button)
        .expect("icon bounds inside the button");
    let label_bounds = label
        .compute_bounds(&button)
        .expect("label bounds inside the button");
    assert!(
        image_bounds.x() < label_bounds.x(),
        "LTR icon leads the label (icon x {}, label x {})",
        image_bounds.x(),
        label_bounds.x()
    );
    assert!(button.grab_focus());
    assert!(
        pump_until(Instant::now() + Duration::from_secs(2), || button
            .has_focus()),
        "button holds keyboard focus"
    );
    focus_window(&window);
    focus_window(&window);
    assert_no_events(&events, "focus on icon button");

    // Clicking the icon and clicking the label each emit exactly one event.
    click_widget(&window, images[0].upcast_ref());
    let event = recv_event(&events, Instant::now() + Duration::from_secs(2))
        .expect("clicking the icon activates the button once");
    assert_eq!(event.model_revision, 10);
    assert_eq!(event.action_id, ActionId::new("save.action"));
    assert_eq!(event.kind, UserEventKind::Activated);
    assert_no_events(&events, "after icon click");

    click_widget(&window, label.upcast_ref());
    let event = recv_event(&events, Instant::now() + Duration::from_secs(2))
        .expect("clicking the label activates the button once");
    assert_eq!(event.model_revision, 10);
    assert_eq!(event.action_id, ActionId::new("save.action"));
    assert_eq!(event.kind, UserEventKind::Activated);
    assert_no_events(&events, "after label click");

    // Keyboard activation from the single focus stop emits one original event.
    focus_window(&window);
    xdotool(&["key", "--clearmodifiers", "Return"]);
    let event = recv_event(&events, Instant::now() + Duration::from_secs(2))
        .expect("Return activates the button once");
    assert_eq!(event.model_revision, 10);
    assert_eq!(event.kind, UserEventKind::Activated);
    assert_no_events(&events, "after Return");

    // Pure update keeps focus and icon and emits nothing.
    view.update_button(
        button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Loading,
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        11,
        Some(ButtonIcon {
            name: REGISTERED_ICON.into(),
        }),
    )
    .expect("status update applies");
    assert!(
        pump_until(Instant::now() + Duration::from_secs(2), || {
            button_widget(view.widget(), "focus:action:save.action").has_focus()
        }),
        "focus is restored after an icon-bearing update"
    );
    assert_eq!(
        images_in(view.widget()).len(),
        1,
        "icon stays after a pure update"
    );
    assert!(contains_label(view.widget(), "Loading\u{2026}"));
    assert_no_events(&events, "pure update");

    // Invalid names reject the whole update and keep revision, icon, focus, queue.
    let too_long = format!("{}-symbolic", "a".repeat(120));
    for invalid in [
        "/usr/share/icons/folder-symbolic",
        "folder",
        too_long.as_str(),
    ] {
        let current = button_widget(view.widget(), "focus:action:save.action");
        focus_window(&window);
        click_widget(&window, current.upcast_ref());
        pump_short();
        let error = view
            .update_button(
                button_model(
                    "Renamed",
                    Availability::Enabled,
                    BusinessStatus::Confirmed,
                    Direction::Ltr,
                ),
                tokens(),
                accessibility(),
                12,
                Some(ButtonIcon {
                    name: invalid.into(),
                }),
            )
            .expect_err("invalid icon names reject the update");
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert_eq!(view.model_revision(), 11);
        let current = button_widget(view.widget(), "focus:action:save.action");
        assert!(current.has_focus(), "focus stays on the bound button");
        assert!(contains_label(view.widget(), "New folder"));
        assert!(!contains_label(view.widget(), "Renamed"));
        let images = images_in(current.upcast_ref());
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].icon_name().as_deref(), Some(REGISTERED_ICON));
        let queued = events
            .try_recv()
            .expect("rejected update keeps the unread original event");
        assert_eq!(queued.model_revision, 11);
        assert_eq!(queued.action_id, ActionId::new("save.action"));
        assert_eq!(queued.kind, UserEventKind::Activated);
        assert_no_events(&events, "rejected icon name");
    }

    // Explicit None starts from a visibly displayed icon and removes it,
    // preserving the label and focus without emitting an event.
    assert_eq!(images_in(view.widget()).len(), 1);
    assert!(
        button_widget(view.widget(), "focus:action:save.action").has_focus(),
        "the button is focused before icon removal"
    );
    view.update_button(
        button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Confirmed,
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        12,
        None,
    )
    .expect("explicit removal applies");
    assert_eq!(view.model_revision(), 12);
    assert!(
        pump_until(Instant::now() + Duration::from_secs(2), || {
            button_widget(view.widget(), "focus:action:save.action").has_focus()
        }),
        "focus is restored after icon removal"
    );
    let removed = button_widget(view.widget(), "focus:action:save.action");
    assert!(images_in(removed.upcast_ref()).is_empty());
    assert_eq!(
        images_in(view.widget()).len(),
        0,
        "explicit None does not inherit the previous icon"
    );
    assert!(contains_label(view.widget(), "New folder"));
    assert_button_accessible_operation(
        removed.upcast_ref(),
        "New folder",
        None,
        "icon-removed button accessible tree",
    );
    assert_no_events(&events, "icon removal");

    view.update_button(
        button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Confirmed,
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        13,
        Some(ButtonIcon {
            name: REGISTERED_ICON.into(),
        }),
    )
    .expect("icon restores");
    assert_eq!(images_in(view.widget()).len(), 1);
    assert!(
        contains_label(view.widget(), "New folder"),
        "the restored icon button still shows its original label"
    );
    assert_button_accessible_operation(
        button_widget(view.widget(), "focus:action:save.action").upcast_ref(),
        "New folder",
        None,
        "restored icon button accessible tree",
    );
    assert_no_events(&events, "icon restore");

    // The legacy entry clears an icon that is currently displayed.
    view.update(
        ControlModel::Button(button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Confirmed,
            Direction::Ltr,
        )),
        tokens(),
        accessibility(),
        14,
    )
    .expect("legacy update applies");
    assert_eq!(view.model_revision(), 14);
    assert!(
        images_in(view.widget()).is_empty(),
        "legacy update clears the displayed icon"
    );
    assert!(contains_label(view.widget(), "New folder"));
    assert_button_accessible_operation(
        button_widget(view.widget(), "focus:action:save.action").upcast_ref(),
        "New folder",
        None,
        "legacy-cleared button accessible tree",
    );
    assert_no_events(&events, "legacy update after icon");

    // A 128-byte valid unregistered name is accepted and falls back to the label.
    let longest_valid = format!("{}-symbolic", "b".repeat(119));
    assert_eq!(longest_valid.len(), 128);
    view.update_button(
        button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Confirmed,
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        15,
        Some(ButtonIcon {
            name: longest_valid,
        }),
    )
    .expect("128-byte compliant name is accepted");
    assert_eq!(view.model_revision(), 15);
    let images = images_in(view.widget());
    assert!(
        images.is_empty(),
        "an unregistered valid name renders the label without an icon"
    );
    assert!(contains_label(view.widget(), "New folder"));
    assert_button_accessible_operation(
        button_widget(view.widget(), "focus:action:save.action").upcast_ref(),
        "New folder",
        None,
        "unregistered icon fallback accessible tree",
    );
    assert_no_events(&events, "unregistered valid name");

    // Theme/asset restoration is re-resolved without emitting an event.
    view.update_button(
        button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Confirmed,
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        16,
        Some(ButtonIcon {
            name: RESTORED_ICON.into(),
        }),
    )
    .expect("missing but valid icon name binds successfully");
    assert!(images_in(view.widget()).is_empty());
    assert_no_events(&events, "missing icon asset");
    fixture.activate(RESTORED_THEME);
    view.update_button(
        button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Confirmed,
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        17,
        Some(ButtonIcon {
            name: RESTORED_ICON.into(),
        }),
    )
    .expect("restored icon theme applies");
    let images = images_in(view.widget());
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].icon_name().as_deref(), Some(RESTORED_ICON));
    assert_no_events(&events, "restored icon theme");
    fixture.activate(BASE_THEME);

    // Disabled: reason stays readable, the icon remains one node and no event fires.
    view.update_button(
        button_model(
            "New folder",
            Availability::Disabled {
                reason: "No write access".into(),
            },
            BusinessStatus::Idle,
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        18,
        Some(ButtonIcon {
            name: REGISTERED_ICON.into(),
        }),
    )
    .expect("disabled icon button applies");
    pump_short();
    let disabled = button_widget(view.widget(), "focus:action:save.action");
    assert!(!disabled.is_sensitive());
    assert!(contains_label(view.widget(), "No write access"));
    assert!(accessible_description_matches(
        disabled.upcast_ref(),
        "No write access"
    ));
    assert_button_accessible_operation(
        disabled.upcast_ref(),
        "New folder",
        Some("No write access"),
        "disabled icon button accessible tree",
    );
    assert_target_at_least_48(&window, disabled.upcast_ref(), "disabled icon button");
    let images = images_in(disabled.upcast_ref());
    assert_eq!(images.len(), 1);
    assert_single_presentation_icon(&images[0], REGISTERED_ICON, "disabled button icon");
    click_widget(&window, images[0].upcast_ref());
    pump_short();
    assert_no_events(&events, "disabled icon click");
    disabled.emit_clicked();
    assert_no_events(&events, "disabled emit_clicked");

    // RTL mirrors icon/label order.
    view.update_button(
        button_model(
            "New folder",
            Availability::Enabled,
            BusinessStatus::Idle,
            Direction::Rtl,
        ),
        tokens(),
        accessibility(),
        19,
        Some(ButtonIcon {
            name: REGISTERED_ICON.into(),
        }),
    )
    .expect("RTL icon button applies");
    pump_short();
    let rtl_button = button_widget(view.widget(), "focus:action:save.action");
    let rtl_images = images_in(rtl_button.upcast_ref());
    assert_eq!(rtl_images.len(), 1);
    let rtl_label = find_label_with_text(rtl_button.upcast_ref(), "New folder").expect("label");
    let image_bounds = rtl_images[0]
        .compute_bounds(&rtl_button)
        .expect("icon bounds");
    let label_bounds = rtl_label.compute_bounds(&rtl_button).expect("label bounds");
    assert!(
        image_bounds.x() > label_bounds.x(),
        "RTL icon trails the label (icon x {}, label x {})",
        image_bounds.x(),
        label_bounds.x()
    );
    assert_no_events(&events, "RTL icon update");

    window.destroy();
    view.destroy();
    drain_main_context();
}

fn row_widget(root: &gtk4::Widget, action: &str) -> gtk4::ListBoxRow {
    find_named(root, &format!("focus:action:{action}"))
        .unwrap_or_else(|| panic!("navigation row {action} exists"))
        .downcast::<gtk4::ListBoxRow>()
        .expect("navigation item is a list box row")
}

fn navigation_scenario() {
    let fixture = IconThemeFixture::install();

    let group = navigation_model(
        &[
            ("places.home", "Home", Availability::Enabled),
            ("places.trash", "Trash", Availability::Enabled),
        ],
        Some("places.home"),
        Direction::Ltr,
    );
    let trash_icon = NavigationItemIcon {
        target_id: ActionId::new("places.trash"),
        name: REGISTERED_ICON.into(),
    };
    let mut view = Control::bind_navigation_group(
        group,
        tokens(),
        accessibility(),
        20,
        std::slice::from_ref(&trash_icon),
    )
    .expect("navigation group binds with one item icon");
    let events = view.user_events();
    let window = gtk4::Window::new();
    let title = "luwe-navigation-icons";
    present_view(&window, &view, title);

    let home = row_widget(view.widget(), "places.home");
    let trash = row_widget(view.widget(), "places.trash");
    assert!(
        images_in(home.upcast_ref()).is_empty(),
        "B6 must not hand the icon to an unnamed item by position"
    );
    let trash_images = images_in(trash.upcast_ref());
    assert_eq!(trash_images.len(), 1);
    assert_single_presentation_icon(&trash_images[0], REGISTERED_ICON, "navigation icon");
    assert_eq!(trash_images[0].pixel_size(), 18);

    assert!(accessible_label_matches(home.upcast_ref(), "Home"));
    assert!(accessible_label_matches(trash.upcast_ref(), "Trash"));
    assert_single_accessible_operation(
        home.upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "Home",
        None,
        "current navigation row accessible tree",
    );
    assert_single_accessible_operation(
        trash.upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "Trash",
        None,
        "icon navigation row accessible tree",
    );
    assert!(
        !accessible_label_matches(trash.upcast_ref(), REGISTERED_ICON),
        "the icon name must not replace the item name"
    );
    assert!(
        find_with_class(home.upcast_ref(), "luwe-current").is_some(),
        "the current item keeps its visible current marker"
    );
    assert!(
        contains_label(home.upcast_ref(), "\u{2022} Home"),
        "the current item keeps its current text marker"
    );
    assert!(find_with_class(trash.upcast_ref(), "luwe-current").is_none());
    assert!(!contains_label(trash.upcast_ref(), "\u{2022}"));
    assert!(
        accessible_state_is(
            home.upcast_ref(),
            gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
            1
        ),
        "the current item exposes its current state on the named row"
    );
    assert!(
        accessible_state_is(
            trash.upcast_ref(),
            gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
            0
        ),
        "a non-current item does not expose the current state"
    );
    assert_target_at_least_48(&window, home.upcast_ref(), "navigation row");
    assert_target_at_least_48(&window, trash.upcast_ref(), "navigation row with icon");

    // Clicking the icon and the label inside the same item each emit one event.
    click_widget(&window, trash_images[0].upcast_ref());
    let event = recv_event(&events, Instant::now() + Duration::from_secs(2))
        .expect("icon click activates the navigation item once");
    assert_eq!(event.model_revision, 20);
    assert_eq!(event.action_id, ActionId::new("places.trash"));
    assert_eq!(event.kind, UserEventKind::Activated);
    assert_no_events(&events, "after navigation icon click");

    let trash_label = find_label_with_text(trash.upcast_ref(), "Trash").expect("row label");
    click_widget(&window, trash_label.upcast_ref());
    let event = recv_event(&events, Instant::now() + Duration::from_secs(2))
        .expect("label click activates the navigation item once");
    assert_eq!(event.model_revision, 20);
    assert_eq!(event.action_id, ActionId::new("places.trash"));
    assert_eq!(event.kind, UserEventKind::Activated);
    assert_no_events(&events, "after navigation label click");

    // Focus movement emits nothing; keyboard activation emits one event.
    assert!(trash.is_focusable());
    assert!(trash.grab_focus());
    assert!(
        pump_until(Instant::now() + Duration::from_secs(2), || {
            trash.has_focus() && focus_name(&window).as_deref() == Some("focus:action:places.trash")
        }),
        "navigation row holds keyboard focus"
    );
    assert_no_events(&events, "navigation focus move");
    focus_window(&window);
    xdotool(&["key", "--clearmodifiers", "Return"]);
    let event = recv_event(&events, Instant::now() + Duration::from_secs(2))
        .expect("Return activates the focused navigation row once");
    assert_eq!(event.model_revision, 20);
    assert_eq!(event.action_id, ActionId::new("places.trash"));
    assert_eq!(event.kind, UserEventKind::Activated);
    assert_no_events(&events, "after navigation Return");

    // Reordering items keeps the icon on the named target rather than position.
    let reordered = navigation_model(
        &[
            ("places.trash", "Trash", Availability::Enabled),
            ("places.home", "Home", Availability::Enabled),
        ],
        Some("places.home"),
        Direction::Ltr,
    );
    view.update_navigation_group(
        reordered,
        tokens(),
        accessibility(),
        21,
        std::slice::from_ref(&trash_icon),
    )
    .expect("reordered group applies");
    assert!(
        pump_until(Instant::now() + Duration::from_secs(2), || {
            trash_row_focused(&view)
        }),
        "focus follows the reordered item"
    );
    assert_eq!(images_in(trash_row(&view).upcast_ref()).len(), 1);
    assert!(images_in(home_row(&view).upcast_ref()).is_empty());
    assert!(
        accessible_state_is(
            home_row(&view).upcast_ref(),
            gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
            1
        ),
        "the current row keeps its accessible current state after reordering"
    );
    assert!(
        accessible_state_is(
            trash_row(&view).upcast_ref(),
            gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
            0
        ),
        "the non-current row keeps its accessible state after reordering"
    );
    assert_no_events(&events, "reordered icons");

    // Unknown ID, duplicate association and invalid names reject the whole update.
    let too_long = format!("{}-symbolic", "a".repeat(120));
    let invalid_rounds: [(&str, Vec<NavigationItemIcon>); 5] = [
        (
            "unknown item",
            vec![NavigationItemIcon {
                target_id: ActionId::new("places.unknown"),
                name: REGISTERED_ICON.into(),
            }],
        ),
        (
            "duplicate item",
            vec![trash_icon.clone(), trash_icon.clone()],
        ),
        (
            "path name",
            vec![NavigationItemIcon {
                target_id: ActionId::new("places.home"),
                name: "/usr/share/icons/home-symbolic".into(),
            }],
        ),
        (
            "no suffix",
            vec![NavigationItemIcon {
                target_id: ActionId::new("places.home"),
                name: "home".into(),
            }],
        ),
        (
            "too long",
            vec![NavigationItemIcon {
                target_id: ActionId::new("places.trash"),
                name: too_long.clone(),
            }],
        ),
    ];
    let current_group = navigation_model(
        &[
            ("places.trash", "Trash", Availability::Enabled),
            ("places.home", "Home", Availability::Enabled),
        ],
        Some("places.home"),
        Direction::Ltr,
    );
    let candidate_group = navigation_model(
        &[
            (
                "places.home",
                "Candidate home",
                Availability::Disabled {
                    reason: "Candidate disabled".into(),
                },
            ),
            ("places.trash", "Candidate trash", Availability::Enabled),
        ],
        Some("places.trash"),
        Direction::Rtl,
    );
    for (context, icons) in &invalid_rounds {
        focus_window(&window);
        xdotool(&["key", "--clearmodifiers", "Return"]);
        pump_short();
        let error = view
            .update_navigation_group(
                candidate_group.clone(),
                tokens(),
                accessibility(),
                22,
                icons,
            )
            .expect_err("invalid icon associations reject the update");
        assert_eq!(error.code, ErrorCode::InvalidArgument, "{context}");
        assert_eq!(view.model_revision(), 21, "{context}");
        let trash = trash_row(&view);
        assert!(trash.has_focus(), "{context}: focus stays on the row");
        assert!(
            contains_label(view.widget(), "Home") && contains_label(view.widget(), "Trash"),
            "{context}: old labels stay bound"
        );
        assert!(
            !contains_label(view.widget(), "Candidate"),
            "{context}: rejected candidate labels are not rendered"
        );
        assert!(
            find_with_class(home_row(&view).upcast_ref(), "luwe-current").is_some(),
            "{context}: current marker stays on the old snapshot"
        );
        assert!(
            accessible_state_is(
                home_row(&view).upcast_ref(),
                gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
                1
            ),
            "{context}: current accessible state stays on the old snapshot"
        );
        assert!(
            accessible_state_is(
                trash.upcast_ref(),
                gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
                0
            ),
            "{context}: non-current accessible state stays on the old snapshot"
        );
        assert_eq!(
            images_in(trash.upcast_ref()).len(),
            1,
            "{context}: bound icon stays"
        );
        assert!(
            images_in(home_row(&view).upcast_ref()).is_empty(),
            "{context}: no partial update"
        );
        assert_single_accessible_operation(
            home_row(&view).upcast_ref(),
            gtk4::AccessibleRole::ListItem,
            "Home",
            None,
            context,
        );
        assert_single_accessible_operation(
            trash.upcast_ref(),
            gtk4::AccessibleRole::ListItem,
            "Trash",
            None,
            context,
        );
        let queued = events.try_recv().unwrap_or_else(|_| {
            panic!("{context}: rejected update keeps the unread original event")
        });
        assert_eq!(queued.model_revision, 21, "{context}");
        assert_eq!(queued.action_id, ActionId::new("places.trash"), "{context}");
        assert_eq!(queued.kind, UserEventKind::Activated, "{context}");
        assert_no_events(&events, context);
    }

    // The rejected revision is reusable once the associations are corrected.
    let home_icon = NavigationItemIcon {
        target_id: ActionId::new("places.home"),
        name: REGISTERED_ICON.into(),
    };
    view.update_navigation_group(
        current_group.clone(),
        tokens(),
        accessibility(),
        22,
        &[home_icon.clone(), trash_icon.clone()],
    )
    .expect("corrected revision applies");
    assert_eq!(view.model_revision(), 22);
    assert_eq!(images_in(home_row(&view).upcast_ref()).len(), 1);
    assert_eq!(images_in(trash_row(&view).upcast_ref()).len(), 1);
    assert_no_events(&events, "corrected navigation icons");

    // Explicit replacement drops unnamed items' icons.
    view.update_navigation_group(
        current_group.clone(),
        tokens(),
        accessibility(),
        23,
        std::slice::from_ref(&home_icon),
    )
    .expect("replacement applies");
    assert_eq!(images_in(home_row(&view).upcast_ref()).len(), 1);
    assert!(images_in(trash_row(&view).upcast_ref()).is_empty());
    assert_no_events(&events, "replaced icon set");

    // Empty associations and the legacy entry both clear the icon set.
    view.update_navigation_group(current_group.clone(), tokens(), accessibility(), 24, &[])
        .expect("empty icon list applies");
    assert!(images_in(view.widget()).is_empty());
    assert_no_events(&events, "empty icon list");

    view.update_navigation_group(
        current_group.clone(),
        tokens(),
        accessibility(),
        25,
        std::slice::from_ref(&trash_icon),
    )
    .expect("icon restores");
    assert_eq!(images_in(trash_row(&view).upcast_ref()).len(), 1);
    view.update(
        ControlModel::NavigationGroup(current_group.clone()),
        tokens(),
        accessibility(),
        26,
    )
    .expect("legacy update applies");
    assert!(images_in(view.widget()).is_empty());
    assert_no_events(&events, "legacy navigation update");

    // Missing but valid name succeeds and shows the original label.
    let absent_icon = NavigationItemIcon {
        target_id: ActionId::new("places.trash"),
        name: ABSENT_ICON.into(),
    };
    view.update_navigation_group(
        current_group.clone(),
        tokens(),
        accessibility(),
        27,
        std::slice::from_ref(&absent_icon),
    )
    .expect("unregistered valid name is accepted");
    assert!(images_in(view.widget()).is_empty());
    assert!(contains_label(trash_row(&view).upcast_ref(), "Trash"));
    assert_single_accessible_operation(
        trash_row(&view).upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "Trash",
        None,
        "unregistered navigation icon fallback accessible tree",
    );
    assert_no_events(&events, "unregistered navigation icon");

    // Disabled item keeps its reason and current state and emits nothing.
    let disabled_group = navigation_model(
        &[
            ("places.home", "Home", Availability::Enabled),
            (
                "places.trash",
                "Trash",
                Availability::Disabled {
                    reason: "Read-only location".into(),
                },
            ),
        ],
        Some("places.home"),
        Direction::Ltr,
    );
    view.update_navigation_group(
        disabled_group,
        tokens(),
        accessibility(),
        28,
        std::slice::from_ref(&trash_icon),
    )
    .expect("disabled navigation item applies");
    pump_short();
    let trash = trash_row(&view);
    assert!(!trash.is_sensitive());
    assert_target_at_least_48(&window, trash.upcast_ref(), "disabled navigation row");
    assert!(accessible_description_matches(
        trash.upcast_ref(),
        "Read-only location"
    ));
    assert_single_accessible_operation(
        trash.upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "Trash",
        Some("Read-only location"),
        "disabled navigation row accessible tree",
    );
    assert_eq!(trash.tooltip_text().as_deref(), Some("Read-only location"));
    assert!(
        find_with_class(home_row(&view).upcast_ref(), "luwe-current").is_some(),
        "disabled sibling does not disturb the current marker"
    );
    let disabled_images = images_in(trash.upcast_ref());
    assert_eq!(disabled_images.len(), 1);
    click_widget(&window, disabled_images[0].upcast_ref());
    pump_short();
    assert_no_events(&events, "disabled navigation icon click");
    let trash_label = find_label_with_text(trash.upcast_ref(), "Trash").expect("label");
    click_widget(&window, trash_label.upcast_ref());
    pump_short();
    assert_no_events(&events, "disabled navigation label click");

    // The restored theme resolves a previously absent asset without intent.
    fixture.activate(RESTORED_THEME);
    let restored_icon = NavigationItemIcon {
        target_id: ActionId::new("places.home"),
        name: RESTORED_ICON.into(),
    };
    view.update_navigation_group(
        current_group,
        tokens(),
        accessibility(),
        29,
        std::slice::from_ref(&restored_icon),
    )
    .expect("restored theme applies to navigation");
    let home_images = images_in(home_row(&view).upcast_ref());
    assert_eq!(home_images.len(), 1);
    assert_eq!(home_images[0].icon_name().as_deref(), Some(RESTORED_ICON));
    assert_no_events(&events, "restored navigation icon theme");

    // A 128-byte compliant name resolves from the restored theme.
    let longest_icon = format!("{}-symbolic", "c".repeat(119));
    assert_eq!(longest_icon.len(), 128);
    let longest_association = NavigationItemIcon {
        target_id: ActionId::new("places.trash"),
        name: longest_icon.clone(),
    };
    view.update_navigation_group(
        navigation_model(
            &[
                ("places.home", "Home", Availability::Enabled),
                ("places.trash", "Trash", Availability::Enabled),
            ],
            Some("places.home"),
            Direction::Rtl,
        ),
        tokens(),
        accessibility(),
        30,
        std::slice::from_ref(&longest_association),
    )
    .expect("128-byte compliant icon name resolves");
    pump_short();
    let trash = trash_row(&view);
    let trash_images = images_in(trash.upcast_ref());
    assert_eq!(trash_images.len(), 1);
    assert_eq!(
        trash_images[0].icon_name().as_deref(),
        Some(longest_icon.as_str())
    );
    let trash_label = find_label_with_text(trash.upcast_ref(), "Trash").expect("label");
    let image_bounds = trash_images[0]
        .compute_bounds(&trash)
        .expect("icon bounds in RTL row");
    let label_bounds = trash_label
        .compute_bounds(&trash)
        .expect("label bounds in RTL row");
    assert!(
        image_bounds.x() > label_bounds.x(),
        "RTL navigation icon trails the label (icon x {}, label x {})",
        image_bounds.x(),
        label_bounds.x()
    );
    assert_no_events(&events, "128-byte RTL navigation icon");

    // Moving the current page flips the accessible state on both named rows
    // while keeping names, roles and events unchanged.
    view.update_navigation_group(
        navigation_model(
            &[
                ("places.home", "Home", Availability::Enabled),
                ("places.trash", "Trash", Availability::Enabled),
            ],
            Some("places.trash"),
            Direction::Ltr,
        ),
        tokens(),
        accessibility(),
        31,
        &[],
    )
    .expect("current item change applies");
    pump_short();
    let home = home_row(&view);
    let trash = trash_row(&view);
    assert!(
        accessible_state_is(
            home.upcast_ref(),
            gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
            0
        ),
        "the previous current row no longer exposes the current state"
    );
    assert!(
        accessible_state_is(
            trash.upcast_ref(),
            gtk4::ffi::GTK_ACCESSIBLE_STATE_SELECTED,
            1
        ),
        "the new current row exposes the current state"
    );
    assert!(
        find_with_class(trash.upcast_ref(), "luwe-current").is_some(),
        "the visible current marker follows the current page"
    );
    assert!(contains_label(trash.upcast_ref(), "\u{2022} Trash"));
    assert!(find_with_class(home.upcast_ref(), "luwe-current").is_none());
    assert!(!contains_label(home.upcast_ref(), "\u{2022}"));
    assert_single_accessible_operation(
        home.upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "Home",
        None,
        "non-current navigation row after current change",
    );
    assert_single_accessible_operation(
        trash.upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "Trash",
        None,
        "current navigation row after current change",
    );
    assert_no_events(&events, "current item change");

    window.destroy();
    view.destroy();
    drain_main_context();
}

fn trash_row(view: &View) -> gtk4::ListBoxRow {
    row_widget(view.widget(), "places.trash")
}

fn home_row(view: &View) -> gtk4::ListBoxRow {
    row_widget(view.widget(), "places.home")
}

fn trash_row_focused(view: &View) -> bool {
    trash_row(view).has_focus()
}

fn narrow_navigation_scenario() {
    let _fixture = IconThemeFixture::install();
    let group = navigation_model(
        &[
            ("narrow.icon", "i", Availability::Enabled),
            ("narrow.plain", "o", Availability::Enabled),
            ("narrow.fallback", "f", Availability::Enabled),
        ],
        None,
        Direction::Ltr,
    );
    let icons = [
        NavigationItemIcon {
            target_id: ActionId::new("narrow.icon"),
            name: REGISTERED_ICON.into(),
        },
        NavigationItemIcon {
            target_id: ActionId::new("narrow.fallback"),
            name: ABSENT_ICON.into(),
        },
    ];
    let view = Control::bind_navigation_group(group, tokens(), accessibility(), 40, &icons)
        .expect("narrow navigation group binds");
    let window = gtk4::Window::new();
    let title = "luwe-narrow-navigation-icons";
    present_view_sized(&window, &view, title, 32, 240);

    let icon_row = row_widget(view.widget(), "narrow.icon");
    let plain_row = row_widget(view.widget(), "narrow.plain");
    let fallback_row = row_widget(view.widget(), "narrow.fallback");
    assert_eq!(images_in(icon_row.upcast_ref()).len(), 1);
    assert!(images_in(plain_row.upcast_ref()).is_empty());
    assert!(images_in(fallback_row.upcast_ref()).is_empty());
    assert!(contains_label(icon_row.upcast_ref(), "i"));
    assert!(contains_label(plain_row.upcast_ref(), "o"));
    assert!(contains_label(fallback_row.upcast_ref(), "f"));

    assert_target_at_least_48(&window, icon_row.upcast_ref(), "narrow icon row");
    assert_target_at_least_48(&window, plain_row.upcast_ref(), "narrow plain row");
    assert_target_at_least_48(&window, fallback_row.upcast_ref(), "narrow fallback row");
    assert_single_accessible_operation(
        icon_row.upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "i",
        None,
        "narrow icon row accessible tree",
    );
    assert_single_accessible_operation(
        plain_row.upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "o",
        None,
        "narrow plain row accessible tree",
    );
    assert_single_accessible_operation(
        fallback_row.upcast_ref(),
        gtk4::AccessibleRole::ListItem,
        "f",
        None,
        "narrow fallback row accessible tree",
    );

    window.destroy();
    view.destroy();
    drain_main_context();
}

#[test]
fn renders_optional_symbolic_icons_without_changing_legacy_semantics() {
    if !display_ready() {
        return;
    }
    buttons_scenario();
    navigation_scenario();
    narrow_navigation_scenario();
}
