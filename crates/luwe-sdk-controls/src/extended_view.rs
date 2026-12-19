//! GTK 4 presentation for the extended controls (C-45–C-48).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvError, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gtk4::accessible::{AccessibleExtManual, Property, State};
use gtk4::prelude::*;
use gtk4::{
    AccessibleRole, AccessibleTristate, Align, Box as GtkBox, Button as GtkButton, CheckButton,
    DrawingArea, EventControllerFocus, EventControllerKey, FlowBox, FlowBoxChild, GestureClick,
    Label, Orientation, PickFlags, PolicyType, ScrolledWindow, SelectionMode as GtkSelectionMode,
    TextBuffer, TextDirection, TextView, WrapMode,
};

use crate::error::{Error, ErrorCode, Result};
use crate::extended_model::{
    availability_is_disabled, collection_grid_target, collection_initial_focus,
    collection_list_target, collection_menu_allowed, collection_menu_request,
    collection_selection_allowed, collection_selection_proposal, normalize_textarea_input,
    slider_pointer_value, slider_step_value, textarea_rejection, CheckboxModel, CollectionItem,
    CollectionState, CollectionViewModel, ExtendedControlModel, ExtendedUserEvent,
    ExtendedUserEventKind, FieldStateModel, FieldStatus, ItemId, MenuOrigin, MenuTarget,
    NavigationDirection, SelectionMode, SliderAdjust, SliderModel, TextRejection, TextareaModel,
    ViewMode,
};
use crate::model::{
    AccessibilityPreferences, ActionId, Availability, ControlModel, Direction, DisplayTokens,
};
use crate::view::{
    apply_presentation, availability_reason, build_content, close_dialog, find_focused_key,
    find_widget_by_name, focus_key, heading_label, helper_label, install_css,
    model_accessible_name, present_dialog, refresh_dialog, restore_focus, text_label,
    wrapped_button, Control, EventSink, ModalRef, ModalState, UserEventKind, FOCUS_HEADING,
};

const FOCUS_STATUS: &str = "focus:status";
const COLLECTION_ITEM_PREFIX: &str = "focus:collection-item:";
const COLLECTION_GRID_NAME: &str = "collection-grid";
const COLLECTION_STATUS_NAME: &str = "collection-selection-status";
const SLIDER_TRACK_PADDING: f64 = 12.0;
const GRID_MIN_TILE_WIDTH: i32 = 100;

/// Clonable stream for extended user events.
#[derive(Clone)]
pub struct ExtendedEventStream {
    receiver: Arc<Mutex<Receiver<ExtendedUserEvent>>>,
}

impl ExtendedEventStream {
    fn new(receiver: Receiver<ExtendedUserEvent>) -> Self {
        Self {
            receiver: Arc::new(Mutex::new(receiver)),
        }
    }

    pub fn recv(&self) -> std::result::Result<ExtendedUserEvent, RecvError> {
        self.lock().recv()
    }

    pub fn try_recv(&self) -> std::result::Result<ExtendedUserEvent, TryRecvError> {
        self.lock().try_recv()
    }

    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> std::result::Result<ExtendedUserEvent, RecvTimeoutError> {
        self.lock().recv_timeout(timeout)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Receiver<ExtendedUserEvent>> {
        self.receiver
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

#[derive(Debug)]
pub(crate) struct ExtendedViewCore {
    model: ExtendedControlModel,
    tokens: DisplayTokens,
    accessibility: AccessibilityPreferences,
    revision: i64,
    sender: mpsc::Sender<ExtendedUserEvent>,
    textarea_candidate: String,
    textarea_rejection: Option<TextRejection>,
    checkbox_candidate: bool,
    slider_candidate: i32,
    last_selection_count: Option<usize>,
}

impl ExtendedViewCore {
    pub(crate) fn bind(
        model: ExtendedControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        revision: i64,
        sender: mpsc::Sender<ExtendedUserEvent>,
    ) -> Result<Self> {
        if revision < 0 {
            return Err(Error::new(
                ErrorCode::InvalidArgument,
                "initial model_revision must be a non-negative integer",
            ));
        }
        model.validate()?;
        let mut core = Self {
            model,
            tokens,
            accessibility,
            revision,
            sender,
            textarea_candidate: String::new(),
            textarea_rejection: None,
            checkbox_candidate: false,
            slider_candidate: 0,
            last_selection_count: None,
        };
        core.sync_candidate_from_model(true);
        Ok(core)
    }

    pub(crate) fn update(
        &mut self,
        model: ExtendedControlModel,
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
        let previous_was_collection = matches!(self.model, ExtendedControlModel::CollectionView(_));
        self.model = model;
        self.tokens = tokens;
        self.accessibility = accessibility;
        self.revision = revision;
        self.sync_candidate_from_model(!previous_was_collection);
        Ok(())
    }

    fn sync_candidate_from_model(&mut self, reset_selection_tracking: bool) {
        match &self.model {
            ExtendedControlModel::Textarea(model) => {
                self.textarea_candidate = model.value.clone();
                self.textarea_rejection = None;
            }
            ExtendedControlModel::Checkbox(model) => {
                self.checkbox_candidate = model.checked;
            }
            ExtendedControlModel::Slider(model) => {
                self.slider_candidate = model.candidate;
            }
            ExtendedControlModel::CollectionView(model) => {
                if reset_selection_tracking {
                    self.last_selection_count = Some(model.selected_item_ids.len());
                }
            }
            ExtendedControlModel::Existing(_) | ExtendedControlModel::FieldState(_) => {}
        }
    }

    #[cfg(test)]
    pub(crate) fn model(&self) -> &ExtendedControlModel {
        &self.model
    }

    #[cfg(test)]
    pub(crate) fn revision(&self) -> i64 {
        self.revision
    }

    pub(crate) fn textarea_candidate(&self) -> &str {
        &self.textarea_candidate
    }

    pub(crate) fn set_textarea_candidate(&mut self, value: String) {
        self.textarea_candidate = value;
    }

    pub(crate) fn textarea_rejection(&self) -> Option<TextRejection> {
        self.textarea_rejection
    }

    pub(crate) fn set_textarea_rejection(&mut self, rejection: Option<TextRejection>) {
        self.textarea_rejection = rejection;
    }

    pub(crate) fn checkbox_candidate(&self) -> bool {
        self.checkbox_candidate
    }

    pub(crate) fn set_checkbox_candidate(&mut self, checked: bool) {
        self.checkbox_candidate = checked;
    }

    pub(crate) fn slider_candidate(&self) -> i32 {
        self.slider_candidate
    }

    pub(crate) fn set_slider_candidate(&mut self, value: i32) {
        self.slider_candidate = value;
    }

    pub(crate) fn emit(&self, action_id: &ActionId, kind: ExtendedUserEventKind) {
        if !self.model.action_enabled(action_id) {
            return;
        }
        let _ = self.sender.send(ExtendedUserEvent {
            model_revision: self.revision,
            control_id: self.model.control_id().clone(),
            action_id: action_id.clone(),
            kind,
        });
    }

    pub(crate) fn emit_existing(&self, action_id: &ActionId, kind: UserEventKind) {
        if !self.model.action_enabled(action_id) {
            return;
        }
        let control_id = self.model.control_id().clone();
        let _ = self.sender.send(ExtendedUserEvent {
            model_revision: self.revision,
            control_id,
            action_id: action_id.clone(),
            kind: ExtendedUserEventKind::Existing(kind),
        });
    }

    pub(crate) fn emit_collection_menu(&self, origin: MenuOrigin, target: MenuTarget) {
        let ExtendedControlModel::CollectionView(model) = &self.model else {
            return;
        };
        if !collection_menu_allowed(model) {
            return;
        }
        let Some(action_id) = &model.context_menu_action_id else {
            return;
        };
        let _ = self.sender.send(ExtendedUserEvent {
            model_revision: self.revision,
            control_id: model.control_id.clone(),
            action_id: action_id.clone(),
            kind: ExtendedUserEventKind::CollectionMenuRequested { origin, target },
        });
    }
}

struct ExtendedEventSink(Arc<Mutex<ExtendedViewCore>>);

impl EventSink for ExtendedEventSink {
    fn emit_kind(&self, action_id: &ActionId, kind: UserEventKind) {
        let core = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        core.emit_existing(action_id, kind);
    }
}

impl Control {
    /// Binds an extended model or an existing model wrapped in `Existing`.
    /// The original `Control::bind` entry keeps its existing model and event
    /// semantics (C-45).
    pub fn bind_extended(
        model: ExtendedControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
    ) -> Result<ExtendedView> {
        if !gtk4::is_initialized() {
            return Err(Error::new(
                ErrorCode::ResourceUnavailable,
                "GTK 4 is not initialized",
            ));
        }
        let (sender, receiver) = mpsc::channel();
        let core = ExtendedViewCore::bind(model, tokens, accessibility, model_revision, sender)?;
        install_css();
        let state = Arc::new(Mutex::new(core));
        let root = GtkBox::new(Orientation::Vertical, 8);
        let modal: ModalRef = Rc::new(std::cell::RefCell::new(ModalState::default()));
        let initial_dialog = is_existing_dialog(&state);
        if !initial_dialog {
            render_extended(&root, &state, &modal, None, None);
        }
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
                if let ExtendedControlModel::Existing(old @ ControlModel::ConfirmationDialog(_)) =
                    &model
                {
                    let sink: Arc<dyn EventSink> = Arc::new(ExtendedEventSink(Arc::clone(&shared)));
                    present_dialog(&root, old, &tokens, &accessibility, &sink, &pending);
                }
            }
        });
        Ok(ExtendedView {
            root,
            state,
            events: ExtendedEventStream::new(receiver),
            modal,
        })
    }
}

