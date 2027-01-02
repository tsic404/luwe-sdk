use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use luwe_sdk_controls::{
    ActionId, Availability, ControlModel, ExtendedControlModel, Field, FieldStateModel,
    FieldStatus, ItemId,
};

use crate::error::{error_for, UiError, UiErrorKind};
use crate::events::{EventStream, UserEvent};
use crate::ids::{NodeId, ResourceId, Revision, RuntimeId, ViewId};
use crate::model::{ViewModel, ViewNode};
use crate::runtime::ViewLifecycle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadingRole {
    Page,
    Dialog,
    Group,
}

impl HeadingRole {
    pub(crate) fn label(self) -> &'static str {
        match self {
            HeadingRole::Page => "page",
            HeadingRole::Dialog => "dialog",
            HeadingRole::Group => "group",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub id: NodeId,
    pub role: HeadingRole,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRole {
    Body,
    Caption,
    Status,
    Badge,
}

impl TextRole {
    pub(crate) fn label(self) -> &'static str {
        match self {
            TextRole::Body => "body",
            TextRole::Caption => "caption",
            TextRole::Status => "status",
            TextRole::Badge => "badge",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTone {
    Neutral,
    Info,
    Success,
    Warning,
    Error,
}

impl TextTone {
    pub(crate) fn label(self) -> &'static str {
        match self {
            TextTone::Neutral => "neutral",
            TextTone::Info => "info",
            TextTone::Success => "success",
            TextTone::Warning => "warning",
            TextTone::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub id: NodeId,
    pub role: TextRole,
    pub tone: TextTone,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardRole {
    Regular,
    Compact,
    Sample,
}

impl CardRole {
    pub(crate) fn label(self) -> &'static str {
        match self {
            CardRole::Regular => "regular",
            CardRole::Compact => "compact",
            CardRole::Sample => "sample",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub id: NodeId,
    pub role: CardRole,
    pub children: Vec<NodeId>,
    pub preview: Option<ResourceId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerticalScroll {
    pub id: NodeId,
    pub children: Vec<NodeId>,
}

/// A plain editable field whose intermediate candidate is delivered before submit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveField {
    pub field: Field,
    pub reset_revision: Option<u64>,
}

impl LiveField {
    pub(crate) fn accepted_reset(&self) -> u64 {
        self.reset_revision.unwrap_or(0)
    }

    pub(crate) fn editable(&self) -> bool {
        matches!(self.field.availability, Availability::Enabled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageNode {
    Existing(ViewNode),
    Heading(Heading),
    Text(Text),
    Card(Card),
    VerticalScroll(VerticalScroll),
    LiveField(LiveField),
}

impl PageNode {
    pub(crate) fn id(&self) -> NodeId {
        match self {
            PageNode::Existing(node) => node.id(),
            PageNode::Heading(heading) => heading.id.clone(),
            PageNode::Text(text) => text.id.clone(),
            PageNode::Card(card) => card.id.clone(),
            PageNode::VerticalScroll(scroll) => scroll.id.clone(),
            PageNode::LiveField(live) => NodeId::new(live.field.control_id.as_str()),
        }
    }

    pub(crate) fn children(&self) -> Option<&[NodeId]> {
        match self {
            PageNode::Existing(ViewNode::Container(container)) => Some(&container.children),
            PageNode::Card(card) => Some(&card.children),
            PageNode::VerticalScroll(scroll) => Some(&scroll.children),
            PageNode::Existing(_)
            | PageNode::Heading(_)
            | PageNode::Text(_)
            | PageNode::LiveField(_) => None,
        }
    }
}

/// Ordered neutral page tree accepted by the compatible host extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageModel {
    pub root: NodeId,
    pub nodes: Vec<PageNode>,
}

impl PageModel {
    pub fn new(root: NodeId, nodes: Vec<PageNode>) -> Self {
        Self { root, nodes }
    }

    pub fn node(&self, id: &NodeId) -> Option<&PageNode> {
        self.nodes.iter().find(|node| &node.id() == id)
    }

    pub(crate) fn validate(&self) -> Result<(), UiError> {
        let invalid =
            |subject: &str| error_for("page_model", subject, UiErrorKind::InvalidArgument);
        if self.nodes.is_empty() {
            return Err(invalid(self.root.as_str()));
        }
        validate_id(&self.root)?;
        let mut map: HashMap<NodeId, &PageNode> = HashMap::new();
        for node in &self.nodes {
            let id = node.id();
            validate_id(&id)?;
            if map.insert(id.clone(), node).is_some() {
                return Err(invalid(id.as_str()));
            }
            validate_node(node)?;
        }
        if !map.contains_key(&self.root) {
            return Err(invalid(self.root.as_str()));
        }
        for node in &self.nodes {
            if let PageNode::Card(card) = node {
                if card.role == CardRole::Sample {
                    for child in &card.children {
                        match map.get(child) {
                            Some(PageNode::Text(_)) => {}
                            _ => return Err(invalid(child.as_str())),
                        }
                    }
                }
            }
        }
        let mut parent: HashMap<NodeId, NodeId> = HashMap::new();
        for node in &self.nodes {
            let id = node.id();
            if let Some(children) = node.children() {
                for child in children {
                    if !map.contains_key(child) || child == &id {
                        return Err(invalid(child.as_str()));
                    }
                    if parent.insert(child.clone(), id.clone()).is_some() {
                        return Err(invalid(child.as_str()));
                    }
                }
            }
        }
        if parent.contains_key(&self.root) {
            return Err(invalid(self.root.as_str()));
        }
        let mut reachable = HashSet::new();
        let mut stack = vec![self.root.clone()];
        while let Some(id) = stack.pop() {
            if !reachable.insert(id.clone()) {
                continue;
            }
            let Some(node) = map.get(&id) else {
                return Err(invalid(id.as_str()));
            };
            if let Some(children) = node.children() {
                for child in children {
                    if !reachable.contains(child) {
                        stack.push(child.clone());
                    }
                }
            }
        }
        if reachable.len() != self.nodes.len() {
            return Err(invalid(self.root.as_str()));
        }
        self.focus_map().map(|_| ())
    }

    pub(crate) fn focus_map(&self) -> Result<FocusMap, UiError> {
        let invalid =
            |subject: &str| error_for("page_model", subject, UiErrorKind::InvalidArgument);
        let mut entries = Vec::new();
        let mut modal_nodes = HashSet::new();
        let mut seen = HashSet::new();
        self.collect_focus(&self.root, &mut entries, &mut modal_nodes, &mut seen)?;
        let modal_scope = if modal_nodes.is_empty() {
            None
        } else {
            let mut scope = HashSet::new();
            for entry in &entries {
                if modal_nodes.contains(&entry.target.node_id) {
                    scope.insert(entry.target.clone());
                }
            }
            Some(scope)
        };
        for (index, entry) in entries.iter_mut().enumerate() {
            entry.order = index;
            if let Some(scope) = &modal_scope {
                entry.in_scope = scope.contains(&entry.target);
            }
        }
        let mut targets = BTreeMap::new();
        for (index, entry) in entries.iter().enumerate() {
            if targets.insert(entry.target.clone(), index).is_some() {
                return Err(invalid(entry.target.node_id.as_str()));
            }
        }
        Ok(FocusMap { entries, targets })
    }

    fn collect_focus(
        &self,
        id: &NodeId,
        entries: &mut Vec<FocusEntry>,
        modal_nodes: &mut HashSet<NodeId>,
        seen: &mut HashSet<NodeId>,
    ) -> Result<(), UiError> {
        if !seen.insert(id.clone()) {
            return Ok(());
        }
        let Some(node) = self.node(id) else {
            return Err(error_for(
                "page_model",
                id.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        };
        match node {
            PageNode::Existing(ViewNode::Container(container)) => {
                for child in &container.children {
                    self.collect_focus(child, entries, modal_nodes, seen)?;
                }
            }
            PageNode::Existing(ViewNode::Control(control)) => {
                self.collect_control_focus(control, entries, modal_nodes)?;
            }
            PageNode::Existing(ViewNode::Extended(control)) => match control {
                ExtendedControlModel::Existing(control) => {
                    self.collect_control_focus(control, entries, modal_nodes)?;
                }
                ExtendedControlModel::FieldState(state) => {
                    self.collect_control_focus(
                        &ControlModel::Field(state.field.clone()),
                        entries,
                        modal_nodes,
                    )?;
                }
                ExtendedControlModel::Textarea(model) => {
                    let focusable = control_focusable(&model.availability);
                    entries.push(FocusEntry::new(
                        FocusTarget::node(NodeId::new(model.control_id.as_str())),
                        "textarea",
                        focusable,
                        focusable,
                    ));
                }
                ExtendedControlModel::Checkbox(model) => {
                    let focusable = control_focusable(&model.availability);
                    entries.push(FocusEntry::new(
                        FocusTarget::node(NodeId::new(model.control_id.as_str())),
                        "checkbox",
                        focusable,
                        focusable,
                    ));
                }
                ExtendedControlModel::Slider(model) => {
                    let focusable = control_focusable(&model.availability);
                    entries.push(FocusEntry::new(
                        FocusTarget::node(NodeId::new(model.control_id.as_str())),
                        "slider",
                        focusable,
                        focusable,
                    ));
                }
                ExtendedControlModel::CollectionView(model) => {
                    let focusable = control_focusable(&model.availability);
                    entries.push(FocusEntry::new(
                        FocusTarget::node(NodeId::new(model.control_id.as_str())),
                        "collection-view",
                        focusable,
                        focusable,
                    ));
                }
            },
            PageNode::Heading(heading) => {
                entries.push(FocusEntry {
                    target: FocusTarget::node(heading.id.clone()),
                    role: format!("heading:{}", heading.role.label()),
                    focusable: true,
                    tab_stop: false,
                    in_scope: true,
                    order: 0,
                });
            }
            PageNode::Text(_) => {}
            PageNode::Card(card) => {
                if card.role != CardRole::Sample {
                    for child in &card.children {
                        self.collect_focus(child, entries, modal_nodes, seen)?;
                    }
                }
            }
            PageNode::VerticalScroll(scroll) => {
                for child in &scroll.children {
                    self.collect_focus(child, entries, modal_nodes, seen)?;
                }
            }
            PageNode::LiveField(live) => {
                let focusable = control_focusable(&live.field.availability);
                entries.push(FocusEntry::new(
                    FocusTarget::node(NodeId::new(live.field.control_id.as_str())),
                    "live-field",
                    focusable,
                    focusable,
                ));
            }
        }
        Ok(())
    }

    fn collect_control_focus(
        &self,
        control: &ControlModel,
        entries: &mut Vec<FocusEntry>,
        modal_nodes: &mut HashSet<NodeId>,
    ) -> Result<(), UiError> {
        let node_id = NodeId::new(control.control_id().as_str());
        match control {
            ControlModel::Button(model) => {
                let focusable = control_focusable(&model.availability);
                entries.push(FocusEntry::new(
                    FocusTarget::node(node_id),
                    "button",
                    focusable,
                    focusable,
                ));
            }
            ControlModel::Switch(model) => {
                let focusable = control_focusable(&model.availability);
                entries.push(FocusEntry::new(
                    FocusTarget::node(node_id),
                    "switch",
                    focusable,
                    focusable,
                ));
            }
            ControlModel::Field(model) => {
                let focusable = control_focusable(&model.availability);
                entries.push(FocusEntry::new(
                    FocusTarget::node(node_id),
                    "field",
                    focusable,
                    focusable,
                ));
            }
            ControlModel::SelectionList(model) => {
                let focusable = control_focusable(&model.availability);
                entries.push(FocusEntry::new(
                    FocusTarget::node(node_id),
                    "selection-list",
                    focusable,
                    focusable,
                ));
            }
            ControlModel::NavigationGroup(model) => {
                let mut item_ids = HashSet::new();
                for item in &model.items {
                    if !item_ids.insert(item.target_id.clone()) {
                        return Err(error_for(
                            "page_model",
                            model.control_id.as_str(),
                            UiErrorKind::InvalidArgument,
                        ));
                    }
                    let focusable = control_focusable(&item.availability);
                    entries.push(FocusEntry::new(
                        FocusTarget::item(node_id.clone(), item.target_id.as_str()),
                        "navigation-group:item",
                        focusable,
                        focusable,
                    ));
                }
            }
            ControlModel::MessageBar(model) => {
                if let Some(action) = &model.action {
                    let focusable = control_focusable(&action.availability);
                    entries.push(FocusEntry::new(
                        FocusTarget::item(node_id, action.id.as_str()),
                        "message-bar:action",
                        focusable,
                        focusable,
                    ));
                }
            }
            ControlModel::ConfirmationDialog(model) => {
                modal_nodes.insert(node_id.clone());
                let cancel_focusable = control_focusable(&model.cancel_action.availability);
                entries.push(FocusEntry::new(
                    FocusTarget::item(node_id.clone(), model.cancel_action.id.as_str()),
                    "confirmation-dialog:action",
                    cancel_focusable,
                    cancel_focusable,
                ));
                let confirm_focusable =
                    model.confirm_enabled && control_focusable(&model.confirm_action.availability);
                entries.push(FocusEntry::new(
                    FocusTarget::item(node_id, model.confirm_action.id.as_str()),
                    "confirmation-dialog:action",
                    confirm_focusable,
                    confirm_focusable,
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn identity_targets(&self) -> Result<Vec<(FocusTarget, String)>, UiError> {
        let map = self.focus_map()?;
        Ok(map
            .entries
            .into_iter()
            .map(|entry| (entry.target, entry.role))
            .collect())
    }

    pub(crate) fn live_fields(&self) -> Vec<(NodeId, &LiveField)> {
        self.nodes
            .iter()
            .filter_map(|node| match node {
                PageNode::LiveField(live) => {
                    Some((NodeId::new(live.field.control_id.as_str()), live))
                }
                _ => None,
            })
            .collect()
    }

    pub(crate) fn legacy_view_model(&self) -> ViewModel {
        let nodes = self
            .nodes
            .iter()
            .filter_map(|node| match node {
                PageNode::Existing(view) => Some(view.clone()),
                PageNode::LiveField(live) => Some(ViewNode::Extended(
                    ExtendedControlModel::FieldState(FieldStateModel {
                        field: live.field.clone(),
                        status: FieldStatus::Idle,
                    }),
                )),
                _ => None,
            })
            .collect();
        ViewModel {
            root: self.root.clone(),
            nodes,
        }
    }
}

fn validate_node(node: &PageNode) -> Result<(), UiError> {
    let invalid = |subject: &str| error_for("page_model", subject, UiErrorKind::InvalidArgument);
    match node {
        PageNode::Existing(ViewNode::Container(container)) => validate_id(&container.id)?,
        PageNode::Existing(ViewNode::Control(control)) => control
            .validate()
            .map_err(|_| invalid(control.control_id().as_str()))?,
        PageNode::Existing(ViewNode::Extended(control)) => control
            .validate()
            .map_err(|_| invalid(control.control_id().as_str()))?,
        PageNode::Heading(heading) => {
            validate_id(&heading.id)?;
            validate_text(&heading.text, heading.id.as_str())?;
        }
        PageNode::Text(text) => {
            validate_id(&text.id)?;
            validate_text(&text.text, text.id.as_str())?;
        }
        PageNode::Card(card) => {
            validate_id(&card.id)?;
            if let Some(preview) = &card.preview {
                preview.validate().map_err(|_| invalid(card.id.as_str()))?;
            }
        }
        PageNode::VerticalScroll(scroll) => validate_id(&scroll.id)?,
        PageNode::LiveField(live) => {
            ExtendedControlModel::FieldState(FieldStateModel {
                field: live.field.clone(),
                status: FieldStatus::Idle,
            })
            .validate()
            .map_err(|_| invalid(live.field.control_id.as_str()))?;
        }
    }
    Ok(())
}

fn validate_text(value: &str, subject: &str) -> Result<(), UiError> {
    if value.is_empty() || value.contains('\0') {
        return Err(error_for(
            "page_model",
            subject,
            UiErrorKind::InvalidArgument,
        ));
    }
    Ok(())
}

fn validate_id(value: &NodeId) -> Result<(), UiError> {
    let text = value.as_str();
    if text.is_empty() || text.contains('\0') {
        return Err(error_for("page_model", text, UiErrorKind::InvalidArgument));
    }
    Ok(())
}

fn control_focusable(availability: &Availability) -> bool {
    !matches!(availability, Availability::Disabled { .. })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FocusTarget {
    pub node_id: NodeId,
    pub item_id: Option<ItemId>,
}

impl FocusTarget {
    pub fn node(node_id: NodeId) -> Self {
        Self {
            node_id,
            item_id: None,
        }
    }

    pub fn item(node_id: NodeId, item_id: impl Into<ItemId>) -> Self {
        Self {
            node_id,
            item_id: Some(item_id.into()),
        }
    }
}

/// Opaque identity of one focus target inside one page view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusHandle {
    pub(crate) runtime_id: RuntimeId,
    pub(crate) view_id: ViewId,
    pub(crate) target: FocusTarget,
    pub(crate) generation: u64,
    pub(crate) handle_generation: u64,
}

impl FocusHandle {
    pub fn target(&self) -> &FocusTarget {
        &self.target
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusIntent {
    Preserve { fallbacks: Vec<FocusTarget> },
    MoveTo { target: FocusTarget },
}

impl Default for FocusIntent {
    fn default() -> Self {
        Self::Preserve {
            fallbacks: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageEvent {
    User(UserEvent),
    FieldEdited {
        node_id: NodeId,
        action_id: ActionId,
        revision: Revision,
        text: String,
    },
}

#[derive(Clone)]
pub struct PageEventStream {
    stream: EventStream<PageEvent>,
}

impl PageEventStream {
    pub(crate) fn new(stream: EventStream<PageEvent>) -> Self {
        Self { stream }
    }

    pub fn next(&self) -> Result<Option<PageEvent>, UiError> {
        self.stream.next()
    }

    pub fn try_next(&self) -> Result<Option<PageEvent>, UiError> {
        self.stream.try_next()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<PageEvent>, UiError> {
        self.stream.recv_timeout(timeout)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveFieldInput {
    Insert(String),
    Paste(String),
    DeleteBackward,
    /// Replaces the full candidate when a backend edit cannot be split into
    /// insert/backspace steps, such as replacing a selected range.
    Replace(String),
    ImePreedit(String),
    ImeCancel,
    ImeCommit(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageSnapshot {
    pub view_id: ViewId,
    pub revision: Revision,
    pub lifecycle: ViewLifecycle,
    pub model: PageModel,
    pub focus: Option<FocusTarget>,
    pub pending_events: Vec<PageEvent>,
    pub scroll_offsets: BTreeMap<NodeId, u32>,
}

pub(crate) struct FocusMap {
    pub(crate) entries: Vec<FocusEntry>,
    pub(crate) targets: BTreeMap<FocusTarget, usize>,
}

pub(crate) struct FocusEntry {
    pub(crate) target: FocusTarget,
    pub(crate) role: String,
    pub(crate) focusable: bool,
    pub(crate) tab_stop: bool,
    pub(crate) in_scope: bool,
    pub(crate) order: usize,
}

impl FocusEntry {
    fn new(target: FocusTarget, role: &str, focusable: bool, tab_stop: bool) -> Self {
        Self {
            target,
            role: role.to_string(),
            focusable,
            tab_stop,
            in_scope: true,
            order: 0,
        }
    }
}

impl FocusMap {
    pub(crate) fn resolve(
        &self,
        previous: Option<&FocusTarget>,
        intent: &FocusIntent,
    ) -> Result<Option<FocusTarget>, UiError> {
        match intent {
            FocusIntent::MoveTo { target } => {
                if self.is_focusable(target) {
                    Ok(Some(target.clone()))
                } else {
                    Err(error_for(
                        "focus",
                        target.node_id.as_str(),
                        UiErrorKind::InvalidArgument,
                    ))
                }
            }
            FocusIntent::Preserve { fallbacks } => {
                if let Some(previous) = previous {
                    if self.is_focusable(previous) {
                        return Ok(Some(previous.clone()));
                    }
                }
                for fallback in fallbacks {
                    if self.is_focusable(fallback) {
                        return Ok(Some(fallback.clone()));
                    }
                }
                Ok(self.first_tab_stop())
            }
        }
    }

    pub(crate) fn is_focusable(&self, target: &FocusTarget) -> bool {
        self.entry(target)
            .is_some_and(|entry| entry.focusable && entry.in_scope)
    }

    pub(crate) fn entry(&self, target: &FocusTarget) -> Option<&FocusEntry> {
        self.targets
            .get(target)
            .and_then(|index| self.entries.get(*index))
    }

    pub(crate) fn first_tab_stop(&self) -> Option<FocusTarget> {
        self.entries
            .iter()
            .find(|entry| entry.tab_stop && entry.focusable && entry.in_scope)
            .map(|entry| entry.target.clone())
    }

    pub(crate) fn next_tab_stop(&self, current: Option<&FocusTarget>) -> Option<FocusTarget> {
        let current_order = current
            .and_then(|target| self.entry(target))
            .map(|entry| entry.order);
        if let Some(order) = current_order {
            if let Some(entry) = self.entries.iter().find(|entry| {
                entry.order > order && entry.tab_stop && entry.focusable && entry.in_scope
            }) {
                return Some(entry.target.clone());
            }
        }
        self.first_tab_stop()
    }

    pub(crate) fn previous_tab_stop(&self, current: Option<&FocusTarget>) -> Option<FocusTarget> {
        let current_order = current
            .and_then(|target| self.entry(target))
            .map(|entry| entry.order);
        if let Some(order) = current_order {
            if let Some(entry) = self.entries.iter().rev().find(|entry| {
                entry.order < order && entry.tab_stop && entry.focusable && entry.in_scope
            }) {
                return Some(entry.target.clone());
            }
        }
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.tab_stop && entry.focusable && entry.in_scope)
            .map(|entry| entry.target.clone())
    }
}
