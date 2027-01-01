use std::sync::{Arc, Mutex};

use luwe_sdk_controls::{
    AccessibilityPreferences, Button, ButtonIcon, Control as ControlsControl, ControlId,
    ControlModel, DisplayTokens, Error as ControlsError, ErrorCode as ControlsErrorCode,
    ExtendedControlModel, ExtendedView as ControlsExtendedView, NavigationGroup,
    NavigationItemIcon, PasswordError, PasswordModel, PasswordState, PasswordSubmission, Switch,
    SwitchStateLabels, View as ControlsView,
};

use crate::error::{error, error_for, UiError, UiErrorKind};
use crate::events::{extended_controls_stream, legacy_controls_stream, EventStream, UserEvent};
use crate::ids::{ControlHandle, NodeId, Revision, RuntimeId, ViewId};
use crate::model::{ViewModel, ViewNode};
use crate::runtime::{RuntimeShared, ViewHandle};

fn controls_error(operation: &'static str, err: ControlsError) -> UiError {
    match err.code {
        ControlsErrorCode::InvalidArgument => error(operation, UiErrorKind::InvalidArgument),
        ControlsErrorCode::ResourceUnavailable => {
            error(operation, UiErrorKind::UnsupportedCapability)
        }
    }
}

fn invalid(operation: &'static str, subject: Option<&str>) -> UiError {
    error_for(
        operation,
        subject.unwrap_or(""),
        UiErrorKind::InvalidArgument,
    )
}

/// Entry points that bind semantic control models to the SDK runtime.
pub struct Control;

impl Control {
    pub fn bind(
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
    ) -> Result<View, UiError> {
        let model_control_id = model.control_id().clone();
        let view = ControlsControl::bind(
            model.clone(),
            tokens.clone(),
            accessibility.clone(),
            model_revision,
        )
        .map_err(|error| controls_error("bind", error))?;
        let handle = ControlsViewHandle::legacy(
            view,
            LegacyExtras::Plain,
            tokens,
            accessibility,
            model_control_id,
        );
        Ok(View::new(handle))
    }

    pub fn bind_switch(
        model: Switch,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
        state_labels: Option<SwitchStateLabels>,
    ) -> Result<View, UiError> {
        let model_control_id = model.control_id.clone();
        let view = ControlsControl::bind_switch(
            model.clone(),
            tokens.clone(),
            accessibility.clone(),
            model_revision,
            state_labels.clone(),
        )
        .map_err(|error| controls_error("bind", error))?;
        let handle = ControlsViewHandle::legacy(
            view,
            LegacyExtras::Switch(state_labels),
            tokens,
            accessibility,
            model_control_id,
        );
        Ok(View::new(handle))
    }

    pub fn bind_button(
        model: Button,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
        icon: Option<ButtonIcon>,
    ) -> Result<View, UiError> {
        let model_control_id = model.control_id.clone();
        let view = ControlsControl::bind_button(
            model.clone(),
            tokens.clone(),
            accessibility.clone(),
            model_revision,
            icon.clone(),
        )
        .map_err(|error| controls_error("bind", error))?;
        let handle = ControlsViewHandle::legacy(
            view,
            LegacyExtras::Button(icon),
            tokens,
            accessibility,
            model_control_id,
        );
        Ok(View::new(handle))
    }

    pub fn bind_navigation_group(
        model: NavigationGroup,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
        icons: &[NavigationItemIcon],
    ) -> Result<View, UiError> {
        let model_control_id = model.control_id.clone();
        let view = ControlsControl::bind_navigation_group(
            model.clone(),
            tokens.clone(),
            accessibility.clone(),
            model_revision,
            icons,
        )
        .map_err(|error| controls_error("bind", error))?;
        let handle = ControlsViewHandle::legacy(
            view,
            LegacyExtras::Navigation(icons.to_vec()),
            tokens,
            accessibility,
            model_control_id,
        );
        Ok(View::new(handle))
    }

