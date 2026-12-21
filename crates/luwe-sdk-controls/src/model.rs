//! Public control model types. Models are owned by the host; the SDK only
//! presents them and returns user events.

use crate::error::{Error, ErrorCode, Result};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlId(String);

impl ControlId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ActionId(String);

impl ActionId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Enabled,
    Disabled { reason: String },
    ReadOnly { reason: String },
}

impl Availability {
    fn enabled(&self) -> bool {
        matches!(self, Availability::Enabled)
    }
}

/// Host-owned business phase shown by controls; the SDK never infers success.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BusinessStatus {
    Idle,
    Loading,
    Submitting,
    AwaitingReadback,
    Confirmed,
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionSpec {
    pub id: ActionId,
    pub label: String,
    pub primary: bool,
    pub availability: Availability,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationItem {
    pub target_id: ActionId,
    pub label: String,
    pub availability: Availability,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationGroup {
    pub control_id: ControlId,
    pub name: String,
    pub items: Vec<NavigationItem>,
    pub current: Option<ActionId>,
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub control_id: ControlId,
    pub action_id: ActionId,
    pub label: String,
    pub availability: Availability,
    pub status: BusinessStatus,
    pub helper_text: Option<String>,
    pub direction: Direction,
}

/// Host-supplied symbolic icon for a `Button`. The name is resolved from the
/// current GTK icon theme on bind/update; colours, materials and arbitrary
/// images are not part of this model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonIcon {
    pub name: String,
}

/// Associates one host-supplied symbolic icon with an existing
/// `NavigationItem`, keyed by the item's stable `target_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationItemIcon {
    pub target_id: ActionId,
    pub name: String,
}

pub(crate) const MAX_SYMBOLIC_ICON_NAME_BYTES: usize = 128;

impl ButtonIcon {
    pub(crate) fn validate(&self) -> Result<()> {
        validate_symbolic_icon_name(&self.name)
    }
}

impl NavigationItemIcon {
    pub(crate) fn validate(&self) -> Result<()> {
        validate_symbolic_icon_name(&self.name)
    }
}

