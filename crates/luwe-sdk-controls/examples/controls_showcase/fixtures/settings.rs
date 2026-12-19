use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Label, Orientation};
use luwe_sdk_controls::{
    ActionId, ActionSpec, Availability, BusinessStatus, Button, CheckboxModel, ControlId,
    ControlModel, EventStream, ExtendedControlModel, ExtendedEventStream, ExtendedUserEventKind,
    FieldStatus, MessageBar, MessageSeverity, NavigationGroup, NavigationItem, SliderModel, View,
};

use super::{
    caption_label, card, host_text_label, legacy_view, section_title, ScenarioPage,
    ShowcaseFixture, ShowcaseOptions, Viewport,
};

pub struct SettingsFixture {
    pub page: ScenarioPage,
    pub navigation: NavigationGroup,
    pub navigation_view: View,
    pub navigation_events: EventStream,
    pub navigation_event_count: u32,
    pub slider: SliderModel,
    pub slider_view: luwe_sdk_controls::ExtendedView,
    pub slider_events: ExtendedEventStream,
    pub checkbox: CheckboxModel,
    pub checkbox_view: luwe_sdk_controls::ExtendedView,
    pub checkbox_events: ExtendedEventStream,
    pub apply_view: View,
    pub apply_events: EventStream,
    pub status_view: View,
    pub status_events: EventStream,
    pub actual_label: Label,
    pub candidate_label: Label,
    pub scope_label: Label,
    pub requested_label: Label,
    pub apply_count: u32,
    pub readback_count: u32,
    pub pending: bool,
    pub failed: bool,
    pub current: String,
    pub options: ShowcaseOptions,
    revision: i64,
    status_revision: i64,
}

impl SettingsFixture {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let page = ScenarioPage::new(options, "Settings · display scale and readback");
        let navigation = NavigationGroup {
            control_id: ControlId::new("settings-categories"),
            name: "Categories".into(),
            items: vec![
                NavigationItem {
                    target_id: ActionId::new("category.display"),
                    label: "Display".into(),
                    availability: Availability::Enabled,
                },
                NavigationItem {
                    target_id: ActionId::new("category.sound"),
                    label: "Sound".into(),
                    availability: Availability::Enabled,
                },
                NavigationItem {
                    target_id: ActionId::new("category.network"),
                    label: "Network".into(),
                    availability: Availability::Disabled {
                        reason: "This seat has no network permission".into(),
                    },
                },
            ],
            current: Some(ActionId::new("category.display")),
            direction: options.direction,
        };
        let navigation_view = legacy_view(
            ControlModel::NavigationGroup(navigation.clone()),
            options,
            1,
        );
        let navigation_events = navigation_view.user_events();

        let slider = SliderModel {
            control_id: ControlId::new("display-scale"),
            action_id: ActionId::new("display-scale.adjust"),
            name: "Display scale".into(),
            direction: options.direction,
            availability: Availability::Enabled,
            helper_text: Some("Adjusting the slider stages a candidate only.".into()),
            status: FieldStatus::Idle,
            actual: 100,
            candidate: 125,
            minimum: 50,
            maximum: 200,
            step: 25,
            unit: "%".into(),
        };
        let slider_view =
            super::extended_view(ExtendedControlModel::Slider(slider.clone()), options, 1);
        let slider_events = slider_view.user_events();

        let checkbox = CheckboxModel {
            control_id: ControlId::new("apply-all"),
            action_id: ActionId::new("apply-all.toggle"),
            name: "Apply to all seats".into(),
            direction: options.direction,
            availability: Availability::Enabled,
            helper_text: Some("Candidate only; the host applies it explicitly.".into()),
            status: FieldStatus::Idle,
            checked: false,
        };
        let checkbox_view =
            super::extended_view(ExtendedControlModel::Checkbox(checkbox.clone()), options, 1);
        let checkbox_events = checkbox_view.user_events();