fn is_existing_dialog(state: &Arc<Mutex<ExtendedViewCore>>) -> bool {
    matches!(
        state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .model,
        ExtendedControlModel::Existing(ControlModel::ConfirmationDialog(_))
    )
}

/// A bound extended control view.
pub struct ExtendedView {
    root: GtkBox,
    state: Arc<Mutex<ExtendedViewCore>>,
    events: ExtendedEventStream,
    modal: ModalRef,
}

impl ExtendedView {
    pub fn update(
        &mut self,
        model: ExtendedControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
    ) -> Result<()> {
        let previous_was_dialog = is_existing_dialog(&self.state);
        let focused_key = find_focused_key(&self.root);
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            state.update(model, tokens, accessibility, model_revision)?;
        }
        let (model, tokens, accessibility) = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            (
                state.model.clone(),
                state.tokens.clone(),
                state.accessibility.clone(),
            )
        };
        if let ExtendedControlModel::Existing(old @ ControlModel::ConfirmationDialog(_)) = &model {
            if !previous_was_dialog {
                self.modal.borrow_mut().trigger_focus = focused_key;
            }
            if self.root.is_mapped() {
                let sink: Arc<dyn EventSink> = Arc::new(ExtendedEventSink(Arc::clone(&self.state)));
                refresh_dialog(&self.root, old, &tokens, &accessibility, &sink, &self.modal);
            }
            return Ok(());
        }
        close_dialog(&self.modal);
        let trigger = if previous_was_dialog {
            self.modal.borrow_mut().trigger_focus.take()
        } else {
            None
        };
        render_extended(
            &self.root,
            &self.state,
            &self.modal,
            trigger.as_deref(),
            focused_key.as_deref(),
        );
        Ok(())
    }

    pub fn user_events(&self) -> ExtendedEventStream {
        self.events.clone()
    }

    pub fn widget(&self) -> &gtk4::Widget {
        self.root.upcast_ref()
    }

    pub fn model(&self) -> ExtendedControlModel {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .model
            .clone()
    }

    pub fn model_revision(&self) -> i64 {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .revision
    }

    pub fn destroy(self) {}
}

impl Drop for ExtendedView {
    fn drop(&mut self) {
        close_dialog(&self.modal);
    }
}

fn render_extended(
    root: &GtkBox,
    state: &Arc<Mutex<ExtendedViewCore>>,
    _modal: &ModalRef,
    preferred_focus: Option<&str>,
    previous_focus: Option<&str>,
) {
    let (model, tokens, accessibility) = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        (
            core.model.clone(),
            core.tokens.clone(),
            core.accessibility.clone(),
        )
    };
    let focused_key = find_focused_key(root);
    while let Some(child) = root.first_child() {
        root.remove(&child);
    }
    apply_extended_presentation(root, &model, &tokens, &accessibility);
    let content = build_extended_content(&model, state);
    root.append(&content);
    let fallback = collection_fallback_focus(&model);
    let configured = root.clone();
    let preferred = preferred_focus.map(str::to_string);
    let previous = previous_focus.map(str::to_string);
    gtk4::glib::idle_add_local_once(move || {
        if let Some(key) = preferred.as_deref() {
            if restore_focus(&configured, key) {
                return;
            }
            restore_focus(&configured, FOCUS_HEADING);
            return;
        }
        if let Some(key) = previous.as_deref() {
            if restore_focus(&configured, key) {
                return;
            }
            if let Some(key) = fallback.as_deref() {
                if restore_focus(&configured, key) {
                    return;
                }
            }
            if restore_focus(&configured, FOCUS_STATUS) {
                return;
            }
            restore_focus(&configured, FOCUS_HEADING);
            return;
        }
        if focused_key.is_some() {
            if restore_focus(&configured, FOCUS_STATUS) {
                return;
            }
            restore_focus(&configured, FOCUS_HEADING);
        }
    });
}

fn collection_fallback_focus(model: &ExtendedControlModel) -> Option<String> {
    let ExtendedControlModel::CollectionView(model) = model else {
        return None;
    };
    let index = collection_initial_focus(model)?;
    Some(focus_key(
        "collection-item",
        model.items[index].item_id.as_str(),
    ))
}

fn apply_extended_presentation(
    root: &GtkBox,
    model: &ExtendedControlModel,
    tokens: &DisplayTokens,
    accessibility: &AccessibilityPreferences,
) {
    if let ExtendedControlModel::Existing(old) = model {
        apply_presentation(root, old, tokens, accessibility);
        return;
    }
    for class in ["luwe-light", "luwe-dark", "luwe-hc", "luwe-reduced-motion"] {
        root.remove_css_class(class);
    }
    root.add_css_class(match tokens.theme {
        crate::model::Theme::Light => "luwe-light",
        crate::model::Theme::Dark => "luwe-dark",
        crate::model::Theme::HighContrast => "luwe-hc",
    });
    if accessibility.reduced_motion {
        root.add_css_class("luwe-reduced-motion");
    }
    root.set_direction(match model.direction() {
        Direction::Ltr => TextDirection::Ltr,
        Direction::Rtl => TextDirection::Rtl,
    });
    let name = match model {
        ExtendedControlModel::Textarea(model) => model.name.clone(),
        ExtendedControlModel::Checkbox(model) => model.name.clone(),
        ExtendedControlModel::Slider(model) => model.name.clone(),
        ExtendedControlModel::CollectionView(model) => model.name.clone(),
        ExtendedControlModel::FieldState(model) => model.field.name.clone(),
        ExtendedControlModel::Existing(old) => model_accessible_name(old),
    };
    root.update_property(&[Property::Label(&name)]);
}

