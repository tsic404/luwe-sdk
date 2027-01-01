use std::time::Duration;

use luwe_sdk::{
    ActionId, ActionSpec, Application, ApplicationConfig,
    ApplicationContext, Availability, BusinessStatus, Button, ConfirmationDialog, ContainerModel,
    ControlId, ControlModel, Direction, ExitStatus, Field, LayoutSpec, MessageBar,
    MessageSeverity, NodeId, PresentationScope, ResourceDescriptor, ResourceId, SelectionList,
    SelectionOption, Switch, UserEvent, UserEventKind, ViewHandle, ViewModel, ViewNode, WindowSpec,
};

struct Host {
    button: Button,
    switch: Switch,
    selection: SelectionList,
    field: Field,
    message: MessageBar,
    dialog: ConfirmationDialog,
    dialog_trigger: Button,
    dialog_open: bool,
    revision: i64,
}

impl Host {
    fn new() -> Self {
        Self {
            button: Button {
                control_id: ControlId::new("primary"),
                action_id: ActionId::new("primary.apply"),
                label: "Apply".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Host owns the confirmed value.".into()),
                direction: Direction::Ltr,
            },
            switch: Switch {
                control_id: ControlId::new("quiet"),
                action_id: ActionId::new("quiet.toggle"),
                label: "Quiet mode".into(),
                checked: false,
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: None,
                direction: Direction::Ltr,
            },
            selection: SelectionList {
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
            },
            field: Field {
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
            },
            message: MessageBar {
                control_id: ControlId::new("feedback"),
                status_title: "Ready".into(),
                body: "Host state is presented here.".into(),
                severity: MessageSeverity::Info,
                action: None,
                direction: Direction::Ltr,
            },
            dialog: ConfirmationDialog {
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
            },
            dialog_trigger: Button {
                control_id: ControlId::new("confirm-open"),
                action_id: ActionId::new("confirm.open"),
                label: "Review the candidate".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Opens the confirmation dialog.".into()),
                direction: Direction::Ltr,
            },
            dialog_open: false,
            revision: 0,
        }
    }

    fn next_revision(&mut self) -> i64 {
        self.revision += 1;
        self.revision
    }

    fn model(&self) -> ViewModel {
        let root = NodeId::new("root");
        let trigger_id = if self.dialog_open {
            self.dialog.control_id.clone()
        } else {
            self.dialog_trigger.control_id.clone()
        };
        let children = vec![
            NodeId::new(self.button.control_id.as_str()),
            NodeId::new(self.switch.control_id.as_str()),
            NodeId::new(self.selection.control_id.as_str()),
            NodeId::new(self.field.control_id.as_str()),
            NodeId::new(self.message.control_id.as_str()),
            NodeId::new(trigger_id.as_str()),
        ];
        let mut nodes = vec![ViewNode::Container(ContainerModel {
            id: root.clone(),
            layout: LayoutSpec::default(),
            children,
        })];
        nodes.push(ViewNode::Control(ControlModel::Button(self.button.clone())));
        nodes.push(ViewNode::Control(ControlModel::Switch(self.switch.clone())));
        nodes.push(ViewNode::Control(ControlModel::SelectionList(
            self.selection.clone(),
        )));
        nodes.push(ViewNode::Control(ControlModel::Field(self.field.clone())));
        nodes.push(ViewNode::Control(ControlModel::MessageBar(
            self.message.clone(),
        )));
        if self.dialog_open {
            nodes.push(ViewNode::Control(ControlModel::ConfirmationDialog(
                self.dialog.clone(),
            )));
        } else {
            nodes.push(ViewNode::Control(ControlModel::Button(
                self.dialog_trigger.clone(),
            )));
        }
        ViewModel { root, nodes }
    }

    fn sync(&mut self, view: &ViewHandle) -> Result<(), luwe_sdk::UiError> {
        let revision = self.next_revision();
        view.update(self.model(), revision)
    }

    fn apply(
        &mut self,
        view: &ViewHandle,
        update: impl FnOnce(&mut Self),
    ) -> Result<(), luwe_sdk::UiError> {
        update(self);
        self.sync(view)
    }
}