        let apply_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("display-try"),
                action_id: ActionId::new("display.try"),
                label: "Try setting".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("The host reads back the effective value after applying.".into()),
                direction: options.direction,
            }),
            options,
            1,
        );
        let apply_events = apply_view.user_events();

        let status_view = legacy_view(
            ControlModel::MessageBar(MessageBar {
                control_id: ControlId::new("display-status"),
                status_title: "No change requested".into(),
                body: "Actual value stays 100% until the host confirms readback.".into(),
                severity: MessageSeverity::Info,
                action: None,
                direction: options.direction,
            }),
            options,
            1,
        );
        let status_events = status_view.user_events();

        let navigation_card = card(8);
        if options.viewport == Viewport::Wide && options.text_scale < 200 {
            navigation_card.set_size_request(180, -1);
        }
        navigation_card.append(&section_title("Categories · B6"));
        navigation_card.append(navigation_view.widget());

        let detail_card = card(10);
        detail_card.set_hexpand(true);
        detail_card.append(&section_title("Setting row · S4 / N1 / C1"));
        let summary = GtkBox::new(Orientation::Vertical, 4);
        let scope_label = host_text_label("Scope: This seat");
        let requested_label = host_text_label("Requested: no pending change");
        let actual_label = host_text_label("Actual: 100% (host-confirmed)");
        let candidate_label = host_text_label("Candidate: 125%");
        summary.append(&scope_label);
        summary.append(&requested_label);
        summary.append(&actual_label);
        summary.append(&candidate_label);
        detail_card.append(&summary);
        detail_card.append(slider_view.widget());
        detail_card.append(checkbox_view.widget());
        let action_row = GtkBox::new(Orientation::Horizontal, 8);
        action_row.set_direction(super::direction_to_text(options.direction));
        action_row.append(apply_view.widget());
        detail_card.append(&action_row);
        detail_card.append(status_view.widget());
        detail_card.append(&caption_label(
            "Narrow windows stack categories above the setting row; long labels wrap instead of clipping.",
        ));

        let body = GtkBox::new(
            if options.viewport == Viewport::Wide && options.text_scale < 200 {
                Orientation::Horizontal
            } else {
                Orientation::Vertical
            },
            12,
        );
        body.set_direction(super::direction_to_text(options.direction));
        body.append(&navigation_card);
        body.append(&detail_card);
        page.content.append(&body);

        Self {
            page,
            navigation,
            navigation_view,
            navigation_events,
            navigation_event_count: 0,
            slider,
            slider_view,
            slider_events,
            checkbox,
            checkbox_view,
            checkbox_events,
            apply_view,
            apply_events,
            status_view,
            status_events,
            actual_label,
            candidate_label,
            scope_label,
            requested_label,
            apply_count: 0,
            readback_count: 0,
            pending: false,
            failed: false,
            current: "category.display".into(),
            options: options.clone(),
            revision: 1,
            status_revision: 1,
        }
    }

    fn next_revision(&mut self) -> i64 {
        self.revision += 1;
        self.revision
    }

    fn update_detail_labels(&self) {
        self.scope_label.set_text("Scope: This seat");
        self.actual_label
            .set_text(&format!("Actual: {}% (host-confirmed)", self.slider.actual));
        self.candidate_label
            .set_text(&format!("Candidate: {}%", self.slider.candidate));
        self.requested_label.set_text(&if self.pending {
            format!(
                "Requested: {}% (waiting for readback)",
                self.slider.candidate
            )
        } else if self.failed {
            "Requested: retry needed".into()
        } else {
            "Requested: no pending change".into()
        });
    }

    fn render_status(
        &mut self,
        title: &str,
        body: &str,
        severity: MessageSeverity,
        action: Option<ActionSpec>,
    ) {
        self.status_revision += 1;
        let _ = self.status_view.update(
            ControlModel::MessageBar(MessageBar {
                control_id: ControlId::new("display-status"),
                status_title: title.into(),
                body: body.into(),
                severity,
                action,
                direction: self.options.direction,
            }),
            self.options.tokens(),
            self.options.accessibility(),
            self.status_revision,
        );
    }

    fn render_apply(&mut self) {
        let revision = self.next_revision();
        let availability = if self.pending {
            Availability::Disabled {
                reason: "Waiting for host readback".into(),
            }
        } else {
            Availability::Enabled
        };
        let _ = self.apply_view.update(
            ControlModel::Button(Button {
                control_id: ControlId::new("display-try"),
                action_id: ActionId::new("display.try"),
                label: "Try setting".into(),
                availability,
                status: BusinessStatus::Idle,
                helper_text: Some("The host reads back the effective value after applying.".into()),
                direction: self.options.direction,
            }),
            self.options.tokens(),
            self.options.accessibility(),
            revision,
        );
    }

    fn begin_apply(&mut self) {
        self.pending = true;
        self.failed = false;
        self.apply_count += 1;
        self.render_apply();
        self.render_status(
            "Waiting for host readback",
            "The candidate has been requested; the actual value has not changed yet.",
            MessageSeverity::Warning,
            None,
        );
        self.update_detail_labels();
    }

    pub fn host_confirm_readback(&mut self) {
        self.pending = false;
        self.failed = false;
        self.readback_count += 1;
        self.render_apply();
        self.slider.actual = self.slider.candidate;
        self.slider.status = FieldStatus::Validated {
            text: "Host confirmed the effective value".into(),
        };
        let revision = self.next_revision();
        let _ = self.slider_view.update(
            ExtendedControlModel::Slider(self.slider.clone()),
            self.options.tokens(),
            self.options.accessibility(),
            revision,
        );
        self.render_status(
            "Applied",
            &format!(
                "Host read back {}% and updated the actual value.",
                self.slider.actual
            ),
            MessageSeverity::Success,
            None,
        );
        self.update_detail_labels();
    }

    pub fn host_fail_readback(&mut self, reason: &str) {
        self.pending = false;
        self.failed = true;
        self.render_apply();
        self.render_status(
            "Setting failed",
            reason,
            MessageSeverity::Error,
            Some(ActionSpec {
                id: ActionId::new("display.retry"),
                label: "Retry".into(),
                primary: false,
                availability: Availability::Enabled,
            }),
        );
        self.update_detail_labels();
    }
}