fn build_extended_content(
    model: &ExtendedControlModel,
    state: &Arc<Mutex<ExtendedViewCore>>,
) -> GtkBox {
    match model {
        ExtendedControlModel::Existing(old) => {
            let sink: Arc<dyn EventSink> = Arc::new(ExtendedEventSink(Arc::clone(state)));
            build_content(old, &sink)
        }
        ExtendedControlModel::Textarea(model) => build_textarea(model, state),
        ExtendedControlModel::Checkbox(model) => build_checkbox(model, state),
        ExtendedControlModel::Slider(model) => build_slider(model, state),
        ExtendedControlModel::CollectionView(model) => build_collection(model, state),
        ExtendedControlModel::FieldState(model) => build_field_state(model, state),
    }
}

fn status_text(status: &FieldStatus) -> Option<String> {
    match status {
        FieldStatus::Idle => None,
        FieldStatus::Checking { text } => Some(format!("Checking: {text}")),
        FieldStatus::Invalid { reason, correction } => {
            Some(format!("Invalid: {reason}. {correction}"))
        }
        FieldStatus::Validated { text } => Some(format!("Validated: {text}")),
    }
}

fn status_heading(text: &str) -> GtkBox {
    let heading = GtkBox::new(Orientation::Horizontal, 0);
    heading.set_focusable(true);
    heading.add_css_class("luwe-heading");
    heading.set_accessible_role(AccessibleRole::Status);
    heading.append(&text_label(text));
    heading.set_widget_name(FOCUS_STATUS);
    heading.update_property(&[Property::Label(text)]);
    heading
}

fn availability_text(availability: &Availability) -> Option<String> {
    match availability {
        Availability::Enabled => None,
        Availability::ReadOnly { reason } => Some(format!("Read-only: {reason}")),
        Availability::Disabled { reason } => Some(format!("Unavailable: {reason}")),
    }
}

fn join_description(parts: &[Option<&str>]) -> String {
    let mut collected = Vec::new();
    for part in parts.iter().flatten() {
        if !part.is_empty() {
            collected.push(*part);
        }
    }
    collected.join(" ")
}

fn field_description(
    helper: Option<&str>,
    required: bool,
    status: &FieldStatus,
    availability: &Availability,
    extra: Option<&str>,
) -> String {
    let required_text = required.then_some("Required");
    let status_text = status_text(status);
    let availability_text = availability_text(availability);
    join_description(&[
        required_text,
        helper,
        availability_text.as_deref(),
        status_text.as_deref(),
        extra,
    ])
}

fn build_textarea(model: &TextareaModel, state: &Arc<Mutex<ExtendedViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.add_css_class("luwe-textarea");
    container.append(&heading_label(&model.name));
    if model.required {
        container.append(&helper_label("Required"));
    }
    if let Some(helper) = &model.helper_text {
        container.append(&helper_label(helper));
    }
    let (candidate, rejection) = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        (
            core.textarea_candidate().to_string(),
            core.textarea_rejection(),
        )
    };
    let editable = model.is_editable();
    let status = status_text(&model.status);

    // Read-only and disabled fields show their value without an edit surface
    // and leave the tab order; C-46 still requires the value and reason readable.
    if !editable {
        let value_label = text_label(&candidate);
        value_label.set_widget_name("textarea-value-readout");
        value_label.update_property(&[Property::Label(&model.name)]);
        container.append(&value_label);
        let description = field_description(
            model.helper_text.as_deref(),
            model.required,
            &model.status,
            &model.availability,
            rejection
                .map(|rejection| rejection.explanation(model.max_bytes))
                .as_deref(),
        );
        container.update_property(&[
            Property::Label(&model.name),
            Property::Description(&description),
        ]);
        if let Some(reason) = availability_reason(&model.availability) {
            let label = match model.availability {
                Availability::ReadOnly { .. } => helper_label(&format!("Read-only: {reason}")),
                Availability::Disabled { .. } => helper_label(&format!("Unavailable: {reason}")),
                Availability::Enabled => unreachable!(),
            };
            container.append(&label);
        }
        if let Some(text) = &status {
            container.append(&status_heading(text));
        }
        container.append(&explanation_label(rejection, model.max_bytes));
        return container;
    }

    let explanation = Label::new(None);
    explanation.set_wrap(true);
    explanation.set_natural_wrap_mode(gtk4::NaturalWrapMode::None);
    explanation.set_xalign(0.0);
    explanation.add_css_class("luwe-error");
    explanation.set_accessible_role(AccessibleRole::Status);
    explanation.set_widget_name("textarea-rejection");
    if let Some(rejection) = rejection {
        explanation.set_text(&rejection.explanation(model.max_bytes));
        explanation.set_visible(true);
    } else {
        explanation.set_visible(false);
    }

    let buffer = TextBuffer::new(None);
    buffer.set_text(&candidate);
    let text_view = TextView::with_buffer(&buffer);
    text_view.set_wrap_mode(WrapMode::WordChar);
    text_view.set_accepts_tab(false);
    text_view.set_cursor_visible(editable);
    text_view.set_editable(editable);
    text_view.set_sensitive(editable);
    text_view.set_focusable(editable);
    text_view.set_accessible_role(AccessibleRole::TextBox);
    text_view.set_widget_name(&focus_key("action", model.action_id.as_str()));
    let description = field_description(
        model.helper_text.as_deref(),
        model.required,
        &model.status,
        &model.availability,
        rejection
            .map(|rejection| rejection.explanation(model.max_bytes))
            .as_deref(),
    );
    text_view.update_property(&[
        Property::Label(&model.name),
        Property::Description(&description),
        Property::MultiLine(true),
        Property::ReadOnly(!editable),
        Property::Required(model.required),
        Property::ValueText(&candidate),
    ]);

    let scroller = ScrolledWindow::new();
    scroller.set_policy(PolicyType::Automatic, PolicyType::Automatic);
    scroller.set_min_content_height(96);
    scroller.set_hexpand(true);
    scroller.set_child(Some(&text_view));
    container.append(&scroller);

    let clear_button = if editable {
        let button = wrapped_button("Clear");
        button.set_widget_name(&focus_key("clear", model.control_id.as_str()));
        button.update_property(&[Property::Label("Clear")]);
        button.set_sensitive(editable && !candidate.is_empty());
        button.set_focusable(editable && !candidate.is_empty());
        container.append(&button);
        Some(button)
    } else {
        None
    };
    if let Some(text) = &status {
        container.append(&status_heading(text));
    }
    container.append(&explanation);

    let suppress = Rc::new(Cell::new(false));
    let pending = Rc::new(Cell::new(false));
    {
        let state = Arc::clone(state);
        let suppress_for_signal = Rc::clone(&suppress);
        let pending_for_signal = Rc::clone(&pending);
        let text_view_weak = text_view.downgrade();
        let explanation_weak = explanation.downgrade();
        let clear_weak = clear_button.as_ref().map(|button| button.downgrade());
        let buffer_weak = buffer.downgrade();
        buffer.connect_changed(move |_| {
            if suppress_for_signal.get() || pending_for_signal.replace(true) {
                return;
            }
            // One user action (paste, selection replace) can emit several
            // buffer changes; fold them into the final state before deciding.
            let state = Arc::clone(&state);
            let suppress = Rc::clone(&suppress_for_signal);
            let pending = Rc::clone(&pending_for_signal);
            let buffer_weak = buffer_weak.clone();
            let text_view_weak = text_view_weak.clone();
            let explanation_weak = explanation_weak.clone();
            let clear_weak = clear_weak.clone();
            gtk4::glib::idle_add_local_once(move || {
                pending.set(false);
                let Some(buffer) = buffer_weak.upgrade() else {
                    return;
                };
                apply_textarea_change(
                    &buffer,
                    &state,
                    &suppress,
                    text_view_weak.upgrade().as_ref(),
                    explanation_weak.upgrade().as_ref(),
                    clear_weak.as_ref().and_then(|weak| weak.upgrade()).as_ref(),
                );
            });
        });
    }

    if let Some(button) = &clear_button {
        let state = Arc::clone(state);
        let suppress = Rc::clone(&suppress);
        let text_view_weak = text_view.downgrade();
        let explanation_weak = explanation.downgrade();
        let clear_weak = button.downgrade();
        button.connect_clicked(move |_| {
            let cleared = {
                let mut core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::Textarea(model) = &core.model else {
                    return;
                };
                if !model.is_editable() || core.textarea_candidate().is_empty() {
                    return;
                }
                let action = model.action_id.clone();
                core.set_textarea_candidate(String::new());
                core.set_textarea_rejection(None);
                core.emit(
                    &action,
                    ExtendedUserEventKind::TextEditRequested {
                        value: String::new(),
                    },
                );
                true
            };
            if cleared {
                suppress.set(true);
                buffer.set_text("");
                suppress.set(false);
                if let Some(view) = text_view_weak.upgrade() {
                    view.grab_focus();
                }
                update_textarea_visuals(
                    &state,
                    text_view_weak.upgrade().as_ref(),
                    explanation_weak.upgrade().as_ref(),
                    clear_weak.upgrade().as_ref(),
                );
            }
        });
    }
    container
}

