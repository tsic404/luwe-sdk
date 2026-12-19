//! Host-owned fixtures used by the controls showcase and its composition tests.
//!
//! The fixtures compose the public SDK controls with GTK 4 layouts. They own
//! host state, actions, focus return and readback; the SDK never mutates any
//! of it.

// The same fixtures back the showcase binary, the rendered capture matrix and
// the integration tests, so accessors used only by checks are not dead code.
#![allow(dead_code)]

pub mod controls;
pub mod files;
pub mod settings;
pub mod shell;

use std::sync::Once;
use std::time::{Duration, Instant};

use gtk4::accessible::Property;
use gtk4::prelude::*;
use gtk4::{
    glib, Box as GtkBox, CssProvider, Label, Orientation, Overlay, PolicyType, ScrolledWindow,
    TextDirection,
};
use luwe_sdk_controls::{
    AccessibilityPreferences, Control, ControlModel, Direction, DisplayTokens,
    ExtendedControlModel, ExtendedView, Theme, View,
};

pub const WIDE_SIZE: (i32, i32) = (720, 420);
pub const NARROW_SIZE: (i32, i32) = (360, 640);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioKind {
    Controls,
    Shell,
    Settings,
    Files,
    FilesDrawer,
    FilesDialog,
}

impl ScenarioKind {
    pub const ALL: [ScenarioKind; 6] = [
        ScenarioKind::Controls,
        ScenarioKind::Shell,
        ScenarioKind::Settings,
        ScenarioKind::Files,
        ScenarioKind::FilesDrawer,
        ScenarioKind::FilesDialog,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ScenarioKind::Controls => "controls",
            ScenarioKind::Shell => "shell",
            ScenarioKind::Settings => "settings",
            ScenarioKind::Files => "files",
            ScenarioKind::FilesDrawer => "files-drawer",
            ScenarioKind::FilesDialog => "files-dialog",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.name() == value || format!("{value}-drawer") == kind.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewport {
    Wide,
    Narrow,
}

impl Viewport {
    pub fn size(self) -> (i32, i32) {
        match self {
            Viewport::Wide => WIDE_SIZE,
            Viewport::Narrow => NARROW_SIZE,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Viewport::Wide => "720x420",
            Viewport::Narrow => "360x640",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "wide" | "720x420" => Some(Viewport::Wide),
            "narrow" | "360x640" => Some(Viewport::Narrow),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShowcaseOptions {
    pub theme: Theme,
    pub direction: Direction,
    pub text_scale: u32,
    pub viewport: Viewport,
    pub reduced_motion: bool,
    pub long_text: bool,
}

impl Default for ShowcaseOptions {
    fn default() -> Self {
        Self {
            theme: Theme::Light,
            direction: Direction::Ltr,
            text_scale: 100,
            viewport: Viewport::Wide,
            reduced_motion: false,
            long_text: false,
        }
    }
}

impl ShowcaseOptions {
    pub fn tokens(&self) -> DisplayTokens {
        DisplayTokens { theme: self.theme }
    }

    pub fn accessibility(&self) -> AccessibilityPreferences {
        AccessibilityPreferences {
            reduced_motion: self.reduced_motion,
        }
    }

    pub fn theme_name(&self) -> &'static str {
        match self.theme {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::HighContrast => "high-contrast",
        }
    }

    pub fn direction_name(&self) -> &'static str {
        match self.direction {
            Direction::Ltr => "ltr",
            Direction::Rtl => "rtl",
        }
    }

    pub fn caption(&self) -> String {
        let mut parts = vec![
            format!("theme {}", self.theme_name()),
            self.direction_name().to_string(),
            format!("text {}%", self.text_scale),
            format!("viewport {}", self.viewport.label()),
        ];
        if self.reduced_motion {
            parts.push("reduced motion".to_string());
        }
        if self.long_text {
            parts.push("long text".to_string());
        }
        parts.join(" · ")
    }

    pub fn artifact_name(&self, scenario: ScenarioKind) -> String {
        let mut parts = vec![
            scenario.name().to_string(),
            self.theme_name().to_string(),
            self.direction_name().to_string(),
            format!("text{}-{}", self.text_scale, self.viewport.label()),
        ];
        if self.reduced_motion {
            parts.push("reduced-motion".to_string());
        }
        if self.long_text {
            parts.push("long-text".to_string());
        }
        format!("{}.png", parts.join("-"))
    }
}

pub fn direction_to_text(direction: Direction) -> TextDirection {
    match direction {
        Direction::Ltr => TextDirection::Ltr,
        Direction::Rtl => TextDirection::Rtl,
    }
}

pub fn theme_class(theme: Theme) -> &'static str {
    match theme {
        Theme::Light => "showcase-light",
        Theme::Dark => "showcase-dark",
        Theme::HighContrast => "showcase-high-contrast",
    }
}

const HOST_CSS: &str = r#"
.showcase-page {
  min-width: 0;
}
.showcase-content {
  padding: 16px;
}
.showcase-light {
  background-color: #F3F5FB;
  color: #1B1B1F;
}
.showcase-dark {
  background-color: #1C1D20;
  color: #F5F5F5;
}
.showcase-high-contrast {
  background-color: @theme_bg_color;
  color: @theme_fg_color;
}
.showcase-header {
  font-weight: bold;
  font-size: 1.25em;
}
.showcase-section-title {
  font-weight: bold;
}
.showcase-caption {
  font-size: 0.85em;
}
.showcase-light .showcase-caption {
  color: #5D6470;
}
.showcase-dark .showcase-caption {
  color: #C4C7CC;
}
.showcase-high-contrast .showcase-caption {
  color: @theme_fg_color;
}
.showcase-card {
  border-radius: 12px;
  padding: 12px;
}
.showcase-light .showcase-card {
  background-color: #FFFFFF;
  border: 1px solid #D7DCE8;
}
.showcase-dark .showcase-card {
  background-color: #2B2D31;
  border: 1px solid #4A4D54;
}
.showcase-high-contrast .showcase-card {
  background-color: @theme_bg_color;
  border: 2px solid @theme_fg_color;
}
.showcase-drawer {
  border-radius: 12px;
  padding: 12px;
}
.showcase-popup-content {
  border-radius: 12px;
  padding: 12px;
}
.showcase-popup-content.showcase-light {
  background-color: #FFFFFF;
  color: #1B1B1F;
  border: 1px solid #D7DCE8;
}
.showcase-popup-content.showcase-dark {
  background-color: #2B2D31;
  color: #F5F5F5;
  border: 1px solid #4A4D54;
}
.showcase-popup-content.showcase-high-contrast {
  background-color: @theme_bg_color;
  color: @theme_fg_color;
  border: 2px solid @theme_fg_color;
  border-radius: 4px;
}
popover.showcase-popup > contents {
  background-color: transparent;
  border: none;
  box-shadow: none;
  padding: 0;
}
.showcase-light .showcase-drawer {
  background-color: #F8F9FC;
  border: 1px solid #D7DCE8;
}
.showcase-dark .showcase-drawer {
  background-color: #202124;
  border: 1px solid #4A4D54;
}
.showcase-high-contrast .showcase-drawer {
  background-color: @theme_bg_color;
  border: 2px solid @theme_fg_color;
}
.showcase-toast {
  border-radius: 8px;
  padding: 10px;
}
.showcase-light .showcase-toast {
  background-color: #FFFFFF;
  border: 1px solid #D7DCE8;
}
.showcase-dark .showcase-toast {
  background-color: #2B2D31;
  border: 1px solid #4A4D54;
}
.showcase-high-contrast .showcase-toast {
  background-color: @theme_bg_color;
  border: 2px solid @theme_fg_color;
}
.showcase-progress {
  min-height: 8px;
}
.showcase-light progressbar progress {
  background-color: #0067C0;
}
.showcase-dark progressbar progress {
  background-color: #8AB4F8;
}
.showcase-light progressbar trough {
  background-color: #D7DCE8;
}
.showcase-dark progressbar trough {
  background-color: #4A4D54;
}
.showcase-high-contrast progressbar progress {
  background-color: @theme_fg_color;
}
.showcase-high-contrast progressbar trough {
  background-color: @theme_bg_color;
  border: 2px solid @theme_fg_color;
}
"#;

static HOST_CSS_INSTALLED: Once = Once::new();

pub fn install_host_css() {
    HOST_CSS_INSTALLED.call_once(|| {
        let Some(display) = gtk4::gdk::Display::default() else {
            return;
        };
        let provider = CssProvider::new();
        provider.load_from_data(HOST_CSS);
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    });
}

pub fn apply_text_scale(scale: u32) {
    if let Some(settings) = gtk4::Settings::default() {
        let percent = scale.max(50) as i32;
        settings.set_gtk_xft_dpi(96 * 1024 * percent / 100);
    }
}

pub fn host_text_label(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_wrap(true);
    label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    label.set_natural_wrap_mode(gtk4::NaturalWrapMode::None);
    label.set_xalign(0.0);
    label
}

pub fn section_title(text: &str) -> Label {
    let label = host_text_label(text);
    label.add_css_class("showcase-section-title");
    label
}

pub fn caption_label(text: &str) -> Label {
    let label = host_text_label(text);
    label.add_css_class("showcase-caption");
    label
}

pub fn focusable_heading(text: &str, name: &str) -> GtkBox {
    let heading = GtkBox::new(Orientation::Horizontal, 0);
    heading.set_focusable(true);
    heading.set_widget_name(name);
    heading.set_accessible_role(gtk4::AccessibleRole::Heading);
    heading.update_property(&[Property::Label(text)]);
    heading.append(&host_text_label(text));
    heading
}

pub fn card(spacing: i32) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, spacing);
    card.add_css_class("showcase-card");
    card
}

