use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvError, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use gtk4::accessible::{AccessibleExtManual, Property, State};
use gtk4::prelude::*;
use gtk4::{
    AccessibleTristate, Box as GtkBox, Button as GtkButton, CssProvider, Entry, EventControllerKey,
    Label, ListBox, Orientation, TextDirection,
};

use crate::error::{Error, ErrorCode, Result};
use crate::model::{
    AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus,
    ConfirmationDialog, ControlModel, Direction, DisplayTokens, Field, MessageBar, MessageSeverity,
    NavigationGroup, SelectionList, Switch, Theme,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserEventKind {
    Activated,
    SelectionRequested { value: String },
    SwitchRequested { desired: bool },
    FieldEditRequested { value: String },
}

/// User intention delivered to the host. Carries the revision that was bound
/// when the user acted; the SDK never mutates host-owned state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserEvent {
    pub model_revision: i64,
    pub action_id: ActionId,
    pub kind: UserEventKind,
}

/// Clonable event stream. A single consumer should call `recv`/`try_recv`.
#[derive(Clone)]
pub struct EventStream {
    receiver: Arc<Mutex<Receiver<UserEvent>>>,
}

impl EventStream {
    fn new(receiver: Receiver<UserEvent>) -> Self {
        Self {
            receiver: Arc::new(Mutex::new(receiver)),
        }
    }

    pub fn recv(&self) -> std::result::Result<UserEvent, RecvError> {
        self.lock().recv()
    }