fn apply_textarea_change(
    buffer: &TextBuffer,
    state: &Arc<Mutex<ExtendedViewCore>>,
    suppress: &Rc<Cell<bool>>,
    text_view: Option<&TextView>,
    explanation: Option<&Label>,
    clear_button: Option<&GtkButton>,
) {
    let raw = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    let (editable, previous, max_bytes, action) = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        let ExtendedControlModel::Textarea(model) = &core.model else {
            return;
        };
        (
            model.is_editable(),
            core.textarea_candidate().to_string(),
            model.max_bytes,
            model.action_id.clone(),
        )
    };
    if !editable {
        suppress.set(true);
        buffer.set_text(&previous);
        suppress.set(false);
        return;
    }
    let normalized = normalize_textarea_input(&raw);
    if let Some(rejection) = textarea_rejection(&normalized, max_bytes) {
        suppress.set(true);
        buffer.set_text(&previous);
        suppress.set(false);
        let mut core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        core.set_textarea_rejection(Some(rejection));
        drop(core);
        update_textarea_visuals(state, text_view, explanation, clear_button);
        return;
    }
    if normalized != raw {
        suppress.set(true);
        buffer.set_text(&normalized);
        buffer.place_cursor(&buffer.end_iter());
        suppress.set(false);
    }
    if normalized != previous {
        let mut core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        core.set_textarea_candidate(normalized.clone());
        core.set_textarea_rejection(None);
        core.emit(
            &action,
            ExtendedUserEventKind::TextEditRequested { value: normalized },
        );
        drop(core);
        update_textarea_visuals(state, text_view, explanation, clear_button);
    }
}

fn explanation_label(rejection: Option<TextRejection>, max_bytes: u32) -> Label {
    let label = Label::new(None);
    label.set_wrap(true);
    label.set_natural_wrap_mode(gtk4::NaturalWrapMode::None);
    label.set_xalign(0.0);
    label.add_css_class("luwe-error");
    label.set_accessible_role(AccessibleRole::Status);
    label.set_widget_name("textarea-rejection");
    if let Some(rejection) = rejection {
        label.set_text(&rejection.explanation(max_bytes));
        label.set_visible(true);
    } else {
        label.set_visible(false);
    }
    label
}

fn update_textarea_visuals(
    state: &Arc<Mutex<ExtendedViewCore>>,
    text_view: Option<&TextView>,
    explanation: Option<&Label>,
    clear_button: Option<&GtkButton>,
) {
    let (candidate, rejection, model) = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        let ExtendedControlModel::Textarea(model) = &core.model else {
            return;
        };
        (
            core.textarea_candidate().to_string(),
            core.textarea_rejection(),
            model.clone(),
        )
    };
    let explanation_text = rejection.map(|rejection| rejection.explanation(model.max_bytes));
    let description = field_description(
        model.helper_text.as_deref(),
        model.required,
        &model.status,
        &model.availability,
        explanation_text.as_deref(),
    );
    if let Some(view) = text_view {
        view.update_property(&[
            Property::Description(&description),
            Property::ValueText(&candidate),
        ]);
    }
    if let Some(label) = explanation {
        if let Some(text) = &explanation_text {
            label.set_text(text);
            label.set_visible(true);
        } else {
            label.set_text("");
            label.set_visible(false);
        }
    }
    if let Some(button) = clear_button {
        let enabled = model.is_editable() && !candidate.is_empty();
        button.set_sensitive(enabled);
        button.set_focusable(enabled);
    }
}