pub fn style_popup(popover: &gtk4::Popover, content: &GtkBox, options: &ShowcaseOptions) {
    popover.add_css_class("showcase-popup");
    popover.add_css_class(theme_class(options.theme));
    content.add_css_class("showcase-popup-content");
    content.add_css_class(theme_class(options.theme));
}

pub fn pump_main_context() {
    let context = glib::MainContext::default();
    for _ in 0..8 {
        if !context.iteration(false) {
            break;
        }
    }
}

pub fn pump_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        pump_main_context();
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub struct ScenarioPage {
    pub stage: GtkBox,
    pub overlay: Overlay,
    pub scroll: ScrolledWindow,
    pub content: GtkBox,
    pub heading: GtkBox,
}

impl ScenarioPage {
    pub fn new(options: &ShowcaseOptions, title: &str) -> Self {
        install_host_css();
        let stage = GtkBox::new(Orientation::Vertical, 0);
        stage.add_css_class("showcase-page");
        stage.add_css_class(theme_class(options.theme));
        stage.set_direction(direction_to_text(options.direction));
        stage.set_hexpand(true);
        stage.set_vexpand(true);

        let scroll = ScrolledWindow::new();
        scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
        scroll.set_hexpand(true);
        scroll.set_vexpand(true);

        let content = GtkBox::new(Orientation::Vertical, 12);
        content.add_css_class("showcase-content");
        let heading = focusable_heading(title, "showcase:page-heading");
        let label = heading
            .first_child()
            .and_then(|child| child.downcast::<Label>().ok())
            .expect("page heading has a label");
        label.add_css_class("showcase-header");
        content.append(&heading);
        content.append(&caption_label(&options.caption()));
        scroll.set_child(Some(&content));
        let overlay = Overlay::new();
        overlay.set_child(Some(&scroll));
        stage.append(&overlay);

        Self {
            stage,
            overlay,
            scroll,
            content,
            heading,
        }
    }
}

pub trait ShowcaseFixture {
    fn stage(&self) -> &GtkBox;

    fn handle_pending_events(&mut self);
}

pub fn legacy_view(model: ControlModel, options: &ShowcaseOptions, revision: i64) -> View {
    Control::bind(model, options.tokens(), options.accessibility(), revision)
        .expect("fixture control binds")
}

pub fn extended_view(
    model: ExtendedControlModel,
    options: &ShowcaseOptions,
    revision: i64,
) -> ExtendedView {
    Control::bind_extended(model, options.tokens(), options.accessibility(), revision)
        .expect("fixture extended control binds")
}