    pub fn try_recv(&self) -> std::result::Result<UserEvent, TryRecvError> {
        self.lock().try_recv()
    }

    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> std::result::Result<UserEvent, RecvTimeoutError> {
        self.lock().recv_timeout(timeout)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Receiver<UserEvent>> {
        self.receiver
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

#[derive(Debug)]
pub(crate) struct ViewCore {
    model: ControlModel,
    tokens: DisplayTokens,
    accessibility: AccessibilityPreferences,
    revision: i64,
    sender: mpsc::Sender<UserEvent>,
}

impl ViewCore {
    pub(crate) fn bind(
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        revision: i64,
        sender: mpsc::Sender<UserEvent>,
    ) -> Result<Self> {
        if revision < 0 {
            return Err(Error::new(
                ErrorCode::InvalidArgument,
                "initial model_revision must be a non-negative integer",
            ));
        }
        model.validate()?;
        Ok(Self {
            model,
            tokens,
            accessibility,
            revision,
            sender,
        })
    }

    pub(crate) fn update(
        &mut self,
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        revision: i64,
    ) -> Result<()> {
        if revision <= self.revision {
            return Err(Error::new(
                ErrorCode::InvalidArgument,
                "model_revision must strictly increase",
            ));
        }
        model.validate()?;
        self.model = model;
        self.tokens = tokens;
        self.accessibility = accessibility;
        self.revision = revision;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn model(&self) -> &ControlModel {
        &self.model
    }

    #[cfg(test)]
    pub(crate) fn revision(&self) -> i64 {
        self.revision
    }

    pub(crate) fn emit(&self, action_id: &ActionId, kind: UserEventKind) {
        if !self.model.action_enabled(action_id) {
            return;
        }
        let _ = self.sender.send(UserEvent {
            model_revision: self.revision,
            action_id: action_id.clone(),
            kind,
        });
    }
}

/// Controls entry point.
pub struct Control;

impl Control {
    /// Creates a GTK view for the given model. `model_revision` must be a
    /// non-negative integer; subsequent updates must strictly increase it.
    pub fn bind(
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
    ) -> Result<View> {
        if !gtk4::is_initialized() {
            return Err(Error::new(
                ErrorCode::ResourceUnavailable,
                "GTK 4 is not initialized",
            ));
        }
        let (sender, receiver) = mpsc::channel();
        let core = ViewCore::bind(model, tokens, accessibility, model_revision, sender)?;
        install_css();
        let state = Arc::new(Mutex::new(core));
        let root = GtkBox::new(Orientation::Vertical, 8);
        let modal: ModalRef = Rc::new(RefCell::new(ModalState::default()));
        let initial_dialog = matches!(
            state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .model,
            ControlModel::ConfirmationDialog(_)
        );
        if !initial_dialog {
            render(&root, &state, &modal, false);
        }
        // Any view can switch to a confirmation before or after it is mounted,
        // so every view installs the map hook. The weak root keeps the handler
        // from owning the widget that owns the handler.
        let mounted = root.downgrade();
        let shared = Arc::clone(&state);
        let pending = Rc::clone(&modal);
        root.connect_map(move |_| {
            if let Some(root) = mounted.upgrade() {
                present_dialog(&root, &shared, &pending);
            }
        });
        Ok(View {
            root,
            state,
            events: EventStream::new(receiver),
            modal,
        })
    }
}

#[derive(Default)]
struct ModalState {
    window: Option<gtk4::Window>,
    /// Window group that scopes the modal grab to the originating host.
    group: Option<gtk4::WindowGroup>,
    host: Option<gtk4::Window>,
    /// Group the host belonged to before the dialog moved it, restored on close.
    original_group: Option<gtk4::WindowGroup>,
    /// Focus key of the control that opened the confirmation (C-31 trigger).
    trigger_focus: Option<String>,
}

type ModalRef = Rc<RefCell<ModalState>>;

/// A bound control view. Owns its GTK widget tree and user-event stream.
pub struct View {
    root: GtkBox,
    state: Arc<Mutex<ViewCore>>,
    events: EventStream,
    modal: ModalRef,
}

impl View {
    /// Applies a new host model. Equal or decreasing revisions are rejected and
    /// leave the previous model, revision and presentation untouched.
    pub fn update(
        &mut self,
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
    ) -> Result<()> {
        let previous_was_dialog = matches!(self.model(), ControlModel::ConfirmationDialog(_));
        let focused_key = find_focused_key(&self.root);
        {
            let mut state = self.lock();
            state.update(model, tokens, accessibility, model_revision)?;
        }
        if matches!(self.model(), ControlModel::ConfirmationDialog(_)) {
            if !previous_was_dialog {
                self.modal.borrow_mut().trigger_focus = focused_key;
            }
            if self.root.is_mapped() {
                refresh_dialog(&self.root, &self.state, &self.modal);
            }
            return Ok(());
        }
        close_dialog(&self.modal);
        render(&self.root, &self.state, &self.modal, previous_was_dialog);
        Ok(())
    }

    pub fn user_events(&self) -> EventStream {
        self.events.clone()
    }

    pub fn widget(&self) -> &gtk4::Widget {
        self.root.upcast_ref()
    }

    /// Returns the currently bound model (readback for the host and tests).
    pub fn model(&self) -> ControlModel {
        self.lock().model.clone()
    }

    pub fn model_revision(&self) -> i64 {
        self.lock().revision
    }

    /// Releases the view; equivalent to dropping it in Rust.
    pub fn destroy(self) {}

    fn lock(&self) -> std::sync::MutexGuard<'_, ViewCore> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

impl Drop for View {
    fn drop(&mut self) {
        close_dialog(&self.modal);
    }
}

/// Presents the confirmation in a real modal window that is transient for the
/// host window and scoped to it, so GTK blocks input to that host's background
/// without touching other hosts.
fn present_dialog(root: &GtkBox, state: &Arc<Mutex<ViewCore>>, modal: &ModalRef) {
    if modal.borrow().window.is_some() {
        return;
    }
    refresh_dialog(root, state, modal);
}

fn refresh_dialog(root: &GtkBox, state: &Arc<Mutex<ViewCore>>, modal: &ModalRef) {
    let (model, tokens, accessibility, title) = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        match &core.model {
            ControlModel::ConfirmationDialog(dialog) => (
                core.model.clone(),
                core.tokens.clone(),
                core.accessibility.clone(),
                dialog.title.clone(),
            ),
            _ => return,
        }
    };
    let host = root
        .root()
        .and_then(|candidate| candidate.downcast::<gtk4::Window>().ok());
    let existing = modal.borrow().window.clone();
    let (window, created) = match existing {
        Some(window) => (window, false),
        None => {
            let window = gtk4::Window::new();
            window.set_modal(true);
            window.set_destroy_with_parent(true);
            window.add_css_class("luwe-dialog-window");
            modal.borrow_mut().window = Some(window.clone());
            (window, true)
        }
    };
    if created {
        // GTK applies a modal grab per window group, and a host left in the
        // application default group shares it with every other plain window.
        // Isolating the host scopes the grab to it. Both the transient parent
        // and the group membership are set once: reassigning the transient
        // parent unregisters the window from its group and drops the grab, so a
        // refresh must leave them alone or the second confirmation on the same
        // host would stop being modal.
        window.set_transient_for(host.as_ref());
        if let Some(host) = &host {
            // Read the host's group before moving it: afterwards it reports the
            // new one and the original would be lost.
            let original = host.group();
            let group = gtk4::WindowGroup::new();
            group.add_window(host);
            group.add_window(&window);
            let mut state = modal.borrow_mut();
            state.original_group = Some(original);
            state.group = Some(group);
            state.host = Some(host.clone());
        }
    }
    window.set_title(Some(&title));
    // The dialog lives in another window, so it must receive the same
    // presentation policy as the view it was opened from (M-7/C-27, AC-52).
    let content = GtkBox::new(Orientation::Vertical, 0);
    apply_presentation(&content, &model, &tokens, &accessibility);
    content.append(&build_content(&model, state));
    // GTK 4 does not inherit direction down the tree, so the window carries it
    // too; otherwise the dialog chrome stays LTR in an RTL host (AC-52).
    window.set_direction(content.direction());
    window.set_child(Some(&content));
    if created {
        window.present();
    } else {
        // Only the first presentation may request activation. Presenting an
        // already-visible dialog again activates it and takes the keyboard focus
        // away from whatever the user is working in, so a refresh keeps the
        // existing grab and restores focus inside the frame with grab_focus,
        // which does not activate the window.
        focus_first_action(&content);
    }
}

fn focus_first_action(root: &impl IsA<gtk4::Widget>) {
    fn walk(widget: &gtk4::Widget) -> bool {
        if let Ok(button) = widget.clone().downcast::<gtk4::Button>() {
            if button.is_sensitive() {
                button.grab_focus();
                return true;
            }
        }
        let mut child = widget.first_child();
        while let Some(candidate) = child {
            if walk(&candidate) {
                return true;
            }
            child = candidate.next_sibling();
        }
        false
    }
    walk(root.as_ref());
}

fn close_dialog(modal: &ModalRef) {
    let (window, group, host, original_group) = {
        let mut state = modal.borrow_mut();
        (
            state.window.take(),
            state.group.take(),
            state.host.take(),
            state.original_group.take(),
        )
    };
    if let Some(window) = window {
        window.destroy();
    }
    if let Some(host) = host {
        // Moving the host back to the group it came from also leaves the
        // dialog's group, so the SDK stops owning the host's window boundary
        // without changing how the host groups with the rest of the session.
        match (original_group, group) {
            (Some(original), _) => original.add_window(&host),
            (None, Some(group)) => group.remove_window(&host),
            (None, None) => {}
        }
    }
}

const FOCUS_HEADING: &str = "focus:heading";

fn focus_key(role: &str, id: &str) -> String {
    format!("focus:{role}:{id}")
}

fn find_focused_key(root: &GtkBox) -> Option<String> {
    fn walk(widget: &gtk4::Widget) -> Option<String> {
        if widget.has_focus() {
            let name = widget.widget_name().to_string();
            return (!name.is_empty()).then_some(name);
        }
        let mut child = widget.first_child();
        while let Some(candidate) = child {
            if let Some(found) = walk(&candidate) {
                return Some(found);
            }
            child = candidate.next_sibling();
        }
        None
    }
    walk(root.upcast_ref())
}

fn find_widget_by_name(root: &GtkBox, name: &str) -> Option<gtk4::Widget> {
    fn walk(widget: &gtk4::Widget, name: &str) -> Option<gtk4::Widget> {
        if widget.widget_name() == name {
            return Some(widget.clone());
        }
        let mut child = widget.first_child();
        while let Some(candidate) = child {
            if let Some(found) = walk(&candidate, name) {
                return Some(found);
            }
            child = candidate.next_sibling();
        }
        None
    }
    walk(root.upcast_ref(), name)
}

fn restore_focus(root: &GtkBox, key: &str) -> bool {
    match find_widget_by_name(root, key) {
        Some(widget) if widget.is_sensitive() && widget.is_focusable() => widget.grab_focus(),
        _ => false,
    }
}

fn render(
    root: &GtkBox,
    state: &Arc<Mutex<ViewCore>>,
    modal: &ModalRef,
    previous_was_dialog: bool,
) {
    let (model, tokens, accessibility) = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        (
            core.model.clone(),
            core.tokens.clone(),
            core.accessibility.clone(),
        )
    };
    // The tree is rebuilt on every update, so remember where focus was and
    // re-target the equivalent widget afterwards instead of dropping it.
    let focused_key = find_focused_key(root);
    while let Some(child) = root.first_child() {
        root.remove(&child);
    }
    apply_presentation(root, &model, &tokens, &accessibility);
    let content = build_content(&model, state);
    root.append(&content);
    let trigger = if previous_was_dialog {
        modal.borrow_mut().trigger_focus.take()
    } else {
        None
    };
    // A rebuilt widget only accepts focus once GTK has realized and mapped it,
    // so hand focus back from an idle callback instead of synchronously.
    let had_focus = focused_key.is_some();
    let configured = root.clone();
    gtk4::glib::idle_add_local_once(move || {
        // C-31: prefer the control that opened the confirmation; if it is gone
        // or no longer usable, fall back to the visible heading.
        if previous_was_dialog {
            if let Some(key) = trigger.as_deref() {
                if restore_focus(&configured, key) {
                    return;
                }
            }
            restore_focus(&configured, FOCUS_HEADING);
            return;
        }
        if let Some(key) = focused_key.as_deref() {
            if restore_focus(&configured, key) {
                return;
            }
        }
        if had_focus {
            restore_focus(&configured, FOCUS_HEADING);
        }
    });
}

fn apply_presentation(
    root: &GtkBox,
    model: &ControlModel,
    tokens: &DisplayTokens,
    accessibility: &AccessibilityPreferences,
) {
    for class in ["luwe-light", "luwe-dark", "luwe-hc", "luwe-reduced-motion"] {
        root.remove_css_class(class);
    }
    root.add_css_class(match tokens.theme {
        Theme::Light => "luwe-light",
        Theme::Dark => "luwe-dark",
        Theme::HighContrast => "luwe-hc",
    });
    if accessibility.reduced_motion {
        root.add_css_class("luwe-reduced-motion");
    }
    root.set_direction(match model.direction() {
        Direction::Ltr => TextDirection::Ltr,
        Direction::Rtl => TextDirection::Rtl,
    });
    let name = model_accessible_name(model);
    root.update_property(&[Property::Label(&name)]);
}

fn model_accessible_name(model: &ControlModel) -> String {
    match model {
        ControlModel::NavigationGroup(model) => model.name.clone(),
        ControlModel::Button(model) => model.label.clone(),
        ControlModel::SelectionList(model) => model.name.clone(),
        ControlModel::Switch(model) => model.label.clone(),
        ControlModel::Field(model) => model.name.clone(),
        ControlModel::MessageBar(model) => model.status_title.clone(),
        ControlModel::ConfirmationDialog(model) => model.title.clone(),
    }
}

fn build_content(model: &ControlModel, state: &Arc<Mutex<ViewCore>>) -> GtkBox {
    match model {
        ControlModel::NavigationGroup(model) => build_navigation(model, state),
        ControlModel::Button(model) => build_button(model, state),
        ControlModel::SelectionList(model) => build_selection(model, state),
        ControlModel::Switch(model) => build_switch(model, state),
        ControlModel::Field(model) => build_field(model, state),
        ControlModel::MessageBar(model) => build_message_bar(model, state),
        ControlModel::ConfirmationDialog(model) => build_confirmation(model, state),
    }
}

fn emit(state: &Arc<Mutex<ViewCore>>, action: &ActionId, kind: UserEventKind) {
    let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
    core.emit(action, kind);
}

fn text_label(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label
}

fn helper_label(text: &str) -> Label {
    let label = text_label(text);
    label.add_css_class("luwe-secondary");
    label
}

fn availability_reason(availability: &Availability) -> Option<&str> {
    match availability {
        Availability::Enabled => None,
        Availability::Disabled { reason } | Availability::ReadOnly { reason } => Some(reason),
    }
}

/// A focusable heading. C-28/C-31 use the group or dialog title as the focus
/// fallback when the previously focused node is gone.
fn heading_label(text: &str) -> GtkBox {
    // GtkLabel cannot take focus in GTK 4; a focusable box that carries the
    // heading text is the smallest container that accepts focus.
    let heading = GtkBox::new(Orientation::Horizontal, 0);
    heading.set_focusable(true);
    heading.add_css_class("luwe-heading");
    heading.set_accessible_role(gtk4::AccessibleRole::Heading);
    heading.append(&text_label(text));
    heading.set_widget_name(FOCUS_HEADING);
    heading.update_property(&[Property::Label(text)]);
    heading
}

fn build_button(model: &crate::model::Button, state: &Arc<Mutex<ViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    let button = GtkButton::with_label(&model.label);
    button.set_widget_name(&focus_key("action", model.action_id.as_str()));
    button.set_sensitive(matches!(model.availability, Availability::Enabled));
    if let Some(reason) = availability_reason(&model.availability) {
        button.set_tooltip_text(Some(reason));
        button.update_property(&[Property::Description(reason)]);
        container.append(&helper_label(reason));
    }
    button.update_property(&[Property::Label(&model.label)]);
    if let Some(text) = status_text(&model.status) {
        container.append(&helper_label(&text));
    }
    if let Some(helper) = &model.helper_text {
        container.append(&helper_label(helper));
    }
    let action = model.action_id.clone();
    let shared = Arc::clone(state);
    button.connect_clicked(move |_| {
        emit(&shared, &action, UserEventKind::Activated);
    });
    container.append(&button);
    container
}

fn build_switch(model: &Switch, state: &Arc<Mutex<ViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    let state_text = if model.checked { "On" } else { "Off" };
    let button = GtkButton::with_label(&format!("{}: {state_text}", model.label));
    button.set_widget_name(&focus_key("action", model.action_id.as_str()));
    button.add_css_class("luwe-switch");
    if model.checked {
        button.add_css_class("luwe-on");
    }
    button.set_sensitive(matches!(model.availability, Availability::Enabled));
    button.update_property(&[Property::Label(&model.label)]);
    button.update_state(&[State::Checked(if model.checked {
        AccessibleTristate::True
    } else {
        AccessibleTristate::False
    })]);
    if let Some(reason) = availability_reason(&model.availability) {
        button.set_tooltip_text(Some(reason));
        button.update_property(&[Property::Description(reason)]);
        container.append(&helper_label(reason));
    }
    if let Some(text) = status_text(&model.status) {
        container.append(&helper_label(&text));
    }
    if let Some(helper) = &model.helper_text {
        container.append(&helper_label(helper));
    }
    let action = model.action_id.clone();
    let desired = !model.checked;
    let shared = Arc::clone(state);
    button.connect_clicked(move |_| {
        emit(&shared, &action, UserEventKind::SwitchRequested { desired });
    });
    container.append(&button);
    container
}

fn build_selection(model: &SelectionList, state: &Arc<Mutex<ViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.append(&heading_label(&model.name));
    let list = ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::Single);
    let enabled = matches!(model.availability, Availability::Enabled);
    list.set_sensitive(enabled);
    for option in &model.options {
        let row = gtk4::ListBoxRow::new();
        let marker = if model.selected.as_deref() == Some(option.value.as_str()) {
            "\u{2022} "
        } else {
            ""
        };
        let content = GtkBox::new(Orientation::Vertical, 0);
        content.append(&text_label(&format!("{marker}{}", option.label)));
        row.set_widget_name(&focus_key("option", &option.value));
        row.update_property(&[Property::Label(&option.label)]);
        if let Some(reason) = &option.disabled_reason {
            content.append(&helper_label(reason));
            row.update_property(&[Property::Description(reason)]);
            row.set_sensitive(false);
        }
        row.set_child(Some(&content));
        list.append(&row);
    }
    if let Some(selected) = &model.selected {
        let key = focus_key("option", selected);
        let mut current = list.row_at_index(0);
        while let Some(row) = current {
            if row.widget_name() == key {
                list.select_row(Some(&row));
                break;
            }
            current = row
                .next_sibling()
                .and_then(|widget| widget.downcast::<gtk4::ListBoxRow>().ok());
        }
    }
    let action = model.action_id.clone();
    let shared = Arc::clone(state);
    list.connect_row_selected(move |_, row| {
        if let Some(row) = row {
            let name = row.widget_name().to_string();
            if let Some(value) = name.strip_prefix("focus:option:") {
                emit(
                    &shared,
                    &action,
                    UserEventKind::SelectionRequested {
                        value: value.to_string(),
                    },
                );
            }
        }
    });
    container.append(&list);
    if let Some(reason) = availability_reason(&model.availability) {
        container.append(&helper_label(reason));
    }
    if let Some(helper) = &model.helper_text {
        container.append(&helper_label(helper));
    }
    container
}

fn build_field(model: &Field, state: &Arc<Mutex<ViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    let mut heading = model.name.clone();
    if let Some(unit) = &model.unit {
        heading.push_str(&format!(" ({unit})"));
    }
    container.append(&heading_label(&heading));
    if let Some(scope) = &model.scope {
        container.append(&helper_label(scope));
    }
    match &model.availability {
        Availability::Enabled => {
            let entry = Entry::new();
            entry.set_widget_name(&focus_key("action", model.action_id.as_str()));
            entry.set_text(model.value.as_deref().unwrap_or(""));
            entry.update_property(&[Property::Label(&model.name)]);
            let action = model.action_id.clone();
            let shared = Arc::clone(state);
            entry.connect_activate(move |entry| {
                emit(
                    &shared,
                    &action,
                    UserEventKind::FieldEditRequested {
                        value: entry.text().to_string(),
                    },
                );
            });
            container.append(&entry);
        }
        Availability::ReadOnly { reason } => {
            container.append(&text_label(model.value.as_deref().unwrap_or("")));
            container.append(&helper_label(&format!("Read-only: {reason}")));
        }
        Availability::Disabled { reason } => {
            let entry = Entry::new();
            entry.set_widget_name(&focus_key("action", model.action_id.as_str()));
            entry.set_text(model.value.as_deref().unwrap_or(""));
            entry.set_sensitive(false);
            container.append(&entry);
            container.append(&helper_label(reason));
        }
    }
    if let Some(helper) = &model.helper_text {
        container.append(&helper_label(helper));
    }
    container
}

fn build_navigation(model: &NavigationGroup, state: &Arc<Mutex<ViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.add_css_class("luwe-navigation");
    container.append(&heading_label(&model.name));
    let list = ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    for item in &model.items {
        let row = gtk4::ListBoxRow::new();
        let row_content = GtkBox::new(Orientation::Horizontal, 4);
        let current = model.current.as_ref() == Some(&item.target_id);
        if current {
            row_content.add_css_class("luwe-current");
        }
        let marker = if current { "\u{2022} " } else { "" };
        row_content.append(&text_label(&format!("{marker}{}", item.label)));
        row.set_child(Some(&row_content));
        row.set_widget_name(&focus_key("action", item.target_id.as_str()));
        row.set_activatable(matches!(item.availability, Availability::Enabled));
        row.set_sensitive(matches!(item.availability, Availability::Enabled));
        if let Some(reason) = availability_reason(&item.availability) {
            row.set_tooltip_text(Some(reason));
            row.update_property(&[Property::Description(reason)]);
        }
        let action = item.target_id.clone();
        let shared = Arc::clone(state);
        row.connect_activate(move |_| {
            emit(&shared, &action, UserEventKind::Activated);
        });
        list.append(&row);
    }
    container.append(&list);
    container
}

fn build_message_bar(model: &MessageBar, state: &Arc<Mutex<ViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.add_css_class("luwe-message-bar");
    container.add_css_class(match model.severity {
        MessageSeverity::Info => "luwe-info",
        MessageSeverity::Success => "luwe-success",
        MessageSeverity::Warning => "luwe-warning",
        MessageSeverity::Error => "luwe-error",
    });
    container.append(&heading_label(&model.status_title));
    container.append(&helper_label(&model.body));
    if let Some(action) = &model.action {
        container.append(&build_action_button(action, state));
    }
    container
}

fn build_action_button(action: &ActionSpec, state: &Arc<Mutex<ViewCore>>) -> GtkButton {
    let button = GtkButton::with_label(&action.label);
    button.set_widget_name(&focus_key("action", action.id.as_str()));
    button.set_sensitive(matches!(action.availability, Availability::Enabled));
    if action.primary {
        button.add_css_class("suggested-action");
    }
    if let Some(reason) = availability_reason(&action.availability) {
        button.set_tooltip_text(Some(reason));
        button.update_property(&[Property::Description(reason)]);
    }
    let id = action.id.clone();
    let shared = Arc::clone(state);
    button.connect_clicked(move |_| {
        emit(&shared, &id, UserEventKind::Activated);
    });
    button
}

fn build_confirmation(model: &ConfirmationDialog, state: &Arc<Mutex<ViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 8);
    container.add_css_class("luwe-dialog");
    // C-31: assistive technology must see a modal dialog, not a generic box,
    // so the confirmation is announced and treated as the only surface.
    container.set_accessible_role(gtk4::AccessibleRole::Dialog);
    container.update_property(&[Property::Modal(true)]);
    let title = heading_label(&model.title);
    container.append(&title);
    container.update_relation(&[gtk4::accessible::Relation::LabelledBy(
        &[title.upcast_ref()],
    )]);
    container.append(&helper_label(&model.body));
    let actions = GtkBox::new(Orientation::Horizontal, 8);
    // GTK 4 resolves an unset direction from the global default, not from the
    // parent, and GtkBoxLayout orders children by the box's own direction. The
    // action row therefore carries the direction itself, or the buttons stay in
    // reading order opposite to the surrounding RTL dialog.
    let direction = match model.direction {
        Direction::Ltr => TextDirection::Ltr,
        Direction::Rtl => TextDirection::Rtl,
    };
    actions.set_direction(direction);
    let cancel = build_action_button(&model.cancel_action, state);
    let confirm = build_action_button(&model.confirm_action, state);
    cancel.set_direction(direction);
    confirm.set_direction(direction);
    if !model.confirm_enabled {
        confirm.set_sensitive(false);
    }
    actions.append(&cancel);
    actions.append(&confirm);
    container.append(&actions);

    // Capture phase so Tab/Escape are redirected before the host window's own
    // focus traversal can move focus to the background.
    let controller = EventControllerKey::new();
    controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let cancel_id = model.cancel_action.id.clone();
    let shared = Arc::clone(state);
    let cancel_focus = cancel.clone();
    let confirm_focus = confirm.clone();
    controller.connect_key_pressed(move |_, key, _, modifiers| match key {
        gtk4::gdk::Key::Escape => {
            emit(&shared, &cancel_id, UserEventKind::Activated);
            gtk4::glib::Propagation::Stop
        }
        gtk4::gdk::Key::Tab | gtk4::gdk::Key::ISO_Left_Tab => {
            let backward = key == gtk4::gdk::Key::ISO_Left_Tab
                || modifiers.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
            let confirm_enabled = confirm_focus.is_sensitive();
            if backward {
                if confirm_focus.has_focus() && cancel_focus.is_sensitive() {
                    cancel_focus.grab_focus();
                } else if confirm_enabled {
                    confirm_focus.grab_focus();
                } else {
                    cancel_focus.grab_focus();
                }
            } else if cancel_focus.has_focus() && confirm_enabled {
                confirm_focus.grab_focus();
            } else {
                cancel_focus.grab_focus();
            }
            gtk4::glib::Propagation::Stop
        }
        _ => gtk4::glib::Propagation::Proceed,
    });
    container.add_controller(controller);
    let focus_cancel = cancel.clone();
    let focus_confirm = confirm.clone();
    container.connect_map(move |_| {
        if focus_cancel.is_sensitive() {
            focus_cancel.grab_focus();
        } else if focus_confirm.is_sensitive() {
            focus_confirm.grab_focus();
        }
    });
    container
}

fn status_text(status: &BusinessStatus) -> Option<String> {
    match status {
        BusinessStatus::Idle => None,
        BusinessStatus::Loading => Some("Loading\u{2026}".to_string()),
        BusinessStatus::Submitting => Some("Submitting\u{2026}".to_string()),
        BusinessStatus::AwaitingReadback => Some("Waiting for confirmation\u{2026}".to_string()),
        BusinessStatus::Confirmed => Some("Confirmed".to_string()),
        BusinessStatus::Failed { reason } => Some(format!("Failed: {reason}")),
    }
}

const CSS: &str = r#"
.luwe-heading {
  font-weight: bold;
  padding: 0;
}
.luwe-light {
  background-color: #F5F6FA;
  color: #1C2027;
  padding: 8px;
  border-radius: 8px;
}
.luwe-light button {
  background-color: #FFFFFF;
  color: #1C2027;
  border: 1px solid rgba(22, 40, 74, 0.2);
  border-radius: 4px;
  padding: 6px 12px;
}
.luwe-light button:focus {
  border: 2px solid #0F6CBD;
}
.luwe-light .luwe-secondary {
  color: #555E6B;
}
.luwe-light .luwe-current {
  background-color: #E1E7F2;
}
.luwe-light .luwe-warning {
  background-color: #FFF5D8;
  padding: 8px;
  border-radius: 4px;
}
.luwe-light .luwe-error {
  background-color: #FDE7E9;
  padding: 8px;
  border-radius: 4px;
}
.luwe-light .luwe-success {
  background-color: #E7F1FC;
  padding: 8px;
  border-radius: 4px;
}
.luwe-dark {
  background-color: #262A34;
  color: #F6F7FA;
  padding: 8px;
  border-radius: 8px;
}
.luwe-dark button {
  background-color: #323744;
  color: #F6F7FA;
  border: 1px solid rgba(224, 231, 255, 0.27);
  border-radius: 4px;
  padding: 6px 12px;
}
.luwe-dark button:focus {
  border: 2px solid #78BFFF;
}
.luwe-dark .luwe-secondary {
  color: #C5CBD6;
}
.luwe-dark .luwe-current {
  background-color: #354150;
}
.luwe-dark .luwe-warning {
  background-color: #443B25;
  padding: 8px;
  border-radius: 4px;
}
.luwe-dark .luwe-error {
  background-color: #4A2A2E;
  padding: 8px;
  border-radius: 4px;
}
.luwe-dark .luwe-success {
  background-color: #223B50;
  padding: 8px;
  border-radius: 4px;
}
.luwe-hc {
  background-color: @theme_bg_color;
  color: @theme_fg_color;
  border: 2px solid @theme_fg_color;
  padding: 8px;
  border-radius: 4px;
}
.luwe-hc button {
  background-color: @theme_bg_color;
  color: @theme_fg_color;
  border: 2px solid @theme_fg_color;
  border-radius: 2px;
  padding: 6px 12px;
}
.luwe-hc button:focus {
  border: 3px solid @theme_fg_color;
}
.luwe-hc .luwe-secondary {
  color: @theme_fg_color;
}
.luwe-hc .luwe-current {
  border: 2px solid @theme_fg_color;
}
.luwe-reduced-motion {
  transition: none;
}
.luwe-reduced-motion * {
  transition: none;
  animation: none;
}
.luwe-dialog {
  padding: 12px;
}
.luwe-switch.luwe-on {
  font-weight: bold;
}
"#;

static CSS_INSTALLED: Once = Once::new();

fn install_css() {
    CSS_INSTALLED.call_once(|| {
        let Some(display) = gtk4::gdk::Display::default() else {
            return;
        };
        let provider = CssProvider::new();
        provider.load_from_data(CSS);
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    });
}
