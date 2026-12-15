use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{glib, Orientation};
use luwe_sdk_controls::{
    AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus, Button,
    ConfirmationDialog, Control, ControlId, ControlModel, Direction, DisplayTokens, Field,
    MessageBar, MessageSeverity, NavigationGroup, NavigationItem, SelectionList, SelectionOption,
    Switch, Theme, UserEvent, View,
};

struct Host {
    revision: i64,
    button: Button,
    switch: Switch,
    selection: SelectionList,
    field: Field,
    message: MessageBar,
    dialog: ConfirmationDialog,
    dialog_open: bool,
    dialog_trigger: Button,
    button_view: View,
    switch_view: View,
    selection_view: View,
    field_view: View,
    message_view: View,
    dialog_view: View,
}

impl Host {
    fn new() -> Self {
        let tokens = DisplayTokens {
            theme: Theme::Light,
        };
        let accessibility = AccessibilityPreferences {
            reduced_motion: false,
        };
        let button = Button {
            control_id: ControlId::new("primary"),
            action_id: ActionId::new("primary.apply"),
            label: "Apply".into(),
            availability: Availability::Enabled,
            status: BusinessStatus::Idle,
            helper_text: Some("Host owns the confirmed value.".into()),
            direction: Direction::Ltr,
        };
        let switch = Switch {
            control_id: ControlId::new("quiet"),
            action_id: ActionId::new("quiet.toggle"),
            label: "Quiet mode".into(),
            checked: false,
            availability: Availability::Enabled,
            status: BusinessStatus::Idle,
            helper_text: None,
            direction: Direction::Ltr,
        };
        let selection = SelectionList {
            control_id: ControlId::new("scale"),
            name: "Candidate scale".into(),
            action_id: ActionId::new("scale.select"),
            options: vec![
                SelectionOption {
                    value: "100".into(),
                    label: "100%".into(),
                    disabled_reason: None,
                },
                SelectionOption {
                    value: "125".into(),
                    label: "125%".into(),
                    disabled_reason: None,
                },
            ],
            selected: Some("100".into()),
            availability: Availability::Enabled,
            helper_text: None,
            direction: Direction::Ltr,
        };
        let field = Field {
            control_id: ControlId::new("output"),
            action_id: ActionId::new("output.edit"),
            name: "Output".into(),
            unit: None,
            scope: Some("This seat".into()),
            value: Some("DP-2".into()),
            availability: Availability::ReadOnly {
                reason: "Host has no write access for this seat".into(),
            },
            helper_text: None,
            direction: Direction::Ltr,
        };
        let message = MessageBar {
            control_id: ControlId::new("feedback"),
            status_title: "Ready".into(),
            body: "Host state is presented here.".into(),
            severity: MessageSeverity::Info,
            action: None,
            direction: Direction::Ltr,
        };
        let dialog = ConfirmationDialog {
            control_id: ControlId::new("confirm"),
            title: "Keep the candidate?".into(),
            body: "The host confirms the result after readback.".into(),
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
            direction: Direction::Ltr,
        };
        let dialog_trigger = Button {
            control_id: ControlId::new("confirm-open"),
            action_id: ActionId::new("confirm.open"),
            label: "Review the candidate".into(),
            availability: Availability::Enabled,
            status: BusinessStatus::Idle,
            helper_text: Some("Opens the confirmation dialog.".into()),
            direction: Direction::Ltr,
        };
        let button_view = bind(&button, &tokens, &accessibility, 0);
        let switch_view = bind(&switch, &tokens, &accessibility, 0);
        let selection_view = bind(&selection, &tokens, &accessibility, 0);
        let field_view = bind(&field, &tokens, &accessibility, 0);
        let message_view = bind(&message, &tokens, &accessibility, 0);
        let dialog_view = bind(&dialog_trigger, &tokens, &accessibility, 0);
        Self {
            revision: 0,
            button,
            switch,
            selection,
            field,
            message,
            dialog,
            dialog_open: false,
            dialog_trigger,
            button_view,
            switch_view,
            selection_view,
            field_view,
            message_view,
            dialog_view,
        }
    }

    fn next_revision(&mut self) -> i64 {
        self.revision += 1;
        self.revision
    }

    fn apply(&mut self, update: impl FnOnce(&mut Self)) {
        update(self);
        self.sync();
    }

