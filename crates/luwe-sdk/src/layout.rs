use std::collections::BTreeMap;

use luwe_sdk_controls::{ControlModel, ExtendedControlModel};

use crate::ids::NodeId;
use crate::metrics::TextMetrics;
use crate::model::{LayoutAxis, LayoutFlow, ViewNode};
use crate::page::{PageModel, PageNode};

const CARD_PADDING: u32 = 12;
const CARD_INNER_PADDING: u32 = 16;
const FIELD_MIN_WIDTH: u32 = 200;
const BUTTON_MIN_WIDTH: u32 = 120;
const SWITCH_MIN_WIDTH: u32 = 160;
const NAVIGATION_MIN_WIDTH: u32 = 180;
const MESSAGE_MIN_WIDTH: u32 = 240;
const DIALOG_MIN_WIDTH: u32 = 320;

pub(crate) type TextMeasure<'a> = &'a dyn Fn(&str, &TextMetrics) -> u32;

/// Deterministic fallback for adapters without a font system. Graphical and
/// headless fixture adapters measure with the host font stack instead.
pub(crate) fn fallback_text_width(text: &str, metrics: &TextMetrics) -> u32 {
    text.split_whitespace()
        .map(|token| {
            let width = token.chars().count() as u64
                * u64::from(metrics.font_size)
                * u64::from(metrics.scale_percent);
            width.div_ceil(200).min(u64::from(u32::MAX)) as u32
        })
        .max()
        .unwrap_or(0)
}

fn line_height(metrics: &TextMetrics) -> u32 {
    let raw = u64::from(metrics.font_size) * u64::from(metrics.scale_percent);
    (raw.div_ceil(100)).max(1).min(u64::from(u32::MAX)) as u32
}

pub(crate) fn min_content_width(
    page: &PageModel,
    metrics: &TextMetrics,
    measure: TextMeasure<'_>,
) -> u32 {
    let mut memo = BTreeMap::new();
    let mut visiting = Vec::new();
    node_min_width(page, &page.root, metrics, measure, &mut memo, &mut visiting)
}

fn node_min_width(
    page: &PageModel,
    id: &NodeId,
    metrics: &TextMetrics,
    measure: TextMeasure<'_>,
    memo: &mut BTreeMap<NodeId, u32>,
    visiting: &mut Vec<NodeId>,
) -> u32 {
    if let Some(width) = memo.get(id) {
        return *width;
    }
    if visiting.contains(id) {
        return 0;
    }
    visiting.push(id.clone());
    let width = match page.node(id) {
        Some(PageNode::Existing(ViewNode::Container(container))) => container_min_width(
            page,
            &container.layout,
            &container.children,
            metrics,
            measure,
            memo,
            visiting,
        ),
        Some(PageNode::Existing(ViewNode::Control(control))) => {
            control_min_width(control, metrics, measure)
        }
        Some(PageNode::Existing(ViewNode::Extended(control))) => {
            extended_min_width(control, metrics, measure)
        }
        Some(PageNode::Heading(heading)) => measure(&heading.text, metrics),
        Some(PageNode::Text(text)) => measure(&text.text, metrics),
        Some(PageNode::Card(card)) => {
            let mut widest = card.preview.as_ref().map(|_| 120u32).unwrap_or(0);
            for child in &card.children {
                widest = widest.max(node_min_width(
                    page, child, metrics, measure, memo, visiting,
                ));
            }
            if card.children.is_empty() {
                CARD_INNER_PADDING * 2
            } else {
                widest.saturating_add(CARD_INNER_PADDING * 2)
            }
        }
        Some(PageNode::VerticalScroll(scroll)) => scroll
            .children
            .iter()
            .map(|child| node_min_width(page, child, metrics, measure, memo, visiting))
            .max()
            .unwrap_or(0),
        Some(PageNode::LiveField(live)) => {
            let mut width = measure(&live.field.name, metrics);
            if let Some(scope) = &live.field.scope {
                width = width.max(measure(scope, metrics));
            }
            if let Some(helper) = &live.field.helper_text {
                width = width.max(measure(helper, metrics));
            }
            if let Some(value) = &live.field.value {
                width = width.max(measure(value, metrics));
            }
            width.max(FIELD_MIN_WIDTH)
        }
        None => 0,
    };
    visiting.pop();
    memo.insert(id.clone(), width);
    width
}

