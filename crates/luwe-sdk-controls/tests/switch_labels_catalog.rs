use std::collections::BTreeMap;
use std::ffi::CStr;
use std::fs;
use std::os::raw::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, Availability, BusinessStatus, Control, ControlId,
    ControlModel, Direction, DisplayTokens, Switch, SwitchStateLabels, Theme, View,
};
use luwe_sdk_locale::{CatalogBundle, LocaleContext, Translation};

const SWITCH_NAME: &str = "focus:action:quiet.toggle";
const STATE_ZH_ON: &str = "开";
const STATE_ZH_OFF: &str = "关";
const STATE_EN_ON: &str = "On";
const STATE_EN_OFF: &str = "Off";
const MESSAGE_ON: &str = "switch.quiet.on";
const MESSAGE_OFF: &str = "switch.quiet.off";
const LOCALE_DATA_VERSION: &str = "48.2.3";
const TZDB_VERSION: &str = "2024a";

const EN_CATALOG: &str = "luwe-sdk-catalog 1
syntax MF2 2.0
language en

message switch.quiet.on
pattern On

message switch.quiet.off
pattern Off
";

const ZH_CATALOG: &str = "luwe-sdk-catalog 1
syntax MF2 2.0
language zh-Hans-CN

message switch.quiet.on
pattern 开

message switch.quiet.off
pattern 关
";

const ZH_MISSING_OFF_CATALOG: &str = "luwe-sdk-catalog 1
syntax MF2 2.0
language zh-Hans-CN

message switch.quiet.on
pattern 开
";

fn tokens() -> DisplayTokens {
    DisplayTokens {
        theme: Theme::Light,
    }
}

fn accessibility() -> AccessibilityPreferences {
    AccessibilityPreferences::default()
}

fn chinese_direct_labels() -> SwitchStateLabels {
    SwitchStateLabels {
        on: STATE_ZH_ON.into(),
        off: STATE_ZH_OFF.into(),
    }
}

fn english_direct_labels() -> SwitchStateLabels {
    SwitchStateLabels {
        on: STATE_EN_ON.into(),
        off: STATE_EN_OFF.into(),
    }
}

fn switch(label: &str, checked: bool, direction: Direction) -> Switch {
    Switch {
        control_id: ControlId::new("quiet"),
        action_id: ActionId::new("quiet.toggle"),
        label: label.into(),
        checked,
        availability: Availability::Enabled,
        status: BusinessStatus::Idle,
        helper_text: None,
        direction,
    }
}

fn contexts() -> (LocaleContext, LocaleContext) {
    let english = LocaleContext::create(
        &["en"],
        "US",
        "America/New_York",
        "h12",
        LOCALE_DATA_VERSION,
        TZDB_VERSION,
    )
    .expect("English context loads from the installed pinned data");
    let chinese = LocaleContext::create(
        &["zh-Hans-CN"],
        "CN",
        "Asia/Shanghai",
        "h23",
        LOCALE_DATA_VERSION,
        TZDB_VERSION,
    )
    .expect("Simplified Chinese context loads from the installed pinned data");
    (english, chinese)
}

struct StagedDataRoot {
    link: Option<PathBuf>,
    directory: Option<PathBuf>,
}

impl Drop for StagedDataRoot {
    fn drop(&mut self) {
        if let Some(link) = &self.link {
            let _ = fs::remove_file(link);
        }
        if let Some(directory) = &self.directory {
            let _ = fs::remove_dir(directory);
        }
    }
}

