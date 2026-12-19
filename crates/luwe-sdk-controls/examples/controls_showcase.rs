#[path = "controls_showcase/fixtures/mod.rs"]
mod fixtures;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{glib, WidgetPaintable, Window};
use luwe_sdk_controls::{Direction, Theme};

use fixtures::controls::ControlsFixture;
use fixtures::files::FilesFixture;
use fixtures::settings::SettingsFixture;
use fixtures::shell::ShellFixture;
use fixtures::{
    apply_text_scale, pump_main_context, pump_until, ScenarioKind, ShowcaseFixture,
    ShowcaseOptions, Viewport,
};

const CAPTURE_MATRIX: &[(ScenarioKind, Theme, Direction, u32, Viewport, bool, bool)] = &[
    (
        ScenarioKind::Controls,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Controls,
        Theme::Dark,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Controls,
        Theme::HighContrast,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Controls,
        Theme::Light,
        Direction::Rtl,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Controls,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        true,
    ),
    (
        ScenarioKind::Controls,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        true,
        false,
    ),
    (
        ScenarioKind::Controls,
        Theme::Light,
        Direction::Ltr,
        200,
        Viewport::Narrow,
        false,
        false,
    ),
    (
        ScenarioKind::Shell,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Shell,
        Theme::Dark,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Shell,
        Theme::HighContrast,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Shell,
        Theme::Light,
        Direction::Rtl,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Shell,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        true,
    ),
    (
        ScenarioKind::Shell,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        true,
        false,
    ),
    (
        ScenarioKind::Shell,
        Theme::Light,
        Direction::Ltr,
        200,
        Viewport::Narrow,
        false,
        false,
    ),
    (
        ScenarioKind::Settings,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Settings,
        Theme::Dark,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Settings,
        Theme::HighContrast,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Settings,
        Theme::Light,
        Direction::Rtl,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Settings,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        true,
    ),
    (
        ScenarioKind::Settings,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        true,
        false,
    ),
    (
        ScenarioKind::Settings,
        Theme::Light,
        Direction::Ltr,
        200,
        Viewport::Narrow,
        false,
        false,
    ),
    (
        ScenarioKind::Files,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Files,
        Theme::Dark,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Files,
        Theme::HighContrast,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Files,
        Theme::Light,
        Direction::Rtl,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::Files,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        true,
    ),
    (
        ScenarioKind::Files,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        true,
        false,
    ),
    (
        ScenarioKind::Files,
        Theme::Light,
        Direction::Ltr,
        200,
        Viewport::Narrow,
        false,
        false,
    ),
    (
        ScenarioKind::FilesDrawer,
        Theme::Light,
        Direction::Ltr,
        200,
        Viewport::Narrow,
        false,
        false,
    ),
    (
        ScenarioKind::FilesDrawer,
        Theme::Dark,
        Direction::Ltr,
        200,
        Viewport::Narrow,
        false,
        false,
    ),
    (
        ScenarioKind::FilesDrawer,
        Theme::HighContrast,
        Direction::Ltr,
        200,
        Viewport::Narrow,
        false,
        true,
    ),
    (
        ScenarioKind::FilesDrawer,
        Theme::Light,
        Direction::Rtl,
        200,
        Viewport::Narrow,
        true,
        true,
    ),
    (
        ScenarioKind::FilesDialog,
        Theme::Light,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        false,
    ),
    (
        ScenarioKind::FilesDialog,
        Theme::Dark,
        Direction::Rtl,
        200,
        Viewport::Narrow,
        false,
        true,
    ),
    (
        ScenarioKind::FilesDialog,
        Theme::HighContrast,
        Direction::Ltr,
        100,
        Viewport::Wide,
        false,
        true,
    ),
];

enum Fixture {
    Controls(Box<ControlsFixture>),
    Shell(Box<ShellFixture>),
    Settings(Box<SettingsFixture>),
    Files(Box<FilesFixture>),
}