    fn sync(&mut self) {
        let tokens = DisplayTokens {
            theme: Theme::Light,
        };
        let accessibility = AccessibilityPreferences {
            reduced_motion: false,
        };
        let revision = self.next_revision();
        let _ = self.button_view.update(
            ControlModel::Button(self.button.clone()),
            tokens.clone(),
            accessibility.clone(),
            revision,
        );
        let _ = self.switch_view.update(
            ControlModel::Switch(self.switch.clone()),
            tokens.clone(),
            accessibility.clone(),
            revision,
        );
        let _ = self.selection_view.update(
            ControlModel::SelectionList(self.selection.clone()),
            tokens.clone(),
            accessibility.clone(),
            revision,
        );
        let _ = self.field_view.update(
            ControlModel::Field(self.field.clone()),
            tokens.clone(),
            accessibility.clone(),
            revision,
        );
        let _ = self.message_view.update(
            ControlModel::MessageBar(self.message.clone()),
            tokens.clone(),
            accessibility.clone(),
            revision,
        );
        let dialog_model = if self.dialog_open {
            ControlModel::ConfirmationDialog(self.dialog.clone())
        } else {
            ControlModel::Button(self.dialog_trigger.clone())
        };
        let _ = self
            .dialog_view
            .update(dialog_model, tokens, accessibility, revision);
    }

    fn handle_button(&mut self, event: UserEvent) {
        if event.action_id.as_str() != "primary.apply" {
            return;
        }
        self.apply(|host| {
            host.button.status = BusinessStatus::Confirmed;
            host.message.status_title = "Submitted".into();
            host.message.body = format!(
                "Host accepted activation at revision {}.",
                event.model_revision
            );
            host.message.severity = MessageSeverity::Success;
        });
    }

    fn handle_switch(&mut self, event: UserEvent) {
        if event.action_id.as_str() != "quiet.toggle" {
            return;
        }
        if let luwe_sdk_controls::UserEventKind::SwitchRequested { desired } = event.kind {
            self.apply(|host| {
                host.switch.checked = desired;
                host.switch.status = BusinessStatus::Confirmed;
                host.message.status_title = "Switch request".into();
                host.message.body = format!("Host request at revision {}.", event.model_revision);
            });
        }
    }

    fn handle_selection(&mut self, event: UserEvent) {
        if event.action_id.as_str() != "scale.select" {
            return;
        }
        if let luwe_sdk_controls::UserEventKind::SelectionRequested { value } = event.kind {
            self.apply(|host| {
                host.selection.selected = Some(value.clone());
                host.message.status_title = "Candidate selected".into();
                host.message.body = format!("Host candidate {value}; not confirmed.");
                host.message.severity = MessageSeverity::Warning;
            });
        }
    }

    fn handle_field(&mut self, event: UserEvent) {
        if let luwe_sdk_controls::UserEventKind::FieldEditRequested { value } = event.kind {
            self.apply(|host| {
                host.field.value = Some(value);
                host.message.status_title = "Field submitted".into();
                host.message.body =
                    format!("Host field edit at revision {}.", event.model_revision);
            });
        }
    }

    fn handle_dialog(&mut self, event: UserEvent) {
        if event.action_id.as_str() == "confirm.open" {
            self.apply(|host| {
                host.dialog_open = true;
                host.dialog.confirm_enabled = true;
            });
            return;
        }
        let confirmed = event.action_id.as_str() == "confirm.keep";
        self.apply(|host| {
            host.dialog_open = false;
            host.message.status_title = if confirmed {
                "Keep requested"
            } else {
                "Restore requested"
            }
            .into();
            host.message.body = format!("Dialog action at revision {}.", event.model_revision);
        });
    }
}

fn bind(
    model: &impl ToModel,
    tokens: &DisplayTokens,
    accessibility: &AccessibilityPreferences,
    revision: i64,
) -> View {
    Control::bind(
        model.to_model(),
        tokens.clone(),
        accessibility.clone(),
        revision,
    )
    .expect("bind control")
}

trait ToModel {
    fn to_model(&self) -> ControlModel;
}

