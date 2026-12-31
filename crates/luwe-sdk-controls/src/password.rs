//! Dedicated secure password input binding (C-47, secure-text.md).
//!
//! Secrets never enter models, ordinary/extended event streams or accessible
//! value properties. The only way out is a single exclusive `SecretValue`
//! handed to the host's submit handler.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{compiler_fence, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use gtk4::accessible::{AccessibleExtManual, Property, State};
use gtk4::gdk::{Key, ModifierType};
use gtk4::glib::{Propagation, WeakRef};
use gtk4::prelude::*;
use gtk4::{
    AccessibleRole, Box as GtkBox, Button as GtkButton, EventControllerKey, EventSequenceState,
    GestureClick, Label, Orientation, PasswordEntry, PropagationPhase,
};

use crate::model::{AccessibilityPreferences, ActionId, ControlId, DisplayTokens, Theme};
use crate::view::{
    find_focused_key, focus_key, heading_label, helper_label, install_css, restore_focus,
    FOCUS_HEADING,
};

const MAX_SECRET_BYTES: usize = 4096;

static NEXT_VIEW_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(test)]
static FORCE_INSECURE_INPUT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn allocate_view_id() -> u64 {
    NEXT_VIEW_ID.fetch_add(1, Ordering::Relaxed)
}

fn lock_core(core: &Arc<Mutex<PasswordCore>>) -> MutexGuard<'_, PasswordCore> {
    core.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Host-facing password state. Every variant is non-secret.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PasswordState {
    #[default]
    Editable,
    Checking {
        text: String,
    },
    Error {
        reason: String,
    },
    ReadOnly {
        reason: String,
    },
    Disabled {
        reason: String,
    },
}

impl PasswordState {
    fn validate(&self) -> Result<(), PasswordError> {
        match self {
            PasswordState::Editable => Ok(()),
            PasswordState::Checking { text } => validate_required_text(text, "checking text"),
            PasswordState::Error { reason }
            | PasswordState::ReadOnly { reason }
            | PasswordState::Disabled { reason } => validate_required_text(reason, "state reason"),
        }
    }
}

/// Public password model; it never carries a secret or candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordModel {
    pub field_id: ControlId,
    pub submit_action_id: ActionId,
    pub name: String,
    pub help: Option<String>,
    pub state: PasswordState,
}

impl PasswordModel {
    pub fn validate(&self) -> Result<(), PasswordError> {
        validate_identifier(self.field_id.as_str(), "field_id")?;
        validate_identifier(self.submit_action_id.as_str(), "submit_action_id")?;
        validate_required_text(&self.name, "name")?;
        if let Some(help) = &self.help {
            if help.contains('\0') {
                return Err(invalid("help must contain no NUL"));
            }
        }
        self.state.validate()
    }
}

/// Stable error categories for the dedicated password binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PasswordErrorCode {
    InvalidArgument,
    SecureInputUnavailable,
}

impl PasswordErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            PasswordErrorCode::InvalidArgument => "InvalidArgument",
            PasswordErrorCode::SecureInputUnavailable => "SecureInputUnavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordError {
    pub code: PasswordErrorCode,
    pub diagnostic: String,
}

impl PasswordError {
    fn new(code: PasswordErrorCode, diagnostic: impl Into<String>) -> Self {
        Self {
            code,
            diagnostic: diagnostic.into(),
        }
    }
}

impl fmt::Display for PasswordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.diagnostic)
    }
}

impl std::error::Error for PasswordError {}

fn invalid(diagnostic: impl Into<String>) -> PasswordError {
    PasswordError::new(PasswordErrorCode::InvalidArgument, diagnostic)
}

fn secure_input_unavailable(diagnostic: impl Into<String>) -> PasswordError {
    PasswordError::new(PasswordErrorCode::SecureInputUnavailable, diagnostic)
}

fn validate_identifier(value: &str, what: &str) -> Result<(), PasswordError> {
    if value.is_empty() || value.contains('\0') {
        return Err(invalid(format!(
            "{what} must be non-empty and contain no NUL"
        )));
    }
    Ok(())
}

fn validate_required_text(value: &str, what: &str) -> Result<(), PasswordError> {
    validate_identifier(value, what)
}

/// Exclusive secret value. It is neither cloneable nor serializable, debug
/// output is fixed, and its storage is wiped before deallocation.
///
/// ```compile_fail
/// use luwe_sdk_controls::SecretValue;
/// fn duplicate(value: &SecretValue) -> SecretValue {
///     value.clone()
/// }
/// ```
pub struct SecretValue {
    bytes: Vec<u8>,
}

