use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Orientation};
use luwe_sdk_controls::{
    ActionId, Availability, BusinessStatus, Button, CheckboxModel, CollectionItem, CollectionState,
    CollectionViewModel, ControlId, ControlModel, EventStream, ExtendedControlModel,
    ExtendedEventStream, ExtendedUserEventKind, Field, FieldStateModel, FieldStatus, ItemId,
    MessageBar, MessageSeverity, NavigationGroup, NavigationItem, SelectionList, SelectionMode,
    SelectionOption, SliderModel, Switch, TextareaModel, View, ViewMode,
};

use super::{
    caption_label, card, extended_view, legacy_view, section_title, ScenarioPage, ShowcaseFixture,
    ShowcaseOptions, Viewport,
};

pub struct ControlsFixture {
    pub page: ScenarioPage,
    pub textarea: TextareaModel,
    pub checkbox: CheckboxModel,
    pub slider: SliderModel,
    pub collection: CollectionViewModel,
    pub textarea_view: luwe_sdk_controls::ExtendedView,
    pub checkbox_view: luwe_sdk_controls::ExtendedView,
    pub slider_view: luwe_sdk_controls::ExtendedView,
    pub collection_view: luwe_sdk_controls::ExtendedView,
    pub field_state_view: luwe_sdk_controls::ExtendedView,
    pub button_view: View,
    pub message_view: View,
    pub selection_view: View,
    pub switch_view: View,
    pub field_view: View,
    pub navigation_view: View,
    pub textarea_events: ExtendedEventStream,
    pub checkbox_events: ExtendedEventStream,
    pub slider_events: ExtendedEventStream,
    pub collection_events: ExtendedEventStream,
    pub button_events: EventStream,
    pub message_events: EventStream,
    pub options: ShowcaseOptions,
    pub revision: i64,
}

impl ControlsFixture {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let page = ScenarioPage::new(options, "LUWE SDK controls");
        let direction = options.direction;
        let long = options.long_text;
        let textarea_value = if long {
            "Labels wrap across the available width even when a single name is long, such as quarterly-report-final-2026.pdf, so the whole value stays readable at 200% text.".to_string()
        } else {
            "Draft notes stay in the host until the explicit apply action.".to_string()
        };
        let textarea = TextareaModel {
            control_id: ControlId::new("notes"),
            action_id: ActionId::new("notes.edit"),
            name: if long {
                "Notes for the selected workspace and every collaborator who may read them".into()
            } else {
                "Notes".into()
            },
            direction,
            availability: Availability::Enabled,
            helper_text: Some(if long {
                "The host keeps the draft and decides when an explicit submission is allowed."
                    .into()
            } else {
                "Host-owned draft".into()
            }),
            status: FieldStatus::Idle,
            value: textarea_value,
            max_bytes: 320,
            required: true,
        };
        let checkbox = CheckboxModel {
            control_id: ControlId::new("attachments"),
            action_id: ActionId::new("attachments.toggle"),
            name: if long {
                "Include generated attachments and every related preview in the exported archive"
                    .into()
            } else {
                "Include attachments".into()
            },
            direction,
            availability: Availability::Enabled,
            helper_text: Some("Changes the candidate only; apply is a separate action.".into()),
            status: FieldStatus::Idle,
            checked: false,
        };
        let slider = SliderModel {
            control_id: ControlId::new("scale"),
            action_id: ActionId::new("scale.adjust"),
            name: "Display scale".into(),
            direction,
            availability: Availability::Enabled,
            helper_text: Some("Actual and candidate are shown independently.".into()),
            status: FieldStatus::Idle,
            actual: 100,
            candidate: 125,
            minimum: 50,
            maximum: 200,
            step: 25,
            unit: "%".into(),
        };
        let items = vec![
            CollectionItem {
                item_id: ItemId::new("a"),
                name: if long {
                    "monthly-report-with-a-very-long-descriptive-file-name-2026.pdf".into()
                } else {
                    "monthly-report.pdf".into()
                },
                details: Some("PDF document".into()),
                availability: Availability::Enabled,
            },
            CollectionItem {
                item_id: ItemId::new("b"),
                name: "monthly-summary.txt".into(),
                details: Some("Plain text".into()),
                availability: Availability::Enabled,
            },
            CollectionItem {
                item_id: ItemId::new("c"),
                name: "monthly-plan.txt".into(),
                details: Some("Plain text".into()),
                availability: Availability::Enabled,
            },
        ];
        let collection = CollectionViewModel {
            control_id: ControlId::new("files"),
            name: "Selection".into(),
            direction,
            selection_action_id: ActionId::new("files.select"),
            context_menu_action_id: Some(ActionId::new("files.menu")),
            items,
            selection_mode: SelectionMode::Multiple,
            selected_item_ids: vec![ItemId::new("a"), ItemId::new("b")],
            view_mode: ViewMode::List,
            sort_label: Some("Name ascending".into()),
            availability: Availability::Enabled,
            state: CollectionState::Ready,
        };
        let field_state = FieldStateModel {
            field: Field {
                control_id: ControlId::new("seat-label"),
                action_id: ActionId::new("seat-label.edit"),
                name: "Seat label".into(),
                unit: None,
                scope: Some("This seat".into()),
                value: Some("Studio".into()),
                availability: Availability::Enabled,
                helper_text: Some("Single-line field with explicit host validation state.".into()),
                direction,
            },
            status: FieldStatus::Validated {
                text: "Host accepted this candidate".into(),
            },
        };
        let button = Button {
            control_id: ControlId::new("apply"),
            action_id: ActionId::new("apply.confirm"),
            label: "Apply changes".into(),
            availability: Availability::Enabled,
            status: BusinessStatus::Idle,
            helper_text: Some("Explicit apply action; the host confirms the result.".into()),
            direction,
        };
        let message = MessageBar {
            control_id: ControlId::new("feedback"),
            status_title: "Draft ready".into(),
            body: "No host state has been applied yet.".into(),
            severity: MessageSeverity::Info,
            action: None,
            direction,
        };
        let selection = SelectionList {
            control_id: ControlId::new("profile"),
            name: "Profile".into(),
            action_id: ActionId::new("profile.select"),
            options: vec![
                SelectionOption {
                    value: "work".into(),
                    label: "Work".into(),
                    disabled_reason: None,
                },
                SelectionOption {
                    value: "studio".into(),
                    label: "Studio".into(),
                    disabled_reason: None,
                },
            ],
            selected: Some("work".into()),
            availability: Availability::Enabled,
            helper_text: None,
            direction,
        };
        let switch = Switch {
            control_id: ControlId::new("quiet"),
            action_id: ActionId::new("quiet.toggle"),
            label: "Quiet hours".into(),
            checked: true,
            availability: Availability::Enabled,
            status: BusinessStatus::Confirmed,
            helper_text: None,
            direction,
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
            direction,
        };
        let navigation = NavigationGroup {
            control_id: ControlId::new("sections"),
            name: "Sections".into(),
            items: vec![
                NavigationItem {
                    target_id: ActionId::new("section.controls"),
                    label: "Controls".into(),
                    availability: Availability::Enabled,
                },
                NavigationItem {
                    target_id: ActionId::new("section.status"),
                    label: "Status".into(),
                    availability: Availability::Enabled,
                },
            ],
            current: Some(ActionId::new("section.controls")),
            direction,
        };

