//! Extended control models and user events (C-45–C-48).
//!
//! New controls use the separate extended entry so the original public enums
//! keep their exhaustive-match compatibility (C-45).

use std::collections::HashSet;
use std::fmt;

use crate::error::{Error, ErrorCode, Result};
use crate::model::{ActionId, Availability, ControlId, ControlModel, Direction, Field};
use crate::view::UserEventKind;

/// Validation and staging status for the new field controls.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FieldStatus {
    #[default]
    Idle,
    Checking {
        text: String,
    },
    Invalid {
        reason: String,
        correction: String,
    },
    Validated {
        text: String,
    },
}

impl FieldStatus {
    pub(crate) fn is_checking(&self) -> bool {
        matches!(self, FieldStatus::Checking { .. })
    }

    pub(crate) fn validate(&self) -> Result<()> {
        match self {
            FieldStatus::Idle => Ok(()),
            FieldStatus::Checking { text } => validate_required_text(text, "checking text"),
            FieldStatus::Invalid { reason, correction } => {
                validate_required_text(reason, "invalid reason")?;
                validate_required_text(correction, "invalid correction")
            }
            FieldStatus::Validated { text } => validate_required_text(text, "validated text"),
        }
    }
}

/// Multi-line text field model (I4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextareaModel {
    pub control_id: ControlId,
    pub action_id: ActionId,
    pub name: String,
    pub direction: Direction,
    pub availability: Availability,
    pub helper_text: Option<String>,
    pub status: FieldStatus,
    pub value: String,
    pub max_bytes: u32,
    pub required: bool,
}

impl TextareaModel {
    pub(crate) fn is_editable(&self) -> bool {
        availability_allows_edit(&self.availability) && !self.status.is_checking()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        validate_control_id(&self.control_id)?;
        validate_action_id(&self.action_id)?;
        validate_required_text(&self.name, "textarea name")?;
        validate_availability(&self.availability)?;
        validate_optional_text(self.helper_text.as_deref(), "textarea helper text")?;
        self.status.validate()?;
        if self.max_bytes == 0 {
            return Err(invalid("textarea max_bytes must be positive"));
        }
        if self.value.contains('\0') || self.value.contains('\r') {
            return Err(invalid(
                "textarea value must use LF line breaks and contain no NUL",
            ));
        }
        if self.value.len() > self.max_bytes as usize {
            return Err(invalid(
                "textarea value exceeds the configured UTF-8 byte limit",
            ));
        }
        Ok(())
    }
}

/// Checkbox candidate model (C1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckboxModel {
    pub control_id: ControlId,
    pub action_id: ActionId,
    pub name: String,
    pub direction: Direction,
    pub availability: Availability,
    pub helper_text: Option<String>,
    pub status: FieldStatus,
    pub checked: bool,
}

impl CheckboxModel {
    pub(crate) fn is_editable(&self) -> bool {
        availability_allows_edit(&self.availability) && !self.status.is_checking()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        validate_control_id(&self.control_id)?;
        validate_action_id(&self.action_id)?;
        validate_required_text(&self.name, "checkbox name")?;
        validate_availability(&self.availability)?;
        validate_optional_text(self.helper_text.as_deref(), "checkbox helper text")?;
        self.status.validate()
    }
}

/// Slider model with separate actual and candidate values (N1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliderModel {
    pub control_id: ControlId,
    pub action_id: ActionId,
    pub name: String,
    pub direction: Direction,
    pub availability: Availability,
    pub helper_text: Option<String>,
    pub status: FieldStatus,
    pub actual: i32,
    pub candidate: i32,
    pub minimum: i32,
    pub maximum: i32,
    pub step: i32,
    pub unit: String,
}

impl SliderModel {
    pub(crate) fn is_editable(&self) -> bool {
        availability_allows_edit(&self.availability) && !self.status.is_checking()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        validate_control_id(&self.control_id)?;
        validate_action_id(&self.action_id)?;
        validate_required_text(&self.name, "slider name")?;
        validate_availability(&self.availability)?;
        validate_optional_text(self.helper_text.as_deref(), "slider helper text")?;
        self.status.validate()?;
        validate_required_text(&self.unit, "slider unit")?;
        if self.minimum >= self.maximum {
            return Err(invalid("slider minimum must be less than maximum"));
        }
        if self.step <= 0 {
            return Err(invalid("slider step must be positive"));
        }
        let step = i64::from(self.step);
        let span = i64::from(self.maximum) - i64::from(self.minimum);
        if span % step != 0 {
            return Err(invalid(
                "slider maximum must align to the step from the minimum",
            ));
        }
        if self.actual < self.minimum || self.actual > self.maximum {
            return Err(invalid("slider actual value must be within the range"));
        }
        if self.candidate < self.minimum || self.candidate > self.maximum {
            return Err(invalid("slider candidate value must be within the range"));
        }
        let offset = i64::from(self.candidate) - i64::from(self.minimum);
        if offset % step != 0 {
            return Err(invalid(
                "slider candidate must align to the step from the minimum",
            ));
        }
        Ok(())
    }
}

