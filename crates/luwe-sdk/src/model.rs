use std::collections::{HashMap, HashSet};

use crate::error::{error_for, UiError, UiErrorKind};
use crate::ids::NodeId;

use luwe_sdk_controls::{ControlId, ControlModel, ExtendedControlModel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutFlow {
    Stack,
    Wrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutDirection {
    Inherit,
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutAlignment {
    Start,
    Center,
    End,
    Stretch,
}

/// Backend-neutral layout description in logical units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutSpec {
    pub axis: LayoutAxis,
    pub flow: LayoutFlow,
    pub spacing: u16,
    pub padding: u16,
    pub direction: LayoutDirection,
    pub alignment: LayoutAlignment,
}

impl Default for LayoutSpec {
    fn default() -> Self {
        Self {
            axis: LayoutAxis::Vertical,
            flow: LayoutFlow::Stack,
            spacing: 8,
            padding: 0,
            direction: LayoutDirection::Inherit,
            alignment: LayoutAlignment::Stretch,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerModel {
    pub id: NodeId,
    pub layout: LayoutSpec,
    pub children: Vec<NodeId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewNode {
    Container(ContainerModel),
    Control(ControlModel),
    Extended(ExtendedControlModel),
}

impl ViewNode {
    pub fn id(&self) -> NodeId {
        match self {
            ViewNode::Container(container) => container.id.clone(),
            ViewNode::Control(model) => NodeId::new(model.control_id().as_str()),
            ViewNode::Extended(model) => NodeId::new(control_id_of(model).as_str()),
        }
    }
}

pub(crate) fn control_id_of(model: &ExtendedControlModel) -> ControlId {
    match model {
        ExtendedControlModel::Existing(model) => model.control_id().clone(),
        ExtendedControlModel::Textarea(model) => model.control_id.clone(),
        ExtendedControlModel::Checkbox(model) => model.control_id.clone(),
        ExtendedControlModel::Slider(model) => model.control_id.clone(),
        ExtendedControlModel::CollectionView(model) => model.control_id.clone(),
        ExtendedControlModel::FieldState(model) => model.field.control_id.clone(),
    }
}

/// Backend-neutral view tree bound to a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewModel {
    pub root: NodeId,
    pub nodes: Vec<ViewNode>,
}

impl ViewModel {
    pub fn node(&self, id: &NodeId) -> Option<&ViewNode> {
        self.nodes.iter().find(|node| &node.id() == id)
    }

    pub(crate) fn validate(&self) -> Result<(), UiError> {
        if self.nodes.is_empty() {
            return Err(error_for(
                "validate_view_model",
                self.root.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        }
        let mut ids = HashSet::new();
        for node in &self.nodes {
            let id = node.id();
            if id.as_str().is_empty() {
                return Err(error_for(
                    "validate_view_model",
                    "node id",
                    UiErrorKind::InvalidArgument,
                ));
            }
            if !ids.insert(id.clone()) {
                return Err(error_for(
                    "validate_view_model",
                    id.as_str(),
                    UiErrorKind::InvalidArgument,
                ));
            }
            match node {
                ViewNode::Container(container) => {
                    if container.id.as_str().is_empty() {
                        return Err(error_for(
                            "validate_view_model",
                            "container id",
                            UiErrorKind::InvalidArgument,
                        ));
                    }
                }
                ViewNode::Control(model) => model.validate().map_err(|_| {
                    error_for(
                        "validate_view_model",
                        id.as_str(),
                        UiErrorKind::InvalidArgument,
                    )
                })?,
                ViewNode::Extended(model) => model.validate().map_err(|_| {
                    error_for(
                        "validate_view_model",
                        id.as_str(),
                        UiErrorKind::InvalidArgument,
                    )
                })?,
            }
        }
        if !ids.contains(&self.root) {
            return Err(error_for(
                "validate_view_model",
                self.root.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        }
        let mut parents: HashMap<NodeId, NodeId> = HashMap::new();
        for node in &self.nodes {
            if let ViewNode::Container(container) = node {
                for child in &container.children {
                    if !ids.contains(child) {
                        return Err(error_for(
                            "validate_view_model",
                            child.as_str(),
                            UiErrorKind::InvalidArgument,
                        ));
                    }
                    if child == &container.id {
                        return Err(error_for(
                            "validate_view_model",
                            child.as_str(),
                            UiErrorKind::InvalidArgument,
                        ));
                    }
                    if parents
                        .insert(child.clone(), container.id.clone())
                        .is_some()
                    {
                        return Err(error_for(
                            "validate_view_model",
                            child.as_str(),
                            UiErrorKind::InvalidArgument,
                        ));
                    }
                }
            }
        }
        if parents.contains_key(&self.root) {
            return Err(error_for(
                "validate_view_model",
                self.root.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        }
        let mut reachable = HashSet::new();
        let mut stack = vec![self.root.clone()];
        while let Some(id) = stack.pop() {
            if !reachable.insert(id.clone()) {
                continue;
            }
            if let Some(ViewNode::Container(container)) = self.node(&id) {
                stack.extend(container.children.iter().cloned());
            }
        }
        if reachable.len() != self.nodes.len() {
            return Err(error_for(
                "validate_view_model",
                self.root.as_str(),
                UiErrorKind::InvalidArgument,
            ));
        }
        Ok(())
    }
}