fn handle_event(
    host: &mut Host,
    view: &ViewHandle,
    event: UserEvent,
) -> Result<(), luwe_sdk::UiError> {
    match event.kind {
        UserEventKind::Activated if event.action_id.as_str() == "primary.apply" => host.apply(
            view,
            |host| {
                host.button.status = BusinessStatus::Confirmed;
                host.message.status_title = "Submitted".into();
                host.message.body =
                    format!("Host accepted activation at revision {}.", event.revision);
                host.message.severity = MessageSeverity::Success;
            },
        ),
        UserEventKind::SwitchRequested { desired } if event.action_id.as_str() == "quiet.toggle" => {
            host.apply(view, |host| {
                host.switch.checked = desired;
                host.switch.status = BusinessStatus::Confirmed;
                host.message.status_title = "Switch request".into();
                host.message.body = format!("Host request at revision {}.", event.revision);
            })
        }
        UserEventKind::SelectionRequested { value }
            if event.action_id.as_str() == "scale.select" =>
        {
            host.apply(view, |host| {
                host.selection.selected = Some(value.clone());
                host.message.status_title = "Candidate selected".into();
                host.message.body = format!("Host candidate {value}; not confirmed.");
                host.message.severity = MessageSeverity::Warning;
            })
        }
        UserEventKind::FieldEditRequested { value } => host.apply(view, |host| {
            host.field.value = Some(value);
            host.message.status_title = "Field submitted".into();
            host.message.body = format!("Host field edit at revision {}.", event.revision);
        }),
        UserEventKind::Activated if event.action_id.as_str() == "confirm.open" => {
            host.apply(view, |host| {
                host.dialog_open = true;
                host.dialog.confirm_enabled = true;
            })
        }
        UserEventKind::Activated if event.action_id.as_str() == "confirm.keep" => {
            host.apply(view, |host| {
                host.dialog_open = false;
                host.message.status_title = "Keep requested".into();
                host.message.body = format!("Dialog action at revision {}.", event.revision);
                host.message.severity = MessageSeverity::Success;
            })
        }
        UserEventKind::Activated if event.action_id.as_str() == "confirm.restore" => {
            host.apply(view, |host| {
                host.dialog_open = false;
                host.message.status_title = "Restore requested".into();
                host.message.body = format!("Dialog action at revision {}.", event.revision);
            })
        }
        _ => Ok(()),
    }
}

fn run_window(context: &ApplicationContext) -> Result<ExitStatus, luwe_sdk::UiError> {
    let surface = context.create_surface(luwe_sdk::SurfaceSpec::new("main"))?;
    let window = context.open_window(WindowSpec::new(
        "LUWE SDK controls consumer",
        surface.id(),
    ))?;
    let mut host = Host::new();
    let revision = host.next_revision();
    let view = window.set_root(host.model(), revision)?;
    println!(
        "graphical-consumer: bound={} revision={}",
        host.model().nodes.len(),
        revision
    );
    loop {
        context.pump_events();
        while let Ok(Some(event)) = view.events().try_next() {
            handle_event(&mut host, &view, event)?;
        }
        if let Err(error) = context.snapshot(&window) {
            if error.code() == "WindowClosed" {
                break;
            }
            return Err(error);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    window.close()?;
    surface.close()?;
    Ok(ExitStatus::Success)
}

fn self_check(context: &ApplicationContext) -> Result<ExitStatus, luwe_sdk::UiError> {
    let surface = context.create_surface(luwe_sdk::SurfaceSpec::new("check"))?;
    let window = context.open_window(WindowSpec::new("SDK checks", surface.id()))?;
    let mut host = Host::new();
    let revision = host.next_revision();
    let view = window.set_root(host.model(), revision)?;
    let model = host.model();
    let error = view
        .update(model, revision)
        .expect_err("equal revision must be rejected");
    assert_eq!(error.code(), "InvalidArgument");
    let snapshot = context.presentation(PresentationScope::Surface(surface.id()))?;
    assert_eq!(snapshot.revision, 0);
    let resource = context.register_resource(ResourceDescriptor::new(
        ResourceId::new("check.marker"),
        "text/plain",
        vec![1],
    ))?;
    let resolved = context.resolve_resource(&resource)?;
    assert_eq!(resolved.data, vec![1]);
    host.apply(&view, |host| {
        host.button.status = BusinessStatus::Confirmed;
    })?;
    let snapshot = context.snapshot(&window)?;
    assert_eq!(snapshot.view.as_ref().map(|view| view.revision), Some(2));
    let state = context.accessible_state(&view);
    assert!(!state.is_empty());
    println!(
        "graphical-consumer: bound={} revision={}",
        host.model().nodes.len(),
        revision
    );
    window.close()?;
    surface.close()?;
    println!("graphical-consumer self-check ok");
    Ok(ExitStatus::Success)
}

fn main() {
    let config = ApplicationConfig::new("dev.luwe.sdk.consumer");
    let check = std::env::args().any(|argument| argument == "--self-check");
    let result = Application::run(config, |context| {
        if check {
            self_check(context)
        } else {
            run_window(context)
        }
    });
    if let Err(error) = result {
        eprintln!("graphical-consumer: {error}");
        std::process::exit(1);
    }
}