pub(crate) fn container_min_width(
    page: &PageModel,
    layout: &crate::model::LayoutSpec,
    children: &[NodeId],
    metrics: &TextMetrics,
    measure: TextMeasure<'_>,
    memo: &mut BTreeMap<NodeId, u32>,
    visiting: &mut Vec<NodeId>,
) -> u32 {
    let widths: Vec<u32> = children
        .iter()
        .map(|child| node_min_width(page, child, metrics, measure, memo, visiting))
        .collect();
    let inner = match layout.axis {
        LayoutAxis::Horizontal if layout.flow == LayoutFlow::Wrap => {
            widths.iter().copied().max().unwrap_or(0)
        }
        LayoutAxis::Horizontal => {
            let sum: u32 = widths.iter().sum();
            let gaps = layout.spacing as u32 * children.len().saturating_sub(1) as u32;
            sum.saturating_add(gaps)
        }
        LayoutAxis::Vertical => widths.iter().copied().max().unwrap_or(0),
    };
    inner.saturating_add(u32::from(layout.padding) * 2)
}

fn control_min_width(
    control: &ControlModel,
    metrics: &TextMetrics,
    measure: TextMeasure<'_>,
) -> u32 {
    match control {
        ControlModel::Button(button) => measure(&button.label, metrics)
            .saturating_add(24)
            .max(BUTTON_MIN_WIDTH),
        ControlModel::Switch(switch) => measure(&switch.label, metrics)
            .saturating_add(80)
            .max(SWITCH_MIN_WIDTH),
        ControlModel::Field(field) => field_min_width(field, metrics, measure),
        ControlModel::SelectionList(list) => list
            .options
            .iter()
            .map(|option| measure(&option.label, metrics).saturating_add(48))
            .max()
            .unwrap_or(FIELD_MIN_WIDTH)
            .max(FIELD_MIN_WIDTH),
        ControlModel::NavigationGroup(group) => group
            .items
            .iter()
            .map(|item| measure(&item.label, metrics).saturating_add(48))
            .max()
            .unwrap_or(NAVIGATION_MIN_WIDTH)
            .max(NAVIGATION_MIN_WIDTH),
        ControlModel::MessageBar(message) => {
            let mut width =
                measure(&message.status_title, metrics).max(measure(&message.body, metrics));
            if let Some(action) = &message.action {
                width = width.max(measure(&action.label, metrics).saturating_add(24));
            }
            width.saturating_add(32).max(MESSAGE_MIN_WIDTH)
        }
        ControlModel::ConfirmationDialog(dialog) => {
            let mut width = measure(&dialog.title, metrics).max(measure(&dialog.body, metrics));
            width = width.max(measure(&dialog.cancel_action.label, metrics).saturating_add(24));
            width = width.max(measure(&dialog.confirm_action.label, metrics).saturating_add(24));
            width.saturating_add(48).max(DIALOG_MIN_WIDTH)
        }
    }
}

fn field_min_width(
    field: &luwe_sdk_controls::Field,
    metrics: &TextMetrics,
    measure: TextMeasure<'_>,
) -> u32 {
    let mut width = measure(&field.name, metrics);
    if let Some(scope) = &field.scope {
        width = width.max(measure(scope, metrics));
    }
    if let Some(helper) = &field.helper_text {
        width = width.max(measure(helper, metrics));
    }
    if let Some(value) = &field.value {
        width = width.max(measure(value, metrics));
    }
    width.max(FIELD_MIN_WIDTH)
}