impl Fixture {
    fn new(kind: ScenarioKind, options: &ShowcaseOptions) -> Self {
        match kind {
            ScenarioKind::Controls => Fixture::Controls(Box::new(ControlsFixture::new(options))),
            ScenarioKind::Shell => {
                let mut fixture = ShellFixture::new(options);
                fixture.populate_default_snapshot();
                Fixture::Shell(Box::new(fixture))
            }
            ScenarioKind::Settings => Fixture::Settings(Box::new(SettingsFixture::new(options))),
            ScenarioKind::Files | ScenarioKind::FilesDrawer | ScenarioKind::FilesDialog => {
                Fixture::Files(Box::new(FilesFixture::new(options)))
            }
        }
    }

    fn stage(&self) -> &gtk4::Box {
        match self {
            Fixture::Controls(fixture) => fixture.stage(),
            Fixture::Shell(fixture) => fixture.stage(),
            Fixture::Settings(fixture) => fixture.stage(),
            Fixture::Files(fixture) => fixture.stage(),
        }
    }

    fn handle_pending_events(&mut self) {
        match self {
            Fixture::Controls(fixture) => fixture.handle_pending_events(),
            Fixture::Shell(fixture) => fixture.handle_pending_events(),
            Fixture::Settings(fixture) => fixture.handle_pending_events(),
            Fixture::Files(fixture) => fixture.handle_pending_events(),
        }
    }
}

fn parse_theme(value: &str) -> Option<Theme> {
    match value {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        "high-contrast" | "high_contrast" | "contrast" => Some(Theme::HighContrast),
        _ => None,
    }
}

fn parse_direction(value: &str) -> Option<Direction> {
    match value {
        "ltr" => Some(Direction::Ltr),
        "rtl" => Some(Direction::Rtl),
        _ => None,
    }
}

fn parse_scale(value: &str) -> Option<u32> {
    match value.trim_end_matches('%').parse::<u32>() {
        Ok(scale) if (50..=400).contains(&scale) => Some(scale),
        _ => None,
    }
}

struct Arguments {
    capture: Option<PathBuf>,
    list: bool,
    scenario: ScenarioKind,
    options: ShowcaseOptions,
}

fn parse_arguments() -> Result<Arguments, String> {
    let mut arguments = Arguments {
        capture: None,
        list: false,
        scenario: ScenarioKind::Controls,
        options: ShowcaseOptions::default(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--list" => arguments.list = true,
            "--reduced-motion" => arguments.options.reduced_motion = true,
            "--long-text" => arguments.options.long_text = true,
            "--capture" => {
                let directory = args
                    .next()
                    .ok_or_else(|| "--capture requires a directory".to_string())?;
                arguments.capture = Some(PathBuf::from(directory));
            }
            "--scenario" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--scenario requires a name".to_string())?;
                arguments.scenario = ScenarioKind::parse(&value)
                    .ok_or_else(|| format!("unknown scenario {value}"))?;
            }
            "--theme" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--theme requires a value".to_string())?;
                arguments.options.theme =
                    parse_theme(&value).ok_or_else(|| format!("unknown theme {value}"))?;
            }
            "--direction" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--direction requires a value".to_string())?;
                arguments.options.direction =
                    parse_direction(&value).ok_or_else(|| format!("unknown direction {value}"))?;
            }
            "--text-scale" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--text-scale requires a value".to_string())?;
                arguments.options.text_scale =
                    parse_scale(&value).ok_or_else(|| format!("unknown text scale {value}"))?;
            }
            "--viewport" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--viewport requires a value".to_string())?;
                arguments.options.viewport =
                    Viewport::parse(&value).ok_or_else(|| format!("unknown viewport {value}"))?;
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(arguments)
}