impl SecretValue {
    /// Builds a one-time secret payload from an already validated secure input
    /// source. Used by runtime adapters that own the protected buffer.
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    /// Borrows the UTF-8 bytes for this single host operation.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue([REDACTED])")
    }
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        wipe_vec(&mut self.bytes);
    }
}

/// One-time payload delivered to the binding's synchronous submit handler.
#[derive(Debug)]
pub struct PasswordSubmission {
    pub view_id: u64,
    pub field_id: ControlId,
    pub submit_action_id: ActionId,
    pub model_revision: i64,
    pub secret: SecretValue,
}

fn wipe_bytes(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

fn wipe_vec(buffer: &mut Vec<u8>) {
    wipe_bytes(buffer.as_mut_slice());
    buffer.clear();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PasswordRejection {
    ForbiddenCharacter,
    TooLong,
}

impl PasswordRejection {
    fn explanation(self) -> &'static str {
        match self {
            PasswordRejection::ForbiddenCharacter => {
                "Change not applied: line breaks and control characters are not allowed. The previous input is unchanged."
            }
            PasswordRejection::TooLong => {
                "Change not applied: the password exceeds 4096 UTF-8 bytes. The previous input is unchanged."
            }
        }
    }
}

fn validate_secret_input(value: &str) -> Result<(), PasswordRejection> {
    if value.chars().any(|ch| {
        matches!(
            ch,
            '\0' | '\r' | '\n' | '\u{0085}' | '\u{2028}' | '\u{2029}'
        )
    }) {
        return Err(PasswordRejection::ForbiddenCharacter);
    }
    if value.len() > MAX_SECRET_BYTES {
        return Err(PasswordRejection::TooLong);
    }
    Ok(())
}

fn secure_input_available() -> bool {
    if !gtk4::is_initialized() {
        return false;
    }
    #[cfg(test)]
    if FORCE_INSECURE_INPUT.load(Ordering::SeqCst) {
        return false;
    }
    // GtkPasswordEntry is the only protected-input path GTK 4 offers; verify
    // the widget exposes the protected text-box role before binding.
    let probe = PasswordEntry::new();
    probe.accessible_role() == AccessibleRole::TextBox
}

struct PasswordCore {
    view_id: u64,
    model: PasswordModel,
    tokens: DisplayTokens,
    accessibility: AccessibilityPreferences,
    revision: i64,
    candidate: Vec<u8>,
    rejection: Option<PasswordRejection>,
    displayed_rejection: Option<PasswordRejection>,
    last_description: String,
    submitted: bool,
    unavailable: bool,
}

impl Drop for PasswordCore {
    fn drop(&mut self) {
        wipe_vec(&mut self.candidate);
    }
}

impl fmt::Debug for PasswordCore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordCore")
            .field("view_id", &self.view_id)
            .field("model", &self.model)
            .field("revision", &self.revision)
            .field("candidate", &"[REDACTED]")
            .field("rejection", &self.rejection)
            .field("submitted", &self.submitted)
            .field("unavailable", &self.unavailable)
            .finish()
    }
}

impl PasswordCore {
    fn new(
        model: PasswordModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        revision: i64,
        view_id: u64,
        capable: bool,
    ) -> Result<Self, PasswordError> {
        if revision < 0 {
            return Err(invalid(
                "initial model_revision must be a non-negative integer",
            ));
        }
        model.validate()?;
        if !capable {
            return Err(secure_input_unavailable(
                "GTK 4 protected password input is unavailable",
            ));
        }
        Ok(Self {
            view_id,
            model,
            tokens,
            accessibility,
            revision,
            candidate: Vec::new(),
            rejection: None,
            displayed_rejection: None,
            last_description: String::new(),
            submitted: false,
            unavailable: false,
        })
    }

    fn accept_update(
        &mut self,
        model: PasswordModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        revision: i64,
        capable: bool,
    ) -> Result<(), PasswordError> {
        if revision <= self.revision {
            return Err(invalid("model_revision must strictly increase"));
        }
        model.validate()?;
        if !capable {
            self.discard_candidate();
            self.unavailable = true;
            return Err(secure_input_unavailable(
                "GTK 4 protected password input is unavailable",
            ));
        }
        self.model = model;
        self.tokens = tokens;
        self.accessibility = accessibility;
        self.revision = revision;
        self.discard_candidate();
        self.submitted = false;
        self.unavailable = false;
        Ok(())
    }

    fn is_editable_state(&self) -> bool {
        matches!(
            self.model.state,
            PasswordState::Editable | PasswordState::Error { .. }
        )
    }

    fn can_edit(&self) -> bool {
        self.is_editable_state() && !self.submitted && !self.unavailable
    }

