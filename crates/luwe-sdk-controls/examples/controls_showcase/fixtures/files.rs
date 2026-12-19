use gtk4::prelude::*;
use gtk4::{
    glib, Box as GtkBox, Button as GtkButton, EventControllerKey, Label, Orientation, PolicyType,
    Popover, PropagationPhase, ScrolledWindow, Window, WindowGroup,
};
use luwe_sdk_controls::{
    ActionId, Availability, BusinessStatus, Button, CollectionItem, CollectionState,
    CollectionViewModel, ControlId, ControlModel, EventStream, ExtendedControlModel,
    ExtendedEventStream, ExtendedUserEventKind, Field, ItemId, MenuOrigin, MenuTarget,
    SelectionMode, View, ViewMode,
};

use super::{
    caption_label, card, direction_to_text, extended_view, focusable_heading, host_text_label,
    legacy_view, section_title, theme_class, ScenarioPage, ShowcaseFixture, ShowcaseOptions,
    Viewport,
};

pub fn find_named(root: &gtk4::Widget, name: &str) -> Option<gtk4::Widget> {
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

pub fn focused_name(root: &gtk4::Widget) -> Option<String> {
    fn walk(widget: &gtk4::Widget) -> Option<String> {
        if widget.has_focus() {
            let name = widget.widget_name().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
        let mut child = widget.first_child();
        while let Some(candidate) = child {
            if let Some(name) = walk(&candidate) {
                return Some(name);
            }
            child = candidate.next_sibling();
        }
        None
    }
    walk(root)
}

fn focus_named(root: &gtk4::Widget, name: &str) -> bool {
    match find_named(root, name) {
        Some(widget) if widget.is_sensitive() && widget.is_focusable() => widget.grab_focus(),
        _ => false,
    }
}

fn wrap_label(label: &Label) {
    label.set_wrap(true);
    label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    label.set_natural_wrap_mode(gtk4::NaturalWrapMode::None);
    label.set_xalign(0.0);
}

pub struct TabsHost {
    pub container: GtkBox,
    pub row: GtkBox,
    pub current_label: Label,
    pub views: Vec<View>,
    pub events: Vec<EventStream>,
    pub names: Vec<&'static str>,
    pub action_ids: Vec<ActionId>,
    pub current: usize,
    pub activation_count: u32,
    pub options: ShowcaseOptions,
    revisions: Vec<i64>,
}

impl TabsHost {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let container = card(8);
        container.append(&section_title("Tabs · N2"));
        let row = GtkBox::new(
            if options.viewport == Viewport::Narrow || options.text_scale >= 200 {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
            8,
        );
        row.set_direction(direction_to_text(options.direction));
        row.set_widget_name("showcase:files:tabs");
        container.append(&row);
        let current_label = caption_label("Current panel: Files (host-owned)");
        current_label.set_widget_name("showcase:files:current-panel");
        container.append(&current_label);
        container.append(&caption_label(
            "Arrow keys only move focus; Enter or Space asks the host to switch panels.",
        ));

        let names = vec!["Files", "Properties", "Activity"];
        let action_ids = vec![
            ActionId::new("tab.files"),
            ActionId::new("tab.properties"),
            ActionId::new("tab.activity"),
        ];
        let mut host = Self {
            container,
            row,
            current_label,
            views: Vec::new(),
            events: Vec::new(),
            names,
            action_ids,
            current: 0,
            activation_count: 0,
            options: options.clone(),
            revisions: Vec::new(),
        };
        host.build_views();
        host.install_key_controller();
        host
    }

    fn build_views(&mut self) {
        while let Some(child) = self.row.first_child() {
            self.row.remove(&child);
        }
        self.views.clear();
        self.events.clear();
        self.revisions = vec![1; self.names.len()];
        for (index, name) in self.names.iter().enumerate() {
            let selected = index == self.current;
            let model = Button {
                control_id: ControlId::new(format!("tab-{index}")),
                action_id: self.action_ids[index].clone(),
                label: if selected {
                    format!("● {name}")
                } else {
                    (*name).to_string()
                },
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: None,
                direction: self.options.direction,
            };
            let view = legacy_view(ControlModel::Button(model), &self.options, 1);
            let events = view.user_events();
            self.row.append(view.widget());
            self.views.push(view);
            self.events.push(events);
        }
        self.current_label.set_text(&format!(
            "Current panel: {} (host-owned)",
            self.names[self.current]
        ));
    }

    fn install_key_controller(&self) {
        let row = self.row.clone();
        let action_ids = self.action_ids.clone();
        let rtl = self.options.direction == luwe_sdk_controls::Direction::Rtl;
        let controller = EventControllerKey::new();
        controller.set_propagation_phase(PropagationPhase::Capture);
        controller.connect_key_pressed(move |_, key, _, _| {
            let forward = match key {
                gtk4::gdk::Key::Right => !rtl,
                gtk4::gdk::Key::Left => rtl,
                _ => return glib::Propagation::Proceed,
            };
            let focused = focused_name(row.upcast_ref());
            let current = focused
                .as_deref()
                .and_then(|name| {
                    action_ids
                        .iter()
                        .position(|id| name == format!("focus:action:{}", id.as_str()))
                })
                .unwrap_or(0);
            let next = if forward {
                (current + 1) % action_ids.len()
            } else {
                (current + action_ids.len() - 1) % action_ids.len()
            };
            focus_named(
                row.upcast_ref(),
                &format!("focus:action:{}", action_ids[next].as_str()),
            );
            glib::Propagation::Stop
        });
        self.row.add_controller(controller);
    }

    pub fn handle_events(&mut self) {
        let streams = self.events.clone();
        let mut requested: Option<ActionId> = None;
        for stream in streams {
            while let Ok(event) = stream.try_recv() {
                requested = Some(event.action_id);
            }
        }
        let Some(action) = requested else {
            return;
        };
        let Some(index) = self.action_ids.iter().position(|id| id == &action) else {
            return;
        };
        self.activation_count += 1;
        self.current = index;
        for (index, view) in self.views.iter_mut().enumerate() {
            let selected = index == self.current;
            self.revisions[index] += 1;
            let revision = self.revisions[index];
            let name = self.names[index];
            let _ = view.update(
                ControlModel::Button(Button {
                    control_id: ControlId::new(format!("tab-{index}")),
                    action_id: self.action_ids[index].clone(),
                    label: if selected {
                        format!("● {name}")
                    } else {
                        name.to_string()
                    },
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: self.options.direction,
                }),
                self.options.tokens(),
                self.options.accessibility(),
                revision,
            );
        }
        self.current_label.set_text(&format!(
            "Current panel: {} (host-owned)",
            self.names[self.current]
        ));
    }

    pub fn button(&self, index: usize) -> GtkButton {
        let action = &self.action_ids[index];
        find_named(
            self.row.upcast_ref(),
            &format!("focus:action:{}", action.as_str()),
        )
        .and_then(|widget| widget.downcast::<GtkButton>().ok())
        .expect("tab button")
    }
}

pub struct BreadcrumbHost {
    pub container: GtkBox,
    pub wide_row: GtkBox,
    pub narrow_row: GtkBox,
    pub ancestor_names: Vec<&'static str>,
    pub ancestor_actions: Vec<ActionId>,
    pub ancestor_availabilities: Vec<Availability>,
    pub ancestor_views: Vec<View>,
    pub ancestor_events: Vec<EventStream>,
    pub more_paths_view: Option<View>,
    pub more_paths_events: Option<EventStream>,
    pub path_popover: Option<Popover>,
    pub popover_views: Vec<View>,
    pub popover_events: Vec<EventStream>,
    pub popover_open: bool,
    pub nav_count: u32,
    pub last_nav: Option<ActionId>,
    pub options: ShowcaseOptions,
}

impl BreadcrumbHost {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let container = card(8);
        container.append(&section_title("Breadcrumb · N3"));
        let narrow = options.viewport == Viewport::Narrow;

        let wide_row = GtkBox::new(Orientation::Horizontal, 8);
        wide_row.set_direction(gtk4::TextDirection::Ltr);
        wide_row.set_widget_name("showcase:files:breadcrumb-wide");
        let narrow_row = GtkBox::new(
            if options.text_scale >= 200 {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
            8,
        );
        narrow_row.set_direction(direction_to_text(options.direction));
        narrow_row.set_widget_name("showcase:files:breadcrumb-narrow");

        let ancestor_names = vec!["Home", "Projects", "Archive"];
        let ancestor_actions = vec![
            ActionId::new("crumb.home"),
            ActionId::new("crumb.projects"),
            ActionId::new("crumb.archive"),
        ];
        let ancestor_availabilities = vec![
            Availability::Enabled,
            Availability::Enabled,
            Availability::Disabled {
                reason: "No read permission for Archive".into(),
            },
        ];
        let mut ancestor_views = Vec::new();
        let mut ancestor_events = Vec::new();
        for (index, name) in ancestor_names.iter().enumerate() {
            let view = legacy_view(
                ControlModel::Button(Button {
                    control_id: ControlId::new(format!("crumb-{index}")),
                    action_id: ancestor_actions[index].clone(),
                    label: (*name).to_string(),
                    availability: ancestor_availabilities[index].clone(),
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: options.direction,
                }),
                options,
                1,
            );
            let events = view.user_events();
            wide_row.append(view.widget());
            ancestor_views.push(view);
            ancestor_events.push(events);
        }
        let current = host_text_label("Workspace");
        current.set_widget_name("showcase:files:current-path");
        wide_row.append(&current);

        let mut more_paths_view = None;
        let mut more_paths_events = None;
        let mut path_popover = None;
        let mut popover_views = Vec::new();
        let mut popover_events = Vec::new();
        if narrow {
            let view = legacy_view(
                ControlModel::Button(Button {
                    control_id: ControlId::new("more-paths"),
                    action_id: ActionId::new("crumb.more"),
                    label: "More paths".into(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: Some("Folded ancestors remain in path order".into()),
                    direction: options.direction,
                }),
                options,
                1,
            );
            let events = view.user_events();
            narrow_row.append(view.widget());
            let narrow_current = host_text_label("Workspace");
            narrow_current.set_widget_name("showcase:files:current-path-narrow");
            narrow_row.append(&narrow_current);

            let popover = Popover::new();
            popover.set_autohide(false);
            popover.set_parent(view.widget());
            let content = GtkBox::new(Orientation::Vertical, 6);
            // Path content keeps ancestor -> current order and literal names
            // even in an RTL interface.
            content.set_direction(gtk4::TextDirection::Ltr);
            content.set_widget_name("showcase:files:path-popover");
            super::style_popup(&popover, &content, options);
            content.append(&focusable_heading(
                "Workspace path",
                "showcase:files:path-popover-title",
            ));
            for (index, name) in ancestor_names.iter().enumerate() {
                let entry = legacy_view(
                    ControlModel::Button(Button {
                        control_id: ControlId::new(format!("path-entry-{index}")),
                        action_id: ancestor_actions[index].clone(),
                        label: (*name).to_string(),
                        availability: ancestor_availabilities[index].clone(),
                        status: BusinessStatus::Idle,
                        helper_text: None,
                        direction: luwe_sdk_controls::Direction::Ltr,
                    }),
                    options,
                    1,
                );
                let entry_events = entry.user_events();
                content.append(entry.widget());
                popover_views.push(entry);
                popover_events.push(entry_events);
            }
            let current_entry = host_text_label("Workspace (current)");
            current_entry.set_widget_name("showcase:files:path-current");
            content.append(&current_entry);
            popover.set_child(Some(&content));
            install_path_popover_keys(&popover, &content, &view);
            path_popover = Some(popover);
            more_paths_view = Some(view);
            more_paths_events = Some(events);
        }

        wide_row.set_visible(!narrow);
        narrow_row.set_visible(narrow);
        container.append(&wide_row);
        container.append(&narrow_row);
        container.append(&caption_label(
            "Path segments keep ancestor-to-current order and are never mirrored in RTL.",
        ));

        Self {
            container,
            wide_row,
            narrow_row,
            ancestor_names,
            ancestor_actions,
            ancestor_availabilities,
            ancestor_views,
            ancestor_events,
            more_paths_view,
            more_paths_events,
            path_popover,
            popover_views,
            popover_events,
            popover_open: false,
            nav_count: 0,
            last_nav: None,
            options: options.clone(),
        }
    }

    pub fn open_more_paths(&mut self) {
        let Some(popover) = &self.path_popover else {
            return;
        };
        popover.popup();
        self.popover_open = true;
        let content = popover.child();
        let first_key = format!("focus:action:{}", self.ancestor_actions[0].as_str());
        let title = "showcase:files:path-popover-title";
        if let Some(content) = content {
            glib::idle_add_local_once(move || {
                if !focus_named(content.upcast_ref(), &first_key) {
                    focus_named(content.upcast_ref(), title);
                }
            });
        }
    }

    pub fn close_more_paths(&mut self, return_focus: bool) {
        if let Some(popover) = &self.path_popover {
            popover.popdown();
        }
        self.popover_open = false;
        if return_focus {
            if let Some(view) = &self.more_paths_view {
                let key = "focus:action:crumb.more";
                focus_named(view.widget(), key);
            }
        }
    }

    pub fn more_paths_button(&self) -> Option<GtkButton> {
        self.more_paths_view.as_ref().and_then(|view| {
            find_named(view.widget(), "focus:action:crumb.more")
                .and_then(|widget| widget.downcast::<GtkButton>().ok())
        })
    }

    pub fn handle_events(&mut self) {
        self.popover_open = self
            .path_popover
            .as_ref()
            .is_some_and(|popover| popover.is_visible());
        let mut activated: Option<ActionId> = None;
        for stream in self.ancestor_events.clone() {
            while let Ok(event) = stream.try_recv() {
                activated = Some(event.action_id);
            }
        }
        for stream in self.popover_events.clone() {
            while let Ok(event) = stream.try_recv() {
                activated = Some(event.action_id);
            }
        }
        if let Some(stream) = self.more_paths_events.clone() {
            while let Ok(_event) = stream.try_recv() {
                if self.popover_open {
                    self.close_more_paths(false);
                } else {
                    self.open_more_paths();
                }
            }
        }
        if let Some(action) = activated {
            self.nav_count += 1;
            self.last_nav = Some(action);
            if self.popover_open {
                self.close_more_paths(true);
            }
        }
    }
}

fn install_path_popover_keys(popover: &Popover, content: &GtkBox, more_paths: &View) {
    let content_weak = content.downgrade();
    let popover_weak = popover.downgrade();
    let more_paths_weak = more_paths.widget().downgrade();
    let controller = EventControllerKey::new();
    controller.set_propagation_phase(PropagationPhase::Capture);
    controller.connect_key_pressed(move |_, key, _, _| {
        let Some(content) = content_weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        match key {
            gtk4::gdk::Key::Escape => {
                if let Some(popover) = popover_weak.upgrade() {
                    popover.popdown();
                }
                if let Some(more_paths) = more_paths_weak.upgrade() {
                    focus_named(&more_paths, "focus:action:crumb.more");
                }
                glib::Propagation::Stop
            }
            gtk4::gdk::Key::Up | gtk4::gdk::Key::Down => {
                let keys = ["crumb.home", "crumb.projects"];
                let focused = focused_name(content.upcast_ref());
                let current = focused
                    .as_deref()
                    .and_then(|name| {
                        keys.iter()
                            .position(|id| name == format!("focus:action:{id}"))
                    })
                    .unwrap_or(if key == gtk4::gdk::Key::Down {
                        0
                    } else {
                        keys.len() - 1
                    });
                let next = if key == gtk4::gdk::Key::Down {
                    (current + 1).min(keys.len() - 1)
                } else {
                    current.saturating_sub(1)
                };
                focus_named(
                    content.upcast_ref(),
                    &format!("focus:action:{}", keys[next]),
                );
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    popover.add_controller(controller);
}

pub struct PopoverHost {
    pub container: GtkBox,
    pub anchor_view: View,
    pub anchor_events: EventStream,
    pub outside_view: View,
    pub outside_events: EventStream,
    pub popover: Popover,
    pub content: GtkBox,
    pub item_views: Vec<View>,
    pub item_events: Vec<EventStream>,
    pub item_actions: Vec<ActionId>,
    pub open: bool,
    pub activation_count: u32,
    pub last_action: Option<ActionId>,
    pub options: ShowcaseOptions,
}

impl PopoverHost {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let direction = direction_to_text(options.direction);
        let anchor_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("view-options-anchor"),
                action_id: ActionId::new("view-options.open"),
                label: "View options".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Opens a non-modal popover".into()),
                direction: options.direction,
            }),
            options,
            1,
        );
        let anchor_events = anchor_view.user_events();
        let outside_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("open-terminal"),
                action_id: ActionId::new("files.open-terminal"),
                label: "Open terminal".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Host control after the popover in tab order".into()),
                direction: options.direction,
            }),
            options,
            1,
        );
        let outside_events = outside_view.user_events();

        let popover = Popover::new();
        popover.set_autohide(false);
        popover.set_parent(anchor_view.widget());
        let content = GtkBox::new(Orientation::Vertical, 6);
        content.set_direction(direction);
        content.set_widget_name("showcase:files:view-options-popover");
        super::style_popup(&popover, &content, options);
        content.append(&focusable_heading(
            "View options",
            "showcase:files:view-options-title",
        ));
        let mut item_views = Vec::new();
        let mut item_events = Vec::new();
        let item_actions = vec![
            ActionId::new("view-options.sort-name"),
            ActionId::new("view-options.sort-modified"),
        ];
        let labels = ["Sort by name", "Sort by modified"];
        for (index, label) in labels.iter().enumerate() {
            let view = legacy_view(
                ControlModel::Button(Button {
                    control_id: ControlId::new(format!("view-option-{index}")),
                    action_id: item_actions[index].clone(),
                    label: (*label).to_string(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: options.direction,
                }),
                options,
                1,
            );
            let events = view.user_events();
            content.append(view.widget());
            item_views.push(view);
            item_events.push(events);
        }
        popover.set_child(Some(&content));
        install_popover_host_keys(&popover, &content, &anchor_view, &outside_view);

        let container = card(8);
        container.append(&section_title("Popover · N5"));
        let row = GtkBox::new(
            if options.viewport == Viewport::Narrow || options.text_scale >= 200 {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
            8,
        );
        row.set_direction(direction);
        row.append(anchor_view.widget());
        row.append(outside_view.widget());
        container.append(&row);
        container.append(&caption_label(
            "Non-modal content: Tab leaves to the next host control; Escape closes and returns to the anchor.",
        ));

        Self {
            container,
            anchor_view,
            anchor_events,
            outside_view,
            outside_events,
            popover,
            content,
            item_views,
            item_events,
            item_actions,
            open: false,
            activation_count: 0,
            last_action: None,
            options: options.clone(),
        }
    }

    pub fn open_popover(&mut self) {
        self.popover.popup();
        self.open = true;
        let content_weak = self.content.downgrade();
        let item_actions = self.item_actions.clone();
        glib::idle_add_local_once(move || {
            let Some(content) = content_weak.upgrade() else {
                return;
            };
            if !focus_named(
                content.upcast_ref(),
                &format!("focus:action:{}", item_actions[0].as_str()),
            ) {
                focus_named(content.upcast_ref(), "showcase:files:view-options-title");
            }
        });
    }

    pub fn close_popover(&mut self, return_focus: bool) {
        self.popover.popdown();
        self.open = false;
        if return_focus {
            focus_named(self.anchor_view.widget(), "focus:action:view-options.open");
        }
    }

    pub fn outside_button(&self) -> GtkButton {
        find_named(
            self.outside_view.widget(),
            "focus:action:files.open-terminal",
        )
        .and_then(|widget| widget.downcast::<GtkButton>().ok())
        .expect("outside button")
    }

    pub fn anchor_button(&self) -> GtkButton {
        find_named(self.anchor_view.widget(), "focus:action:view-options.open")
            .and_then(|widget| widget.downcast::<GtkButton>().ok())
            .expect("anchor button")
    }

    pub fn item_button(&self, index: usize) -> GtkButton {
        let key = format!("focus:action:{}", self.item_actions[index].as_str());
        find_named(self.item_views[index].widget(), &key)
            .and_then(|widget| widget.downcast::<GtkButton>().ok())
            .expect("popover item button")
    }

    pub fn handle_events(&mut self) {
        self.open = self.popover.is_visible();
        let mut open_requested = false;
        while let Ok(_event) = self.anchor_events.try_recv() {
            open_requested = true;
        }
        let mut item_action = None;
        for stream in self.item_events.clone() {
            while let Ok(event) = stream.try_recv() {
                item_action = Some(event.action_id);
            }
        }
        while let Ok(_event) = self.outside_events.try_recv() {}
        if let Some(action) = item_action {
            self.activation_count += 1;
            self.last_action = Some(action);
            self.close_popover(true);
        } else if open_requested {
            if self.open {
                self.close_popover(true);
            } else {
                self.open_popover();
            }
        }
    }
}

fn install_popover_host_keys(popover: &Popover, content: &GtkBox, anchor: &View, outside: &View) {
    let content_weak = content.downgrade();
    let popover_weak = popover.downgrade();
    let anchor_weak = anchor.widget().downgrade();
    let outside_weak = outside.widget().downgrade();
    let controller = EventControllerKey::new();
    controller.set_propagation_phase(PropagationPhase::Capture);
    controller.connect_key_pressed(move |_, key, _, modifiers| {
        let Some(content) = content_weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        match key {
            gtk4::gdk::Key::Escape => {
                if let Some(popover) = popover_weak.upgrade() {
                    popover.popdown();
                }
                if let Some(anchor) = anchor_weak.upgrade() {
                    focus_named(&anchor, "focus:action:view-options.open");
                }
                glib::Propagation::Stop
            }
            gtk4::gdk::Key::Tab | gtk4::gdk::Key::ISO_Left_Tab => {
                let backward = key == gtk4::gdk::Key::ISO_Left_Tab
                    || modifiers.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
                let keys = [
                    "focus:action:view-options.sort-name",
                    "focus:action:view-options.sort-modified",
                ];
                let focused = focused_name(content.upcast_ref());
                let current = focused
                    .as_deref()
                    .and_then(|name| keys.iter().position(|key| name == *key));
                let next = match (backward, current) {
                    (false, Some(index)) if index + 1 < keys.len() => Some(index + 1),
                    (false, _) => None,
                    (true, Some(index)) if index > 0 => Some(index - 1),
                    (true, _) => None,
                };
                if let Some(next) = next {
                    focus_named(content.upcast_ref(), keys[next]);
                } else {
                    if let Some(popover) = popover_weak.upgrade() {
                        popover.popdown();
                    }
                    if let Some(outside) = outside_weak.upgrade() {
                        focus_named(&outside, "focus:action:files.open-terminal");
                    } else if let Some(anchor) = anchor_weak.upgrade() {
                        focus_named(&anchor, "focus:action:view-options.open");
                    }
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    popover.add_controller(controller);
}

pub struct MenuCommandSpec {
    pub action_id: ActionId,
    pub label: String,
    pub availability: Availability,
}

pub struct ContextMenuHost {
    pub popover: Option<Popover>,
    pub views: Vec<View>,
    pub events: Vec<EventStream>,
    pub command_specs: Vec<MenuCommandSpec>,
    pub open: bool,
    pub command_count: u32,
    pub last_command: Option<ActionId>,
    pub options: ShowcaseOptions,
    restore_key: Option<String>,
    search_root: GtkBox,
}

impl ContextMenuHost {
    pub fn new(options: &ShowcaseOptions, search_root: GtkBox) -> Self {
        Self {
            popover: None,
            views: Vec::new(),
            events: Vec::new(),
            command_specs: Vec::new(),
            open: false,
            command_count: 0,
            last_command: None,
            options: options.clone(),
            restore_key: None,
            search_root,
        }
    }

    pub fn open_with(
        &mut self,
        title: &str,
        commands: Vec<MenuCommandSpec>,
        parent: &gtk4::Widget,
        restore_key: Option<String>,
    ) {
        self.close(false);
        self.views.clear();
        self.events.clear();
        self.command_specs = commands;
        self.restore_key = restore_key;
        let popover = Popover::new();
        popover.set_autohide(false);
        popover.set_parent(parent);
        let content = GtkBox::new(Orientation::Vertical, 6);
        content.set_direction(direction_to_text(self.options.direction));
        content.set_widget_name("showcase:files:context-menu");
        super::style_popup(&popover, &content, &self.options);
        content.append(&focusable_heading(title, "showcase:files:menu-title"));
        let mut enabled_keys = Vec::new();
        for (index, spec) in self.command_specs.iter().enumerate() {
            let view = legacy_view(
                ControlModel::Button(Button {
                    control_id: ControlId::new(format!("menu-command-{index}")),
                    action_id: spec.action_id.clone(),
                    label: spec.label.clone(),
                    availability: spec.availability.clone(),
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: self.options.direction,
                }),
                &self.options,
                1,
            );
            let events = view.user_events();
            if matches!(spec.availability, Availability::Enabled) {
                enabled_keys.push(format!("focus:action:{}", spec.action_id.as_str()));
            }
            content.append(view.widget());
            self.views.push(view);
            self.events.push(events);
        }
        popover.set_child(Some(&content));

        let content_weak = content.downgrade();
        let popover_weak = popover.downgrade();
        let search_root = self.search_root.clone();
        let restore_key_for_keys = self.restore_key.clone();
        let enabled_for_keys = enabled_keys.clone();
        let controller = EventControllerKey::new();
        controller.set_propagation_phase(PropagationPhase::Capture);
        controller.connect_key_pressed(move |_, key, _, _| {
            let Some(content) = content_weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match key {
                gtk4::gdk::Key::Escape => {
                    if let Some(popover) = popover_weak.upgrade() {
                        popover.popdown();
                    }
                    if let Some(key) = &restore_key_for_keys {
                        focus_named(search_root.upcast_ref(), key);
                    }
                    glib::Propagation::Stop
                }
                gtk4::gdk::Key::Up | gtk4::gdk::Key::Down => {
                    if enabled_for_keys.is_empty() {
                        focus_named(content.upcast_ref(), "showcase:files:menu-title");
                        return glib::Propagation::Stop;
                    }
                    let focused = focused_name(content.upcast_ref());
                    let current = focused.as_deref().and_then(|name| {
                        enabled_for_keys.iter().position(|key| name == key.as_str())
                    });
                    let next = match (key == gtk4::gdk::Key::Down, current) {
                        (true, Some(index)) => (index + 1).min(enabled_for_keys.len() - 1),
                        (true, None) => 0,
                        (false, Some(index)) => index.saturating_sub(1),
                        (false, None) => enabled_for_keys.len() - 1,
                    };
                    focus_named(content.upcast_ref(), &enabled_for_keys[next]);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        popover.add_controller(controller);

        popover.popup();
        self.popover = Some(popover);
        self.open = true;
        let first_key = enabled_keys.first().cloned();
        let content_weak = content.downgrade();
        glib::idle_add_local_once(move || {
            let Some(content) = content_weak.upgrade() else {
                return;
            };
            if let Some(key) = first_key {
                if focus_named(content.upcast_ref(), &key) {
                    return;
                }
            }
            focus_named(content.upcast_ref(), "showcase:files:menu-title");
        });
    }

    pub fn close(&mut self, return_focus: bool) {
        if let Some(popover) = self.popover.take() {
            popover.popdown();
            popover.unparent();
        }
        self.open = false;
        if return_focus {
            if let Some(key) = &self.restore_key {
                focus_named(self.search_root.upcast_ref(), key);
            }
        }
    }

    pub fn view_for(&self, action: &ActionId) -> Option<&View> {
        self.command_specs
            .iter()
            .position(|spec| &spec.action_id == action)
            .and_then(|index| self.views.get(index))
    }

    pub fn handle_events(&mut self) {
        self.open = self
            .popover
            .as_ref()
            .is_some_and(|popover| popover.is_visible());
        let mut activated = None;
        for (index, stream) in self.events.iter().cloned().enumerate() {
            while let Ok(event) = stream.try_recv() {
                let spec = &self.command_specs[index];
                if matches!(spec.availability, Availability::Enabled) {
                    activated = Some(event.action_id);
                }
            }
        }
        if let Some(action) = activated {
            self.command_count += 1;
            self.last_command = Some(action);
            self.close(true);
        }
    }
}

pub struct DrawerHost {
    pub container: GtkBox,
    pub title: GtkBox,
    pub close_view: View,
    pub close_events: EventStream,
    pub body_scroll: ScrolledWindow,
    pub body: GtkBox,
    pub open: bool,
    pub open_count: u32,
    pub close_count: u32,
    source: GtkButton,
    fallback: GtkBox,
    options: ShowcaseOptions,
}

impl DrawerHost {
    pub fn new(
        options: &ShowcaseOptions,
        source: &GtkButton,
        fallback: &GtkBox,
        long_text: bool,
    ) -> Self {
        let direction = direction_to_text(options.direction);
        let container = GtkBox::new(Orientation::Vertical, 8);
        container.add_css_class("showcase-drawer");
        container.set_direction(direction);
        container.set_widget_name("showcase:files:drawer");
        container.set_visible(false);
        container.set_valign(gtk4::Align::Fill);
        if options.viewport == Viewport::Narrow || options.text_scale >= 200 {
            container.set_halign(gtk4::Align::Fill);
        } else {
            container.set_halign(gtk4::Align::End);
            container.set_size_request(360, -1);
        }

        let header = GtkBox::new(
            if options.viewport == Viewport::Narrow || options.text_scale >= 200 {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
            8,
        );
        header.set_direction(direction);
        header.set_widget_name("showcase:files:drawer-header");
        let title = focusable_heading("Details", "showcase:files:drawer-title");
        let close_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("drawer-close"),
                action_id: ActionId::new("drawer.close"),
                label: "Back to files".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: None,
                direction: options.direction,
            }),
            options,
            1,
        );
        let close_events = close_view.user_events();
        header.append(&title);
        header.append(close_view.widget());
        container.append(&header);

        let body_scroll = ScrolledWindow::new();
        body_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
        body_scroll.set_vexpand(true);
        body_scroll.set_hexpand(true);
        body_scroll.set_widget_name("showcase:files:drawer-scroll");
        let body = GtkBox::new(Orientation::Vertical, 8);
        body.set_direction(direction);
        body.set_widget_name("showcase:files:drawer-body");
        let note = if long_text {
            "This supplementary view is a host-composed drawer. Its content reflows into a single scrollable column at 360x640 with 200% text, keeping the title and back action visible above the scrolling body so neither is clipped or hidden."
        } else {
            "The drawer is a supplementary, non-modal host view. Its title receives focus on open and its back action mirrors Escape."
        };
        for (label, value) in [
            ("Name", "monthly-report.pdf"),
            ("Type", "PDF document"),
            ("Size", "2.4 MB"),
            ("Location", "/home/studio/Documents/Projects/Workspace"),
            ("Modified", "2026-12-18 14:20"),
            ("Permissions", "Read and write for this account"),
            ("Note", note),
        ] {
            let row = host_text_label(&format!("{label}: {value}"));
            row.set_widget_name("showcase:files:drawer-row");
            body.append(&row);
        }
        body_scroll.set_child(Some(&body));
        container.append(&body_scroll);

        let container_weak = container.downgrade();
        let controller = EventControllerKey::new();
        controller.set_propagation_phase(PropagationPhase::Capture);
        let source_for_keys = source.clone();
        let fallback_for_keys = fallback.clone();
        controller.connect_key_pressed(move |_, key, _, _| {
            if key != gtk4::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            if let Some(container) = container_weak.upgrade() {
                container.set_visible(false);
            }
            if source_for_keys.is_sensitive() && source_for_keys.is_focusable() {
                source_for_keys.grab_focus();
            } else {
                fallback_for_keys.grab_focus();
            }
            glib::Propagation::Stop
        });
        container.add_controller(controller);

        Self {
            container,
            title,
            close_view,
            close_events,
            body_scroll,
            body,
            open: false,
            open_count: 0,
            close_count: 0,
            source: source.clone(),
            fallback: fallback.clone(),
            options: options.clone(),
        }
    }

    pub fn open_drawer(&mut self) {
        self.container.set_visible(true);
        self.open = true;
        self.open_count += 1;
        let title = self.title.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(title) = title.upgrade() {
                title.grab_focus();
            }
        });
    }

    pub fn close_drawer(&mut self) {
        if !self.open {
            return;
        }
        self.container.set_visible(false);
        self.open = false;
        self.close_count += 1;
        if self.source.is_sensitive() && self.source.is_focusable() {
            self.source.grab_focus();
        } else {
            self.fallback.grab_focus();
        }
    }

    pub fn close_button(&self) -> GtkButton {
        find_named(self.close_view.widget(), "focus:action:drawer.close")
            .and_then(|widget| widget.downcast::<GtkButton>().ok())
            .expect("drawer close button")
    }

    pub fn handle_events(&mut self) {
        if self.open && !self.container.is_visible() {
            self.open = false;
            self.close_count += 1;
        }
        let mut close_requested = false;
        while let Ok(_event) = self.close_events.try_recv() {
            close_requested = true;
        }
        if close_requested && self.open {
            self.close_drawer();
        }
    }
}

pub struct DialogActionSpec {
    pub action_id: ActionId,
    pub label: String,
    pub primary: bool,
}

pub struct ConflictDialogHost {
    pub window: Option<Window>,
    pub content: Option<GtkBox>,
    pub views: Vec<View>,
    pub events: Vec<EventStream>,
    pub action_ids: Vec<ActionId>,
    pub open: bool,
    pub valid: bool,
    pub action_count: u32,
    pub last_action: Option<ActionId>,
    pub invalidations: u32,
    pub options: ShowcaseOptions,
    trigger: GtkButton,
    fallback: GtkBox,
    safe_action: ActionId,
    group: Option<WindowGroup>,
    original_group: Option<WindowGroup>,
    host: Option<Window>,
}

impl ConflictDialogHost {
    pub fn new(options: &ShowcaseOptions, trigger: GtkButton, fallback: GtkBox) -> Self {
        Self {
            window: None,
            content: None,
            views: Vec::new(),
            events: Vec::new(),
            action_ids: vec![
                ActionId::new("conflict.cancel"),
                ActionId::new("conflict.skip"),
                ActionId::new("conflict.replace"),
            ],
            open: false,
            valid: true,
            action_count: 0,
            last_action: None,
            invalidations: 0,
            options: options.clone(),
            trigger,
            fallback,
            safe_action: ActionId::new("conflict.cancel"),
            group: None,
            original_group: None,
            host: None,
        }
    }

    pub fn open_dialog(&mut self, host: &Window) {
        if self.open {
            return;
        }
        let window = Window::new();
        window.set_title(Some("Copy to Archive"));
        window.set_modal(true);
        window.set_destroy_with_parent(true);
        window.set_transient_for(Some(host));
        let size = if self.options.viewport == Viewport::Narrow {
            (320, 420)
        } else {
            (480, 300)
        };
        window.set_default_size(size.0, size.1);

        let original = host.group();
        let group = WindowGroup::new();
        group.add_window(host);
        group.add_window(&window);
        self.original_group = Some(original);
        self.group = Some(group);
        self.host = Some(host.clone());

        let content = GtkBox::new(Orientation::Vertical, 12);
        content.add_css_class("showcase-page");
        content.add_css_class(theme_class(self.options.theme));
        content.set_direction(direction_to_text(self.options.direction));
        content.add_css_class("showcase-content");
        content.set_size_request(size.0 - 32, size.1 - 40);
        content.set_widget_name("showcase:files:conflict-dialog");

        let heading = host_text_label("Replace existing file?");
        heading.add_css_class("showcase-header");
        content.append(&heading);
        content.append(&host_text_label(
            "monthly-report.pdf already exists in Archive. Choose how the host should proceed.",
        ));

        let actions = GtkBox::new(
            if self.options.viewport == Viewport::Narrow || self.options.text_scale >= 200 {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
            8,
        );
        actions.set_direction(direction_to_text(self.options.direction));
        content.append(&actions);

        let specs = [
            DialogActionSpec {
                action_id: ActionId::new("conflict.cancel"),
                label: "Cancel".into(),
                primary: false,
            },
            DialogActionSpec {
                action_id: ActionId::new("conflict.skip"),
                label: "Skip".into(),
                primary: false,
            },
            DialogActionSpec {
                action_id: ActionId::new("conflict.replace"),
                label: "Replace".into(),
                primary: true,
            },
        ];
        self.views.clear();
        self.events.clear();
        self.action_ids = specs.iter().map(|spec| spec.action_id.clone()).collect();
        let mut buttons = Vec::new();
        for (index, spec) in specs.iter().enumerate() {
            let view = legacy_view(
                ControlModel::Button(Button {
                    control_id: ControlId::new(format!("conflict-action-{index}")),
                    action_id: spec.action_id.clone(),
                    label: spec.label.clone(),
                    availability: Availability::Enabled,
                    status: BusinessStatus::Idle,
                    helper_text: None,
                    direction: self.options.direction,
                }),
                &self.options,
                1,
            );
            let events = view.user_events();
            let button = find_named(
                view.widget(),
                &format!("focus:action:{}", spec.action_id.as_str()),
            )
            .and_then(|widget| widget.downcast::<GtkButton>().ok())
            .expect("dialog action button");
            actions.append(view.widget());
            self.views.push(view);
            self.events.push(events);
            buttons.push(button);
        }

        let safe_button = buttons
            .iter()
            .find(|button| {
                button.widget_name() == format!("focus:action:{}", self.safe_action.as_str())
            })
            .cloned()
            .unwrap_or_else(|| buttons[0].clone());
        let safe_button_for_escape = safe_button.clone();
        let buttons_for_keys = buttons.clone();
        let controller = EventControllerKey::new();
        controller.set_propagation_phase(PropagationPhase::Capture);
        controller.connect_key_pressed(move |_, key, _, modifiers| match key {
            gtk4::gdk::Key::Escape => {
                safe_button_for_escape.emit_clicked();
                glib::Propagation::Stop
            }
            gtk4::gdk::Key::Tab | gtk4::gdk::Key::ISO_Left_Tab => {
                let enabled: Vec<&GtkButton> = buttons_for_keys
                    .iter()
                    .filter(|button| button.is_sensitive())
                    .collect();
                if enabled.is_empty() {
                    return glib::Propagation::Stop;
                }
                let current = enabled.iter().position(|button| button.has_focus());
                let backward = key == gtk4::gdk::Key::ISO_Left_Tab
                    || modifiers.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
                let next = match (backward, current) {
                    (false, Some(index)) => (index + 1) % enabled.len(),
                    (false, None) => 0,
                    (true, Some(index)) => (index + enabled.len() - 1) % enabled.len(),
                    (true, None) => enabled.len() - 1,
                };
                enabled[next].grab_focus();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        content.add_controller(controller);
        let focus_safe = safe_button.clone();
        let content_for_map = content.clone();
        content_for_map.connect_map(move |_| {
            focus_safe.grab_focus();
        });

        window.set_child(Some(&content));
        window.present();
        self.window = Some(window);
        self.content = Some(content);
        self.open = true;
    }

    pub fn close_dialog(&mut self, focus_source: bool) {
        if let Some(window) = self.window.take() {
            window.destroy();
        }
        self.content = None;
        self.views.clear();
        if let Some(host) = self.host.take() {
            match (self.original_group.take(), self.group.take()) {
                (Some(original), _) => original.add_window(&host),
                (None, Some(group)) => group.remove_window(&host),
                (None, None) => {}
            }
        }
        self.open = false;
        if focus_source {
            if self.trigger.is_sensitive() && self.trigger.is_focusable() {
                self.trigger.grab_focus();
            } else {
                self.fallback.grab_focus();
            }
        }
    }

    pub fn invalidate_target(&mut self) {
        self.invalidations += 1;
        self.valid = false;
        for button in self.buttons() {
            button.set_sensitive(false);
            button.set_focusable(false);
        }
        self.close_dialog(true);
    }

    pub fn reset_target(&mut self) {
        self.valid = true;
    }

    pub fn buttons(&self) -> Vec<GtkButton> {
        let Some(content) = &self.content else {
            return Vec::new();
        };
        self.action_ids
            .iter()
            .filter_map(|action| {
                find_named(
                    content.upcast_ref(),
                    &format!("focus:action:{}", action.as_str()),
                )
                .and_then(|widget| widget.downcast::<GtkButton>().ok())
            })
            .collect()
    }

    pub fn button(&self, action: &ActionId) -> Option<GtkButton> {
        let content = self.content.as_ref()?;
        find_named(
            content.upcast_ref(),
            &format!("focus:action:{}", action.as_str()),
        )
        .and_then(|widget| widget.downcast::<GtkButton>().ok())
    }

    pub fn safe_action(&self) -> &ActionId {
        &self.safe_action
    }

    pub fn handle_events(&mut self) {
        let mut action = None;
        for stream in self.events.clone() {
            while let Ok(event) = stream.try_recv() {
                if self.valid {
                    action = Some(event.action_id);
                }
            }
        }
        if let Some(action) = action {
            self.action_count += 1;
            self.last_action = Some(action);
            self.close_dialog(true);
        }
    }
}

pub struct FilesFixture {
    pub page: ScenarioPage,
    pub tabs: TabsHost,
    pub breadcrumb: BreadcrumbHost,
    pub filter: Field,
    pub filter_view: View,
    pub filter_events: EventStream,
    pub filter_caption: Label,
    pub all_items: Vec<CollectionItem>,
    pub collection: CollectionViewModel,
    pub collection_view: luwe_sdk_controls::ExtendedView,
    pub collection_events: ExtendedEventStream,
    pub list_view: View,
    pub grid_view: View,
    pub sort_view: View,
    pub list_events: EventStream,
    pub grid_events: EventStream,
    pub sort_events: EventStream,
    pub command_caption: Label,
    pub menu: ContextMenuHost,
    pub popover: PopoverHost,
    pub tooltip_label: Label,
    pub error_label: Label,
    pub details_view: View,
    pub details_events: EventStream,
    pub dialog_view: View,
    pub dialog_events: EventStream,
    pub drawer: DrawerHost,
    pub conflict: ConflictDialogHost,
    pub command_count: u32,
    applied_menu_commands: u32,
    pub last_command: Option<ActionId>,
    pub options: ShowcaseOptions,
    revisions: Vec<i64>,
}

impl FilesFixture {
    pub fn new(options: &ShowcaseOptions) -> Self {
        let page = ScenarioPage::new(options, "Files · Workspace");
        let tabs = TabsHost::new(options);
        let breadcrumb = BreadcrumbHost::new(options);
        let long = options.long_text;
        let direction = options.direction;

        let filter = Field {
            control_id: ControlId::new("file-filter"),
            action_id: ActionId::new("file-filter.apply"),
            name: "Filter by name".into(),
            unit: None,
            scope: None,
            value: Some(String::new()),
            availability: Availability::Enabled,
            helper_text: Some("Enter asks the host to filter the current directory.".into()),
            direction,
        };
        let filter_view = legacy_view(ControlModel::Field(filter.clone()), options, 1);
        let filter_events = filter_view.user_events();
        let filter_card = card(6);
        filter_card.append(&section_title("Current-directory filter · I1 / B4"));
        filter_card.append(filter_view.widget());
        let filter_caption = caption_label("Query: (none) · 3 items in Workspace");
        filter_caption.set_widget_name("showcase:files:filter-caption");
        filter_card.append(&filter_caption);

        let all_items = vec![
            CollectionItem {
                item_id: ItemId::new("a"),
                name: if long {
                    "monthly-report-with-a-very-long-descriptive-file-name-2026.pdf".into()
                } else {
                    "monthly-report.pdf".into()
                },
                details: Some("PDF document · 2.4 MB".into()),
                availability: Availability::Enabled,
            },
            CollectionItem {
                item_id: ItemId::new("b"),
                name: "monthly-summary.txt".into(),
                details: Some("Plain text · 18 KB".into()),
                availability: Availability::Enabled,
            },
            CollectionItem {
                item_id: ItemId::new("c"),
                name: "monthly-plan.txt".into(),
                details: Some("Plain text · 12 KB".into()),
                availability: Availability::Enabled,
            },
        ];
        let collection = CollectionViewModel {
            control_id: ControlId::new("files-collection"),
            name: "Workspace files".into(),
            direction,
            selection_action_id: ActionId::new("files.selection"),
            context_menu_action_id: Some(ActionId::new("files.menu")),
            items: all_items.clone(),
            selection_mode: SelectionMode::Multiple,
            selected_item_ids: vec![ItemId::new("a"), ItemId::new("b")],
            view_mode: ViewMode::List,
            sort_label: Some("Sorted by name ascending".into()),
            availability: Availability::Enabled,
            state: CollectionState::Ready,
        };
        let collection_view = extended_view(
            ExtendedControlModel::CollectionView(collection.clone()),
            options,
            1,
        );
        let collection_events = collection_view.user_events();
        let collection_card = card(8);
        collection_card.append(&section_title("Collection view · L2"));
        collection_card.append(collection_view.widget());

        let list_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("view-list"),
                action_id: ActionId::new("files.view-list"),
                label: "● List".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Confirmed,
                helper_text: Some("Current view".into()),
                direction,
            }),
            options,
            1,
        );
        let grid_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("view-grid"),
                action_id: ActionId::new("files.view-grid"),
                label: "Grid".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: None,
                direction,
            }),
            options,
            1,
        );
        let sort_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("sort-direction"),
                action_id: ActionId::new("files.sort-toggle"),
                label: "Sort: name ascending".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Host applies the next sort snapshot".into()),
                direction,
            }),
            options,
            1,
        );
        let list_events = list_view.user_events();
        let grid_events = grid_view.user_events();
        let sort_events = sort_view.user_events();

        let tooltip_label = host_text_label("Sort and view buttons use host snapshots only.");
        tooltip_label.set_widget_name("showcase:files:tooltip-label");
        tooltip_label.set_tooltip_text(Some(
            "Supplemental hint only; the visible label carries the full meaning.",
        ));
        let error_label = host_text_label(
            "Unavailable action reason: No permission for this location (always visible text).",
        );
        error_label.set_widget_name("showcase:files:error-reason");

        let view_controls = card(8);
        view_controls.append(&section_title("Tooltip · N6 and view controls · B1"));
        let stacked = options.viewport == Viewport::Narrow || options.text_scale >= 200;
        let controls_row = GtkBox::new(
            if stacked {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
            8,
        );
        controls_row.set_direction(direction_to_text(direction));
        controls_row.append(list_view.widget());
        controls_row.append(grid_view.widget());
        controls_row.append(sort_view.widget());
        view_controls.append(&controls_row);
        view_controls.append(&tooltip_label);
        view_controls.append(&error_label);

        let popover = PopoverHost::new(options);

        let details_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("details-open"),
                action_id: ActionId::new("files.details"),
                label: "Details".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Opens the supplementary drawer".into()),
                direction,
            }),
            options,
            1,
        );
        let details_events = details_view.user_events();
        let details_button = find_named(details_view.widget(), "focus:action:files.details")
            .and_then(|widget| widget.downcast::<GtkButton>().ok())
            .expect("details button");

        let dialog_view = legacy_view(
            ControlModel::Button(Button {
                control_id: ControlId::new("copy-archive"),
                action_id: ActionId::new("files.copy-archive"),
                label: "Copy to archive".into(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Opens a host modal conflict dialog".into()),
                direction,
            }),
            options,
            1,
        );
        let dialog_events = dialog_view.user_events();
        let dialog_trigger = find_named(dialog_view.widget(), "focus:action:files.copy-archive")
            .and_then(|widget| widget.downcast::<GtkButton>().ok())
            .expect("copy to archive button");

        let actions_card = card(8);
        actions_card.append(&section_title("Host actions · N10"));
        let actions_row = GtkBox::new(
            if stacked {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
            8,
        );
        actions_row.set_direction(direction_to_text(direction));
        actions_row.append(details_view.widget());
        actions_row.append(dialog_view.widget());
        actions_card.append(&actions_row);
        let command_caption = caption_label("Host command count: 0");
        command_caption.set_widget_name("showcase:files:command-caption");
        actions_card.append(&command_caption);

        let drawer = DrawerHost::new(options, &details_button, &page.heading, long);
        let conflict = ConflictDialogHost::new(options, dialog_trigger, page.heading.clone());
        let menu = ContextMenuHost::new(options, page.content.clone());

        page.content.append(&tabs.container);
        page.content.append(&breadcrumb.container);
        page.content.append(&filter_card);
        page.content.append(&collection_card);
        page.content.append(&view_controls);
        page.content.append(&popover.container);
        page.content.append(&actions_card);
        page.overlay.add_overlay(&drawer.container);
        page.content.append(&caption_label(
            "Files sample: the host owns results, sort/view snapshots, conflict choices and the drawer return path.",
        ));

        Self {
            page,
            tabs,
            breadcrumb,
            filter,
            filter_view,
            filter_events,
            filter_caption,
            all_items,
            collection,
            collection_view,
            collection_events,
            list_view,
            grid_view,
            sort_view,
            list_events,
            grid_events,
            sort_events,
            command_caption,
            menu,
            popover,
            tooltip_label,
            error_label,
            details_view,
            details_events,
            dialog_view,
            dialog_events,
            drawer,
            conflict,
            command_count: 0,
            applied_menu_commands: 0,
            last_command: None,
            options: options.clone(),
            revisions: vec![1, 1, 1, 1, 1],
        }
    }

    pub fn collection_revision(&mut self) -> i64 {
        self.revisions[0] += 1;
        self.revisions[0]
    }

    fn update_collection(&mut self) {
        let revision = self.collection_revision();
        let _ = self.collection_view.update(
            ExtendedControlModel::CollectionView(self.collection.clone()),
            self.options.tokens(),
            self.options.accessibility(),
            revision,
        );
    }

    fn update_view_buttons(&mut self) {
        let list_selected = self.collection.view_mode == ViewMode::List;
        self.revisions[1] += 1;
        let _ = self.list_view.update(
            ControlModel::Button(Button {
                control_id: ControlId::new("view-list"),
                action_id: ActionId::new("files.view-list"),
                label: if list_selected { "● List" } else { "List" }.into(),
                availability: Availability::Enabled,
                status: if list_selected {
                    BusinessStatus::Confirmed
                } else {
                    BusinessStatus::Idle
                },
                helper_text: list_selected.then(|| "Current view".to_string()),
                direction: self.options.direction,
            }),
            self.options.tokens(),
            self.options.accessibility(),
            self.revisions[1],
        );
        self.revisions[2] += 1;
        let _ = self.grid_view.update(
            ControlModel::Button(Button {
                control_id: ControlId::new("view-grid"),
                action_id: ActionId::new("files.view-grid"),
                label: if list_selected { "Grid" } else { "● Grid" }.into(),
                availability: Availability::Enabled,
                status: if list_selected {
                    BusinessStatus::Idle
                } else {
                    BusinessStatus::Confirmed
                },
                helper_text: (!list_selected).then(|| "Current view".to_string()),
                direction: self.options.direction,
            }),
            self.options.tokens(),
            self.options.accessibility(),
            self.revisions[2],
        );
        self.revisions[3] += 1;
        let _ = self.sort_view.update(
            ControlModel::Button(Button {
                control_id: ControlId::new("sort-direction"),
                action_id: ActionId::new("files.sort-toggle"),
                label: self
                    .collection
                    .sort_label
                    .clone()
                    .unwrap_or_else(|| "Sort".into()),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: Some("Host applies the next sort snapshot".into()),
                direction: self.options.direction,
            }),
            self.options.tokens(),
            self.options.accessibility(),
            self.revisions[3],
        );
    }

    fn apply_filter(&mut self, query: &str) {
        let query = query.trim();
        let filtered: Vec<CollectionItem> = if query.is_empty() {
            self.all_items.clone()
        } else {
            let needle = query.to_lowercase();
            self.all_items
                .iter()
                .filter(|item| item.name.to_lowercase().contains(&needle))
                .cloned()
                .collect()
        };
        if filtered.is_empty() {
            self.collection.items.clear();
            self.collection.selected_item_ids.clear();
            self.collection.state = CollectionState::Empty {
                text: format!("No matches for \"{query}\" in Workspace."),
            };
        } else {
            self.collection.items = filtered;
            let surviving: Vec<ItemId> = self
                .collection
                .items
                .iter()
                .filter(|item| self.collection.selected_item_ids.contains(&item.item_id))
                .map(|item| item.item_id.clone())
                .collect();
            self.collection.selected_item_ids = surviving;
            self.collection.state = CollectionState::Ready;
        }
        self.filter_caption.set_text(&format!(
            "Query: {} · {} items in Workspace",
            if query.is_empty() { "(none)" } else { query },
            self.collection.items.len()
        ));
        self.update_collection();
    }

    fn open_menu_for(&mut self, origin: MenuOrigin, target: MenuTarget) {
        let (title, specs) = menu_specs(&self.collection, &origin, &target);
        let restore = match &origin {
            MenuOrigin::Item(id) => Some(format!("focus:collection-item:{}", id.as_str())),
            MenuOrigin::Collection => focused_name(self.page.content.upcast_ref())
                .filter(|name| {
                    name.starts_with("focus:collection-item:") || name == "focus:heading"
                })
                .or_else(|| Some("showcase:page-heading".to_string())),
        };
        let parent = self.collection_view.widget().clone();
        self.menu.open_with(&title, specs, &parent, restore);
    }

    fn apply_command(&mut self, action: &ActionId) {
        self.command_count += 1;
        self.last_command = Some(action.clone());
        self.command_caption.set_text(&format!(
            "Host command count: {} · last {}",
            self.command_count,
            action.as_str()
        ));
    }

    pub fn open_drawer(&mut self) {
        self.drawer.open_drawer();
    }

    pub fn open_conflict_dialog(&mut self) {
        let root = self.page.stage.root();
        let Some(window) = root.and_then(|root| root.downcast::<Window>().ok()) else {
            return;
        };
        self.conflict.open_dialog(&window);
    }

    pub fn collection_focus(&self, item_id: &str) -> bool {
        focus_named(
            self.collection_view.widget(),
            &format!("focus:collection-item:{item_id}"),
        )
    }
}

fn menu_specs(
    collection: &CollectionViewModel,
    origin: &MenuOrigin,
    target: &MenuTarget,
) -> (String, Vec<MenuCommandSpec>) {
    let title = match (origin, target) {
        (MenuOrigin::Item(id), MenuTarget::Items(items)) if items.len() == 1 => collection
            .items
            .iter()
            .find(|item| &item.item_id == id)
            .map(|item| item.name.clone())
            .unwrap_or_else(|| "Item".into()),
        (_, MenuTarget::Items(items)) => format!("{} selected items", items.len()),
        _ => "Workspace directory".into(),
    };
    let specs = vec![
        MenuCommandSpec {
            action_id: ActionId::new("files.copy"),
            label: "Copy".into(),
            availability: Availability::Enabled,
        },
        MenuCommandSpec {
            action_id: ActionId::new("files.move-trash"),
            label: "Move to Trash".into(),
            availability: Availability::Enabled,
        },
        MenuCommandSpec {
            action_id: ActionId::new("files.delete"),
            label: "Delete permanently".into(),
            availability: Availability::Disabled {
                reason: "No permission for this location".into(),
            },
        },
    ];
    (title, specs)
}

impl ShowcaseFixture for FilesFixture {
    fn stage(&self) -> &GtkBox {
        &self.page.stage
    }

    fn handle_pending_events(&mut self) {
        self.tabs.handle_events();
        self.breadcrumb.handle_events();
        self.popover.handle_events();
        self.menu.handle_events();
        self.drawer.handle_events();
        self.conflict.handle_events();

        while self.details_events.try_recv().is_ok() {
            self.drawer.open_drawer();
        }
        while self.dialog_events.try_recv().is_ok() {
            if self.conflict.valid {
                self.open_conflict_dialog();
            }
        }
        while let Ok(event) = self.filter_events.try_recv() {
            if let luwe_sdk_controls::UserEventKind::FieldEditRequested { value } = event.kind {
                self.apply_filter(&value);
            }
        }
        while let Ok(event) = self.collection_events.try_recv() {
            match event.kind {
                ExtendedUserEventKind::CollectionSelectionRequested {
                    selected_item_ids, ..
                } => {
                    self.collection.selected_item_ids = selected_item_ids;
                    self.update_collection();
                }
                ExtendedUserEventKind::CollectionMenuRequested { origin, target } => {
                    self.open_menu_for(origin, target);
                }
                _ => {}
            }
        }
        let mut view_change: Option<ViewMode> = None;
        while let Ok(_event) = self.list_events.try_recv() {
            view_change = Some(ViewMode::List);
        }
        while let Ok(_event) = self.grid_events.try_recv() {
            view_change = Some(ViewMode::Grid);
        }
        let mut sort_toggle = false;
        while let Ok(_event) = self.sort_events.try_recv() {
            sort_toggle = true;
        }
        if let Some(view_mode) = view_change {
            self.collection.view_mode = view_mode;
            self.update_collection();
            self.update_view_buttons();
        }
        if sort_toggle {
            let mut reversed = self.all_items.clone();
            reversed.reverse();
            let descending = self
                .collection
                .sort_label
                .as_deref()
                .map(|label| !label.contains("descending"))
                .unwrap_or(true);
            let filtered: Vec<CollectionItem> = reversed
                .into_iter()
                .filter(|item| {
                    self.collection
                        .items
                        .iter()
                        .any(|visible| visible.item_id == item.item_id)
                })
                .collect();
            self.collection.items = filtered;
            self.collection.selected_item_ids = self
                .collection
                .items
                .iter()
                .filter(|item| self.collection.selected_item_ids.contains(&item.item_id))
                .map(|item| item.item_id.clone())
                .collect();
            self.collection.sort_label = Some(if descending {
                "Sorted by name descending".into()
            } else {
                "Sorted by name ascending".into()
            });
            self.update_collection();
            self.update_view_buttons();
        }
        if self.menu.command_count > self.applied_menu_commands {
            self.applied_menu_commands = self.menu.command_count;
            if let Some(action) = self.menu.last_command.clone() {
                self.apply_command(&action);
            }
        }
    }
}
