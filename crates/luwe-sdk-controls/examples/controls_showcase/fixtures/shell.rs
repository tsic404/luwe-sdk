use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Label, Orientation, ProgressBar, Revealer, Spinner};
use luwe_sdk_controls::{
    ActionId, ActionSpec, Availability, BusinessStatus, Button, ControlId, ControlModel,
    EventStream, MessageBar, MessageSeverity, Switch, View,
};

use super::{
    caption_label, card, host_text_label, legacy_view, section_title, ScenarioPage,
    ShowcaseFixture, ShowcaseOptions,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressItem {
    pub name: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressSnapshot {
    pub stage: String,
    pub detail: String,
    pub percent: Option<i32>,
    pub items: Vec<ProgressItem>,
    pub cancel_reason: Option<String>,
}

pub struct ProgressComposition {
    pub container: GtkBox,
    pub stage_view: View,
    pub cancel_view: View,
    pub cancel_events: EventStream,
    pub percent_label: Label,
    pub progress: ProgressBar,
    pub spinner: Spinner,
    pub items_box: GtkBox,
    pub announcement_count: u32,
    pub cancel_request_count: u32,
    pub last_severity: Option<MessageSeverity>,
    revision: i64,
    last_announcement: Option<String>,
    last_cancel_reason: Option<Option<String>>,
}

impl ProgressComposition {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let container = card(8);
        container.append(&section_title("Task progress · N7"));
        let heading_row = GtkBox::new(Orientation::Horizontal, 8);
        heading_row.set_direction(super::direction_to_text(options.direction));
        let spinner = Spinner::new();
        spinner.set_visible(!options.reduced_motion);
        spinner.set_spinning(!options.reduced_motion);
        spinner.set_widget_name("showcase:shell:spinner");
        heading_row.append(&spinner);
        heading_row.append(&caption_label(if options.reduced_motion {
            "Reduced motion: the stage text carries progress without animation."
        } else {
            "Spinner is decorative; stage text carries progress."
        }));
        container.append(&heading_row);

        let stage_view = legacy_view(
            ControlModel::MessageBar(MessageBar {
                control_id: ControlId::new("task-stage"),
                status_title: "Preparing workspace".into(),
                body: "Waiting for the host snapshot.".into(),
                severity: MessageSeverity::Info,
                action: None,
                direction: options.direction,
            }),
            options,
            1,
        );
        container.append(stage_view.widget());

        let progress_row = GtkBox::new(Orientation::Horizontal, 8);
        progress_row.set_direction(super::direction_to_text(options.direction));
        let progress = ProgressBar::new();
        progress.set_show_text(false);
        progress.set_hexpand(true);
        progress.add_css_class("showcase-progress");
        progress.set_widget_name("showcase:shell:progress");
        progress.set_visible(false);
        let percent_label = host_text_label("");
        percent_label.set_widget_name("showcase:shell:percent");
        percent_label.set_visible(false);
        progress_row.append(&progress);
        progress_row.append(&percent_label);
        container.append(&progress_row);

        let items_box = GtkBox::new(Orientation::Vertical, 4);
        items_box.set_widget_name("showcase:shell:items");
        container.append(&items_box);

        let cancel_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("task-cancel"),
                action_id: ActionId::new("task.cancel"),
                label: "Cancel task".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some(
                    "Cancellation is an intention; the host confirms the stop.".into(),
                ),
                direction: options.direction,
            }),
            options,
            1,
        );
        let cancel_events = cancel_view.user_events();
        container.append(cancel_view.widget());

        Self {
            container,
            stage_view,
            cancel_view,
            cancel_events,
            percent_label,
            progress,
            spinner,
            items_box,
            announcement_count: 0,
            cancel_request_count: 0,
            last_severity: None,
            revision: 1,
            last_announcement: None,
            last_cancel_reason: None,
        }
    }

    fn next_revision(&mut self) -> i64 {
        self.revision += 1;
        self.revision
    }

    pub fn update(&mut self, snapshot: &ProgressSnapshot, options: &ShowcaseOptions) {
        let announcement = format!(
            "{}|{}|{}",
            snapshot.stage,
            snapshot.detail,
            snapshot
                .items
                .iter()
                .map(|item| format!("{}:{}", item.name, item.state))
                .collect::<Vec<_>>()
                .join(",")
        );
        if self.last_announcement.as_deref() != Some(&announcement) {
            self.last_announcement = Some(announcement);
            self.announcement_count += 1;
            let severity = if snapshot
                .items
                .iter()
                .any(|item| item.state.to_lowercase().contains("fail"))
            {
                MessageSeverity::Error
            } else {
                MessageSeverity::Info
            };
            self.last_severity = Some(severity);
            let revision = self.next_revision();
            let _ = self.stage_view.update(
                ControlModel::MessageBar(MessageBar {
                    control_id: ControlId::new("task-stage"),
                    status_title: snapshot.stage.clone(),
                    body: snapshot.detail.clone(),
                    severity,
                    action: None,
                    direction: options.direction,
                }),
                options.tokens(),
                options.accessibility(),
                revision,
            );
        }

        match snapshot.percent {
            Some(percent) if (0..=100).contains(&percent) => {
                self.progress.set_visible(true);
                self.percent_label.set_visible(true);
                self.progress.set_fraction(f64::from(percent) / 100.0);
                self.percent_label.set_text(&format!("{percent}%"));
            }
            _ => {
                self.progress.set_visible(false);
                self.percent_label.set_visible(false);
                self.percent_label.set_text("");
            }
        }

        while let Some(child) = self.items_box.first_child() {
            self.items_box.remove(&child);
        }
        for item in &snapshot.items {
            let row = host_text_label(&format!("{}: {}", item.name, item.state));
            row.set_widget_name("showcase:shell:item");
            self.items_box.append(&row);
        }

        if self.last_cancel_reason.as_ref() != Some(&snapshot.cancel_reason) {
            self.last_cancel_reason = Some(snapshot.cancel_reason.clone());
            let availability = match &snapshot.cancel_reason {
                Some(reason) => Availability::Disabled {
                    reason: reason.clone(),
                },
                None => Availability::Enabled,
            };
            let revision = self.next_revision();
            let _ = self.cancel_view.update(
                ControlModel::Button(Button {
                    control_id: ControlId::new("task-cancel"),
                    action_id: ActionId::new("task.cancel"),
                    label: "Cancel task".into(),
                    availability,
                    status: BusinessStatus::Idle,
                    helper_text: Some(
                        "Cancellation is an intention; the host confirms the stop.".into(),
                    ),
                    direction: options.direction,
                }),
                options.tokens(),
                options.accessibility(),
                revision,
            );
        }
    }

    pub fn drain_cancel_events(&mut self) {
        while self.cancel_events.try_recv().is_ok() {
            self.cancel_request_count += 1;
        }
    }
}