fn extended_min_width(
    control: &ExtendedControlModel,
    metrics: &TextMetrics,
    measure: TextMeasure<'_>,
) -> u32 {
    match control {
        ExtendedControlModel::Existing(control) => control_min_width(control, metrics, measure),
        ExtendedControlModel::Textarea(textarea) => measure(&textarea.value, metrics)
            .max(FIELD_MIN_WIDTH)
            .saturating_add(16),
        ExtendedControlModel::Checkbox(checkbox) => measure(&checkbox.name, metrics)
            .saturating_add(48)
            .max(SWITCH_MIN_WIDTH),
        ExtendedControlModel::Slider(slider) => measure(&slider.name, metrics)
            .saturating_add(120)
            .max(FIELD_MIN_WIDTH),
        ExtendedControlModel::CollectionView(collection) => collection
            .items
            .iter()
            .map(|item| {
                measure(&item.name, metrics)
                    .max(
                        item.details
                            .as_deref()
                            .map(|d| measure(d, metrics))
                            .unwrap_or(0),
                    )
                    .saturating_add(48)
            })
            .max()
            .unwrap_or(NAVIGATION_MIN_WIDTH)
            .max(NAVIGATION_MIN_WIDTH),
        ExtendedControlModel::FieldState(field_state) => {
            field_min_width(&field_state.field, metrics, measure)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LayoutRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScrollGeometry {
    pub top: u32,
    pub content_height: u32,
    pub viewport_height: u32,
    pub max_offset: u32,
}

pub(crate) struct PageGeometry {
    pub boxes: BTreeMap<NodeId, LayoutRect>,
    pub scrolls: BTreeMap<NodeId, ScrollGeometry>,
    pub scroll_ancestors: BTreeMap<NodeId, Vec<NodeId>>,
}

pub(crate) fn layout_page(
    page: &PageModel,
    metrics: &TextMetrics,
    window_height: Option<u32>,
    measure: TextMeasure<'_>,
) -> PageGeometry {
    let width = min_content_width(page, metrics, measure).max(1);
    let mut geometry = PageGeometry {
        boxes: BTreeMap::new(),
        scrolls: BTreeMap::new(),
        scroll_ancestors: BTreeMap::new(),
    };
    let mut ancestors = Vec::new();
    let _ = place_node(
        page,
        &page.root,
        0,
        0,
        width,
        metrics,
        measure,
        window_height,
        &mut ancestors,
        &mut geometry,
    );
    geometry
}

#[allow(clippy::too_many_arguments)]
fn place_node(
    page: &PageModel,
    id: &NodeId,
    x: u32,
    y: u32,
    available_width: u32,
    metrics: &TextMetrics,
    measure: TextMeasure<'_>,
    window_height: Option<u32>,
    ancestors: &mut Vec<NodeId>,
    geometry: &mut PageGeometry,
) -> LayoutRect {
    geometry
        .scroll_ancestors
        .insert(id.clone(), ancestors.clone());
    let line = line_height(metrics);
    match page.node(id) {
        Some(PageNode::Existing(ViewNode::Container(container))) => {
            let mut x_cursor = x + u32::from(container.layout.padding);
            let mut y_cursor = y + u32::from(container.layout.padding);
            let inner_width =
                available_width.saturating_sub(u32::from(container.layout.padding) * 2);
            let child_metrics = |child: &NodeId| {
                // Each child uses its intrinsic width; vertical containers
                // give children the available width for text wrapping.
                if container.layout.axis == LayoutAxis::Vertical {
                    inner_width.max(1)
                } else {
                    min_content_width_for_child(page, child, metrics, measure).max(1)
                }
            };
            let mut max_height = 0;
            let mut children_rects = Vec::new();
            for child in &container.children {
                let width = child_metrics(child);
                let rect = place_node(
                    page,
                    child,
                    x_cursor,
                    y_cursor,
                    width,
                    metrics,
                    measure,
                    window_height,
                    ancestors,
                    geometry,
                );
                match container.layout.axis {
                    LayoutAxis::Horizontal => {
                        x_cursor += rect
                            .width
                            .saturating_add(u32::from(container.layout.spacing));
                        max_height = max_height.max(rect.height);
                    }
                    LayoutAxis::Vertical => {
                        y_cursor += rect
                            .height
                            .saturating_add(u32::from(container.layout.spacing));
                        max_height = max_height.max(y_cursor.saturating_sub(y));
                    }
                }
                children_rects.push(rect);
            }
            let width = match container.layout.axis {
                LayoutAxis::Horizontal => {
                    let used = x_cursor.saturating_sub(x);
                    used.saturating_sub(u32::from(container.layout.spacing))
                }
                LayoutAxis::Vertical => available_width,
            }
            .saturating_add(u32::from(container.layout.padding));
            let height = match container.layout.axis {
                LayoutAxis::Horizontal => max_height,
                LayoutAxis::Vertical => y_cursor
                    .saturating_sub(y)
                    .saturating_sub(u32::from(container.layout.spacing)),
            }
            .saturating_add(u32::from(container.layout.padding) * 2);
            let rect = LayoutRect {
                x,
                y,
                width,
                height,
            };
            let _ = children_rects;
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
        Some(PageNode::Existing(ViewNode::Control(control))) => {
            let width = control_min_width(control, metrics, measure)
                .min(available_width.max(1))
                .max(1);
            let height = control_height(control);
            let rect = LayoutRect {
                x,
                y,
                width,
                height,
            };
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
        Some(PageNode::Existing(ViewNode::Extended(control))) => {
            let width = extended_min_width(control, metrics, measure)
                .min(available_width.max(1))
                .max(1);
            let height = 56;
            let rect = LayoutRect {
                x,
                y,
                width,
                height,
            };
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
        Some(PageNode::Heading(heading)) => {
            let natural = measure(&heading.text, metrics).max(1);
            let width = natural.min(available_width.max(1)).max(1);
            let lines = if width == 0 {
                1
            } else {
                natural.div_ceil(width).max(1)
            };
            let height = line.saturating_mul(lines.saturating_mul(2));
            let rect = LayoutRect {
                x,
                y,
                width,
                height: height.max(line),
            };
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
        Some(PageNode::Text(text)) => {
            let natural = measure(&text.text, metrics).max(1);
            let width = natural.min(available_width.max(1)).max(1);
            let lines = if width == 0 {
                1
            } else {
                natural.div_ceil(width).max(1)
            };
            let height = line.saturating_mul(lines).max(line);
            let rect = LayoutRect {
                x,
                y,
                width,
                height,
            };
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
        Some(PageNode::Card(card)) => {
            let inner_x = x + CARD_PADDING;
            let mut y_cursor = y + CARD_PADDING;
            let inner_available = available_width.saturating_sub(CARD_PADDING * 2).max(1);
            let mut width: u32 = if card.preview.is_some() { 120 } else { 0 };
            for child in &card.children {
                let rect = place_node(
                    page,
                    child,
                    inner_x,
                    y_cursor,
                    inner_available,
                    metrics,
                    measure,
                    window_height,
                    ancestors,
                    geometry,
                );
                width = width.max(rect.width);
                y_cursor += rect.height;
            }
            let rect = LayoutRect {
                x,
                y,
                width: width.saturating_add(CARD_PADDING * 2),
                height: y_cursor.saturating_sub(y).saturating_add(CARD_PADDING),
            };
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
        Some(PageNode::VerticalScroll(scroll)) => {
            ancestors.push(id.clone());
            let mut cursor = y;
            let mut max_width = 0;
            for child in &scroll.children {
                let rect = place_node(
                    page,
                    child,
                    x,
                    cursor,
                    available_width.max(1),
                    metrics,
                    measure,
                    window_height,
                    ancestors,
                    geometry,
                );
                cursor += rect.height;
                max_width = max_width.max(rect.width);
                geometry.scroll_ancestors.entry(child.clone()).or_default();
                if let Some(list) = geometry.scroll_ancestors.get_mut(child) {
                    if !list.contains(id) {
                        list.push(id.clone());
                    }
                }
            }
            ancestors.pop();
            let content_height = cursor.saturating_sub(y);
            let viewport_height = window_height
                .map(|height| height.saturating_sub(y).max(1))
                .unwrap_or(content_height);
            let max_offset = content_height.saturating_sub(viewport_height);
            geometry.scrolls.insert(
                id.clone(),
                ScrollGeometry {
                    top: y,
                    content_height,
                    viewport_height,
                    max_offset,
                },
            );
            let rect = LayoutRect {
                x,
                y,
                width: max_width.max(1),
                height: viewport_height,
            };
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
        Some(PageNode::LiveField(live)) => {
            let natural = {
                let mut width = measure(&live.field.name, metrics);
                if let Some(value) = &live.field.value {
                    width = width.max(measure(value, metrics));
                }
                if let Some(helper) = &live.field.helper_text {
                    width = width.max(measure(helper, metrics));
                }
                width.max(FIELD_MIN_WIDTH)
            };
            let width = natural.min(available_width.max(1)).max(1);
            let rect = LayoutRect {
                x,
                y,
                width,
                height: 64,
            };
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
        None => {
            let rect = LayoutRect {
                x,
                y,
                width: 0,
                height: 0,
            };
            geometry.boxes.insert(id.clone(), rect);
            rect
        }
    }
}

fn min_content_width_for_child(
    page: &PageModel,
    id: &NodeId,
    metrics: &TextMetrics,
    measure: TextMeasure<'_>,
) -> u32 {
    let mut memo = BTreeMap::new();
    let mut visiting = Vec::new();
    node_min_width(page, id, metrics, measure, &mut memo, &mut visiting)
}

fn control_height(control: &ControlModel) -> u32 {
    match control {
        ControlModel::Button(_) | ControlModel::Switch(_) => 40,
        ControlModel::Field(_) => 56,
        ControlModel::NavigationGroup(group) => {
            40 + 36 * group.items.len().saturating_sub(1) as u32
        }
        ControlModel::SelectionList(list) => 40 + 36 * list.options.len().saturating_sub(1) as u32,
        ControlModel::MessageBar(_) => 72,
        ControlModel::ConfirmationDialog(_) => 160,
    }
}

pub(crate) fn clamped_scroll_offsets(
    geometry: &PageGeometry,
    previous: &BTreeMap<NodeId, u32>,
) -> BTreeMap<NodeId, u32> {
    let mut offsets = BTreeMap::new();
    for (id, scroll) in &geometry.scrolls {
        let offset = previous
            .get(id)
            .copied()
            .unwrap_or(0)
            .min(scroll.max_offset);
        offsets.insert(id.clone(), offset);
    }
    offsets
}

pub(crate) fn reveal_target(
    geometry: &PageGeometry,
    offsets: &mut BTreeMap<NodeId, u32>,
    target_node: &NodeId,
) {
    let Some(target_box) = geometry.boxes.get(target_node) else {
        return;
    };
    let Some(ancestors) = geometry.scroll_ancestors.get(target_node) else {
        return;
    };
    for scroll_id in ancestors {
        let Some(scroll) = geometry.scrolls.get(scroll_id) else {
            continue;
        };
        let Some(scroll_box) = geometry.boxes.get(scroll_id) else {
            continue;
        };
        let relative_top = target_box.y.saturating_sub(scroll_box.y);
        let relative_bottom = relative_top.saturating_add(target_box.height);
        let current = offsets
            .get(scroll_id)
            .copied()
            .unwrap_or(0)
            .min(scroll.max_offset);
        let next = if target_box.height >= scroll.viewport_height {
            relative_top.min(scroll.max_offset)
        } else if relative_bottom > current.saturating_add(scroll.viewport_height) {
            relative_bottom
                .saturating_sub(scroll.viewport_height)
                .min(scroll.max_offset)
        } else if relative_top < current {
            relative_top.min(scroll.max_offset)
        } else {
            current
        };
        offsets.insert(scroll_id.clone(), next);
    }
}