    pub fn bind_extended(
        model: ExtendedControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
    ) -> Result<ExtendedView, UiError> {
        let view = ControlsControl::bind_extended(
            model,
            tokens.clone(),
            accessibility.clone(),
            model_revision,
        )
        .map_err(|error| controls_error("bind_extended", error))?;
        Ok(ExtendedView::new(ControlsViewHandle::extended(
            view,
            tokens,
            accessibility,
        )))
    }
}

#[derive(Clone)]
pub(crate) enum LegacyExtras {
    Plain,
    Switch(Option<SwitchStateLabels>),
    Button(Option<ButtonIcon>),
    Navigation(Vec<NavigationItemIcon>),
}

/// Backend-neutral handle to a bound control view. Native widgets stay inside
/// the SDK adapter and are never reachable from application code (C-38).
pub struct View {
    state: Arc<Mutex<ControlsViewHandle>>,
}

impl View {
    fn new(handle: ControlsViewHandle) -> Self {
        Self {
            state: Arc::new(Mutex::new(handle)),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ControlsViewHandle> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn update(
        &mut self,
        model: ControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
    ) -> Result<(), UiError> {
        let mut state = self.lock();
        let result = match &mut *state {
            ControlsViewHandle::Legacy {
                view,
                tokens: current_tokens,
                accessibility: current_accessibility,
                control_id,
                ..
            } => {
                view.update(
                    model.clone(),
                    tokens.clone(),
                    accessibility.clone(),
                    model_revision,
                )
                .map_err(|error| controls_error("update", error))?;
                *current_tokens = tokens;
                *current_accessibility = accessibility;
                *control_id.lock().unwrap_or_else(|p| p.into_inner()) = model.control_id().clone();
                Ok(())
            }
            ControlsViewHandle::Extended { .. } => Err(invalid("update", None)),
        };
        result
    }

    pub fn update_switch(
        &mut self,
        model: Switch,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
        state_labels: Option<SwitchStateLabels>,
    ) -> Result<(), UiError> {
        let mut state = self.lock();
        match &mut *state {
            ControlsViewHandle::Legacy {
                view,
                extras,
                tokens: current_tokens,
                accessibility: current_accessibility,
                control_id,
                ..
            } => {
                if !matches!(extras, LegacyExtras::Switch(_) | LegacyExtras::Plain) {
                    return Err(invalid("update_switch", Some(model.control_id.as_str())));
                }
                let control = model.control_id.clone();
                view.update_switch(
                    model,
                    tokens.clone(),
                    accessibility.clone(),
                    model_revision,
                    state_labels.clone(),
                )
                .map_err(|error| controls_error("update_switch", error))?;
                *extras = LegacyExtras::Switch(state_labels);
                *current_tokens = tokens;
                *current_accessibility = accessibility;
                *control_id.lock().unwrap_or_else(|p| p.into_inner()) = control;
                Ok(())
            }
            ControlsViewHandle::Extended { .. } => Err(invalid("update_switch", None)),
        }
    }

    pub fn update_button(
        &mut self,
        model: Button,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
        icon: Option<ButtonIcon>,
    ) -> Result<(), UiError> {
        let mut state = self.lock();
        match &mut *state {
            ControlsViewHandle::Legacy {
                view,
                extras,
                tokens: current_tokens,
                accessibility: current_accessibility,
                control_id,
                ..
            } => {
                if !matches!(extras, LegacyExtras::Button(_) | LegacyExtras::Plain) {
                    return Err(invalid("update_button", Some(model.control_id.as_str())));
                }
                let control = model.control_id.clone();
                view.update_button(
                    model,
                    tokens.clone(),
                    accessibility.clone(),
                    model_revision,
                    icon.clone(),
                )
                .map_err(|error| controls_error("update_button", error))?;
                *extras = LegacyExtras::Button(icon);
                *current_tokens = tokens;
                *current_accessibility = accessibility;
                *control_id.lock().unwrap_or_else(|p| p.into_inner()) = control;
                Ok(())
            }
            ControlsViewHandle::Extended { .. } => Err(invalid("update_button", None)),
        }
    }

    pub fn update_navigation_group(
        &mut self,
        model: NavigationGroup,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
        icons: &[NavigationItemIcon],
    ) -> Result<(), UiError> {
        let mut state = self.lock();
        match &mut *state {
            ControlsViewHandle::Legacy {
                view,
                extras,
                tokens: current_tokens,
                accessibility: current_accessibility,
                control_id,
                ..
            } => {
                if !matches!(extras, LegacyExtras::Navigation(_) | LegacyExtras::Plain) {
                    return Err(invalid(
                        "update_navigation_group",
                        Some(model.control_id.as_str()),
                    ));
                }
                let control = model.control_id.clone();
                view.update_navigation_group(
                    model,
                    tokens.clone(),
                    accessibility.clone(),
                    model_revision,
                    icons,
                )
                .map_err(|error| controls_error("update_navigation_group", error))?;
                *extras = LegacyExtras::Navigation(icons.to_vec());
                *current_tokens = tokens;
                *current_accessibility = accessibility;
                *control_id.lock().unwrap_or_else(|p| p.into_inner()) = control;
                Ok(())
            }
            ControlsViewHandle::Extended { .. } => Err(invalid("update_navigation_group", None)),
        }
    }

    pub fn user_events(&self) -> EventStream<UserEvent> {
        self.lock().events()
    }

    pub fn handle(&self) -> ViewHandle {
        ViewHandle::controls(Arc::clone(&self.state))
    }

    pub fn model(&self) -> ControlModel {
        match &*self.lock() {
            ControlsViewHandle::Legacy { view, .. } => view.model(),
            ControlsViewHandle::Extended { view, .. } => {
                ControlModel::Button(extended_placeholder(view.model()))
            }
        }
    }

    pub fn model_revision(&self) -> Revision {
        self.lock().model_revision()
    }

    pub fn destroy(self) {}
}

/// Backend-neutral handle to an extended control view.
pub struct ExtendedView {
    state: Arc<Mutex<ControlsViewHandle>>,
}

impl ExtendedView {
    fn new(handle: ControlsViewHandle) -> Self {
        Self {
            state: Arc::new(Mutex::new(handle)),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ControlsViewHandle> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn update(
        &mut self,
        model: ExtendedControlModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
    ) -> Result<(), UiError> {
        let mut state = self.lock();
        match &mut *state {
            ControlsViewHandle::Extended {
                view,
                tokens: current_tokens,
                accessibility: current_accessibility,
                ..
            } => {
                view.update(model, tokens.clone(), accessibility.clone(), model_revision)
                    .map_err(|error| controls_error("update_extended", error))?;
                *current_tokens = tokens;
                *current_accessibility = accessibility;
                Ok(())
            }
            ControlsViewHandle::Legacy { .. } => Err(invalid("update_extended", None)),
        }
    }

    pub fn user_events(&self) -> EventStream<UserEvent> {
        self.lock().events()
    }

    pub fn handle(&self) -> ViewHandle {
        ViewHandle::controls(Arc::clone(&self.state))
    }

    pub fn model(&self) -> ExtendedControlModel {
        self.lock().model_extended()
    }

    pub fn model_revision(&self) -> Revision {
        self.lock().model_revision()
    }

    pub fn destroy(self) {}
}

/// Backend-neutral handle to a password binding. Secret input is owned by the
/// runtime; the binding only exposes its slot handle (C-38, C-76).
pub struct PasswordBinding {
    inner: PasswordBindingInner,
}

enum PasswordBindingInner {
    Controls {
        binding: luwe_sdk_controls::PasswordBinding,
        view_id: ViewId,
        field_id: ControlId,
        generation: u64,
    },
    Runtime {
        shared: Arc<RuntimeShared>,
        password_id: u64,
        view_id: ViewId,
        field_id: ControlId,
        generation: u64,
    },
}

impl PasswordBinding {
    pub fn bind(
        model: PasswordModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
        submit_handler: impl Fn(PasswordSubmission) + 'static,
    ) -> Result<Self, PasswordError> {
        let field_id = model.field_id.clone();
        let binding = luwe_sdk_controls::PasswordBinding::bind(
            model,
            tokens,
            accessibility,
            model_revision,
            submit_handler,
        )?;
        let view_id = ViewId {
            runtime_id: RuntimeId::allocate(),
            value: 1,
        };
        Ok(Self {
            inner: PasswordBindingInner::Controls {
                binding,
                view_id,
                field_id,
                generation: 1,
            },
        })
    }

    pub(crate) fn runtime(
        shared: Arc<RuntimeShared>,
        password_id: u64,
        view_id: ViewId,
        field_id: ControlId,
        generation: u64,
    ) -> Self {
        Self {
            inner: PasswordBindingInner::Runtime {
                shared,
                password_id,
                view_id,
                field_id,
                generation,
            },
        }
    }

    pub fn update(
        &mut self,
        model: PasswordModel,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        model_revision: Revision,
    ) -> Result<(), PasswordError> {
        match &mut self.inner {
            PasswordBindingInner::Controls {
                binding, field_id, ..
            } => {
                let next_field = model.field_id.clone();
                binding.update(model, tokens, accessibility, model_revision)?;
                *field_id = next_field;
                Ok(())
            }
            PasswordBindingInner::Runtime {
                shared,
                password_id,
                field_id,
                generation,
                ..
            } => {
                let next_field = model.field_id.clone();
                shared.update_password(
                    *password_id,
                    *generation,
                    model,
                    tokens,
                    accessibility,
                    model_revision,
                )?;
                *field_id = next_field;
                Ok(())
            }
        }
    }

    pub fn handle(&self) -> ControlHandle {
        let (view_id, field_id, generation) = match &self.inner {
            PasswordBindingInner::Controls {
                view_id,
                field_id,
                generation,
                ..
            } => (*view_id, field_id, *generation),
            PasswordBindingInner::Runtime {
                view_id,
                field_id,
                generation,
                ..
            } => (*view_id, field_id, *generation),
        };
        ControlHandle {
            node_id: NodeId::new(field_id.as_str()),
            view_id,
            generation,
        }
    }

    pub fn model_revision(&self) -> Revision {
        match &self.inner {
            PasswordBindingInner::Controls { binding, .. } => binding.model_revision(),
            PasswordBindingInner::Runtime {
                shared,
                password_id,
                ..
            } => shared.password_revision(*password_id).unwrap_or(0),
        }
    }

    pub fn destroy(self) {
        match self.inner {
            PasswordBindingInner::Controls { binding, .. } => binding.destroy(),
            PasswordBindingInner::Runtime {
                shared,
                password_id,
                ..
            } => shared.close_password(password_id),
        }
    }
}

pub(crate) enum ControlsViewHandle {
    Legacy {
        view: ControlsView,
        extras: LegacyExtras,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        view_id: ViewId,
        control_id: Arc<Mutex<ControlId>>,
    },
    Extended {
        view: ControlsExtendedView,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        view_id: ViewId,
    },
}

impl ControlsViewHandle {
    fn legacy(
        view: ControlsView,
        extras: LegacyExtras,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
        control_id: ControlId,
    ) -> Self {
        Self::Legacy {
            view,
            extras,
            tokens,
            accessibility,
            view_id: ViewId {
                runtime_id: RuntimeId::allocate(),
                value: 1,
            },
            control_id: Arc::new(Mutex::new(control_id)),
        }
    }

    fn extended(
        view: ControlsExtendedView,
        tokens: DisplayTokens,
        accessibility: AccessibilityPreferences,
    ) -> Self {
        Self::Extended {
            view,
            tokens,
            accessibility,
            view_id: ViewId {
                runtime_id: RuntimeId::allocate(),
                value: 1,
            },
        }
    }

    pub(crate) fn view_id(&self) -> ViewId {
        match self {
            Self::Legacy { view_id, .. } | Self::Extended { view_id, .. } => *view_id,
        }
    }

    pub(crate) fn events(&self) -> EventStream<UserEvent> {
        match self {
            Self::Legacy {
                view,
                view_id,
                control_id,
                ..
            } => legacy_controls_stream(*view_id, Arc::clone(control_id), view.user_events()),
            Self::Extended { view, view_id, .. } => {
                extended_controls_stream(*view_id, view.user_events())
            }
        }
    }

    fn model_extended(&self) -> ExtendedControlModel {
        match self {
            Self::Extended { view, .. } => view.model(),
            Self::Legacy { view, .. } => ExtendedControlModel::Existing(view.model()),
        }
    }

    fn model_revision(&self) -> Revision {
        match self {
            Self::Legacy { view, .. } => view.model_revision(),
            Self::Extended { view, .. } => view.model_revision(),
        }
    }

    pub(crate) fn update(&mut self, model: ViewModel, revision: Revision) -> Result<(), UiError> {
        model.validate()?;
        let node = single_node(&model)?;
        match self {
            Self::Legacy {
                view,
                extras,
                tokens,
                accessibility,
                control_id,
                ..
            } => {
                let ViewNode::Control(next) = node else {
                    return Err(invalid("update_view", None));
                };
                match (extras, next) {
                    (LegacyExtras::Switch(labels), ControlModel::Switch(switch)) => view
                        .update_switch(
                            switch.clone(),
                            tokens.clone(),
                            accessibility.clone(),
                            revision,
                            labels.clone(),
                        ),
                    (LegacyExtras::Button(icon), ControlModel::Button(button)) => view
                        .update_button(
                            button.clone(),
                            tokens.clone(),
                            accessibility.clone(),
                            revision,
                            icon.clone(),
                        ),
                    (LegacyExtras::Navigation(icons), ControlModel::NavigationGroup(group)) => view
                        .update_navigation_group(
                            group.clone(),
                            tokens.clone(),
                            accessibility.clone(),
                            revision,
                            icons,
                        ),
                    (LegacyExtras::Plain, _) => view.update(
                        next.clone(),
                        tokens.clone(),
                        accessibility.clone(),
                        revision,
                    ),
                    _ => return Err(invalid("update_view", Some(next.control_id().as_str()))),
                }
                .map_err(|error| controls_error("update_view", error))?;
                *control_id.lock().unwrap_or_else(|p| p.into_inner()) = next.control_id().clone();
                Ok(())
            }
            Self::Extended {
                view,
                tokens,
                accessibility,
                ..
            } => {
                let ViewNode::Extended(next) = node else {
                    return Err(invalid("update_view", None));
                };
                view.update(
                    next.clone(),
                    tokens.clone(),
                    accessibility.clone(),
                    revision,
                )
                .map_err(|error| controls_error("update_view", error))
            }
        }
    }
}

fn single_node(model: &ViewModel) -> Result<&ViewNode, UiError> {
    if model.nodes.len() != 1 {
        return Err(invalid("update_view", None));
    }
    let node = model
        .node(&model.root)
        .ok_or_else(|| error("update_view", UiErrorKind::InvalidArgument))?;
    if matches!(node, ViewNode::Container(_)) {
        return Err(invalid("update_view", None));
    }
    Ok(node)
}

fn extended_placeholder(model: ExtendedControlModel) -> Button {
    let _ = model;
    Button {
        control_id: ControlId::new("extended"),
        action_id: luwe_sdk_controls::ActionId::new("extended"),
        label: String::new(),
        availability: luwe_sdk_controls::Availability::Disabled {
            reason: "extended control".into(),
        },
        status: luwe_sdk_controls::BusinessStatus::Idle,
        helper_text: None,
        direction: luwe_sdk_controls::Direction::Ltr,
    }
}

#[allow(dead_code)]
fn _unused_password_state_anchor(_: &PasswordState) {}