/// Wraps an existing single-line `Field` with an explicit `FieldStatus`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldStateModel {
    pub field: Field,
    pub status: FieldStatus,
}

impl FieldStateModel {
    pub(crate) fn is_editable(&self) -> bool {
        availability_allows_edit(&self.field.availability) && !self.status.is_checking()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ControlModel::Field(self.field.clone()).validate()?;
        validate_control_id(&self.field.control_id)?;
        validate_action_id(&self.field.action_id)?;
        validate_required_text(&self.field.name, "field name")?;
        validate_availability(&self.field.availability)?;
        validate_optional_text(self.field.unit.as_deref(), "field unit")?;
        validate_optional_text(self.field.scope.as_deref(), "field scope")?;
        validate_optional_text(self.field.helper_text.as_deref(), "field helper text")?;
        validate_optional_text(self.field.value.as_deref(), "field value")?;
        self.status.validate()
    }
}

/// Opaque item identity inside a `CollectionView` result.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(String);

impl ItemId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for ItemId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for ItemId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// One host-presented item; selection is carried only by the model's id list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionItem {
    pub item_id: ItemId,
    pub name: String,
    pub details: Option<String>,
    pub availability: Availability,
}

impl CollectionItem {
    pub(crate) fn is_disabled(&self) -> bool {
        matches!(self.availability, Availability::Disabled { .. })
    }