    fn can_clear(&self) -> bool {
        self.can_edit() && !self.candidate.is_empty()
    }

    fn can_submit(&self) -> bool {
        self.can_edit() && !self.candidate.is_empty() && self.rejection.is_none()
    }

    fn discard_candidate(&mut self) {
        wipe_vec(&mut self.candidate);
        self.rejection = None;
    }

    fn set_candidate(&mut self, bytes: &[u8]) {
        wipe_vec(&mut self.candidate);
        self.candidate.extend_from_slice(bytes);
        self.rejection = None;
    }

    fn state_text(&self) -> Option<String> {
        if self.unavailable {
            return Some("Secure input unavailable".to_string());
        }
        if self.submitted {
            return Some("Awaiting host result".to_string());
        }
        match &self.model.state {
            PasswordState::Editable => None,
            PasswordState::Checking { text } => Some(format!("Checking: {text}")),
            PasswordState::Error { reason } => Some(format!("Error: {reason}")),
            PasswordState::ReadOnly { reason } => Some(format!("Read-only: {reason}")),
            PasswordState::Disabled { reason } => Some(format!("Unavailable: {reason}")),
        }
    }

    fn description(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if let Some(help) = &self.model.help {
            if !help.is_empty() {
                parts.push(help);
            }
        }
        let state_text = self.state_text();
        if let Some(text) = &state_text {
            parts.push(text);
        }
        if let Some(rejection) = self.rejection {
            parts.push(rejection.explanation());
        }
        parts.join(" ")
    }
}

fn entry_key(field_id: &str) -> String {
    focus_key("password-entry", field_id)
}

fn status_key(field_id: &str) -> String {
    focus_key("password-status", field_id)
}

fn clear_key(field_id: &str) -> String {
    focus_key("password-clear", field_id)
}

fn submit_key(field_id: &str) -> String {
    focus_key("password-submit", field_id)
}

/// A bound dedicated password view. It has no event stream and no
/// secret readback; the host receives secrets only through its submit handler.
pub struct PasswordBinding {
    root: GtkBox,
    core: Arc<Mutex<PasswordCore>>,
    submit_handler: Rc<dyn Fn(PasswordSubmission)>,
}

impl PasswordBinding {
    pub fn bind(
        model: PasswordModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
        submit_handler: impl Fn(PasswordSubmission) + 'static,
    ) -> Result<Self, PasswordError> {
        let capable = secure_input_available();
        let core = PasswordCore::new(
            model,
            tokens,
            accessibility,
            model_revision,
            allocate_view_id(),
            capable,
        )?;
        install_css();
        let state = Arc::new(Mutex::new(core));
        let root = GtkBox::new(Orientation::Vertical, 4);
        let handler: Rc<dyn Fn(PasswordSubmission)> = Rc::new(submit_handler);
        render(&root, &state, &handler, None);
        Ok(Self {
            root,
            core: state,
            submit_handler: handler,
        })
    }

    pub fn update(
        &mut self,
        model: PasswordModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: i64,
    ) -> Result<(), PasswordError> {
        let capable = secure_input_available();
        let outcome = {
            let mut core = lock_core(&self.core);
            core.accept_update(model, tokens, accessibility, model_revision, capable)
        };
        // Both an accepted update and a capability loss change the visible
        // surface; invalid arguments leave the bound view untouched.
        let should_render = match &outcome {
            Ok(()) => true,
            Err(error) => error.code == PasswordErrorCode::SecureInputUnavailable,
        };
        if should_render {
            render(&self.root, &self.core, &self.submit_handler, None);
        }
        outcome
    }

    pub fn widget(&self) -> &gtk4::Widget {
        self.root.upcast_ref()
    }

    pub fn model_revision(&self) -> i64 {
        lock_core(&self.core).revision
    }

    /// Releases the binding; dropping it wipes the transient candidate.
    pub fn destroy(self) {}
}