fn print_help() {
    println!(
        "LUWE SDK controls showcase\n\
         \n\
         Usage: controls_showcase [OPTIONS]\n\
         \n\
         Options:\n\
           --scenario <controls|shell|settings|files|files-drawer|files-dialog>\n\
           --theme <light|dark|high-contrast>\n\
           --direction <ltr|rtl>\n\
           --text-scale <50..400>\n\
           --viewport <wide|narrow>\n\
           --reduced-motion\n\
           --long-text\n\
           --capture <directory>   render the full scenario matrix to PNG files\n\
           --list                  print the scenarios and capture matrix\n\
           --help\n\
         \n\
         Without --capture the selected scenario opens in a window. --capture\n\
         always renders the matrix (scenario as a filter when passed)."
    );
}

fn capture_one(
    kind: ScenarioKind,
    options: &ShowcaseOptions,
    directory: &Path,
) -> Result<PathBuf, String> {
    apply_text_scale(options.text_scale);
    let (width, height) = options.viewport.size();
    let window = Window::new();
    window.set_title(Some(&format!("LUWE SDK showcase · {}", kind.name())));
    window.set_default_size(width, height);
    let mut fixture = Fixture::new(kind, options);
    window.set_child(Some(fixture.stage()));
    window.present();
    if !pump_until(Duration::from_secs(3), || window.is_mapped()) {
        return Err(format!("{} window did not map", kind.name()));
    }
    pump_until(Duration::from_millis(250), || false);
    fixture.handle_pending_events();
    pump_until(Duration::from_millis(120), || false);

    let render_root: gtk4::Widget = match (kind, &mut fixture) {
        (ScenarioKind::FilesDrawer, Fixture::Files(files)) => {
            files.open_drawer();
            files.handle_pending_events();
            pump_until(Duration::from_millis(200), || {
                files.drawer.container.is_mapped() && files.drawer.container.has_focus()
                    || files.drawer.container.width() > 0
            });
            pump_until(Duration::from_millis(200), || false);
            files.handle_pending_events();
            pump_until(Duration::from_millis(120), || false);
            files.page.stage.clone().upcast()
        }
        (ScenarioKind::FilesDialog, Fixture::Files(files)) => {
            files.open_conflict_dialog();
            files.handle_pending_events();
            let mut dialog = None;
            pump_until(Duration::from_secs(3), || {
                dialog = files.conflict.window.clone();
                dialog
                    .as_ref()
                    .map(|window| window.is_mapped())
                    .unwrap_or(false)
            });
            pump_until(Duration::from_millis(250), || false);
            files.handle_pending_events();
            pump_until(Duration::from_millis(120), || false);
            let content = files
                .conflict
                .content
                .clone()
                .ok_or_else(|| "dialog content missing".to_string())?;
            content.upcast()
        }
        _ => {
            fixture.handle_pending_events();
            fixture.stage().clone().upcast()
        }
    };

    let path = directory.join(options.artifact_name(kind));
    render_png(&render_root, &path)?;
    window.destroy();
    pump_main_context();
    Ok(path)
}

fn render_png(root: &gtk4::Widget, path: &Path) -> Result<(), String> {
    let width = root.width();
    let height = root.height();
    if width <= 0 || height <= 0 {
        return Err(format!(
            "widget has no allocated size: {width}x{height} for {}",
            path.display()
        ));
    }
    let paintable = WidgetPaintable::new(Some(root));
    let snapshot = gtk4::Snapshot::new();
    gdk::prelude::PaintableExt::snapshot(
        &paintable,
        &snapshot,
        f64::from(width),
        f64::from(height),
    );
    let node = snapshot
        .to_node()
        .ok_or_else(|| "snapshot produced no render node".to_string())?;
    let renderer = root
        .native()
        .and_then(|native| native.renderer())
        .ok_or_else(|| "widget has no renderer".to_string())?;
    let viewport = gtk4::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = renderer.render_texture(&node, Some(&viewport));
    if texture.width() != width || texture.height() != height {
        return Err(format!(
            "rendered {}x{} but expected {width}x{height} for {}",
            texture.width(),
            texture.height(),
            path.display()
        ));
    }
    texture
        .save_to_png(path)
        .map_err(|error| format!("failed to save {}: {error}", path.display()))
}