    pub(crate) fn validate(&self) -> Result<()> {
        validate_identifier(self.item_id.as_str(), "collection item id")?;
        validate_required_text(&self.name, "collection item name")?;
        validate_optional_text(self.details.as_deref(), "collection item details")?;
        validate_availability(&self.availability)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
    Single,
    Multiple,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    List,
    Grid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionState {
    Ready,
    Empty { text: String },
    Loading { text: String },
    Failed { reason: String },
}

impl CollectionState {
    pub(crate) fn validate(&self) -> Result<()> {
        match self {
            CollectionState::Ready => Ok(()),
            CollectionState::Empty { text } => validate_required_text(text, "empty text"),
            CollectionState::Loading { text } => validate_required_text(text, "loading text"),
            CollectionState::Failed { reason } => validate_required_text(reason, "failure reason"),
        }
    }

    pub(crate) fn is_ready(&self) -> bool {
        matches!(self, CollectionState::Ready)
    }
}

/// Collection view model (L2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionViewModel {
    pub control_id: ControlId,
    pub name: String,
    pub direction: Direction,
    pub selection_action_id: ActionId,
    pub context_menu_action_id: Option<ActionId>,
    pub items: Vec<CollectionItem>,
    pub selection_mode: SelectionMode,
    pub selected_item_ids: Vec<ItemId>,
    pub view_mode: ViewMode,
    pub sort_label: Option<String>,
    pub availability: Availability,
    pub state: CollectionState,
}

impl CollectionViewModel {
    pub(crate) fn validate(&self) -> Result<()> {
        validate_control_id(&self.control_id)?;
        validate_required_text(&self.name, "collection name")?;
        validate_action_id(&self.selection_action_id)?;
        if let Some(action) = &self.context_menu_action_id {
            validate_action_id(action)?;
            if action == &self.selection_action_id {
                return Err(invalid(
                    "collection selection and menu action ids must differ",
                ));
            }
        }
        validate_optional_text(self.sort_label.as_deref(), "collection sort label")?;
        validate_availability(&self.availability)?;
        self.state.validate()?;

        let mut item_positions = std::collections::HashMap::new();
        for (index, item) in self.items.iter().enumerate() {
            item.validate()?;
            if item_positions
                .insert(item.item_id.as_str(), index)
                .is_some()
            {
                return Err(invalid("collection item ids must be unique"));
            }
        }

        if self.selection_mode == SelectionMode::Single && self.selected_item_ids.len() > 1 {
            return Err(invalid(
                "single selection mode accepts at most one selected item",
            ));
        }

        let mut seen = HashSet::new();
        let mut last_index: Option<usize> = None;
        for selected in &self.selected_item_ids {
            if !seen.insert(selected.as_str()) {
                return Err(invalid("selected item ids must not repeat"));
            }
            let Some(&position) = item_positions.get(selected.as_str()) else {
                return Err(invalid(
                    "selected item ids must refer to items in the current result",
                ));
            };
            if self.items[position].is_disabled() {
                return Err(invalid("disabled items cannot be selected"));
            }
            if let Some(previous) = last_index {
                if position <= previous {
                    return Err(invalid(
                        "selected item ids must follow the presented item order",
                    ));
                }
            }
            last_index = Some(position);
        }

        match &self.state {
            CollectionState::Ready => {
                if self.items.is_empty() {
                    return Err(invalid("ready collection requires at least one item"));
                }
            }
            CollectionState::Empty { .. }
            | CollectionState::Loading { .. }
            | CollectionState::Failed { .. } => {
                if !self.items.is_empty() || !self.selected_item_ids.is_empty() {
                    return Err(invalid(
                        "non-ready collection states require empty items and selection",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Extended model accepted by `Control::bind_extended`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtendedControlModel {
    Existing(ControlModel),
    Textarea(TextareaModel),
    Checkbox(CheckboxModel),
    Slider(SliderModel),
    CollectionView(CollectionViewModel),
    FieldState(FieldStateModel),
}

impl ExtendedControlModel {
    pub fn control_id(&self) -> &ControlId {
        match self {
            ExtendedControlModel::Existing(model) => model.control_id(),
            ExtendedControlModel::Textarea(model) => &model.control_id,
            ExtendedControlModel::Checkbox(model) => &model.control_id,
            ExtendedControlModel::Slider(model) => &model.control_id,
            ExtendedControlModel::CollectionView(model) => &model.control_id,
            ExtendedControlModel::FieldState(model) => &model.field.control_id,
        }
    }

    pub fn direction(&self) -> Direction {
        match self {
            ExtendedControlModel::Existing(model) => model.direction(),
            ExtendedControlModel::Textarea(model) => model.direction,
            ExtendedControlModel::Checkbox(model) => model.direction,
            ExtendedControlModel::Slider(model) => model.direction,
            ExtendedControlModel::CollectionView(model) => model.direction,
            ExtendedControlModel::FieldState(model) => model.field.direction,
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        match self {
            ExtendedControlModel::Existing(model) => model.validate(),
            ExtendedControlModel::Textarea(model) => model.validate(),
            ExtendedControlModel::Checkbox(model) => model.validate(),
            ExtendedControlModel::Slider(model) => model.validate(),
            ExtendedControlModel::CollectionView(model) => model.validate(),
            ExtendedControlModel::FieldState(model) => model.validate(),
        }
    }

    pub(crate) fn action_enabled(&self, action_id: &ActionId) -> bool {
        match self {
            ExtendedControlModel::Existing(model) => model.action_enabled(action_id),
            ExtendedControlModel::Textarea(model) => {
                &model.action_id == action_id && model.is_editable()
            }
            ExtendedControlModel::Checkbox(model) => {
                &model.action_id == action_id && model.is_editable()
            }
            ExtendedControlModel::Slider(model) => {
                &model.action_id == action_id && model.is_editable()
            }
            ExtendedControlModel::CollectionView(model) => {
                &model.selection_action_id == action_id && collection_selection_allowed(model)
            }
            ExtendedControlModel::FieldState(model) => {
                &model.field.action_id == action_id && model.is_editable()
            }
        }
    }
}

/// Origin of a collection context-menu request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuOrigin {
    Item(ItemId),
    Collection,
}

/// Target set of a collection context-menu request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuTarget {
    Items(Vec<ItemId>),
    Collection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtendedUserEventKind {
    Existing(UserEventKind),
    TextEditRequested {
        value: String,
    },
    CheckRequested {
        desired: bool,
    },
    SliderValueRequested {
        value: i32,
    },
    CollectionSelectionRequested {
        selected_item_ids: Vec<ItemId>,
        item_id: ItemId,
    },
    CollectionMenuRequested {
        origin: MenuOrigin,
        target: MenuTarget,
    },
}

/// User intention from an extended view, carrying the bound revision, control
/// and action identifiers captured when the action happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedUserEvent {
    pub model_revision: i64,
    pub control_id: ControlId,
    pub action_id: ActionId,
    pub kind: ExtendedUserEventKind,
}

pub(crate) fn invalid(diagnostic: impl Into<String>) -> Error {
    Error::new(ErrorCode::InvalidArgument, diagnostic)
}

pub(crate) fn validate_identifier(value: &str, what: &str) -> Result<()> {
    if value.is_empty() || value.contains('\0') {
        return Err(invalid(format!(
            "{what} must be non-empty and contain no NUL"
        )));
    }
    Ok(())
}

pub(crate) fn validate_required_text(value: &str, what: &str) -> Result<()> {
    validate_identifier(value, what)
}

pub(crate) fn validate_optional_text(value: Option<&str>, what: &str) -> Result<()> {
    if let Some(value) = value {
        if value.contains('\0') {
            return Err(invalid(format!("{what} must contain no NUL")));
        }
    }
    Ok(())
}

pub(crate) fn validate_control_id(id: &ControlId) -> Result<()> {
    validate_identifier(id.as_str(), "control_id")
}

pub(crate) fn validate_action_id(id: &ActionId) -> Result<()> {
    validate_identifier(id.as_str(), "action_id")
}

pub(crate) fn validate_availability(availability: &Availability) -> Result<()> {
    match availability {
        Availability::Enabled => Ok(()),
        Availability::Disabled { reason } | Availability::ReadOnly { reason } => {
            validate_required_text(reason, "availability reason")
        }
    }
}

pub(crate) fn availability_allows_edit(availability: &Availability) -> bool {
    matches!(availability, Availability::Enabled)
}

pub(crate) fn availability_is_disabled(availability: &Availability) -> bool {
    matches!(availability, Availability::Disabled { .. })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextRejection {
    NullCharacter,
    TooLong,
}

impl TextRejection {
    pub(crate) fn explanation(self, max_bytes: u32) -> String {
        match self {
            TextRejection::NullCharacter => {
                "Change not applied: NUL characters are not allowed. The previous text is unchanged."
                    .to_string()
            }
            TextRejection::TooLong => format!(
                "Change not applied: the text exceeds {max_bytes} UTF-8 bytes. The previous text is unchanged."
            ),
        }
    }
}

/// Normalizes pasted line endings to LF before byte validation (I4).
pub(crate) fn normalize_textarea_input(raw: &str) -> String {
    if !raw.contains('\r') {
        return raw.to_string();
    }
    let mut normalized = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            normalized.push('\n');
        } else {
            normalized.push(ch);
        }
    }
    normalized
}

pub(crate) fn textarea_rejection(normalized: &str, max_bytes: u32) -> Option<TextRejection> {
    if normalized.contains('\0') {
        return Some(TextRejection::NullCharacter);
    }
    if normalized.len() > max_bytes as usize {
        return Some(TextRejection::TooLong);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SliderAdjust {
    Increase,
    Decrease,
    Minimum,
    Maximum,
}

pub(crate) fn slider_step_value(
    minimum: i32,
    maximum: i32,
    step: i32,
    current: i32,
    adjust: SliderAdjust,
) -> i32 {
    let current = i64::from(current);
    let minimum = i64::from(minimum);
    let maximum = i64::from(maximum);
    let step = i64::from(step);
    let next = match adjust {
        SliderAdjust::Increase => (current + step).min(maximum),
        SliderAdjust::Decrease => (current - step).max(minimum),
        SliderAdjust::Minimum => minimum,
        SliderAdjust::Maximum => maximum,
    };
    next as i32
}

/// Maps a pointer position on the track to the nearest aligned step; ties take
/// the larger value and RTL mirrors the track.
pub(crate) fn slider_pointer_value(
    minimum: i32,
    maximum: i32,
    step: i32,
    track_ratio: f64,
    rtl: bool,
) -> i32 {
    let ratio = track_ratio.clamp(0.0, 1.0);
    let logical = if rtl { 1.0 - ratio } else { ratio };
    let span = (i64::from(maximum) - i64::from(minimum)) as f64;
    let step = f64::from(step);
    let step_count = (span / step).round() as i64;
    // The epsilon keeps an exact half-step tie on the larger value despite
    // binary rounding in the ratio multiplication.
    let mut index = ((span * logical / step) + 0.5 + 1e-9).floor() as i64;
    index = index.clamp(0, step_count);
    (i64::from(minimum) + index * step as i64) as i32
}

pub(crate) fn collection_selection_allowed(model: &CollectionViewModel) -> bool {
    !availability_is_disabled(&model.availability) && model.state.is_ready()
}

pub(crate) fn collection_menu_allowed(model: &CollectionViewModel) -> bool {
    model.context_menu_action_id.is_some()
        && !availability_is_disabled(&model.availability)
        && matches!(
            model.state,
            CollectionState::Ready | CollectionState::Empty { .. }
        )
}

/// Computes the proposed selection from the bound snapshot without mutating
/// the visible selection; the host decides whether to accept it.
pub(crate) fn collection_selection_proposal(
    model: &CollectionViewModel,
    item_id: &ItemId,
    toggle: bool,
) -> Vec<ItemId> {
    let Some(item) = model.items.iter().find(|item| &item.item_id == item_id) else {
        return model.selected_item_ids.clone();
    };
    if item.is_disabled() {
        return model.selected_item_ids.clone();
    }
    match model.selection_mode {
        SelectionMode::Single => vec![item_id.clone()],
        SelectionMode::Multiple => {
            let mut next = model.selected_item_ids.clone();
            if toggle {
                if let Some(position) = next.iter().position(|id| id == item_id) {
                    next.remove(position);
                } else {
                    next.push(item_id.clone());
                }
            } else {
                next = vec![item_id.clone()];
            }
            next.sort_by_key(|id| {
                model
                    .items
                    .iter()
                    .position(|item| &item.item_id == id)
                    .unwrap_or(usize::MAX)
            });
            next
        }
    }
}

pub(crate) fn collection_menu_request(
    model: &CollectionViewModel,
    clicked: Option<&ItemId>,
) -> Option<(MenuOrigin, MenuTarget)> {
    if !collection_menu_allowed(model) {
        return None;
    }
    match clicked {
        Some(item_id) => {
            let target = if model.selected_item_ids.contains(item_id) {
                MenuTarget::Items(model.selected_item_ids.clone())
            } else {
                MenuTarget::Items(vec![item_id.clone()])
            };
            Some((MenuOrigin::Item(item_id.clone()), target))
        }
        None => Some((MenuOrigin::Collection, MenuTarget::Collection)),
    }
}

pub(crate) fn collection_initial_focus(model: &CollectionViewModel) -> Option<usize> {
    if !model.state.is_ready() {
        return None;
    }
    model
        .items
        .iter()
        .position(|item| !item.is_disabled() && model.selected_item_ids.contains(&item.item_id))
        .or_else(|| model.items.iter().position(|item| !item.is_disabled()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavigationDirection {
    Up,
    Down,
    Left,
    Right,
}

pub(crate) fn collection_list_target(
    model: &CollectionViewModel,
    current: usize,
    direction: NavigationDirection,
) -> Option<usize> {
    match direction {
        NavigationDirection::Up => (0..current)
            .rev()
            .find(|&index| !model.items[index].is_disabled()),
        NavigationDirection::Down => {
            ((current + 1)..model.items.len()).find(|&index| !model.items[index].is_disabled())
        }
        NavigationDirection::Left | NavigationDirection::Right => None,
    }
}

/// Moves by the laid-out grid geometry so RTL and responsive wrapping follow
/// the visible rows and columns instead of a fixed column guess.
pub(crate) fn collection_grid_target(
    model: &CollectionViewModel,
    positions: &[(f64, f64)],
    current: usize,
    direction: NavigationDirection,
) -> Option<usize> {
    if current >= positions.len() || positions.len() != model.items.len() {
        return None;
    }
    let (cx, cy) = positions[current];
    const EPSILON: f64 = 1.0;
    match direction {
        NavigationDirection::Left | NavigationDirection::Right => {
            let forward = direction == NavigationDirection::Right;
            (0..model.items.len())
                .filter(|&index| index != current && !model.items[index].is_disabled())
                .filter(|&index| {
                    let (x, y) = positions[index];
                    (y - cy).abs() <= EPSILON
                        && if forward {
                            x > cx + EPSILON
                        } else {
                            x < cx - EPSILON
                        }
                })
                .min_by(|&a, &b| {
                    let da = (positions[a].0 - cx).abs();
                    let db = (positions[b].0 - cx).abs();
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
        }
        NavigationDirection::Up | NavigationDirection::Down => {
            let forward = direction == NavigationDirection::Down;
            let target_y = (0..model.items.len())
                .filter(|&index| !model.items[index].is_disabled())
                .filter(|&index| {
                    let (_, y) = positions[index];
                    if forward {
                        y > cy + EPSILON
                    } else {
                        y < cy - EPSILON
                    }
                })
                .map(|index| positions[index].1)
                .min_by(|a, b| {
                    (a - cy)
                        .abs()
                        .partial_cmp(&(b - cy).abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })?;
            (0..model.items.len())
                .filter(|&index| !model.items[index].is_disabled())
                .filter(|&index| (positions[index].1 - target_y).abs() <= EPSILON)
                .min_by(|&a, &b| {
                    let da = (positions[a].0 - cx).abs();
                    let db = (positions[b].0 - cx).abs();
                    da.partial_cmp(&db)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| {
                            positions[a]
                                .0
                                .partial_cmp(&positions[b].0)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                })
        }
    }
}