fn render(
    root: &GtkBox,
    core: &Arc<Mutex<PasswordCore>>,
    submit_handler: &Rc<dyn Fn(PasswordSubmission)>,
    preferred_focus: Option<&str>,
) {
    let focused_key = find_focused_key(root);
    let (model, tokens, accessibility, unavailable, submitted, rejection, description) = {
        let mut guard = lock_core(core);
        guard.displayed_rejection = guard.rejection;
        (
            guard.model.clone(),
            guard.tokens.clone(),
            guard.accessibility.clone(),
            guard.unavailable,
            guard.submitted,
            guard.rejection,
            guard.description(),
        )
    };
    while let Some(child) = root.first_child() {
        root.remove(&child);
    }
    apply_presentation(root, &tokens, &accessibility);
    root.update_property(&[
        Property::Label(&model.name),
        Property::Description(&description),
    ]);
    root.set_sensitive(!(unavailable || matches!(model.state, PasswordState::Disabled { .. })));

    let field_id = model.field_id.as_str();
    let heading = heading_label(&model.name);
    root.append(&heading);
    if let Some(help) = &model.help {
        root.append(&helper_label(help));
    }

    let mut status_widget_key: Option<String> = None;
    let mut entry_widget_key: Option<String> = None;
    let suppress = Rc::new(Cell::new(false));

    if unavailable {
        let text = "Secure input unavailable";
        root.append(&status_heading(text, &status_key(field_id)));
        status_widget_key = Some(status_key(field_id));
    } else {
        match &model.state {
            PasswordState::Checking { text } => {
                let heading = status_heading(&format!("Checking: {text}"), &status_key(field_id));
                heading.update_state(&[State::Busy(true)]);
                root.append(&heading);
                status_widget_key = Some(status_key(field_id));
            }
            PasswordState::ReadOnly { reason } => {
                root.append(&helper_label(&format!("Read-only: {reason}")));
            }
            PasswordState::Disabled { reason } => {
                root.append(&helper_label(&format!("Unavailable: {reason}")));
            }
            PasswordState::Editable | PasswordState::Error { .. } => {
                if let PasswordState::Error { reason } = &model.state {
                    if submitted {
                        root.append(&helper_label(&format!("Error: {reason}")));
                    } else {
                        let heading =
                            status_heading(&format!("Error: {reason}"), &status_key(field_id));
                        root.append(&heading);
                        status_widget_key = Some(status_key(field_id));
                    }
                }

                let editable = !submitted;
                let entry = PasswordEntry::new();
                entry.set_show_peek_icon(false);
                entry.set_activates_default(false);
                entry.set_enable_undo(false);
                entry.set_widget_name(&entry_key(field_id));
                entry.set_accessible_role(AccessibleRole::TextBox);
                entry.set_editable(editable);
                entry.set_sensitive(editable);
                entry.set_focusable(editable);
                entry.update_property(&[
                    Property::Label(&model.name),
                    Property::Description(&description),
                ]);
                if !editable {
                    entry.update_state(&[State::Disabled(true)]);
                }
                {
                    let guard = lock_core(core);
                    if let Ok(candidate) = std::str::from_utf8(&guard.candidate) {
                        if !candidate.is_empty() {
                            suppress.set(true);
                            entry.set_text(candidate);
                            entry.set_position(-1);
                            suppress.set(false);
                        }
                    }
                }
                root.append(&entry);
                entry_widget_key = Some(entry_key(field_id));

                let explanation = Label::new(None);
                explanation.set_wrap(true);
                explanation.set_natural_wrap_mode(gtk4::NaturalWrapMode::None);
                explanation.set_xalign(0.0);
                explanation.add_css_class("luwe-error");
                explanation.set_widget_name("password-rejection");
                explanation.set_accessible_role(AccessibleRole::Status);
                if let Some(rejection) = rejection {
                    explanation.set_text(rejection.explanation());
                    explanation.set_visible(true);
                } else {
                    explanation.set_visible(false);
                }
                root.append(&explanation);

                let clear = GtkButton::with_label("Clear");
                clear.set_widget_name(&clear_key(field_id));
                clear.update_property(&[Property::Label("Clear")]);
                let can_clear = !submitted
                    && matches!(
                        model.state,
                        PasswordState::Editable | PasswordState::Error { .. }
                    )
                    && {
                        let guard = lock_core(core);
                        !guard.candidate.is_empty()
                    };
                clear.set_sensitive(can_clear);
                clear.set_focusable(can_clear);

                let submit = GtkButton::with_label("Submit");
                submit.set_widget_name(&submit_key(field_id));
                submit.update_property(&[Property::Label("Submit")]);
                let can_submit = {
                    let guard = lock_core(core);
                    guard.can_submit()
                };
                submit.set_sensitive(can_submit);
                submit.set_focusable(can_submit);

                let actions = GtkBox::new(Orientation::Horizontal, 4);
                actions.append(&clear);
                actions.append(&submit);
                root.append(&actions);

                if submitted {
                    let heading = status_heading("Awaiting host result", &status_key(field_id));
                    root.append(&heading);
                    status_widget_key = Some(status_key(field_id));
                }

                {
                    let mut guard = lock_core(core);
                    guard.last_description = description.clone();
                }

                attach_entry_input(
                    &entry,
                    core,
                    &suppress,
                    Some(&explanation),
                    Some(&clear),
                    Some(&submit),
                );
                attach_clear(
                    &clear,
                    core,
                    &suppress,
                    &entry,
                    Some(&explanation),
                    Some(&clear),
                    Some(&submit),
                );
                let root_weak = root.downgrade();
                let state = Arc::clone(core);
                let handler = Rc::clone(submit_handler);
                let submit_field_id = field_id.to_string();
                submit.connect_clicked(move |_| {
                    let Some(root) = root_weak.upgrade() else {
                        return;
                    };
                    submit_candidate(&root, &state, &handler, &submit_field_id);
                });
            }
        }
    }

    let configured = root.clone();
    let preferred = preferred_focus.map(str::to_string);
    let previous = focused_key;
    gtk4::glib::idle_add_local_once(move || {
        if let Some(key) = preferred.as_deref() {
            if restore_focus(&configured, key) {
                return;
            }
        }
        if let Some(key) = previous.as_deref() {
            if restore_focus(&configured, key) {
                return;
            }
        }
        if previous.is_some() || preferred.is_some() {
            if let Some(key) = status_widget_key.as_deref() {
                if restore_focus(&configured, key) {
                    return;
                }
            }
            if let Some(key) = entry_widget_key.as_deref() {
                if restore_focus(&configured, key) {
                    return;
                }
            }
            restore_focus(&configured, FOCUS_HEADING);
        }
    });
}