fn run_capture(
    directory: &Path,
    filter: Option<ScenarioKind>,
    base: &ShowcaseOptions,
) -> Result<(), String> {
    std::fs::create_dir_all(directory)
        .map_err(|error| format!("failed to create {}: {error}", directory.display()))?;
    let mut captured = 0usize;
    for &(scenario, theme, direction, text_scale, viewport, reduced_motion, long_text) in
        CAPTURE_MATRIX
    {
        if filter.is_some_and(|wanted| wanted != scenario) {
            continue;
        }
        let options = ShowcaseOptions {
            theme,
            direction,
            text_scale,
            viewport,
            reduced_motion: reduced_motion || base.reduced_motion,
            long_text: long_text || base.long_text,
        };
        let path = capture_one(scenario, &options, directory)?;
        println!("captured {}", path.display());
        captured += 1;
    }
    println!("captured {captured} screenshots in {}", directory.display());
    Ok(())
}

fn run_interactive(scenario: ScenarioKind, options: &ShowcaseOptions) -> Result<(), String> {
    apply_text_scale(options.text_scale);
    let (width, height) = options.viewport.size();
    let window = Window::new();
    window.set_title(Some(&format!("LUWE SDK showcase · {}", scenario.name())));
    window.set_default_size(width, height);
    let fixture = Rc::new(RefCell::new(Fixture::new(scenario, options)));
    window.set_child(Some(fixture.borrow().stage()));
    window.present();
    if matches!(scenario, ScenarioKind::FilesDrawer) {
        if let Fixture::Files(files) = &mut *fixture.borrow_mut() {
            files.open_drawer();
        }
    }

    let main_loop = glib::MainLoop::new(None, false);
    let quit = main_loop.clone();
    window.connect_close_request(move |_| {
        quit.quit();
        glib::Propagation::Proceed
    });
    let tick_fixture = Rc::clone(&fixture);
    glib::timeout_add_local(Duration::from_millis(50), move || {
        tick_fixture.borrow_mut().handle_pending_events();
        glib::ControlFlow::Continue
    });
    main_loop.run();
    Ok(())
}

fn print_list() {
    println!("scenarios:");
    for scenario in ScenarioKind::ALL {
        println!("  {}", scenario.name());
    }
    println!("capture matrix ({} screenshots):", CAPTURE_MATRIX.len());
    for &(scenario, theme, direction, text_scale, viewport, reduced_motion, long_text) in
        CAPTURE_MATRIX
    {
        let options = ShowcaseOptions {
            theme,
            direction,
            text_scale,
            viewport,
            reduced_motion,
            long_text,
        };
        println!("  {}", options.artifact_name(scenario));
    }
}

fn main() {
    let arguments = match parse_arguments() {
        Ok(arguments) => arguments,
        Err(message) => {
            eprintln!("controls_showcase: {message}");
            std::process::exit(2);
        }
    };
    if arguments.list {
        print_list();
        return;
    }
    if gtk4::init().is_err() {
        eprintln!("controls_showcase: GTK 4 display is required (use xvfb-run on a headless host)");
        std::process::exit(2);
    }
    let result = match &arguments.capture {
        Some(directory) => {
            let filter = std::env::args()
                .collect::<Vec<_>>()
                .iter()
                .any(|argument| argument == "--scenario")
                .then_some(arguments.scenario);
            run_capture(directory, filter, &arguments.options)
        }
        None => run_interactive(arguments.scenario, &arguments.options),
    };
    if let Err(message) = result {
        eprintln!("controls_showcase: {message}");
        std::process::exit(1);
    }
}