fn build_checkbox(model: &CheckboxModel, state: &Arc<Mutex<ExtendedViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.add_css_class("luwe-checkbox");
    let candidate = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        core.checkbox_candidate()
    };
    let editable = model.is_editable();
    let check = CheckButton::new();
    check.set_child(Some(&text_label(&model.name)));
    check.set_widget_name(&focus_key("action", model.action_id.as_str()));
    check.set_active(candidate);
    check.set_sensitive(editable);
    check.set_focusable(editable);
    check.set_accessible_role(AccessibleRole::Checkbox);
    let description = field_description(
        model.helper_text.as_deref(),
        false,
        &model.status,
        &model.availability,
        None,
    );
    check.update_property(&[
        Property::Label(&model.name),
        Property::Description(&description),
    ]);
    check.update_state(&[State::Checked(if candidate {
        AccessibleTristate::True
    } else {
        AccessibleTristate::False
    })]);
    container.append(&check);
    if let Some(reason) = availability_reason(&model.availability) {
        if !matches!(model.availability, Availability::Enabled) {
            let label = match model.availability {
                Availability::ReadOnly { .. } => helper_label(&format!("Read-only: {reason}")),
                Availability::Disabled { .. } => helper_label(&format!("Unavailable: {reason}")),
                Availability::Enabled => unreachable!(),
            };
            container.append(&label);
        }
    }
    if let Some(text) = status_text(&model.status) {
        container.append(&status_heading(&text));
    }
    if let Some(helper) = &model.helper_text {
        container.append(&helper_label(helper));
    }

    let suppress = Rc::new(Cell::new(false));
    {
        let state = Arc::clone(state);
        let suppress = Rc::clone(&suppress);
        check.connect_toggled(move |button| {
            if suppress.get() {
                return;
            }
            let desired = {
                let mut core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::Checkbox(model) = &core.model else {
                    return;
                };
                if !model.is_editable() {
                    let candidate = core.checkbox_candidate();
                    drop(core);
                    suppress.set(true);
                    button.set_active(candidate);
                    suppress.set(false);
                    return;
                }
                let action = model.action_id.clone();
                let desired = !core.checkbox_candidate();
                core.set_checkbox_candidate(desired);
                core.emit(&action, ExtendedUserEventKind::CheckRequested { desired });
                desired
            };
            if button.is_active() != desired {
                suppress.set(true);
                button.set_active(desired);
                suppress.set(false);
            }
            button.update_state(&[State::Checked(if desired {
                AccessibleTristate::True
            } else {
                AccessibleTristate::False
            })]);
        });
    }
    {
        let state = Arc::clone(state);
        let suppress = Rc::clone(&suppress);
        let check_weak = check.downgrade();
        let space_down = Rc::new(Cell::new(false));
        let controller = EventControllerKey::new();
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let space_down_press = Rc::clone(&space_down);
        controller.connect_key_pressed(move |_, key, _, _| {
            if key != gtk4::gdk::Key::space {
                return gtk4::glib::Propagation::Proceed;
            }
            if space_down_press.replace(true) {
                return gtk4::glib::Propagation::Stop;
            }
            let desired = {
                let mut core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::Checkbox(model) = &core.model else {
                    return gtk4::glib::Propagation::Stop;
                };
                if !model.is_editable() {
                    return gtk4::glib::Propagation::Stop;
                }
                let action = model.action_id.clone();
                let desired = !core.checkbox_candidate();
                core.set_checkbox_candidate(desired);
                core.emit(&action, ExtendedUserEventKind::CheckRequested { desired });
                desired
            };
            if let Some(check) = check_weak.upgrade() {
                suppress.set(true);
                check.set_active(desired);
                suppress.set(false);
                check.update_state(&[State::Checked(if desired {
                    AccessibleTristate::True
                } else {
                    AccessibleTristate::False
                })]);
            }
            gtk4::glib::Propagation::Stop
        });
        let space_down_release = Rc::clone(&space_down);
        controller.connect_key_released(move |_, key, _, _| {
            if key == gtk4::gdk::Key::space {
                space_down_release.set(false);
            }
        });
        check.add_controller(controller);
    }
    container
}