fn apply_presentation(
    root: &GtkBox,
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
}

fn status_heading(text: &str, key: &str) -> GtkBox {
    let heading = GtkBox::new(Orientation::Horizontal, 0);
    heading.set_focusable(true);
    heading.add_css_class("luwe-heading");
    heading.set_accessible_role(AccessibleRole::Status);
    heading.set_widget_name(key);
    let label = Label::new(Some(text));
    label.set_wrap(true);
    label.set_natural_wrap_mode(gtk4::NaturalWrapMode::None);
    label.set_xalign(0.0);
    heading.append(&label);
    heading.update_property(&[Property::Label(text)]);
    heading
}

fn attach_entry_input(
    entry: &PasswordEntry,
    core: &Arc<Mutex<PasswordCore>>,
    suppress: &Rc<Cell<bool>>,
    rejection_label: Option<&Label>,
    clear_button: Option<&GtkButton>,
    submit_button: Option<&GtkButton>,
) {
    let state = Arc::clone(core);
    let suppress_changed = Rc::clone(suppress);
    let pending = Rc::new(Cell::new(false));
    let rejection_weak = rejection_label.map(|label| label.downgrade());
    let clear_weak = clear_button.map(|button| button.downgrade());
    let submit_weak = submit_button.map(|button| button.downgrade());
    entry.connect_changed(move |entry| {
        if suppress_changed.get() || pending.replace(true) {
            return;
        }
        let state = Arc::clone(&state);
        let suppress = Rc::clone(&suppress_changed);
        let pending = Rc::clone(&pending);
        let entry_weak = entry.downgrade();
        let rejection_weak = rejection_weak.clone();
        let clear_weak = clear_weak.clone();
        let submit_weak = submit_weak.clone();
        gtk4::glib::idle_add_local_once(move || {
            pending.set(false);
            let Some(entry) = entry_weak.upgrade() else {
                return;
            };
            apply_entry_change(
                &entry,
                &state,
                &suppress,
                rejection_weak.as_ref(),
                clear_weak.as_ref(),
                submit_weak.as_ref(),
            );
        });
    });

    let controller = EventControllerKey::new();
    controller.set_propagation_phase(PropagationPhase::Capture);
    controller.connect_key_pressed(move |_, key, _, modifiers| {
        let ctrl = modifiers.contains(ModifierType::CONTROL_MASK);
        let shift = modifiers.contains(ModifierType::SHIFT_MASK);
        match key {
            Key::Return | Key::KP_Enter | Key::ISO_Enter => Propagation::Stop,
            Key::c | Key::C | Key::x | Key::X | Key::z | Key::Z | Key::y | Key::Y if ctrl => {
                Propagation::Stop
            }
            Key::Insert if ctrl => Propagation::Stop,
            Key::Delete if shift => Propagation::Stop,
            _ => Propagation::Proceed,
        }
    });
    entry.add_controller(controller);

    // Block the context menu so copy/cut are unreachable; Ctrl+V paste stays
    // available as the one supported way to bring in text.
    let click = GestureClick::new();
    click.set_button(3);
    click.set_propagation_phase(PropagationPhase::Capture);
    click.connect_pressed(|gesture, _, _, _| {
        gesture.set_state(EventSequenceState::Claimed);
    });
    entry.add_controller(click);
}