pub struct StatusComposition {
    pub container: GtkBox,
    pub view: View,
    pub events: EventStream,
    pub announcement_count: u32,
    pub revision: i64,
    last_key: Option<String>,
}

impl StatusComposition {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let container = card(8);
        container.append(&section_title("Inline status · N8"));
        let view = legacy_view(
            ControlModel::MessageBar(MessageBar {
                control_id: ControlId::new("shell-status"),
                status_title: "● Ready".into(),
                body: "Host state is current.".into(),
                severity: MessageSeverity::Success,
                action: None,
                direction: options.direction,
            }),
            options,
            1,
        );
        let events = view.user_events();
        container.append(view.widget());
        Self {
            container,
            view,
            events,
            announcement_count: 1,
            revision: 1,
            last_key: Some("Ready|Host state is current.|Success".into()),
        }
    }

    pub fn update(
        &mut self,
        marker: &str,
        title: &str,
        body: &str,
        severity: MessageSeverity,
        options: &ShowcaseOptions,
    ) {
        let key = format!("{marker}|{title}|{body}|{severity:?}");
        if self.last_key.as_deref() == Some(&key) {
            return;
        }
        self.last_key = Some(key);
        self.announcement_count += 1;
        self.revision += 1;
        let _ = self.view.update(
            ControlModel::MessageBar(MessageBar {
                control_id: ControlId::new("shell-status"),
                status_title: format!("{marker} {title}"),
                body: body.into(),
                severity,
                action: None,
                direction: options.direction,
            }),
            options.tokens(),
            options.accessibility(),
            self.revision,
        );
    }
}