fn ensure_installed_data_root() -> StagedDataRoot {
    let fixed = PathBuf::from("/usr/share/luwe-sdk/data");
    if fixed.exists() {
        return StagedDataRoot {
            link: None,
            directory: None,
        };
    }
    let generated = fs::canonicalize(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data"))
        .expect("generated data directory exists");
    assert!(
        generated.join("cldr/48.2.3/blob").is_file(),
        "generated pinned data is missing under {}; run packaging/generate-data.sh first",
        generated.display()
    );
    let parent = fixed.parent().expect("fixed data root has a parent");
    let directory = if parent.exists() {
        None
    } else {
        fs::create_dir_all(parent).unwrap_or_else(|error| {
            panic!(
                "installed data root {} is missing and cannot be created: {error}",
                fixed.display()
            )
        });
        Some(parent.to_path_buf())
    };
    std::os::unix::fs::symlink(&generated, &fixed)
        .unwrap_or_else(|error| panic!("stage generated data at {}: {error}", fixed.display()));
    StagedDataRoot {
        link: Some(fixed),
        directory,
    }
}

fn load_bundle(catalogs: &[(&str, &str)]) -> CatalogBundle {
    let by_language: BTreeMap<String, String> = catalogs
        .iter()
        .map(|(language, content)| ((*language).to_string(), (*content).to_string()))
        .collect();
    let loaded = CatalogBundle::load("en", &by_language, LOCALE_DATA_VERSION)
        .expect("application-owned catalogs load against the pinned data");
    assert!(
        loaded.diagnostics.is_empty(),
        "test catalogs should load without diagnostics: {:?}",
        loaded.diagnostics
    );
    loaded.bundle.expect("loaded catalog bundle is present")
}

fn translate(bundle: &CatalogBundle, context: &LocaleContext, message_id: &str) -> Translation {
    bundle
        .translate(context, message_id, &[])
        .unwrap_or_else(|error| panic!("translate {message_id}: {error:?}"))
}

fn host_labels(bundle: &CatalogBundle, context: &LocaleContext) -> SwitchStateLabels {
    let on = translate(bundle, context, MESSAGE_ON);
    let off = translate(bundle, context, MESSAGE_OFF);
    let requested = context
        .resolved_languages()
        .first()
        .expect("context has a requested language");
    if on.resolved_language == *requested && off.resolved_language == *requested {
        SwitchStateLabels {
            on: on.text,
            off: off.text,
        }
    } else if requested == "zh-Hans-CN" {
        chinese_direct_labels()
    } else {
        english_direct_labels()
    }
}

fn display_ready() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    if std::env::var_os("LUWE_SDK_REQUIRE_DISPLAY").is_some() {
        panic!("GTK 4 display is required for the switch state labels catalog test");
    }
    eprintln!(
        "skipping switch state labels catalog test: no display (set LUWE_SDK_REQUIRE_DISPLAY=1 to require one)"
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

fn assert_bound_view_labels(view: &View, expected: &str, checked: bool, context: &str) {
    let window = gtk4::Window::new();
    present_view(&window, view, "luwe-switch-catalog-locale-child");
    assert_state_label(view, expected, context);
    assert_accessible_state(view, checked, context);
    window.destroy();
    drain_main_context();
}

fn run_interleaved_scenario(
    chinese_labels: &SwitchStateLabels,
    english_labels: &SwitchStateLabels,
    context: &str,
) {
    let mut chinese = Control::bind_switch(
        switch("Quiet mode", false, Direction::Rtl),
        tokens(),
        accessibility(),
        0,
        Some(chinese_labels.clone()),
    )
    .expect("chinese view binds from catalogs");
    let mut english = Control::bind_switch(
        switch("静音模式", false, Direction::Ltr),
        tokens(),
        accessibility(),
        10,
        Some(english_labels.clone()),
    )
    .expect("english view binds from catalogs");
    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    container.append(chinese.widget());
    container.append(english.widget());
    let window = gtk4::Window::new();
    window.set_title(Some("luwe-switch-catalog-labels"));
    window.set_default_size(280, 160);
    window.set_child(Some(&container));
    window.present();
    assert!(
        pump_until(Instant::now() + Duration::from_secs(3), || window
            .is_mapped()),
        "{context}: interleaved switch host maps"
    );
    drain_main_context();

    assert_state_label(
        &chinese,
        STATE_ZH_OFF,
        &format!("{context} initial chinese off"),
    );
    assert_state_label(
        &english,
        STATE_EN_OFF,
        &format!("{context} initial english off"),
    );
    assert_accessible_state(&chinese, false, &format!("{context} initial chinese off"));
    assert_accessible_state(&english, false, &format!("{context} initial english off"));

    chinese
        .update_switch(
            switch("Quiet mode", true, Direction::Rtl),
            tokens(),
            accessibility(),
            1,
            Some(chinese_labels.clone()),
        )
        .expect("chinese on update applies");
    assert_state_label(&chinese, STATE_ZH_ON, &format!("{context} chinese on"));
    assert_state_label(
        &english,
        STATE_EN_OFF,
        &format!("{context} english unchanged"),
    );
    assert_accessible_state(&chinese, true, &format!("{context} chinese on"));
    assert_accessible_state(&english, false, &format!("{context} english unchanged"));

    english
        .update_switch(
            switch("静音模式", true, Direction::Ltr),
            tokens(),
            accessibility(),
            11,
            Some(english_labels.clone()),
        )
        .expect("english on update applies");
    assert_state_label(
        &chinese,
        STATE_ZH_ON,
        &format!("{context} chinese unchanged"),
    );
    assert_state_label(&english, STATE_EN_ON, &format!("{context} english on"));
    assert_accessible_state(&chinese, true, &format!("{context} chinese unchanged"));
    assert_accessible_state(&english, true, &format!("{context} english on"));

    chinese
        .update_switch(
            switch("Quiet mode", false, Direction::Rtl),
            tokens(),
            accessibility(),
            2,
            Some(chinese_labels.clone()),
        )
        .expect("chinese off update applies");
    assert_state_label(&chinese, STATE_ZH_OFF, &format!("{context} chinese off"));
    assert_state_label(
        &english,
        STATE_EN_ON,
        &format!("{context} english still on"),
    );
    assert_accessible_state(&chinese, false, &format!("{context} chinese off"));
    assert_accessible_state(&english, true, &format!("{context} english still on"));

    english
        .update_switch(
            switch("静音模式", false, Direction::Ltr),
            tokens(),
            accessibility(),
            12,
            Some(english_labels.clone()),
        )
        .expect("english off update applies");
    assert_state_label(
        &chinese,
        STATE_ZH_OFF,
        &format!("{context} chinese still off"),
    );
    assert_state_label(&english, STATE_EN_OFF, &format!("{context} english off"));
    assert_accessible_state(&chinese, false, &format!("{context} chinese still off"));
    assert_accessible_state(&english, false, &format!("{context} english off"));

    window.destroy();
    drain_main_context();
}

fn missing_chinese_message_requires_complete_host_pair() {
    let (_english_context, chinese_context) = contexts();
    let bundle = load_bundle(&[("en", EN_CATALOG), ("zh-Hans-CN", ZH_MISSING_OFF_CATALOG)]);
    let on = translate(&bundle, &chinese_context, MESSAGE_ON);
    assert_eq!(on.text, STATE_ZH_ON);
    assert_eq!(on.requested_language, "zh-Hans-CN");
    assert_eq!(on.resolved_language, "zh-Hans-CN");

    let off = translate(&bundle, &chinese_context, MESSAGE_OFF);
    assert_eq!(off.text, STATE_EN_OFF);
    assert_eq!(off.requested_language, "zh-Hans-CN");
    assert_eq!(
        off.resolved_language, "en",
        "missing Chinese message must fall back to the English source, not a Chinese catalog row"
    );
    assert_ne!(off.text, STATE_ZH_OFF);

    let labels = host_labels(&bundle, &chinese_context);
    assert_eq!(
        labels,
        chinese_direct_labels(),
        "host must replace an incomplete translation with the complete Chinese pair"
    );

    let mut view = Control::bind_switch(
        switch("Quiet mode", false, Direction::Ltr),
        tokens(),
        accessibility(),
        0,
        Some(labels.clone()),
    )
    .expect("switch binds with complete host Chinese pair");
    let window = gtk4::Window::new();
    present_view(&window, &view, "luwe-switch-catalog-missing");
    assert_state_label(
        &view,
        STATE_ZH_OFF,
        "missing Chinese translation off keeps 关",
    );
    assert_accessible_state(&view, false, "missing Chinese translation off");

    view.update_switch(
        switch("Quiet mode", true, Direction::Ltr),
        tokens(),
        accessibility(),
        1,
        Some(labels),
    )
    .expect("switch updates with complete host Chinese pair");
    assert_state_label(
        &view,
        STATE_ZH_ON,
        "missing Chinese translation on keeps 开",
    );
    assert_accessible_state(&view, true, "missing Chinese translation on");
    window.destroy();
    drain_main_context();
}

fn run_plain_fallback_scenario(context: &str) {
    for checked in [false, true] {
        let expected_default = if checked { STATE_EN_ON } else { STATE_EN_OFF };
        let expected_chinese = if checked { STATE_ZH_ON } else { STATE_ZH_OFF };

        let legacy = Control::bind(
            ControlModel::Switch(switch("Quiet mode", checked, Direction::Ltr)),
            tokens(),
            accessibility(),
            0,
        )
        .expect("legacy switch binds");
        assert_bound_view_labels(
            &legacy,
            expected_default,
            checked,
            &format!("{context} legacy checked={checked}"),
        );

        let unlabelled = Control::bind_switch(
            switch("Quiet mode", checked, Direction::Ltr),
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
            &format!("{context} none checked={checked}"),
        );

        let chinese = Control::bind_switch(
            switch("Quiet mode", checked, Direction::Ltr),
            tokens(),
            accessibility(),
            0,
            Some(chinese_direct_labels()),
        )
        .expect("chinese switch binds");
        assert_bound_view_labels(
            &chinese,
            expected_chinese,
            checked,
            &format!("{context} chinese checked={checked}"),
        );

        let english = Control::bind_switch(
            switch("Quiet mode", checked, Direction::Ltr),
            tokens(),
            accessibility(),
            0,
            Some(english_direct_labels()),
        )
        .expect("english switch binds");
        assert_bound_view_labels(
            &english,
            expected_default,
            checked,
            &format!("{context} english checked={checked}"),
        );
    }
}

#[test]
fn renders_switch_labels_from_app_catalogs() {
    if !display_ready() {
        return;
    }
    let _data_root = ensure_installed_data_root();
    let (english_context, chinese_context) = contexts();
    let bundle = load_bundle(&[("en", EN_CATALOG), ("zh-Hans-CN", ZH_CATALOG)]);

    let zh_on = translate(&bundle, &chinese_context, MESSAGE_ON);
    let zh_off = translate(&bundle, &chinese_context, MESSAGE_OFF);
    let en_on = translate(&bundle, &english_context, MESSAGE_ON);
    let en_off = translate(&bundle, &english_context, MESSAGE_OFF);
    assert_eq!(zh_on.text, STATE_ZH_ON);
    assert_eq!(zh_on.requested_language, "zh-Hans-CN");
    assert_eq!(zh_on.resolved_language, "zh-Hans-CN");
    assert_eq!(zh_off.text, STATE_ZH_OFF);
    assert_eq!(zh_off.requested_language, "zh-Hans-CN");
    assert_eq!(zh_off.resolved_language, "zh-Hans-CN");
    assert_eq!(en_on.text, STATE_EN_ON);
    assert_eq!(en_on.requested_language, "en");
    assert_eq!(en_on.resolved_language, "en");
    assert_eq!(en_off.text, STATE_EN_OFF);
    assert_eq!(en_off.requested_language, "en");
    assert_eq!(en_off.resolved_language, "en");

    let chinese_labels = SwitchStateLabels {
        on: zh_on.text.clone(),
        off: zh_off.text.clone(),
    };
    let english_labels = SwitchStateLabels {
        on: en_on.text.clone(),
        off: en_off.text.clone(),
    };
    assert_eq!(host_labels(&bundle, &chinese_context), chinese_labels);
    assert_eq!(host_labels(&bundle, &english_context), english_labels);

    run_interleaved_scenario(&chinese_labels, &english_labels, "catalog-resolved labels");
    missing_chinese_message_requires_complete_host_pair();
    catalog_labels_ignore_process_locale();
}

fn catalog_labels_ignore_process_locale() {
    let locale_env = process_locale_env();
    let executable = std::env::current_exe().expect("test executable path");
    for locale in ["en_US.UTF-8", "zh_CN.UTF-8"] {
        let mut command = std::process::Command::new(&executable);
        command
            .args([
                "--ignored",
                "--exact",
                "process_locale_child_renders_catalog_labels",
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
fn process_locale_child_renders_catalog_labels() {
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

    let _data_root = ensure_installed_data_root();
    let (english_context, chinese_context) = contexts();
    let bundle = load_bundle(&[("en", EN_CATALOG), ("zh-Hans-CN", ZH_CATALOG)]);
    let chinese_labels = host_labels(&bundle, &chinese_context);
    let english_labels = host_labels(&bundle, &english_context);
    assert_eq!(chinese_labels, chinese_direct_labels());
    assert_eq!(english_labels, english_direct_labels());

    run_interleaved_scenario(&chinese_labels, &english_labels, &effective);
    run_plain_fallback_scenario(&effective);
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