fn build_slider(model: &SliderModel, state: &Arc<Mutex<ExtendedViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.add_css_class("luwe-slider");
    container.append(&heading_label(&model.name));
    let candidate = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        core.slider_candidate()
    };
    let editable = model.is_editable();
    let area = DrawingArea::new();
    area.set_content_width(240);
    area.set_content_height(48);
    area.set_hexpand(true);
    area.set_widget_name(&focus_key("action", model.action_id.as_str()));
    area.set_accessible_role(AccessibleRole::Slider);
    area.set_focusable(editable);
    area.set_sensitive(editable);
    let description = slider_description(model, candidate);
    area.update_property(&[
        Property::Label(&model.name),
        Property::Description(&description),
        Property::Orientation(Orientation::Horizontal),
        Property::ValueMin(f64::from(model.minimum)),
        Property::ValueMax(f64::from(model.maximum)),
        Property::ValueNow(f64::from(candidate)),
        Property::ValueText(&format!("{} {}", candidate, model.unit)),
    ]);
    {
        let state = Arc::clone(state);
        area.set_draw_func(move |area, cr, width, height| {
            let (candidate, minimum, maximum, direction) = {
                let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::Slider(model) = &core.model else {
                    return;
                };
                (
                    core.slider_candidate(),
                    model.minimum,
                    model.maximum,
                    model.direction,
                )
            };
            let theme = {
                let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                core.tokens.theme
            };
            draw_slider(
                area,
                cr,
                SliderPaint {
                    width,
                    height,
                    candidate,
                    minimum,
                    maximum,
                    direction,
                    theme,
                },
            );
        });
    }
    let candidate_label = text_label(&format!("Candidate: {candidate} {}", model.unit));
    candidate_label.set_widget_name("slider-candidate-readout");
    let actual_label = text_label(&format!("Actual: {} {}", model.actual, model.unit));
    actual_label.set_widget_name("slider-actual-readout");
    let range_label = text_label(&format!(
        "Range: {}–{} {}, step {}",
        model.minimum, model.maximum, model.unit, model.step
    ));
    range_label.add_css_class("luwe-secondary");
    container.append(&area);
    container.append(&candidate_label);
    container.append(&actual_label);
    container.append(&range_label);
    if let Some(reason) = availability_reason(&model.availability) {
        if !matches!(model.availability, Availability::Enabled) {
            let label = match model.availability {
                Availability::ReadOnly { .. } => helper_label(&format!("Read-only: {reason}")),
                Availability::Disabled { .. } => helper_label(&format!("Unavailable: {reason}")),
                Availability::Enabled => unreachable!(),
            };
            container.append(&label);
        }
    }
    if let Some(text) = status_text(&model.status) {
        container.append(&status_heading(&text));
    }
    if let Some(helper) = &model.helper_text {
        container.append(&helper_label(helper));
    }

    {
        let state = Arc::clone(state);
        let area_weak = area.downgrade();
        let candidate_weak = candidate_label.downgrade();
        let controller = EventControllerKey::new();
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        controller.connect_key_pressed(move |_, key, _, _| {
            let adjust = match key {
                gtk4::gdk::Key::Up => Some(SliderAdjust::Increase),
                gtk4::gdk::Key::Down => Some(SliderAdjust::Decrease),
                gtk4::gdk::Key::Home => Some(SliderAdjust::Minimum),
                gtk4::gdk::Key::End => Some(SliderAdjust::Maximum),
                gtk4::gdk::Key::Left | gtk4::gdk::Key::Right => {
                    let direction = {
                        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                        match &core.model {
                            ExtendedControlModel::Slider(model) => Some(model.direction),
                            _ => None,
                        }
                    };
                    match (direction, key) {
                        (Some(Direction::Ltr), gtk4::gdk::Key::Right)
                        | (Some(Direction::Rtl), gtk4::gdk::Key::Left) => {
                            Some(SliderAdjust::Increase)
                        }
                        (Some(Direction::Ltr), gtk4::gdk::Key::Left)
                        | (Some(Direction::Rtl), gtk4::gdk::Key::Right) => {
                            Some(SliderAdjust::Decrease)
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            let Some(adjust) = adjust else {
                return gtk4::glib::Propagation::Proceed;
            };
            let changed = {
                let mut core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::Slider(model) = &core.model else {
                    return gtk4::glib::Propagation::Stop;
                };
                if !model.is_editable() {
                    return gtk4::glib::Propagation::Stop;
                }
                let next = slider_step_value(
                    model.minimum,
                    model.maximum,
                    model.step,
                    core.slider_candidate(),
                    adjust,
                );
                if next == core.slider_candidate() {
                    false
                } else {
                    let action = model.action_id.clone();
                    core.set_slider_candidate(next);
                    core.emit(
                        &action,
                        ExtendedUserEventKind::SliderValueRequested { value: next },
                    );
                    true
                }
            };
            if changed {
                update_slider_visuals(
                    &state,
                    area_weak.upgrade().as_ref(),
                    candidate_weak.upgrade().as_ref(),
                );
            }
            gtk4::glib::Propagation::Stop
        });
        area.add_controller(controller);
    }
    {
        let state = Arc::clone(state);
        let area_weak = area.downgrade();
        let candidate_weak = candidate_label.downgrade();
        let click = GestureClick::new();
        click.set_button(1);
        let press_weak = area.downgrade();
        click.connect_pressed(move |_, _, _, _| {
            if let Some(area) = press_weak.upgrade() {
                area.grab_focus();
            }
        });
        click.connect_released(move |gesture, _, x, _| {
            let Some(area) = area_weak.upgrade() else {
                return;
            };
            let width = f64::from(area.width());
            let track = width - 2.0 * SLIDER_TRACK_PADDING;
            if track <= 0.0 {
                return;
            }
            let ratio = (x - SLIDER_TRACK_PADDING) / track;
            let changed = {
                let mut core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::Slider(model) = &core.model else {
                    return;
                };
                if !model.is_editable() {
                    return;
                }
                let rtl = model.direction == Direction::Rtl;
                let value =
                    slider_pointer_value(model.minimum, model.maximum, model.step, ratio, rtl);
                if value == core.slider_candidate() {
                    false
                } else {
                    let action = model.action_id.clone();
                    core.set_slider_candidate(value);
                    core.emit(
                        &action,
                        ExtendedUserEventKind::SliderValueRequested { value },
                    );
                    true
                }
            };
            if changed {
                update_slider_visuals(
                    &state,
                    area_weak.upgrade().as_ref(),
                    candidate_weak.upgrade().as_ref(),
                );
            }
            let _ = gesture;
        });
        area.add_controller(click);
    }
    container
}

fn slider_description(model: &SliderModel, candidate: i32) -> String {
    let mut parts = vec![
        format!(
            "Range {} to {} {}, step {}, unit {}.",
            model.minimum, model.maximum, model.unit, model.step, model.unit
        ),
        format!("Candidate {} {}.", candidate, model.unit),
        format!("Actual {} {}.", model.actual, model.unit),
    ];
    if let Some(text) = status_text(&model.status) {
        parts.push(text);
    }
    if let Some(text) = availability_text(&model.availability) {
        parts.push(text);
    }
    if let Some(helper) = &model.helper_text {
        parts.push(helper.clone());
    }
    parts.join(" ")
}

fn update_slider_visuals(
    state: &Arc<Mutex<ExtendedViewCore>>,
    area: Option<&DrawingArea>,
    candidate_label: Option<&Label>,
) {
    let (model, candidate, description) = {
        let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        let ExtendedControlModel::Slider(model) = &core.model else {
            return;
        };
        let candidate = core.slider_candidate();
        (
            model.clone(),
            candidate,
            slider_description(model, candidate),
        )
    };
    if let Some(area) = area {
        area.update_property(&[
            Property::Description(&description),
            Property::ValueNow(f64::from(candidate)),
            Property::ValueText(&format!("{} {}", candidate, model.unit)),
        ]);
        area.queue_draw();
    }
    if let Some(label) = candidate_label {
        label.set_text(&format!("Candidate: {candidate} {}", model.unit));
    }
}

#[derive(Clone, Copy)]
struct SliderPaint {
    width: i32,
    height: i32,
    candidate: i32,
    minimum: i32,
    maximum: i32,
    direction: Direction,
    theme: crate::model::Theme,
}

fn draw_slider(area: &DrawingArea, cr: &gtk4::cairo::Context, paint: SliderPaint) {
    let rtl = paint.direction == Direction::Rtl;
    let center_y = f64::from(paint.height) / 2.0;
    let start_x = SLIDER_TRACK_PADDING;
    let end_x = f64::from(paint.width) - SLIDER_TRACK_PADDING;
    if end_x <= start_x {
        return;
    }
    let span = f64::from(paint.maximum) - f64::from(paint.minimum);
    let ratio = if span > 0.0 {
        (f64::from(paint.candidate) - f64::from(paint.minimum)) / span
    } else {
        0.0
    }
    .clamp(0.0, 1.0);
    let visual = if rtl { 1.0 - ratio } else { ratio };
    let thumb_x = start_x + visual * (end_x - start_x);
    let (track, accent, high_contrast) = match paint.theme {
        crate::model::Theme::Light => ((0.843, 0.863, 0.910, 1.0), (0.0, 0.404, 0.753, 1.0), false),
        crate::model::Theme::Dark => (
            (0.290, 0.302, 0.329, 1.0),
            (0.541, 0.706, 0.973, 1.0),
            false,
        ),
        crate::model::Theme::HighContrast => {
            let color = area.style_context().color();
            let value = (
                f64::from(color.red()),
                f64::from(color.green()),
                f64::from(color.blue()),
                f64::from(color.alpha()),
            );
            (value, value, true)
        }
    };
    cr.set_line_width(if high_contrast { 2.0 } else { 4.0 });
    cr.set_source_rgba(track.0, track.1, track.2, track.3);
    cr.move_to(start_x, center_y);
    cr.line_to(end_x, center_y);
    let _ = cr.stroke();
    let fill_start = if rtl { end_x } else { start_x };
    cr.set_line_width(if high_contrast { 3.0 } else { 4.0 });
    cr.set_source_rgba(accent.0, accent.1, accent.2, accent.3);
    cr.move_to(fill_start, center_y);
    cr.line_to(thumb_x, center_y);
    let _ = cr.stroke();
    cr.set_source_rgba(accent.0, accent.1, accent.2, accent.3);
    cr.arc(thumb_x, center_y, 8.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
    if area.has_focus() {
        cr.set_line_width(if high_contrast { 3.0 } else { 2.0 });
        cr.set_source_rgba(accent.0, accent.1, accent.2, accent.3);
        cr.arc(
            thumb_x,
            center_y,
            if high_contrast { 12.0 } else { 11.0 },
            0.0,
            std::f64::consts::TAU,
        );
        let _ = cr.stroke();
    }
}

fn build_field_state(model: &FieldStateModel, state: &Arc<Mutex<ExtendedViewCore>>) -> GtkBox {
    let field = &model.field;
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.add_css_class("luwe-field-state");
    let mut heading = field.name.clone();
    if let Some(unit) = &field.unit {
        heading.push_str(&format!(" ({unit})"));
    }
    container.append(&heading_label(&heading));
    if let Some(scope) = &field.scope {
        container.append(&helper_label(scope));
    }
    let editable = model.is_editable();
    let description = field_description(
        field.helper_text.as_deref(),
        false,
        &model.status,
        &field.availability,
        None,
    );
    match &field.availability {
        Availability::Enabled => {
            let entry = gtk4::Entry::new();
            entry.set_widget_name(&focus_key("action", field.action_id.as_str()));
            entry.set_text(field.value.as_deref().unwrap_or(""));
            entry.set_editable(editable);
            entry.set_sensitive(editable);
            entry.set_focusable(editable);
            entry.update_property(&[
                Property::Label(&field.name),
                Property::Description(&description),
                Property::ReadOnly(!editable),
            ]);
            let action = field.action_id.clone();
            let shared = Arc::clone(state);
            entry.connect_activate(move |entry| {
                let core = shared.lock().unwrap_or_else(|poison| poison.into_inner());
                core.emit_existing(
                    &action,
                    UserEventKind::FieldEditRequested {
                        value: entry.text().to_string(),
                    },
                );
            });
            container.append(&entry);
        }
        Availability::ReadOnly { reason } => {
            container.append(&text_label(field.value.as_deref().unwrap_or("")));
            container.append(&helper_label(&format!("Read-only: {reason}")));
        }
        Availability::Disabled { reason } => {
            let entry = gtk4::Entry::new();
            entry.set_widget_name(&focus_key("action", field.action_id.as_str()));
            entry.set_text(field.value.as_deref().unwrap_or(""));
            entry.set_sensitive(false);
            entry.set_focusable(false);
            container.append(&entry);
            container.append(&helper_label(reason));
        }
    }
    if let Some(text) = status_text(&model.status) {
        container.append(&status_heading(&text));
    }
    if let Some(helper) = &field.helper_text {
        container.append(&helper_label(helper));
    }
    container
}

fn build_collection(model: &CollectionViewModel, state: &Arc<Mutex<ExtendedViewCore>>) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, 6);
    container.add_css_class("luwe-collection");
    container.update_property(&[Property::Label(&model.name)]);
    let heading = heading_label(&model.name);
    container.append(&heading);
    if let Some(sort) = &model.sort_label {
        container.append(&helper_label(sort));
    }
    if let Some(reason) = availability_reason(&model.availability) {
        if !matches!(model.availability, Availability::Enabled) {
            let label = match model.availability {
                Availability::ReadOnly { .. } => helper_label(&format!("Read-only: {reason}")),
                Availability::Disabled { .. } => helper_label(&format!("Unavailable: {reason}")),
                Availability::Enabled => unreachable!(),
            };
            container.append(&label);
        }
    }

    let group_disabled = availability_is_disabled(&model.availability);
    match &model.state {
        CollectionState::Ready => match model.view_mode {
            ViewMode::List => {
                let list = GtkBox::new(Orientation::Vertical, 4);
                list.set_accessible_role(AccessibleRole::List);
                list.set_widget_name("collection-list");
                for item in &model.items {
                    list.append(&build_collection_item(model, item, state, group_disabled));
                }
                container.append(&list);
            }
            ViewMode::Grid => {
                let grid = FlowBox::new();
                grid.set_accessible_role(AccessibleRole::Grid);
                grid.set_selection_mode(GtkSelectionMode::None);
                grid.set_homogeneous(true);
                grid.set_min_children_per_line(1);
                grid.set_max_children_per_line(model.items.len().max(1) as u32);
                grid.set_column_spacing(8);
                grid.set_row_spacing(8);
                grid.set_valign(Align::Start);
                grid.set_widget_name(COLLECTION_GRID_NAME);
                for item in &model.items {
                    let child = FlowBoxChild::new();
                    child.set_focusable(false);
                    child.set_child(Some(&build_collection_item(
                        model,
                        item,
                        state,
                        group_disabled,
                    )));
                    grid.insert(&child, -1);
                }
                container.append(&grid);
            }
        },
        CollectionState::Empty { text } => {
            container.append(&text_label(text));
        }
        CollectionState::Loading { text } => {
            container.append(&text_label(text));
        }
        CollectionState::Failed { reason } => {
            container.append(&text_label(reason));
        }
    }

    let count = model.selected_item_ids.len();
    let count_changed = {
        let mut core = state.lock().unwrap_or_else(|poison| poison.into_inner());
        let changed = core.last_selection_count != Some(count);
        core.last_selection_count = Some(count);
        changed
    };
    let status_label = Label::new(Some(&format!("{count} selected")));
    status_label.set_widget_name(COLLECTION_STATUS_NAME);
    status_label.set_xalign(0.0);
    status_label.add_css_class("luwe-secondary");
    status_label.set_accessible_role(if count_changed {
        AccessibleRole::Status
    } else {
        AccessibleRole::Label
    });
    status_label.update_property(&[Property::Label(&format!("{count} selected"))]);
    container.append(&status_label);

    attach_collection_input(&container, model, state);
    container
}

fn build_collection_item(
    model: &CollectionViewModel,
    item: &CollectionItem,
    state: &Arc<Mutex<ExtendedViewCore>>,
    group_disabled: bool,
) -> GtkBox {
    let selected = model.selected_item_ids.contains(&item.item_id);
    let disabled = item.is_disabled() || group_disabled;
    let row = GtkBox::new(Orientation::Vertical, 2);
    row.add_css_class("luwe-collection-item");
    if selected {
        row.add_css_class("luwe-selected");
    }
    let marker = if selected { "\u{2713} " } else { "" };
    let name = text_label(&format!("{marker}{}", item.name));
    row.append(&name);
    if selected {
        let selected_label = helper_label("Selected");
        selected_label.set_widget_name("collection-item-selected");
        row.append(&selected_label);
    }
    if let Some(details) = &item.details {
        row.append(&helper_label(details));
    }
    let mut description_parts: Vec<String> = Vec::new();
    if selected {
        description_parts.push("Selected".to_string());
    }
    if let Some(details) = &item.details {
        description_parts.push(details.clone());
    }
    if let Some(text) = availability_text(&item.availability) {
        description_parts.push(text.clone());
        row.append(&helper_label(&text));
    }
    let description = description_parts.join(" ");
    row.set_widget_name(&format!(
        "{COLLECTION_ITEM_PREFIX}{}",
        item.item_id.as_str()
    ));
    row.set_accessible_role(match model.view_mode {
        ViewMode::List => AccessibleRole::ListItem,
        ViewMode::Grid => AccessibleRole::GridCell,
    });
    row.update_property(&[
        Property::Label(&item.name),
        Property::Description(&description),
    ]);
    row.update_state(&[State::Selected(Some(selected)), State::Disabled(disabled)]);
    row.set_focusable(!disabled);
    row.set_sensitive(!disabled);

    if !disabled {
        let click = GestureClick::new();
        click.set_button(1);
        let row_weak = row.downgrade();
        click.connect_pressed(move |_, _, _, _| {
            if let Some(row) = row_weak.upgrade() {
                row.grab_focus();
            }
        });
        let state = Arc::clone(state);
        let item_id = item.item_id.clone();
        click.connect_released(move |gesture, _, _, _| {
            let ctrl = gesture
                .current_event_state()
                .contains(gtk4::gdk::ModifierType::CONTROL_MASK);
            let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
            let ExtendedControlModel::CollectionView(model) = &core.model else {
                return;
            };
            if !collection_selection_allowed(model) {
                return;
            }
            let toggle = model.selection_mode == SelectionMode::Multiple && ctrl;
            let proposal = collection_selection_proposal(model, &item_id, toggle);
            if proposal != model.selected_item_ids {
                let action = model.selection_action_id.clone();
                core.emit(
                    &action,
                    ExtendedUserEventKind::CollectionSelectionRequested {
                        selected_item_ids: proposal,
                        item_id: item_id.clone(),
                    },
                );
            }
        });
        row.add_controller(click);
    }
    row
}

fn attach_collection_input(
    container: &GtkBox,
    model: &CollectionViewModel,
    state: &Arc<Mutex<ExtendedViewCore>>,
) {
    let inside = Rc::new(Cell::new(false));
    let enter = EventControllerFocus::new();
    {
        let container_weak = container.downgrade();
        let state = Arc::clone(state);
        let inside_enter = Rc::clone(&inside);
        enter.connect_enter(move |_| {
            if inside_enter.replace(true) {
                return;
            }
            let Some(container) = container_weak.upgrade() else {
                return;
            };
            let state = Arc::clone(&state);
            gtk4::glib::idle_add_local_once(move || {
                let Some(heading) = find_widget_by_name(&container, FOCUS_HEADING) else {
                    return;
                };
                if !heading.has_focus() {
                    return;
                }
                let target = {
                    let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                    let ExtendedControlModel::CollectionView(model) = &core.model else {
                        return;
                    };
                    collection_initial_focus(model).map(|index| {
                        focus_key("collection-item", model.items[index].item_id.as_str())
                    })
                };
                if let Some(key) = target {
                    if let Some(widget) = find_widget_by_name(&container, &key) {
                        if widget.is_sensitive() && widget.is_focusable() {
                            widget.grab_focus();
                        }
                    }
                }
            });
        });
    }
    {
        let inside_leave = Rc::clone(&inside);
        enter.connect_leave(move |_| {
            inside_leave.set(false);
        });
    }
    container.add_controller(enter);

    {
        let state = Arc::clone(state);
        let container_weak = container.downgrade();
        let controller = EventControllerKey::new();
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        controller.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(container) = container_weak.upgrade() else {
                return gtk4::glib::Propagation::Proceed;
            };
            let focused = find_focused_key(&container);
            let focused_item = focused
                .as_deref()
                .and_then(|key| key.strip_prefix(COLLECTION_ITEM_PREFIX))
                .map(ItemId::new);

            if key == gtk4::gdk::Key::space {
                let Some(item_id) = focused_item else {
                    return gtk4::glib::Propagation::Stop;
                };
                let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::CollectionView(model) = &core.model else {
                    return gtk4::glib::Propagation::Stop;
                };
                if !collection_selection_allowed(model) {
                    return gtk4::glib::Propagation::Stop;
                }
                let toggle = model.selection_mode == SelectionMode::Multiple;
                let proposal = collection_selection_proposal(model, &item_id, toggle);
                if proposal != model.selected_item_ids {
                    let action = model.selection_action_id.clone();
                    core.emit(
                        &action,
                        ExtendedUserEventKind::CollectionSelectionRequested {
                            selected_item_ids: proposal,
                            item_id,
                        },
                    );
                }
                return gtk4::glib::Propagation::Stop;
            }

            let menu_key = key == gtk4::gdk::Key::Menu
                || (key == gtk4::gdk::Key::F10
                    && modifiers.contains(gtk4::gdk::ModifierType::SHIFT_MASK));
            if menu_key {
                let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::CollectionView(model) = &core.model else {
                    return gtk4::glib::Propagation::Stop;
                };
                if let Some((origin, target)) =
                    collection_menu_request(model, focused_item.as_ref())
                {
                    core.emit_collection_menu(origin, target);
                }
                return gtk4::glib::Propagation::Stop;
            }

            let direction = match key {
                gtk4::gdk::Key::Up => NavigationDirection::Up,
                gtk4::gdk::Key::Down => NavigationDirection::Down,
                gtk4::gdk::Key::Left => NavigationDirection::Left,
                gtk4::gdk::Key::Right => NavigationDirection::Right,
                _ => return gtk4::glib::Propagation::Proceed,
            };
            let target_key = {
                let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
                let ExtendedControlModel::CollectionView(model) = &core.model else {
                    return gtk4::glib::Propagation::Proceed;
                };
                if !model.state.is_ready() {
                    return gtk4::glib::Propagation::Stop;
                }
                let Some(current) = focused_item
                    .as_ref()
                    .and_then(|id| model.items.iter().position(|item| &item.item_id == id))
                else {
                    if direction == NavigationDirection::Down {
                        return collection_initial_focus(model).map_or(
                            gtk4::glib::Propagation::Stop,
                            |index| {
                                focus_collection_item(
                                    &container,
                                    model.items[index].item_id.as_str(),
                                );
                                gtk4::glib::Propagation::Stop
                            },
                        );
                    }
                    return gtk4::glib::Propagation::Stop;
                };
                let target = match model.view_mode {
                    ViewMode::List => collection_list_target(model, current, direction),
                    ViewMode::Grid => {
                        let positions = collection_grid_positions(&container, model);
                        collection_grid_target(model, &positions, current, direction)
                    }
                };
                let Some(index) = target else {
                    return gtk4::glib::Propagation::Stop;
                };
                let key = focus_key("collection-item", model.items[index].item_id.as_str());
                Some(key)
            };
            if let Some(key) = target_key {
                if let Some(widget) = find_widget_by_name(&container, &key) {
                    if widget.is_sensitive() && widget.is_focusable() {
                        widget.grab_focus();
                    }
                }
            }
            gtk4::glib::Propagation::Stop
        });
        container.add_controller(controller);
    }

    {
        let state = Arc::clone(state);
        let container_weak = container.downgrade();
        let click = GestureClick::new();
        click.set_button(3);
        click.connect_pressed(move |_, _, x, y| {
            let Some(container) = container_weak.upgrade() else {
                return;
            };
            let picked = container.pick(x, y, PickFlags::DEFAULT | PickFlags::INSENSITIVE);
            let clicked = picked.and_then(|widget| item_id_under(&widget, &container));
            let core = state.lock().unwrap_or_else(|poison| poison.into_inner());
            let ExtendedControlModel::CollectionView(model) = &core.model else {
                return;
            };
            if let Some((origin, target)) = collection_menu_request(model, clicked.as_ref()) {
                core.emit_collection_menu(origin, target);
            }
        });
        container.add_controller(click);
    }
    let _ = model;
}

