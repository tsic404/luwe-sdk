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
    AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus, Button,
    ButtonIcon, ConfirmationDialog, ControlModel, Direction, DisplayTokens, Field, MessageBar,
    MessageSeverity, NavigationGroup, NavigationItemIcon, SelectionList, Switch, SwitchStateLabels,
    Theme,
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

/// Optional presentation inputs that do not live on the legacy control
/// structs, so existing consumers keep compiling unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum ViewExtras {
    #[default]
    None,
    SwitchLabels(Option<SwitchStateLabels>),
    ButtonIcon(Option<ButtonIcon>),
    NavigationIcons(Vec<NavigationItemIcon>),
}

impl ViewExtras {
    pub(crate) fn validate(&self, model: &ControlModel) -> Result<()> {
        match self {
            ViewExtras::None => Ok(()),
            ViewExtras::SwitchLabels(labels) => {
                labels.as_ref().map_or(Ok(()), SwitchStateLabels::validate)
            }
            ViewExtras::ButtonIcon(icon) => {
                if !matches!(model, ControlModel::Button(_)) {
                    return Err(Error::new(
                        ErrorCode::InvalidArgument,
                        "a button icon requires a button model",
                    ));
                }
                icon.as_ref().map_or(Ok(()), ButtonIcon::validate)
            }
            ViewExtras::NavigationIcons(icons) => {
                let ControlModel::NavigationGroup(group) = model else {
                    return Err(Error::new(
                        ErrorCode::InvalidArgument,
                        "navigation item icons require a navigation group model",
                    ));
                };
                let mut associated = std::collections::HashSet::new();
                for icon in icons {
                    icon.validate()?;
                    if !group
                        .items
                        .iter()
                        .any(|item| item.target_id == icon.target_id)
                    {
                        return Err(Error::new(
                            ErrorCode::InvalidArgument,
                            "an icon association references an unknown navigation item",
                        ));
                    }
                    if !associated.insert(&icon.target_id) {
                        return Err(Error::new(
                            ErrorCode::InvalidArgument,
                            "each navigation item may carry at most one icon",
                        ));
                    }
                }
                Ok(())
            }
        }
    }

    fn switch_labels(&self) -> Option<&SwitchStateLabels> {
        match self {
            ViewExtras::SwitchLabels(labels) => labels.as_ref(),
            _ => None,
        }
    }

    fn button_icon(&self) -> Option<&ButtonIcon> {
        match self {
            ViewExtras::ButtonIcon(icon) => icon.as_ref(),
            _ => None,
        }
    }

    fn navigation_icon(&self, target_id: &ActionId) -> Option<&NavigationItemIcon> {
        match self {
            ViewExtras::NavigationIcons(icons) => {
                icons.iter().find(|icon| &icon.target_id == target_id)
            }
            _ => None,
        }
    }
}

#[derive(Debug)]
pub(crate) struct ViewCore {
    model: ControlModel,
    tokens: DisplayTokens,
    accessibility: AccessibilityPreferences,
    revision: i64,
    sender: mpsc::Sender<UserEvent>,
    extras: ViewExtras,
}

impl ViewCore {
    pub(crate) fn bind(
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        revision: i64,
        sender: mpsc::Sender<UserEvent>,
        extras: ViewExtras,
    ) -> Result<Self> {
        if revision < 0 {
            return Err(Error::new(
                ErrorCode::InvalidArgument,
                "initial model_revision must be a non-negative integer",
            ));
        }
        model.validate()?;
        extras.validate(&model)?;
        Ok(Self {
            model,
            tokens,
            accessibility,
            revision,
            sender,
            extras,
        })
    }