pub struct ToastComposition {
    pub container: GtkBox,
    pub revealer: Revealer,
    pub label: Label,
    pub dismiss_view: View,
    pub dismiss_events: EventStream,
    pub dismiss_count: u32,
}

impl ToastComposition {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let container = GtkBox::new(Orientation::Vertical, 6);
        let revealer = Revealer::new();
        revealer.set_reveal_child(false);
        revealer.set_transition_type(gtk4::RevealerTransitionType::Crossfade);
        revealer.set_transition_duration(if options.reduced_motion { 0 } else { 150 });
        let toast = GtkBox::new(Orientation::Vertical, 6);
        toast.add_css_class("showcase-toast");
        toast.set_widget_name("showcase:shell:toast");
        let label = host_text_label("2 items copied to Archive.");
        label.set_widget_name("showcase:shell:toast-text");
        toast.append(&label);
        let dismiss_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("toast-dismiss"),
                action_id: ActionId::new("toast.dismiss"),
                label: "Dismiss".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Dismissing the toast keeps the notification card.".into()),
                direction: options.direction,
            }),
            options,
            1,
        );
        let dismiss_events = dismiss_view.user_events();
        toast.append(dismiss_view.widget());
        revealer.set_child(Some(&toast));
        container.append(&revealer);
        Self {
            container,
            revealer,
            label,
            dismiss_view,
            dismiss_events,
            dismiss_count: 0,
        }
    }

    pub fn show(&mut self, text: &str) {
        self.label.set_text(text);
        self.revealer.set_reveal_child(true);
    }

    pub fn hide(&mut self) {
        self.revealer.set_reveal_child(false);
    }

    pub fn visible(&self) -> bool {
        self.revealer.reveals_child()
    }

    pub fn drain_events(&mut self) {
        while self.dismiss_events.try_recv().is_ok() {
            self.dismiss_count += 1;
            self.hide();
        }
    }
}

pub struct NotificationCardComposition {
    pub container: GtkBox,
    pub view: View,
    pub events: EventStream,
    pub read: bool,
    pub pending: bool,
    pub request_count: u32,
    pub revision: i64,
}

