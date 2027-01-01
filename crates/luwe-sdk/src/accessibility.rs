use luwe_sdk_controls::{ActionSpec, Availability, ControlModel, ExtendedControlModel};

use crate::adapter::{AccessibleNode, AccessibleRole, AccessibleState};
use crate::ids::NodeId;
use crate::model::{ViewModel, ViewNode};
use crate::page::{FocusTarget, PageModel, PageNode, TextRole};

/// Backend-neutral accessible projection shared by runtime adapters so
/// conformance fixtures compare semantics rather than widget-tree details.
pub(crate) fn model_accessible(model: &ViewModel) -> Vec<AccessibleNode> {
    let mut nodes = Vec::new();
    collect_model_accessible(model, &model.root, &mut nodes);
    nodes
}

fn collect_model_accessible(model: &ViewModel, id: &NodeId, nodes: &mut Vec<AccessibleNode>) {
    let Some(node) = model.node(id) else {
        return;
    };
    match node {
        ViewNode::Container(container) => {
            for child in &container.children {
                collect_model_accessible(model, child, nodes);
            }
        }
        ViewNode::Control(control) => push_control_accessible(control, nodes),
        ViewNode::Extended(control) => push_extended_accessible(control, nodes),
    }
}

fn push_extended_accessible(control: &ExtendedControlModel, nodes: &mut Vec<AccessibleNode>) {
    match control {
        ExtendedControlModel::Existing(control) => push_control_accessible(control, nodes),
        ExtendedControlModel::Checkbox(checkbox) => nodes.push(AccessibleNode {
            role: AccessibleRole::CheckBox,
            name: checkbox.name.clone(),
            states: vec![
                availability_state(&checkbox.availability),
                if checkbox.checked {
                    AccessibleState::Checked
                } else {
                    AccessibleState::Unchecked
                },
            ],
            children: Vec::new(),
        }),
        ExtendedControlModel::Slider(slider) => nodes.push(AccessibleNode {
            role: AccessibleRole::Slider,
            name: slider.name.clone(),
            states: vec![availability_state(&slider.availability)],
            children: Vec::new(),
        }),
        ExtendedControlModel::Textarea(textarea) => nodes.push(AccessibleNode {
            role: AccessibleRole::TextBox,
            name: textarea.name.clone(),
            states: vec![availability_state(&textarea.availability)],
            children: Vec::new(),
        }),
        ExtendedControlModel::FieldState(field_state) => nodes.push(AccessibleNode {
            role: AccessibleRole::TextBox,
            name: field_state.field.name.clone(),
            states: vec![availability_state(&field_state.field.availability)],
            children: Vec::new(),
        }),
        _ => {}
    }
}

/// Accessible projection for the compatible page tree. Headings keep an
/// explicit heading role so assistive technology does not read them as alerts.
pub(crate) fn page_accessible(page: &PageModel) -> Vec<AccessibleNode> {
    let map = page.focus_map().ok();
    let mut nodes = Vec::new();
    collect_page_accessible(page, &page.root, map.as_ref(), &mut nodes);
    nodes
}

fn collect_page_accessible(
    page: &PageModel,
    id: &NodeId,
    map: Option<&crate::page::FocusMap>,
    nodes: &mut Vec<AccessibleNode>,
) {
    let Some(node) = page.node(id) else {
        return;
    };
    match node {
        PageNode::Existing(ViewNode::Container(container)) => {
            for child in &container.children {
                collect_page_accessible(page, child, map, nodes);
            }
        }
        PageNode::Existing(ViewNode::Control(control)) => push_control_accessible(control, nodes),
        PageNode::Existing(ViewNode::Extended(control)) => push_extended_accessible(control, nodes),
        PageNode::Heading(heading) => {
            let focusable =
                map.is_some_and(|map| map.is_focusable(&FocusTarget::node(heading.id.clone())));
            let states = if focusable {
                vec![AccessibleState::Enabled, AccessibleState::Focusable]
            } else {
                vec![AccessibleState::Enabled]
            };
            nodes.push(AccessibleNode {
                role: AccessibleRole::Other("heading".to_string()),
                name: heading.text.clone(),
                states,
                children: Vec::new(),
            });
        }
        PageNode::Text(text) => {
            let role = match text.role {
                TextRole::Body | TextRole::Caption => "text",
                TextRole::Status => "status",
                TextRole::Badge => "badge",
            };
            nodes.push(AccessibleNode {
                role: AccessibleRole::Other(role.to_string()),
                name: text.text.clone(),
                states: Vec::new(),
                children: Vec::new(),
            });
        }
        PageNode::Card(card) => {
            for child in &card.children {
                collect_page_accessible(page, child, map, nodes);
            }
        }
        PageNode::VerticalScroll(scroll) => {
            for child in &scroll.children {
                collect_page_accessible(page, child, map, nodes);
            }
        }
        PageNode::LiveField(live) => nodes.push(AccessibleNode {
            role: AccessibleRole::TextBox,
            name: live.field.name.clone(),
            states: vec![availability_state(&live.field.availability)],
            children: Vec::new(),
        }),
    }
}

fn push_control_accessible(control: &ControlModel, nodes: &mut Vec<AccessibleNode>) {
    match control {
        ControlModel::Button(button) => push_button_node(
            button.label.clone(),
            matches!(button.availability, Availability::Enabled),
            nodes,
        ),
        ControlModel::Switch(switch) => nodes.push(AccessibleNode {
            role: AccessibleRole::Switch,
            name: switch.label.clone(),
            states: vec![
                availability_state(&switch.availability),
                if switch.checked {
                    AccessibleState::Checked
                } else {
                    AccessibleState::Unchecked
                },
            ],
            children: Vec::new(),
        }),
        ControlModel::Field(field) => nodes.push(AccessibleNode {
            role: AccessibleRole::TextBox,
            name: field.name.clone(),
            states: vec![availability_state(&field.availability)],
            children: Vec::new(),
        }),
        ControlModel::MessageBar(message) => {
            if let Some(action) = &message.action {
                push_action_accessible(action, action_enabled(&action.availability), nodes);
            }
        }
        ControlModel::ConfirmationDialog(dialog) => {
            push_action_accessible(
                &dialog.cancel_action,
                action_enabled(&dialog.cancel_action.availability),
                nodes,
            );
            push_action_accessible(
                &dialog.confirm_action,
                dialog.confirm_enabled && action_enabled(&dialog.confirm_action.availability),
                nodes,
            );
        }
        ControlModel::NavigationGroup(_) | ControlModel::SelectionList(_) => {}
    }
}

fn push_action_accessible(action: &ActionSpec, enabled: bool, nodes: &mut Vec<AccessibleNode>) {
    push_button_node(action.label.clone(), enabled, nodes);
}

fn push_button_node(label: String, enabled: bool, nodes: &mut Vec<AccessibleNode>) {
    let states = if enabled {
        vec![AccessibleState::Enabled, AccessibleState::Focusable]
    } else {
        vec![AccessibleState::Disabled]
    };
    nodes.push(AccessibleNode {
        role: AccessibleRole::Button,
        name: label,
        states,
        children: Vec::new(),
    });
}

fn action_enabled(availability: &Availability) -> bool {
    matches!(availability, Availability::Enabled)
}

fn availability_state(availability: &Availability) -> AccessibleState {
    match availability {
        Availability::Enabled => AccessibleState::Enabled,
        Availability::Disabled { .. } | Availability::ReadOnly { .. } => AccessibleState::Disabled,
    }
}