    pub(crate) fn update(
        &mut self,
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        revision: i64,
        extras: ViewExtras,
    ) -> Result<()> {
        if revision <= self.revision {
            return Err(Error::new(
                ErrorCode::InvalidArgument,
                "model_revision must strictly increase",
            ));
        }
        model.validate()?;
        extras.validate(&model)?;
        self.model = model;
        self.tokens = tokens;
        self.accessibility = accessibility;
        self.revision = revision;
        self.extras = extras;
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

    #[cfg(test)]
    pub(crate) fn visible_switch_label(&self) -> Option<&str> {
        match &self.model {
            ControlModel::Switch(model) => Some(switch_state_label(
                model.checked,
                self.extras.switch_labels(),
            )),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn visible_button_icon(&self) -> Option<&str> {
        match &self.model {
            ControlModel::Button(_) => self.extras.button_icon().map(|icon| icon.name.as_str()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn visible_navigation_icon(&self, target_id: &ActionId) -> Option<&str> {
        match &self.model {
            ControlModel::NavigationGroup(_) => self
                .extras
                .navigation_icon(target_id)
                .map(|icon| icon.name.as_str()),
            _ => None,
        }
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

/// Internal event sink so the same GTK builders can serve both the original
/// `View` and an extended view carrying `Existing` models.
pub(crate) trait EventSink {
    fn emit_kind(&self, action_id: &ActionId, kind: UserEventKind);
}

pub(crate) struct ViewEventSink(pub(crate) Arc<Mutex<ViewCore>>);

impl EventSink for ViewEventSink {
    fn emit_kind(&self, action_id: &ActionId, kind: UserEventKind) {
        let core = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        core.emit(action_id, kind);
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
        Self::bind_with_extras(
            model,
            tokens,
            accessibility,
            model_revision,
            ViewExtras::None,
        )
    }

    /// Creates a GTK view for a switch. `state_labels` supplies the text shown
    /// for the confirmed `checked` value; `None` shows `On` / `Off`.
    pub fn bind_switch(
        model: Switch,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        state_labels: Option<SwitchStateLabels>,
    ) -> Result<View> {
        Self::bind_with_extras(
            ControlModel::Switch(model),
            tokens,
            accessibility,
            model_revision,
            ViewExtras::SwitchLabels(state_labels),
        )
    }

    /// Creates a GTK view for a button with an optional host-supplied symbolic
    /// icon. `icon` is resolved from the current GTK icon theme; `None` shows
    /// the label alone.
    pub fn bind_button(
        model: Button,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        icon: Option<ButtonIcon>,
    ) -> Result<View> {
        Self::bind_with_extras(
            ControlModel::Button(model),
            tokens,
            accessibility,
            model_revision,
            ViewExtras::ButtonIcon(icon),
        )
    }

    /// Creates a GTK view for a navigation group whose items may carry
    /// symbolic icons. Each association names an existing item by its stable
    /// `target_id`; items without an association show no icon.
    pub fn bind_navigation_group(
        model: NavigationGroup,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        icons: &[NavigationItemIcon],
    ) -> Result<View> {
        Self::bind_with_extras(
            ControlModel::NavigationGroup(model),
            tokens,
            accessibility,
            model_revision,
            ViewExtras::NavigationIcons(icons.to_vec()),
        )
    }

    fn bind_with_extras(
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        extras: ViewExtras,
    ) -> Result<View> {
        if !gtk4::is_initialized() {
            return Err(Error::new(
                ErrorCode::ResourceUnavailable,
                "GTK 4 is not initialized",
            ));
        }
        let (sender, receiver) = mpsc::channel();
        let core = ViewCore::bind(model, tokens, accessibility, model_revision, sender, extras)?;
        install_css();
        let state = Arc::new(Mutex::new(core));
        let root = GtkBox::new(Orientation::Vertical, 8);
        let modal: ModalRef = Rc::new(RefCell::new(ModalState::default()));
        let sink: Arc<dyn EventSink> = Arc::new(ViewEventSink(Arc::clone(&state)));
        let initial_dialog = matches!(
            state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .model,
            ControlModel::ConfirmationDialog(_)
        );
        if !initial_dialog {
            render(&root, &state, &sink, &modal, false);
        }
        // Any view can switch to a confirmation before or after it is mounted,
        // so every view installs the map hook. The weak root keeps the handler
        // from owning the widget that owns the handler.
        let mounted = root.downgrade();
        let shared = Arc::clone(&state);
        let pending = Rc::clone(&modal);
        root.connect_map(move |_| {
            if let Some(root) = mounted.upgrade() {
                let (model, tokens, accessibility) = {
                    let core = shared.lock().unwrap_or_else(|poison| poison.into_inner());
                    (
                        core.model.clone(),
                        core.tokens.clone(),
                        core.accessibility.clone(),
                    )
                };
                if matches!(model, ControlModel::ConfirmationDialog(_)) {
                    let sink: Arc<dyn EventSink> = Arc::new(ViewEventSink(Arc::clone(&shared)));
                    present_dialog(&root, &model, &tokens, &accessibility, &sink, &pending);
                }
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
pub(crate) struct ModalState {
    window: Option<gtk4::Window>,
    /// Window group that scopes the modal grab to the originating host.
    group: Option<gtk4::WindowGroup>,
    host: Option<gtk4::Window>,
    /// Group the host belonged to before the dialog moved it, restored on close.
    original_group: Option<gtk4::WindowGroup>,
    /// Focus key of the control that opened the confirmation (C-31 trigger).
    pub(crate) trigger_focus: Option<String>,
}

pub(crate) type ModalRef = Rc<RefCell<ModalState>>;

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
        self.update_with_extras(
            model,
            tokens,
            accessibility,
            model_revision,
            ViewExtras::None,
        )
    }

    /// Applies a new switch snapshot and host-supplied state labels. `None`
    /// clears previous labels and shows `On` / `Off`.
    pub fn update_switch(
        &mut self,
        model: Switch,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        state_labels: Option<SwitchStateLabels>,
    ) -> Result<()> {
        self.update_with_extras(
            ControlModel::Switch(model),
            tokens,
            accessibility,
            model_revision,
            ViewExtras::SwitchLabels(state_labels),
        )
    }

    /// Applies a new button snapshot with an optional symbolic icon. `None`
    /// clears any previous icon and shows the label alone.
    pub fn update_button(
        &mut self,
        model: Button,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        icon: Option<ButtonIcon>,
    ) -> Result<()> {
        self.update_with_extras(
            ControlModel::Button(model),
            tokens,
            accessibility,
            model_revision,
            ViewExtras::ButtonIcon(icon),
        )
    }

    /// Applies a new navigation group snapshot and its item icon
    /// associations. An empty slice clears all previous icons.
    pub fn update_navigation_group(
        &mut self,
        model: NavigationGroup,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        icons: &[NavigationItemIcon],
    ) -> Result<()> {
        self.update_with_extras(
            ControlModel::NavigationGroup(model),
            tokens,
            accessibility,
            model_revision,
            ViewExtras::NavigationIcons(icons.to_vec()),
        )
    }

    fn update_with_extras(
        &mut self,
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        extras: ViewExtras,
    ) -> Result<()> {
        let previous_was_dialog = matches!(self.model(), ControlModel::ConfirmationDialog(_));
        let focused_key = find_focused_key(&self.root);
        {
            let mut state = self.lock();
            state.update(model, tokens, accessibility, model_revision, extras)?;
        }
        if matches!(self.model(), ControlModel::ConfirmationDialog(_)) {
            if !previous_was_dialog {
                self.modal.borrow_mut().trigger_focus = focused_key;
            }
            if self.root.is_mapped() {
                let (model, tokens, accessibility) = {
                    let core = self.lock();
                    (
                        core.model.clone(),
                        core.tokens.clone(),
                        core.accessibility.clone(),
                    )
                };
                let sink: Arc<dyn EventSink> = Arc::new(ViewEventSink(Arc::clone(&self.state)));
                refresh_dialog(
                    &self.root,
                    &model,
                    &tokens,
                    &accessibility,
                    &sink,
                    &self.modal,
                );
            }
            return Ok(());
        }
        close_dialog(&self.modal);
        let sink: Arc<dyn EventSink> = Arc::new(ViewEventSink(Arc::clone(&self.state)));
        render(
            &self.root,
            &self.state,
            &sink,
            &self.modal,
            previous_was_dialog,
        );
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
pub(crate) fn present_dialog(
    root: &GtkBox,
    model: &ControlModel,
    tokens: &DisplayTokens,
    accessibility: &AccessibilityPreferences,
    sink: &Arc<dyn EventSink>,
    modal: &ModalRef,
) {
    if modal.borrow().window.is_some() {
        return;
    }
    refresh_dialog(root, model, tokens, accessibility, sink, modal);
}

pub(crate) fn refresh_dialog(
    root: &GtkBox,
    model: &ControlModel,
    tokens: &DisplayTokens,
    accessibility: &AccessibilityPreferences,
    sink: &Arc<dyn EventSink>,
    modal: &ModalRef,
) {
    let title = match model {
        ControlModel::ConfirmationDialog(dialog) => dialog.title.clone(),
        _ => return,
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
    apply_presentation(&content, model, tokens, accessibility);
    content.append(&build_content(model, sink));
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

pub(crate) fn close_dialog(modal: &ModalRef) {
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

pub(crate) const FOCUS_HEADING: &str = "focus:heading";

pub(crate) fn focus_key(role: &str, id: &str) -> String {
    format!("focus:{role}:{id}")
}

pub(crate) fn find_focused_key(root: &GtkBox) -> Option<String> {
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

pub(crate) fn find_widget_by_name(root: &GtkBox, name: &str) -> Option<gtk4::Widget> {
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

pub(crate) fn restore_focus(root: &GtkBox, key: &str) -> bool {
    match find_widget_by_name(root, key) {
        Some(widget) if widget.is_sensitive() && widget.is_focusable() => widget.grab_focus(),
        _ => false,
    }
}

fn render(
    root: &GtkBox,
    state: &Arc<Mutex<ViewCore>>,
    sink: &Arc<dyn EventSink>,
    modal: &ModalRef,
    previous_was_dialog: bool,
) {
    let (model, tokens, accessibility, extras) = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        (
            core.model.clone(),
            core.tokens.clone(),
            core.accessibility.clone(),
            core.extras.clone(),
        )
    };
    // The tree is rebuilt on every update, so remember where focus was and
    // re-target the equivalent widget afterwards instead of dropping it.
    let focused_key = find_focused_key(root);
    while let Some(child) = root.first_child() {
        root.remove(&child);
    }
    apply_presentation(root, &model, &tokens, &accessibility);
    let content = build_content_with_extras(&model, sink, &extras);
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

pub(crate) fn apply_presentation(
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

pub(crate) fn model_accessible_name(model: &ControlModel) -> String {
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

pub(crate) fn build_content(model: &ControlModel, sink: &Arc<dyn EventSink>) -> GtkBox {
    build_content_with_extras(model, sink, &ViewExtras::None)
}

pub(crate) fn build_content_with_extras(
    model: &ControlModel,
    sink: &Arc<dyn EventSink>,
    extras: &ViewExtras,
) -> GtkBox {
    match model {
        ControlModel::NavigationGroup(model) => build_navigation(model, sink, extras),
        ControlModel::Button(model) => build_button(model, sink, extras.button_icon()),
        ControlModel::SelectionList(model) => build_selection(model, sink),
        ControlModel::Switch(model) => build_switch(model, sink, extras.switch_labels()),
        ControlModel::Field(model) => build_field(model, sink),
        ControlModel::MessageBar(model) => build_message_bar(model, sink),
        ControlModel::ConfirmationDialog(model) => build_confirmation(model, sink),
    }
}

pub(crate) fn text_label(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_wrap(true);
    label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    label.set_natural_wrap_mode(gtk4::NaturalWrapMode::None);
    label.set_xalign(0.0);
    label
}

/// Builds a button whose label wraps inside narrow windows and scaled text
/// instead of being ellipsized, while keeping the GTK `label` property.
pub(crate) fn wrapped_button(text: &str) -> GtkButton {
    let button = GtkButton::with_label(text);
    if let Some(child) = button.child() {
        if let Ok(label) = child.downcast::<Label>() {
            label.set_wrap(true);
            label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
            label.set_natural_wrap_mode(gtk4::NaturalWrapMode::None);
            label.set_justify(gtk4::Justification::Center);
        }
    }
    button
}

fn decorative_label(text: &str) -> Label {
    let label = text_label(text);
    label.set_accessible_role(gtk4::AccessibleRole::Presentation);
    label
}

fn decorative_box(orientation: Orientation, spacing: i32) -> GtkBox {
    let content = GtkBox::new(orientation, spacing);
    content.set_accessible_role(gtk4::AccessibleRole::Presentation);
    content
}

pub(crate) fn helper_label(text: &str) -> Label {
    let label = text_label(text);
    label.add_css_class("luwe-secondary");
    label
}

pub(crate) fn availability_reason(availability: &Availability) -> Option<&str> {
    match availability {
        Availability::Enabled => None,
        Availability::Disabled { reason } | Availability::ReadOnly { reason } => Some(reason),
    }
}

/// A focusable heading. C-28/C-31 use the group or dialog title as the focus
/// fallback when the previously focused node is gone.
pub(crate) fn heading_label(text: &str) -> GtkBox {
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

fn build_button(model: &Button, sink: &Arc<dyn EventSink>, icon: Option<&ButtonIcon>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    let button = match icon.and_then(|icon| resolved_icon_widget(&icon.name)) {
        Some(image) => {
            let content = decorative_box(Orientation::Horizontal, 8);
            content.set_direction(match model.direction {
                Direction::Ltr => TextDirection::Ltr,
                Direction::Rtl => TextDirection::Rtl,
            });
            content.append(&image);
            content.append(&decorative_label(&model.label));
            let button = GtkButton::new();
            button.set_child(Some(&content));
            button
        }
        None => {
            let button = wrapped_button(&model.label);
            if let Some(child) = button.child() {
                if let Ok(label) = child.downcast::<Label>() {
                    label.set_accessible_role(gtk4::AccessibleRole::Presentation);
                    button.reset_relation(gtk4::AccessibleRelation::LabelledBy);
                }
            }
            button
        }
    };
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
    let shared = Arc::clone(sink);
    button.connect_clicked(move |_| {
        shared.emit_kind(&action, UserEventKind::Activated);
    });
    container.append(&button);
    container
}

const ICON_PIXEL_SIZE: i32 = 18;

/// Resolves a host icon name against the current GTK icon theme. A missing
/// asset renders nothing so the control falls back to its label.
fn resolved_icon_widget(name: &str) -> Option<gtk4::Image> {
    let display = gtk4::gdk::Display::default()?;
    let theme = gtk4::IconTheme::for_display(&display);
    if !theme.has_icon(name) {
        return None;
    }
    let image = gtk4::Image::from_icon_name(name);
    image.set_pixel_size(ICON_PIXEL_SIZE);
    image.set_can_focus(false);
    image.set_accessible_role(gtk4::AccessibleRole::Presentation);
    Some(image)
}

const SWITCH_TRACK_WIDTH: f64 = 40.0;
const SWITCH_KNOB_SIZE: f64 = 14.0;
const SWITCH_KNOB_INSET: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchKnobEnd {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemColor {
    Canvas,
    CanvasText,
    Highlight,
    HighlightText,
}

impl SystemColor {
    const fn css(self) -> &'static str {
        match self {
            Self::Canvas => "@theme_bg_color",
            Self::CanvasText => "@theme_fg_color",
            Self::Highlight => "@theme_selected_bg_color",
            Self::HighlightText => "@theme_selected_fg_color",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchColor {
    Token([u8; 3]),
    System(SystemColor),
}

impl SwitchColor {
    fn css(self) -> String {
        match self {
            Self::Token([red, green, blue]) => format!("#{red:02X}{green:02X}{blue:02X}"),
            Self::System(color) => color.css().to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SwitchPalette {
    pub border: SwitchColor,
    pub track: SwitchColor,
    pub knob: SwitchColor,
}

pub(crate) fn switch_state_label(checked: bool, state_labels: Option<&SwitchStateLabels>) -> &str {
    match state_labels {
        Some(labels) if checked => &labels.on,
        Some(labels) => &labels.off,
        None if checked => "On",
        None => "Off",
    }
}

pub(crate) fn switch_knob_end(direction: Direction, checked: bool) -> SwitchKnobEnd {
    match (direction, checked) {
        (Direction::Ltr, false) | (Direction::Rtl, true) => SwitchKnobEnd::Start,
        (Direction::Ltr, true) | (Direction::Rtl, false) => SwitchKnobEnd::End,
    }
}

pub(crate) fn switch_knob_offset(direction: Direction, checked: bool) -> f64 {
    match switch_knob_end(direction, checked) {
        SwitchKnobEnd::Start => 0.0,
        SwitchKnobEnd::End => SWITCH_TRACK_WIDTH - SWITCH_KNOB_SIZE - 2.0 * SWITCH_KNOB_INSET,
    }
}

pub(crate) fn switch_palette(theme: Theme, checked: bool) -> SwitchPalette {
    let token = SwitchColor::Token;
    let system = SwitchColor::System;
    match (theme, checked) {
        (Theme::Light, false) => SwitchPalette {
            border: token([0xD7, 0xDC, 0xE8]),
            track: token([0xFF, 0xFF, 0xFF]),
            knob: token([0x5D, 0x64, 0x70]),
        },
        (Theme::Light, true) => SwitchPalette {
            border: token([0x00, 0x67, 0xC0]),
            track: token([0x00, 0x67, 0xC0]),
            knob: token([0xFF, 0xFF, 0xFF]),
        },
        (Theme::Dark, false) => SwitchPalette {
            border: token([0x4A, 0x4D, 0x54]),
            track: token([0x2B, 0x2D, 0x31]),
            knob: token([0xC4, 0xC7, 0xCC]),
        },
        (Theme::Dark, true) => SwitchPalette {
            border: token([0x8A, 0xB4, 0xF8]),
            track: token([0x8A, 0xB4, 0xF8]),
            knob: token([0x14, 0x24, 0x3A]),
        },
        (Theme::HighContrast, false) => SwitchPalette {
            border: system(SystemColor::CanvasText),
            track: system(SystemColor::Canvas),
            knob: system(SystemColor::CanvasText),
        },
        (Theme::HighContrast, true) => SwitchPalette {
            border: system(SystemColor::Highlight),
            track: system(SystemColor::Highlight),
            knob: system(SystemColor::HighlightText),
        },
    }
}

pub(crate) fn switch_css() -> String {
    let mut css = String::new();
    for (class, theme) in [
        ("luwe-light", Theme::Light),
        ("luwe-dark", Theme::Dark),
        ("luwe-hc", Theme::HighContrast),
    ] {
        for (on_class, checked) in [("", false), (".luwe-on ", true)] {
            let palette = switch_palette(theme, checked);
            css.push_str(&format!(
                ".{class} {on_class}.luwe-switch-track {{\n  border-color: {};\n  background-color: {};\n}}\n",
                palette.border.css(),
                palette.track.css()
            ));
            css.push_str(&format!(
                ".{class} {on_class}.luwe-switch-knob {{\n  background-color: {};\n}}\n",
                palette.knob.css()
            ));
        }
    }
    css
}

fn build_switch(
    model: &Switch,
    sink: &Arc<dyn EventSink>,
    state_labels: Option<&SwitchStateLabels>,
) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    let button = GtkButton::new();
    button.set_widget_name(&focus_key("action", model.action_id.as_str()));
    button.add_css_class("luwe-switch");
    button.set_accessible_role(gtk4::AccessibleRole::Switch);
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

    let direction = match model.direction {
        Direction::Ltr => TextDirection::Ltr,
        Direction::Rtl => TextDirection::Rtl,
    };
    let content = GtkBox::new(Orientation::Horizontal, 8);
    content.set_direction(direction);
    content.set_valign(gtk4::Align::Center);
    let label = text_label(&model.label);
    label.set_hexpand(true);
    label.set_valign(gtk4::Align::Center);
    let state_label = Label::new(Some(switch_state_label(model.checked, state_labels)));
    state_label.set_valign(gtk4::Align::Center);
    let track = gtk4::Fixed::new();
    track.add_css_class("luwe-switch-track");
    track.set_direction(direction);
    track.set_valign(gtk4::Align::Center);
    let knob = GtkBox::new(Orientation::Horizontal, 0);
    knob.add_css_class("luwe-switch-knob");
    knob.set_direction(direction);
    let knob_x = switch_knob_offset(model.direction, model.checked);
    track.put(&knob, knob_x, 0.0);
    content.append(&label);
    content.append(&state_label);
    content.append(&track);
    button.set_child(Some(&content));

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
    let shared = Arc::clone(sink);
    button.connect_clicked(move |_| {
        shared.emit_kind(&action, UserEventKind::SwitchRequested { desired });
    });
    container.append(&button);
    container
}

fn build_selection(model: &SelectionList, sink: &Arc<dyn EventSink>) -> GtkBox {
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
    let shared = Arc::clone(sink);
    list.connect_row_selected(move |_, row| {
        if let Some(row) = row {
            let name = row.widget_name().to_string();
            if let Some(value) = name.strip_prefix("focus:option:") {
                shared.emit_kind(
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

fn build_field(model: &Field, sink: &Arc<dyn EventSink>) -> GtkBox {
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
            let shared = Arc::clone(sink);
            entry.connect_activate(move |entry| {
                shared.emit_kind(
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

fn build_navigation(
    model: &NavigationGroup,
    sink: &Arc<dyn EventSink>,
    extras: &ViewExtras,
) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.add_css_class("luwe-navigation");
    container.append(&heading_label(&model.name));
    let list = ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    // Pointer activation is handled per row so keyboard activation keeps
    // using the row's own `activate` signal without a second event on click.
    list.set_activate_on_single_click(false);
    for item in &model.items {
        let row = gtk4::ListBoxRow::new();
        let row_content = decorative_box(Orientation::Horizontal, 4);
        row_content.set_direction(match model.direction {
            Direction::Ltr => TextDirection::Ltr,
            Direction::Rtl => TextDirection::Rtl,
        });
        let current = model.current.as_ref() == Some(&item.target_id);
        if current {
            row_content.add_css_class("luwe-current");
        }
        let marker = if current { "\u{2022} " } else { "" };
        if let Some(icon) = extras.navigation_icon(&item.target_id) {
            if let Some(image) = resolved_icon_widget(&icon.name) {
                row_content.append(&image);
            }
        }
        row_content.append(&decorative_label(&format!("{marker}{}", item.label)));
        row.set_child(Some(&row_content));
        row.set_widget_name(&focus_key("action", item.target_id.as_str()));
        row.set_activatable(matches!(item.availability, Availability::Enabled));
        row.set_sensitive(matches!(item.availability, Availability::Enabled));
        row.set_size_request(48, 48);
        row.update_property(&[Property::Label(&item.label)]);
        if let Some(reason) = availability_reason(&item.availability) {
            row.set_tooltip_text(Some(reason));
            row.update_property(&[Property::Description(reason)]);
        }
        // The visual current marker lives in the Presentation label, so the
        // named row exposes the host-confirmed current page as Selected.
        // GtkListBox resets SELECTED on non-selectable rows when rooted, so
        // re-apply it after the root change lands.
        row.update_state(&[State::Selected(Some(current))]);
        row.connect_root_notify(move |row| {
            if row.root().is_some() {
                row.update_state(&[State::Selected(Some(current))]);
            }
        });
        let action = item.target_id.clone();
        let shared = Arc::clone(sink);
        row.connect_activate(move |_| {
            shared.emit_kind(&action, UserEventKind::Activated);
        });
        let click = gtk4::GestureClick::new();
        click.set_button(1);
        let action = item.target_id.clone();
        let shared = Arc::clone(sink);
        click.connect_released(move |_, _, _, _| {
            shared.emit_kind(&action, UserEventKind::Activated);
        });
        row.add_controller(click);
        list.append(&row);
    }
    container.append(&list);
    container
}

fn build_message_bar(model: &MessageBar, sink: &Arc<dyn EventSink>) -> GtkBox {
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
        container.append(&build_action_button(action, sink));
    }
    container
}

fn build_action_button(action: &ActionSpec, sink: &Arc<dyn EventSink>) -> GtkButton {
    let button = wrapped_button(&action.label);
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
    let shared = Arc::clone(sink);
    button.connect_clicked(move |_| {
        shared.emit_kind(&id, UserEventKind::Activated);
    });
    button
}

fn build_confirmation(model: &ConfirmationDialog, sink: &Arc<dyn EventSink>) -> GtkBox {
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
    let cancel = build_action_button(&model.cancel_action, sink);
    let confirm = build_action_button(&model.confirm_action, sink);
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
    let shared = Arc::clone(sink);
    let cancel_focus = cancel.clone();
    let confirm_focus = confirm.clone();
    controller.connect_key_pressed(move |_, key, _, modifiers| match key {
        gtk4::gdk::Key::Escape => {
            shared.emit_kind(&cancel_id, UserEventKind::Activated);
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

pub(crate) fn status_text(status: &BusinessStatus) -> Option<String> {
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
  background-color: transparent;
  color: #1B1B1F;
  padding: 0;
}
.luwe-light button {
  background-color: #FFFFFF;
  background-image: none;
  color: #1B1B1F;
  border: 1px solid #D7DCE8;
  border-radius: 8px;
  padding: 10px 14px;
  min-height: 48px;
  min-width: 48px;
}
.luwe-light button:hover {
  background-color: #F3F5FB;
}
.luwe-light button:active {
  background-color: #E8F1FF;
}
.luwe-light button:focus {
  border-color: #0067C0;
  box-shadow: 0 0 0 2px #0067C0;
}
.luwe-light entry,
.luwe-light textview {
  background-color: #FFFFFF;
  background-image: none;
  color: #1B1B1F;
  border: 1px solid #D7DCE8;
  border-radius: 8px;
  min-height: 48px;
  padding: 8px;
}
.luwe-light entry:focus,
.luwe-light textview:focus {
  border-color: #0067C0;
  box-shadow: 0 0 0 2px #0067C0;
}
.luwe-light checkbutton {
  min-height: 48px;
  padding: 4px 0;
}
.luwe-light list {
  background-color: transparent;
}
.luwe-light list row {
  background-color: transparent;
  color: #1B1B1F;
  min-height: 48px;
  min-width: 48px;
  padding: 8px;
  border-radius: 8px;
}
.luwe-light list row:hover {
  background-color: #F3F5FB;
}
.luwe-light list row:selected {
  background-color: #E8F1FF;
  color: #1B1B1F;
}
.luwe-light .luwe-secondary {
  color: #5D6470;
}
.luwe-light .luwe-current {
  background-color: #E8F1FF;
  color: #1B1B1F;
  border-radius: 8px;
  padding: 8px;
}
.luwe-light .luwe-selected {
  background-color: #E8F1FF;
  border: 1px solid #0067C0;
  border-radius: 8px;
  padding: 8px;
  min-height: 48px;
}
.luwe-light .luwe-info {
  background-color: #E8F1FF;
  padding: 10px;
  border-radius: 8px;
}
.luwe-light .luwe-warning {
  background-color: #FFF4D6;
  padding: 10px;
  border-radius: 8px;
}
.luwe-light .luwe-error {
  background-color: #FFEBED;
  color: #B3261E;
  padding: 10px;
  border-radius: 8px;
}
.luwe-light .luwe-error .luwe-secondary {
  color: #B3261E;
}
.luwe-light .luwe-success {
  background-color: #FFFFFF;
  color: #087F5B;
  border: 1px solid #087F5B;
  padding: 10px;
  border-radius: 8px;
}
.luwe-light .luwe-success .luwe-secondary {
  color: #087F5B;
}
.luwe-dark {
  background-color: transparent;
  color: #F5F5F5;
  padding: 0;
}
.luwe-dark button {
  background-color: #2B2D31;
  background-image: none;
  color: #F5F5F5;
  border: 1px solid #4A4D54;
  border-radius: 8px;
  padding: 10px 14px;
  min-height: 48px;
  min-width: 48px;
}
.luwe-dark button:hover {
  background-color: #202124;
}
.luwe-dark button:active {
  background-color: #303F52;
}
.luwe-dark button:focus {
  border-color: #8AB4F8;
  box-shadow: 0 0 0 2px #8AB4F8;
}
.luwe-dark entry,
.luwe-dark textview {
  background-color: #2B2D31;
  background-image: none;
  color: #F5F5F5;
  border: 1px solid #4A4D54;
  border-radius: 8px;
  min-height: 48px;
  padding: 8px;
}
.luwe-dark entry:focus,
.luwe-dark textview:focus {
  border-color: #8AB4F8;
  box-shadow: 0 0 0 2px #8AB4F8;
}
.luwe-dark checkbutton {
  min-height: 48px;
  padding: 4px 0;
}
.luwe-dark list {
  background-color: transparent;
}
.luwe-dark list row {
  background-color: transparent;
  color: #F5F5F5;
  min-height: 48px;
  min-width: 48px;
  padding: 8px;
  border-radius: 8px;
}
.luwe-dark list row:hover {
  background-color: #202124;
}
.luwe-dark list row:selected {
  background-color: #303F52;
  color: #F5F5F5;
}
.luwe-dark .luwe-secondary {
  color: #C4C7CC;
}
.luwe-dark .luwe-current {
  background-color: #303F52;
  color: #F5F5F5;
  border-radius: 8px;
  padding: 8px;
}
.luwe-dark .luwe-selected {
  background-color: #303F52;
  border: 1px solid #8AB4F8;
  border-radius: 8px;
  padding: 8px;
  min-height: 48px;
}
.luwe-dark .luwe-info {
  background-color: #263B54;
  padding: 10px;
  border-radius: 8px;
}
.luwe-dark .luwe-warning {
  background-color: #4D4024;
  padding: 10px;
  border-radius: 8px;
}
.luwe-dark .luwe-error {
  background-color: #4E2B2F;
  color: #FFB4AB;
  padding: 10px;
  border-radius: 8px;
}
.luwe-dark .luwe-error .luwe-secondary {
  color: #FFB4AB;
}
.luwe-dark .luwe-success {
  background-color: #2B2D31;
  color: #8BD5B3;
  border: 1px solid #8BD5B3;
  padding: 10px;
  border-radius: 8px;
}
.luwe-dark .luwe-success .luwe-secondary {
  color: #8BD5B3;
}
.luwe-hc {
  background-color: transparent;
  color: @theme_fg_color;
  padding: 0;
}
.luwe-hc button {
  background-color: @theme_bg_color;
  background-image: none;
  color: @theme_fg_color;
  border: 2px solid @theme_fg_color;
  border-radius: 2px;
  padding: 10px 14px;
  min-height: 48px;
  min-width: 48px;
}
.luwe-hc button:focus {
  border: 3px solid @theme_selected_bg_color;
  box-shadow: 0 0 0 2px @theme_selected_bg_color;
}
.luwe-hc entry,
.luwe-hc textview {
  background-color: @theme_bg_color;
  background-image: none;
  color: @theme_fg_color;
  border: 2px solid @theme_fg_color;
  border-radius: 2px;
  min-height: 48px;
  padding: 8px;
}
.luwe-hc entry:focus,
.luwe-hc textview:focus {
  border: 3px solid @theme_selected_bg_color;
  box-shadow: 0 0 0 2px @theme_selected_bg_color;
}
.luwe-hc checkbutton {
  min-height: 48px;
  padding: 4px 0;
}
.luwe-hc list {
  background-color: transparent;
}
.luwe-hc list row {
  background-color: transparent;
  color: @theme_fg_color;
  min-height: 48px;
  min-width: 48px;
  padding: 8px;
  border: 2px solid transparent;
}
.luwe-hc list row:selected {
  background-color: @theme_selected_bg_color;
  color: @theme_selected_fg_color;
  border: 2px solid @theme_fg_color;
}
.luwe-hc .luwe-secondary {
  color: @theme_fg_color;
}
.luwe-hc .luwe-current {
  background-color: @theme_selected_bg_color;
  color: @theme_selected_fg_color;
  border: 2px solid @theme_fg_color;
  padding: 8px;
}
.luwe-hc .luwe-selected {
  background-color: @theme_selected_bg_color;
  color: @theme_selected_fg_color;
  border: 2px solid @theme_fg_color;
  padding: 8px;
  min-height: 48px;
}
.luwe-hc .luwe-selected .luwe-secondary,
.luwe-hc .luwe-current .luwe-secondary {
  color: @theme_selected_fg_color;
}
.luwe-hc .luwe-info,
.luwe-hc .luwe-warning,
.luwe-hc .luwe-error,
.luwe-hc .luwe-success {
  border: 2px solid @theme_fg_color;
  padding: 10px;
  border-radius: 2px;
}
.luwe-hc .luwe-error .luwe-secondary,
.luwe-hc .luwe-success .luwe-secondary {
  color: @theme_fg_color;
}
.luwe-light button.suggested-action,
.luwe-light button.suggested-action:hover,
.luwe-light button.suggested-action:active {
  background-color: #0067C0;
  border-color: #0067C0;
  color: #FFFFFF;
}
.luwe-dark button.suggested-action,
.luwe-dark button.suggested-action:hover,
.luwe-dark button.suggested-action:active {
  background-color: #8AB4F8;
  border-color: #8AB4F8;
  color: #14243A;
}
.luwe-hc button.suggested-action,
.luwe-hc button.suggested-action:hover,
.luwe-hc button.suggested-action:active {
  background-color: @theme_selected_bg_color;
  border-color: @theme_selected_bg_color;
  color: @theme_selected_fg_color;
}
.luwe-light button.luwe-switch,
.luwe-dark button.luwe-switch,
.luwe-hc button.luwe-switch {
  background-color: transparent;
  background-image: none;
  border: none;
  padding: 0;
  min-width: 48px;
  min-height: 48px;
  border-radius: 8px;
}
.luwe-light button.luwe-switch:hover,
.luwe-light button.luwe-switch:active,
.luwe-dark button.luwe-switch:hover,
.luwe-dark button.luwe-switch:active,
.luwe-hc button.luwe-switch:hover,
.luwe-hc button.luwe-switch:active {
  background-color: transparent;
}
.luwe-light button.luwe-switch:focus {
  box-shadow: 0 0 0 2px #0067C0;
}
.luwe-dark button.luwe-switch:focus {
  box-shadow: 0 0 0 2px #8AB4F8;
}
.luwe-hc button.luwe-switch:focus {
  border: none;
  box-shadow: 0 0 0 3px @theme_selected_bg_color;
}
.luwe-light .luwe-switch-track,
.luwe-dark .luwe-switch-track {
  min-width: 34px;
  min-height: 14px;
  padding: 2px;
  border-width: 1px;
  border-style: solid;
  border-radius: 10px;
}
.luwe-hc .luwe-switch-track {
  min-width: 34px;
  min-height: 14px;
  padding: 1px;
  border-width: 2px;
  border-style: solid;
  border-radius: 10px;
}
.luwe-light .luwe-switch-knob,
.luwe-dark .luwe-switch-knob,
.luwe-hc .luwe-switch-knob {
  min-width: 14px;
  min-height: 14px;
  border-radius: 7px;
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
"#;

static CSS_INSTALLED: Once = Once::new();

pub(crate) fn install_css() {
    CSS_INSTALLED.call_once(|| {
        let Some(display) = gtk4::gdk::Display::default() else {
            return;
        };
        let css = format!("{CSS}{}", switch_css());
        let provider = CssProvider::new();
        provider.load_from_data(&css);
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    });
}