        let textarea_view =
            extended_view(ExtendedControlModel::Textarea(textarea.clone()), options, 1);
        let checkbox_view =
            extended_view(ExtendedControlModel::Checkbox(checkbox.clone()), options, 1);
        let slider_view = extended_view(ExtendedControlModel::Slider(slider.clone()), options, 1);
        let collection_view = extended_view(
            ExtendedControlModel::CollectionView(collection.clone()),
            options,
            1,
        );
        let field_state_view = extended_view(
            ExtendedControlModel::FieldState(field_state.clone()),
            options,
            1,
        );
        let button_view = legacy_view(ControlModel::Button(button.clone()), options, 1);
        let message_view = legacy_view(ControlModel::MessageBar(message.clone()), options, 1);
        let selection_view =
            legacy_view(ControlModel::SelectionList(selection.clone()), options, 1);
        let switch_view = legacy_view(ControlModel::Switch(switch.clone()), options, 1);
        let field_view = legacy_view(ControlModel::Field(field.clone()), options, 1);
        let navigation_view = legacy_view(
            ControlModel::NavigationGroup(navigation.clone()),
            options,
            1,
        );

        let textarea_events = textarea_view.user_events();
        let checkbox_events = checkbox_view.user_events();
        let slider_events = slider_view.user_events();
        let collection_events = collection_view.user_events();
        let button_events = button_view.user_events();
        let message_events = message_view.user_events();

        let columns = GtkBox::new(
            if options.viewport == Viewport::Wide && options.text_scale < 200 {
                Orientation::Horizontal
            } else {
                Orientation::Vertical
            },
            12,
        );
        if options.viewport == Viewport::Wide && options.text_scale < 200 {
            columns.set_homogeneous(true);
        }
        columns.set_direction(super::direction_to_text(options.direction));
        let left = GtkBox::new(Orientation::Vertical, 12);
        let right = GtkBox::new(Orientation::Vertical, 12);