fn apply_entry_change(
    entry: &PasswordEntry,
    core: &Arc<Mutex<PasswordCore>>,
    suppress: &Rc<Cell<bool>>,
    rejection_weak: Option<&WeakRef<Label>>,
    clear_weak: Option<&WeakRef<GtkButton>>,
    submit_weak: Option<&WeakRef<GtkButton>>,
) {
    if !secure_input_available() {
        let mut guard = lock_core(core);
        guard.discard_candidate();
        guard.unavailable = true;
        drop(guard);
        suppress.set(true);
        entry.set_text("");
        suppress.set(false);
        entry.set_sensitive(false);
        entry.set_editable(false);
        entry.set_focusable(false);
        if let Some(button) = clear_weak.and_then(|weak| weak.upgrade()) {
            button.set_sensitive(false);
            button.set_focusable(false);
        }
        if let Some(button) = submit_weak.and_then(|weak| weak.upgrade()) {
            button.set_sensitive(false);
            button.set_focusable(false);
        }
        return;
    }
    let mut guard = lock_core(core);
    if !guard.can_edit() {
        restore_entry_text(entry, &guard.candidate, suppress);
        return;
    }
    let current = entry.text();
    if let Err(rejection) = validate_secret_input(current.as_str()) {
        restore_entry_text(entry, &guard.candidate, suppress);
        guard.rejection = Some(rejection);
        let description = guard.description();
        if description != guard.last_description {
            guard.last_description = description.clone();
            entry.update_property(&[Property::Description(&description)]);
        }
        if guard.displayed_rejection != Some(rejection) {
            guard.displayed_rejection = Some(rejection);
            if let Some(label) = rejection_weak.and_then(|weak| weak.upgrade()) {
                label.set_text(rejection.explanation());
                label.set_visible(true);
            }
        }
        refresh_buttons(&guard, clear_weak, submit_weak);
        return;
    }
    if current.as_bytes() == guard.candidate.as_slice() {
        return;
    }
    guard.set_candidate(current.as_bytes());
    let description = guard.description();
    if description != guard.last_description {
        guard.last_description = description.clone();
        entry.update_property(&[Property::Description(&description)]);
    }
    if guard.displayed_rejection.is_some() {
        guard.displayed_rejection = None;
        if let Some(label) = rejection_weak.and_then(|weak| weak.upgrade()) {
            label.set_text("");
            label.set_visible(false);
        }
    }
    refresh_buttons(&guard, clear_weak, submit_weak);
}

fn restore_entry_text(entry: &PasswordEntry, candidate: &[u8], suppress: &Rc<Cell<bool>>) {
    if let Ok(previous) = std::str::from_utf8(candidate) {
        suppress.set(true);
        entry.set_text(previous);
        entry.set_position(-1);
        suppress.set(false);
    }
}

fn refresh_buttons(
    guard: &PasswordCore,
    clear_weak: Option<&WeakRef<GtkButton>>,
    submit_weak: Option<&WeakRef<GtkButton>>,
) {
    let can_clear = guard.can_clear();
    if let Some(button) = clear_weak.and_then(|weak| weak.upgrade()) {
        button.set_sensitive(can_clear);
        button.set_focusable(can_clear);
    }
    let can_submit = guard.can_submit();
    if let Some(button) = submit_weak.and_then(|weak| weak.upgrade()) {
        button.set_sensitive(can_submit);
        button.set_focusable(can_submit);
    }
}

fn attach_clear(
    clear: &GtkButton,
    core: &Arc<Mutex<PasswordCore>>,
    suppress: &Rc<Cell<bool>>,
    entry: &PasswordEntry,
    rejection_label: Option<&Label>,
    clear_button: Option<&GtkButton>,
    submit_button: Option<&GtkButton>,
) {
    let state = Arc::clone(core);
    let suppress_click = Rc::clone(suppress);
    let entry_weak = entry.downgrade();
    let rejection_weak = rejection_label.map(|label| label.downgrade());
    let clear_weak = clear_button.map(|button| button.downgrade());
    let submit_weak = submit_button.map(|button| button.downgrade());
    clear.connect_clicked(move |_| {
        let mut guard = lock_core(&state);
        if !guard.can_clear() {
            return;
        }
        guard.discard_candidate();
        let description = guard.description();
        if description != guard.last_description {
            guard.last_description = description.clone();
            if let Some(entry) = entry_weak.upgrade() {
                entry.update_property(&[Property::Description(&description)]);
            }
        }
        if guard.displayed_rejection.is_some() {
            guard.displayed_rejection = None;
            if let Some(label) = rejection_weak.as_ref().and_then(|weak| weak.upgrade()) {
                label.set_text("");
                label.set_visible(false);
            }
        }
        if let Some(entry) = entry_weak.upgrade() {
            restore_entry_text(&entry, &guard.candidate, &suppress_click);
            entry.grab_focus();
        }
        refresh_buttons(&guard, clear_weak.as_ref(), submit_weak.as_ref());
    });
}