fn focus_collection_item(container: &GtkBox, item_id: &str) {
    let key = focus_key("collection-item", item_id);
    if let Some(widget) = find_widget_by_name(container, &key) {
        if widget.is_sensitive() && widget.is_focusable() {
            widget.grab_focus();
        }
    }
}

fn item_id_under(widget: &gtk4::Widget, container: &GtkBox) -> Option<ItemId> {
    let mut current = Some(widget.clone());
    while let Some(widget) = current {
        let name = widget.widget_name();
        if let Some(id) = name.strip_prefix(COLLECTION_ITEM_PREFIX) {
            return Some(ItemId::new(id));
        }
        if widget == container.clone().upcast::<gtk4::Widget>() {
            return None;
        }
        current = widget.parent();
    }
    None
}

fn collection_grid_positions(container: &GtkBox, model: &CollectionViewModel) -> Vec<(f64, f64)> {
    let grid = find_widget_by_name(container, COLLECTION_GRID_NAME);
    if let Some(grid) = &grid {
        let mut positions = Vec::with_capacity(model.items.len());
        let mut complete = true;
        for item in &model.items {
            let key = focus_key("collection-item", item.item_id.as_str());
            let Some(widget) = find_widget_by_name(container, &key) else {
                complete = false;
                break;
            };
            let Some(bounds) = widget.compute_bounds(grid) else {
                complete = false;
                break;
            };
            if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
                complete = false;
                break;
            }
            positions.push((
                f64::from(bounds.x()) + f64::from(bounds.width()) / 2.0,
                f64::from(bounds.y()) + f64::from(bounds.height()) / 2.0,
            ));
        }
        if complete {
            return positions;
        }
    }
    let columns = grid
        .map(|grid| {
            let width = grid.width();
            if width > 0 {
                (width / GRID_MIN_TILE_WIDTH).max(1) as usize
            } else {
                3
            }
        })
        .unwrap_or(3);
    let rtl = model.direction == Direction::Rtl;
    model
        .items
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let row = index / columns;
            let column = index % columns;
            let visual_column = if rtl { columns - 1 - column } else { column };
            (
                visual_column as f64 * f64::from(GRID_MIN_TILE_WIDTH),
                row as f64 * f64::from(GRID_MIN_TILE_WIDTH),
            )
        })
        .collect()
}