        let textarea_card = card(6);
        textarea_card.append(&section_title("Textarea · I4"));
        textarea_card.append(textarea_view.widget());
        left.append(&textarea_card);

        let checkbox_card = card(6);
        checkbox_card.append(&section_title("Checkbox · C1"));
        checkbox_card.append(checkbox_view.widget());
        left.append(&checkbox_card);

        let slider_card = card(6);
        slider_card.append(&section_title("Slider · N1"));
        slider_card.append(slider_view.widget());
        left.append(&slider_card);

        let button_card = card(6);
        button_card.append(&section_title("Actions · B1 / B5"));
        button_card.append(button_view.widget());
        button_card.append(message_view.widget());
        left.append(&button_card);

        let collection_card = card(6);
        collection_card.append(&section_title("Collection · L2"));
        collection_card.append(collection_view.widget());
        right.append(&collection_card);

        let field_state_card = card(6);
        field_state_card.append(&section_title("Field state · C-46"));
        field_state_card.append(field_state_view.widget());
        right.append(&field_state_card);

        let selection_card = card(6);
        selection_card.append(&section_title("Selection / Switch / Field · B2 / B3 / B4"));
        selection_card.append(selection_view.widget());
        selection_card.append(switch_view.widget());
        selection_card.append(field_view.widget());
        right.append(&selection_card);

        let navigation_card = card(6);
        navigation_card.append(&section_title("Navigation · B6"));
        navigation_card.append(navigation_view.widget());
        right.append(&navigation_card);

        columns.append(&left);
        columns.append(&right);
        page.content.append(&columns);
        page.content.append(&caption_label(
            "Host fixture: every event only changes a candidate until the host applies it.",
        ));

        Self {
            page,
            textarea,
            checkbox,
            slider,
            collection,
            textarea_view,
            checkbox_view,
            slider_view,
            collection_view,
            field_state_view,
            button_view,
            message_view,
            selection_view,
            switch_view,
            field_view,
            navigation_view,
            textarea_events,
            checkbox_events,
            slider_events,
            collection_events,
            button_events,
            message_events,
            options: options.clone(),
            revision: 1,
        }
    }

    fn next_revision(&mut self) -> i64 {
        self.revision += 1;
        self.revision
    }

    pub fn drain_events(&mut self) {
        while let Ok(event) = self.textarea_events.try_recv() {
            if let ExtendedUserEventKind::TextEditRequested { value } = event.kind {
                self.textarea.value = value;
                let revision = self.next_revision();
                let _ = self.textarea_view.update(
                    ExtendedControlModel::Textarea(self.textarea.clone()),
                    self.options.tokens(),
                    self.options.accessibility(),
                    revision,
                );
            }
        }
        while let Ok(event) = self.checkbox_events.try_recv() {
            if let ExtendedUserEventKind::CheckRequested { desired } = event.kind {
                self.checkbox.checked = desired;
                let revision = self.next_revision();
                let _ = self.checkbox_view.update(
                    ExtendedControlModel::Checkbox(self.checkbox.clone()),
                    self.options.tokens(),
                    self.options.accessibility(),
                    revision,
                );
            }
        }
        while let Ok(event) = self.slider_events.try_recv() {
            if let ExtendedUserEventKind::SliderValueRequested { value } = event.kind {
                self.slider.candidate = value;
                let revision = self.next_revision();
                let _ = self.slider_view.update(
                    ExtendedControlModel::Slider(self.slider.clone()),
                    self.options.tokens(),
                    self.options.accessibility(),
                    revision,
                );
            }
        }
        while let Ok(event) = self.collection_events.try_recv() {
            if let ExtendedUserEventKind::CollectionSelectionRequested {
                selected_item_ids, ..
            } = event.kind
            {
                self.collection.selected_item_ids = selected_item_ids;
                let revision = self.next_revision();
                let _ = self.collection_view.update(
                    ExtendedControlModel::CollectionView(self.collection.clone()),
                    self.options.tokens(),
                    self.options.accessibility(),
                    revision,
                );
            }
        }
        while self.button_events.try_recv().is_ok() {
            let revision = self.next_revision();
            let _ = self.message_view.update(
                ControlModel::MessageBar(MessageBar {
                    control_id: ControlId::new("feedback"),
                    status_title: "Apply requested".into(),
                    body: "The host still confirms the result separately.".into(),
                    severity: MessageSeverity::Warning,
                    action: None,
                    direction: self.options.direction,
                }),
                self.options.tokens(),
                self.options.accessibility(),
                revision,
            );
        }
    }
}

impl ShowcaseFixture for ControlsFixture {
    fn stage(&self) -> &GtkBox {
        &self.page.stage
    }

    fn handle_pending_events(&mut self) {
        self.drain_events();
    }
}