fn submit_candidate(
    root: &GtkBox,
    core: &Arc<Mutex<PasswordCore>>,
    submit_handler: &Rc<dyn Fn(PasswordSubmission)>,
    field_id: &str,
) {
    if !secure_input_available() {
        let mut guard = lock_core(core);
        guard.discard_candidate();
        guard.unavailable = true;
        drop(guard);
        render(root, core, submit_handler, None);
        return;
    }
    let payload = {
        let mut guard = lock_core(core);
        if !guard.can_submit() {
            return;
        }
        guard.submitted = true;
        guard.rejection = None;
        let bytes = std::mem::take(&mut guard.candidate);
        (
            guard.view_id,
            guard.model.field_id.clone(),
            guard.model.submit_action_id.clone(),
            guard.revision,
            bytes,
        )
    };
    let (view_id, field_id_value, submit_action_id, model_revision, bytes) = payload;
    let preferred = status_key(field_id);
    render(root, core, submit_handler, Some(&preferred));
    submit_handler(PasswordSubmission {
        view_id,
        field_id: field_id_value,
        submit_action_id,
        model_revision,
        secret: SecretValue::from_bytes(bytes),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> PasswordModel {
        PasswordModel {
            field_id: ControlId::new("password.field"),
            submit_action_id: ActionId::new("password.submit"),
            name: "Password".into(),
            help: None,
            state: PasswordState::Editable,
        }
    }

    #[test]
    fn rejects_negative_revision_and_incomplete_models() {
        let mut core = PasswordCore::new(
            model(),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            0,
            1,
            true,
        )
        .expect("valid model binds");
        assert_eq!(
            core.accept_update(
                model(),
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                -1,
                true,
            )
            .unwrap_err()
            .code,
            PasswordErrorCode::InvalidArgument
        );
        assert_eq!(
            PasswordCore::new(
                model(),
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                -1,
                2,
                true,
            )
            .unwrap_err()
            .code,
            PasswordErrorCode::InvalidArgument
        );

        let mut empty_name = model();
        empty_name.name.clear();
        assert_eq!(
            PasswordCore::new(
                empty_name,
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                0,
                3,
                true,
            )
            .unwrap_err()
            .code,
            PasswordErrorCode::InvalidArgument
        );

        for state in [
            PasswordState::Checking {
                text: String::new(),
            },
            PasswordState::Error {
                reason: String::new(),
            },
            PasswordState::ReadOnly {
                reason: String::new(),
            },
            PasswordState::Disabled {
                reason: String::new(),
            },
        ] {
            let mut incomplete = model();
            incomplete.state = state;
            assert_eq!(
                PasswordCore::new(
                    incomplete,
                    DisplayTokens::default(),
                    AccessibilityPreferences::default(),
                    0,
                    4,
                    true,
                )
                .unwrap_err()
                .code,
                PasswordErrorCode::InvalidArgument
            );
        }
        assert_eq!(core.revision, 0);
    }

    #[test]
    fn capability_loss_discards_the_candidate_without_advancing_revision() {
        let mut core = PasswordCore::new(
            model(),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            10,
            1,
            true,
        )
        .expect("binds");
        core.set_candidate(b"first secret");
        let error = core
            .accept_update(
                model(),
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                11,
                false,
            )
            .unwrap_err();
        assert_eq!(error.code, PasswordErrorCode::SecureInputUnavailable);
        assert!(core.unavailable);
        assert!(core.candidate.is_empty());
        assert_eq!(core.revision, 10);
    }

    #[test]
    fn accepted_update_discards_the_candidate_and_invalid_update_preserves_it() {
        let mut core = PasswordCore::new(
            model(),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            10,
            1,
            true,
        )
        .expect("binds");
        core.set_candidate(b"secret");
        assert!(core
            .accept_update(
                model(),
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                10,
                true,
            )
            .is_err());
        assert_eq!(core.candidate, b"secret");

        core.accept_update(
            model(),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            11,
            true,
        )
        .expect("higher revision accepted");
        assert!(core.candidate.is_empty());
        assert_eq!(core.revision, 11);
    }

    #[test]
    fn secret_input_boundaries_reject_whole_edits() {
        let max = "a".repeat(MAX_SECRET_BYTES);
        assert!(validate_secret_input(&max).is_ok());
        let over = format!("{max}b");
        assert_eq!(
            validate_secret_input(&over),
            Err(PasswordRejection::TooLong)
        );
        let mut multibyte = "a".repeat(MAX_SECRET_BYTES - 1);
        multibyte.push('月');
        assert_eq!(
            validate_secret_input(&multibyte),
            Err(PasswordRejection::TooLong)
        );
        for forbidden in ['\0', '\r', '\n', '\u{0085}', '\u{2028}', '\u{2029}'] {
            let mut value = "abc".to_string();
            value.push(forbidden);
            assert_eq!(
                validate_secret_input(&value),
                Err(PasswordRejection::ForbiddenCharacter)
            );
        }
    }

    #[test]
    fn secret_value_is_redacted_and_borrows_bytes() {
        let secret = SecretValue::from_bytes(b"passphrase".to_vec());
        assert_eq!(secret.as_bytes(), b"passphrase");
        assert_eq!(format!("{secret:?}"), "SecretValue([REDACTED])");
    }

    #[test]
    fn wiping_clears_the_whole_allocated_buffer() {
        let mut buffer = b"secret-bytes".to_vec();
        let pointer = buffer.as_ptr();
        let capacity = buffer.capacity();
        wipe_vec(&mut buffer);
        assert!(buffer.is_empty());
        let exposed = unsafe { std::slice::from_raw_parts(pointer, capacity) };
        assert!(exposed.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn candidate_clear_and_replace_zero_previous_storage() {
        let mut core = PasswordCore::new(
            model(),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            0,
            1,
            true,
        )
        .expect("binds");
        core.set_candidate(b"first-secret");
        let pointer = core.candidate.as_ptr();
        let capacity = core.candidate.capacity();
        core.discard_candidate();
        assert!(core.candidate.is_empty());
        let exposed = unsafe { std::slice::from_raw_parts(pointer, capacity) };
        assert!(exposed.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn test_capability_flag_forces_unavailability() {
        FORCE_INSECURE_INPUT.store(true, Ordering::SeqCst);
        assert!(!secure_input_available());
        FORCE_INSECURE_INPUT.store(false, Ordering::SeqCst);
    }

    #[test]
    fn view_ids_are_never_reused() {
        let first = allocate_view_id();
        let second = allocate_view_id();
        assert!(second > first);
    }

    #[test]
    fn rejection_blocks_submit_until_a_valid_change_or_clear() {
        let mut core = PasswordCore::new(
            model(),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            1,
            1,
            true,
        )
        .expect("binds");
        assert!(!core.can_submit());
        assert!(!core.can_clear());
        core.set_candidate(b"candidate");
        assert!(core.can_submit());
        assert!(core.can_clear());
        core.rejection = Some(PasswordRejection::TooLong);
        assert!(!core.can_submit());
        assert!(core.can_clear());
        core.set_candidate(b"shorter");
        assert!(core.rejection.is_none());
        assert!(core.can_submit());
    }

    #[test]
    fn clearing_candidate_keeps_host_error_reason_and_submission_closes_revision() {
        let mut error_model = model();
        error_model.state = PasswordState::Error {
            reason: "Host rejected the credential".into(),
        };
        let mut core = PasswordCore::new(
            error_model,
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            4,
            1,
            true,
        )
        .expect("binds");
        core.set_candidate(b"typed");
        core.discard_candidate();
        assert_eq!(
            core.state_text().as_deref(),
            Some("Error: Host rejected the credential")
        );
        assert!(!core.can_submit());
        assert!(!core.can_clear());

        core.set_candidate(b"again");
        core.submitted = true;
        assert!(!core.can_edit());
        assert!(!core.can_submit());
        assert!(!core.can_clear());
        assert_eq!(core.state_text().as_deref(), Some("Awaiting host result"));
        core.accept_update(
            model(),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            5,
            true,
        )
        .expect("higher revision reopens editing");
        assert!(!core.submitted);
        assert!(core.can_edit());
        assert!(core.candidate.is_empty());
    }

    #[test]
    fn descriptions_never_include_the_candidate_and_replacement_zeroes_the_tail() {
        let mut core = PasswordCore::new(
            model(),
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            1,
            1,
            true,
        )
        .expect("binds");
        core.set_candidate(b"first-secret");
        assert!(!core.description().contains("first-secret"));
        let pointer = core.candidate.as_ptr();
        let capacity = core.candidate.capacity();
        core.set_candidate(b"abc");
        assert_eq!(core.candidate, b"abc");
        let exposed = unsafe { std::slice::from_raw_parts(pointer, capacity) };
        assert!(exposed[3..].iter().all(|byte| *byte == 0));
    }
}