impl NotificationCardComposition {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let container = card(8);
        container.append(&section_title("Notification card · N9"));
        let view = legacy_view(
            ControlModel::MessageBar(MessageBar {
                control_id: ControlId::new("notification-card"),
                status_title: "Backup finished".into(),
                body: "Monthly workspace backup completed with host verification.".into(),
                severity: MessageSeverity::Info,
                action: Some(ActionSpec {
                    id: ActionId::new("notify.mark-read"),
                    label: "Mark read".into(),
                    primary: false,
                    availability: Availability::Enabled,
                }),
                direction: options.direction,
            }),
            options,
            1,
        );
        let events = view.user_events();
        container.append(view.widget());
        Self {
            container,
            view,
            events,
            read: false,
            pending: false,
            request_count: 0,
            revision: 1,
        }
    }

    pub fn render(&mut self, options: &ShowcaseOptions) {
        self.revision += 1;
        let action = if self.read {
            None
        } else if self.pending {
            Some(ActionSpec {
                id: ActionId::new("notify.mark-read"),
                label: "Mark read".into(),
                primary: false,
                availability: Availability::Disabled {
                    reason: "Marking as read; waiting for host readback.".into(),
                },
            })
        } else {
            Some(ActionSpec {
                id: ActionId::new("notify.mark-read"),
                label: "Mark read".into(),
                primary: false,
                availability: Availability::Enabled,
            })
        };
        let body = if self.read {
            "Read state confirmed by the host."
        } else if self.pending {
            "Read request sent; waiting for host readback."
        } else {
            "Monthly workspace backup completed with host verification."
        };
        let _ = self.view.update(
            ControlModel::MessageBar(MessageBar {
                control_id: ControlId::new("notification-card"),
                status_title: "Backup finished".into(),
                body: body.into(),
                severity: MessageSeverity::Info,
                action,
                direction: options.direction,
            }),
            options.tokens(),
            options.accessibility(),
            self.revision,
        );
    }

    pub fn drain_events(&mut self, options: &ShowcaseOptions) {
        let mut changed = false;
        loop {
            match self.events.try_recv() {
                Ok(event) if event.action_id == ActionId::new("notify.mark-read") => {
                    if self.pending || self.read {
                        continue;
                    }
                    self.pending = true;
                    self.request_count += 1;
                    changed = true;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        if changed {
            self.render(options);
        }
    }

    pub fn host_confirm_read(&mut self, options: &ShowcaseOptions) {
        self.pending = false;
        self.read = true;
        self.render(options);
    }
}

pub struct ShellFixture {
    pub page: ScenarioPage,
    pub progress: ProgressComposition,
    pub status: StatusComposition,
    pub toast: ToastComposition,
    pub notification: NotificationCardComposition,
    pub quiet: Switch,
    pub quiet_view: View,
    pub quiet_events: EventStream,
    pub quiet_toggle_count: u32,
    pub options: ShowcaseOptions,
}

impl ShellFixture {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let page = ScenarioPage::new(options, "Shell · quick settings and notifications");
        let progress = ProgressComposition::new(options);
        let status = StatusComposition::new(options);
        let toast = ToastComposition::new(options);
        let notification = NotificationCardComposition::new(options);

        let quiet = Switch {
            control_id: ControlId::new("quiet"),
            action_id: ActionId::new("quiet.toggle"),
            label: "Quiet mode".into(),
            checked: false,
            availability: Availability::Enabled,
            status: BusinessStatus::Confirmed,
            helper_text: Some("Host reads back the effective value after the request.".into()),
            direction: options.direction,
        };
        let quiet_view = legacy_view(ControlModel::Switch(quiet.clone()), options, 1);
        let quiet_events = quiet_view.user_events();
        let quiet_card = card(6);
        quiet_card.append(&section_title("Quick setting · B3"));
        quiet_card.append(quiet_view.widget());
        quiet_card.append(&caption_label(
            "The switch only requests a change; the host confirms the effective value.",
        ));

        page.content.append(&progress.container);
        page.content.append(&status.container);
        page.content.append(&notification.container);
        page.content.append(&toast.container);
        page.content.append(&quiet_card);

        Self {
            page,
            progress,
            status,
            toast,
            notification,
            quiet,
            quiet_view,
            quiet_events,
            quiet_toggle_count: 0,
            options: options.clone(),
        }
    }

    pub fn populate_default_snapshot(&mut self) {
        self.progress.update(
            &ProgressSnapshot {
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
            },
            &self.options,
        );
        self.status.update(
            "●",
            "Ready",
            "Session state is current and readable.",
            MessageSeverity::Success,
            &self.options,
        );
        self.toast.show("2 items copied to Archive.");
        self.quiet_view
            .update(
                ControlModel::Switch(self.quiet.clone()),
                self.options.tokens(),
                self.options.accessibility(),
                2,
            )
            .expect("quick setting updates");
    }
}

impl ShowcaseFixture for ShellFixture {
    fn stage(&self) -> &GtkBox {
        &self.page.stage
    }

    fn handle_pending_events(&mut self) {
        self.progress.drain_cancel_events();
        self.toast.drain_events();
        self.notification.drain_events(&self.options);
        while let Ok(event) = self.quiet_events.try_recv() {
            if let luwe_sdk_controls::UserEventKind::SwitchRequested { desired } = event.kind {
                self.quiet_toggle_count += 1;
                self.quiet.checked = desired;
                let revision = self.quiet_view.model_revision() + 1;
                let _ = self.quiet_view.update(
                    ControlModel::Switch(self.quiet.clone()),
                    self.options.tokens(),
                    self.options.accessibility(),
                    revision,
                );
            }
        }
    }
}