impl ShowcaseFixture for SettingsFixture {
    fn stage(&self) -> &GtkBox {
        &self.page.stage
    }

    fn handle_pending_events(&mut self) {
        let mut changed = false;
        while let Ok(event) = self.slider_events.try_recv() {
            if let ExtendedUserEventKind::SliderValueRequested { value } = event.kind {
                self.slider.candidate = value;
                changed = true;
            }
        }
        let mut checkbox_changed = false;
        while let Ok(event) = self.checkbox_events.try_recv() {
            if let ExtendedUserEventKind::CheckRequested { desired } = event.kind {
                self.checkbox.checked = desired;
                checkbox_changed = true;
            }
        }
        if changed {
            self.pending = false;
            self.failed = false;
            self.slider.status = FieldStatus::Idle;
            let revision = self.next_revision();
            let _ = self.slider_view.update(
                ExtendedControlModel::Slider(self.slider.clone()),
                self.options.tokens(),
                self.options.accessibility(),
                revision,
            );
            self.update_detail_labels();
        }
        if checkbox_changed {
            let revision = self.next_revision();
            let _ = self.checkbox_view.update(
                ExtendedControlModel::Checkbox(self.checkbox.clone()),
                self.options.tokens(),
                self.options.accessibility(),
                revision,
            );
        }

        let mut apply_requested = false;
        while self.apply_events.try_recv().is_ok() {
            apply_requested = true;
        }
        let mut retry_requested = false;
        loop {
            match self.status_events.try_recv() {
                Ok(event) if event.action_id == ActionId::new("display.retry") => {
                    retry_requested = true;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        if (apply_requested || retry_requested) && !self.pending {
            self.begin_apply();
        }

        while let Ok(event) = self.navigation_events.try_recv() {
            self.navigation_event_count += 1;
            self.current = event.action_id.as_str().to_string();
            let revision = self.navigation_view.model_revision() + 1;
            let _ = self.navigation_view.update(
                ControlModel::NavigationGroup(NavigationGroup {
                    current: Some(event.action_id),
                    ..self.navigation.clone()
                }),
                self.options.tokens(),
                self.options.accessibility(),
                revision,
            );
        }
    }
}