impl ToModel for Button {
    fn to_model(&self) -> ControlModel {
        ControlModel::Button(self.clone())
    }
}
impl ToModel for Switch {
    fn to_model(&self) -> ControlModel {
        ControlModel::Switch(self.clone())
    }
}
impl ToModel for SelectionList {
    fn to_model(&self) -> ControlModel {
        ControlModel::SelectionList(self.clone())
    }
}
impl ToModel for Field {
    fn to_model(&self) -> ControlModel {
        ControlModel::Field(self.clone())
    }
}
impl ToModel for MessageBar {
    fn to_model(&self) -> ControlModel {
        ControlModel::MessageBar(self.clone())
    }
}
impl ToModel for ConfirmationDialog {
    fn to_model(&self) -> ControlModel {
        ControlModel::ConfirmationDialog(self.clone())
    }
}

fn self_check() {
    let tokens = DisplayTokens::default();
    let accessibility = AccessibilityPreferences::default();
    let navigation = NavigationGroup {
        control_id: ControlId::new("categories"),
        name: "Categories".into(),
        items: vec![NavigationItem {
            target_id: ActionId::new("category.display"),
            label: "Display".into(),
            availability: Availability::Enabled,
        }],
        current: Some(ActionId::new("category.display")),
        direction: Direction::Ltr,
    };
    let navigation_view = Control::bind(
        ControlModel::NavigationGroup(navigation),
        tokens.clone(),
        accessibility.clone(),
        0,
    )
    .expect("navigation binds");
    let mut host = Host::new();
    let events = host.button_view.user_events();
    host.apply(|host| {
        host.button.status = BusinessStatus::Submitting;
    });
    println!(
        "graphical-consumer: bound={} revision={}",
        navigation_view.model_revision(),
        host.button_view.model_revision()
    );
    let model = ControlModel::Button(host.button.clone());
    let revision = host.revision;
    let error = host
        .button_view
        .update(model, tokens, accessibility, revision)
        .expect_err("equal revision must be rejected");
    assert_eq!(error.code, luwe_sdk_controls::ErrorCode::InvalidArgument);
    host.apply(|host| {
        host.button.status = BusinessStatus::Confirmed;
    });
    let _ = events.try_recv();
    println!("graphical-consumer self-check ok");
}

fn run_window() {
    let window = gtk4::Window::new();
    window.set_title(Some("LUWE SDK controls consumer"));
    window.set_default_size(360, 640);
    let container = gtk4::Box::new(Orientation::Vertical, 12);
    window.set_child(Some(&container));

    let host = Rc::new(RefCell::new(Host::new()));
    {
        let host = host.borrow();
        container.append(host.button_view.widget());
        container.append(host.switch_view.widget());
        container.append(host.selection_view.widget());
        container.append(host.field_view.widget());
        container.append(host.message_view.widget());
        container.append(host.dialog_view.widget());
    }

    let button_events = host.borrow().button_view.user_events();
    let switch_events = host.borrow().switch_view.user_events();
    let selection_events = host.borrow().selection_view.user_events();
    let field_events = host.borrow().field_view.user_events();
    let dialog_events = host.borrow().dialog_view.user_events();

    let host_tick = Rc::clone(&host);
    glib::timeout_add_local(Duration::from_millis(50), move || {
        for (stream, handler) in [
            (button_events.clone(), 0),
            (switch_events.clone(), 1),
            (selection_events.clone(), 2),
            (field_events.clone(), 3),
            (dialog_events.clone(), 4),
        ] {
            loop {
                match stream.try_recv() {
                    Ok(event) => {
                        let mut host = host_tick.borrow_mut();
                        match handler {
                            0 => host.handle_button(event),
                            1 => host.handle_switch(event),
                            2 => host.handle_selection(event),
                            3 => host.handle_field(event),
                            _ => host.handle_dialog(event),
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
        }
        glib::ControlFlow::Continue
    });

    let main_loop = glib::MainLoop::new(None, false);
    let quit_loop = main_loop.clone();
    window.connect_close_request(move |_| {
        quit_loop.quit();
        glib::Propagation::Proceed
    });
    window.present();
    main_loop.run();
}

fn main() {
    if gtk4::init().is_err() {
        eprintln!("GTK 4 display is required");
        std::process::exit(2);
    }
    if std::env::args().any(|argument| argument == "--self-check") {
        self_check();
    } else {
        run_window();
    }
}