pub(crate) fn validate_symbolic_icon_name(name: &str) -> Result<()> {
    let bytes = name.as_bytes();
    let first_ok = bytes.len() <= MAX_SYMBOLIC_ICON_NAME_BYTES
        && bytes
            .first()
            .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    let body_ok = bytes
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-');
    if !(first_ok && body_ok && name.ends_with("-symbolic")) {
        return Err(Error::new(
            ErrorCode::InvalidArgument,
            "icon name must be at most 128 ASCII bytes, start with a lowercase letter or digit, contain only lowercase letters, digits or hyphens, and end with `-symbolic`",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionOption {
    pub value: String,
    pub label: String,
    pub disabled_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionList {
    pub control_id: ControlId,
    pub name: String,
    pub action_id: ActionId,
    pub options: Vec<SelectionOption>,
    pub selected: Option<String>,
    pub availability: Availability,
    pub helper_text: Option<String>,
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch {
    pub control_id: ControlId,
    pub action_id: ActionId,
    pub label: String,
    pub checked: bool,
    pub availability: Availability,
    pub status: BusinessStatus,
    pub helper_text: Option<String>,
    pub direction: Direction,
}

/// Host-supplied pair of switch state labels, shown verbatim for the
/// confirmed `checked` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchStateLabels {
    pub on: String,
    pub off: String,
}

impl SwitchStateLabels {
    pub(crate) fn validate(&self) -> Result<()> {
        validate_switch_label(&self.on, "on")?;
        validate_switch_label(&self.off, "off")
    }
}

fn validate_switch_label(text: &str, name: &str) -> Result<()> {
    if text.contains('\0') || text.trim().is_empty() {
        return Err(Error::new(
            ErrorCode::InvalidArgument,
            format!("switch state label `{name}` must be non-blank text without NUL"),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub control_id: ControlId,
    pub action_id: ActionId,
    pub name: String,
    pub unit: Option<String>,
    pub scope: Option<String>,
    pub value: Option<String>,
    pub availability: Availability,
    pub helper_text: Option<String>,
    pub direction: Direction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageSeverity {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageBar {
    pub control_id: ControlId,
    pub status_title: String,
    pub body: String,
    pub severity: MessageSeverity,
    pub action: Option<ActionSpec>,
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmationDialog {
    pub control_id: ControlId,
    pub title: String,
    pub body: String,
    pub confirm_action: ActionSpec,
    pub cancel_action: ActionSpec,
    pub confirm_enabled: bool,
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlModel {
    NavigationGroup(NavigationGroup),
    Button(Button),
    SelectionList(SelectionList),
    Switch(Switch),
    Field(Field),
    MessageBar(MessageBar),
    ConfirmationDialog(ConfirmationDialog),
}

impl ControlModel {
    pub fn control_id(&self) -> &ControlId {
        match self {
            ControlModel::NavigationGroup(model) => &model.control_id,
            ControlModel::Button(model) => &model.control_id,
            ControlModel::SelectionList(model) => &model.control_id,
            ControlModel::Switch(model) => &model.control_id,
            ControlModel::Field(model) => &model.control_id,
            ControlModel::MessageBar(model) => &model.control_id,
            ControlModel::ConfirmationDialog(model) => &model.control_id,
        }
    }

    pub fn direction(&self) -> Direction {
        match self {
            ControlModel::NavigationGroup(model) => model.direction,
            ControlModel::Button(model) => model.direction,
            ControlModel::SelectionList(model) => model.direction,
            ControlModel::Switch(model) => model.direction,
            ControlModel::Field(model) => model.direction,
            ControlModel::MessageBar(model) => model.direction,
            ControlModel::ConfirmationDialog(model) => model.direction,
        }
    }

    pub(crate) fn action_enabled(&self, action_id: &ActionId) -> bool {
        match self {
            ControlModel::NavigationGroup(model) => model
                .items
                .iter()
                .any(|item| &item.target_id == action_id && item.availability.enabled()),
            ControlModel::Button(model) => {
                &model.action_id == action_id && model.availability.enabled()
            }
            ControlModel::SelectionList(model) => {
                &model.action_id == action_id && model.availability.enabled()
            }
            ControlModel::Switch(model) => {
                &model.action_id == action_id && model.availability.enabled()
            }
            ControlModel::Field(model) => {
                &model.action_id == action_id && model.availability.enabled()
            }
            ControlModel::MessageBar(model) => model
                .action
                .as_ref()
                .is_some_and(|action| &action.id == action_id && action.availability.enabled()),
            ControlModel::ConfirmationDialog(model) => {
                (&model.confirm_action.id == action_id
                    && model.confirm_enabled
                    && model.confirm_action.availability.enabled())
                    || (&model.cancel_action.id == action_id
                        && model.cancel_action.availability.enabled())
            }
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let control_id = self.control_id();
        if control_id.as_str().is_empty() {
            return Err(Error::new(
                ErrorCode::InvalidArgument,
                "control_id must not be empty",
            ));
        }
        match self {
            ControlModel::NavigationGroup(model) => {
                for item in &model.items {
                    validate_action_id(&item.target_id)?;
                    if item.label.is_empty() {
                        return Err(Error::new(
                            ErrorCode::InvalidArgument,
                            "navigation item label must not be empty",
                        ));
                    }
                }
            }
            ControlModel::Button(model) => {
                validate_action_id(&model.action_id)?;
                if model.label.is_empty() {
                    return Err(Error::new(
                        ErrorCode::InvalidArgument,
                        "button label must not be empty",
                    ));
                }
            }
            ControlModel::SelectionList(model) => {
                validate_action_id(&model.action_id)?;
                let mut seen = std::collections::HashSet::new();
                for option in &model.options {
                    if option.value.is_empty() || !seen.insert(option.value.as_str()) {
                        return Err(Error::new(
                            ErrorCode::InvalidArgument,
                            "selection option values must be non-empty and unique",
                        ));
                    }
                }
            }
            ControlModel::Switch(model) => {
                validate_action_id(&model.action_id)?;
                if model.label.is_empty() {
                    return Err(Error::new(
                        ErrorCode::InvalidArgument,
                        "switch label must not be empty",
                    ));
                }
            }
            ControlModel::Field(model) => {
                validate_action_id(&model.action_id)?;
                if model.name.is_empty() {
                    return Err(Error::new(
                        ErrorCode::InvalidArgument,
                        "field name must not be empty",
                    ));
                }
            }
            ControlModel::MessageBar(model) => {
                if let Some(action) = &model.action {
                    validate_action_id(&action.id)?;
                }
            }
            ControlModel::ConfirmationDialog(model) => {
                validate_action_id(&model.confirm_action.id)?;
                validate_action_id(&model.cancel_action.id)?;
                if model.confirm_action.id == model.cancel_action.id {
                    return Err(Error::new(
                        ErrorCode::InvalidArgument,
                        "confirmation actions must use distinct identifiers",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn validate_action_id(id: &ActionId) -> Result<()> {
    if id.as_str().is_empty() {
        return Err(Error::new(
            ErrorCode::InvalidArgument,
            "action id must not be empty",
        ));
    }
    Ok(())
}

/// Host-provided display tokens. Colors stay in the SDK's theme mapping; the
/// host only chooses the semantic theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    HighContrast,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayTokens {
    pub theme: Theme,
}

impl Default for DisplayTokens {
    fn default() -> Self {
        Self {
            theme: Theme::Light,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessibilityPreferences {
    pub reduced_motion: bool,
}
