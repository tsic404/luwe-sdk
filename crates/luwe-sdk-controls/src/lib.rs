//! GTK 4 controls and Fluent 2 presentation semantics for LUWE applications.
//!
//! Models and business state are owned by the host. The SDK presents them,
//! follows host accessibility preferences and returns user events carrying the
//! bound model revision. It never calls backends or confirms host actions.

mod error;
mod extended_model;
mod extended_view;
mod model;
mod password;
mod view;

pub use error::{Error, ErrorCode, Result};
pub use extended_model::{
    CheckboxModel, CollectionItem, CollectionState, CollectionViewModel, ExtendedControlModel,
    ExtendedUserEvent, ExtendedUserEventKind, FieldStateModel, FieldStatus, ItemId, MenuOrigin,
    MenuTarget, SelectionMode, SliderModel, TextareaModel, ViewMode,
};
pub use extended_view::{ExtendedEventStream, ExtendedView};
pub use model::{
    AccessibilityPreferences, ActionId, ActionSpec, Availability, BusinessStatus, Button,
    ButtonIcon, ConfirmationDialog, ControlId, ControlModel, Direction, DisplayTokens, Field,
    MessageBar, MessageSeverity, NavigationGroup, NavigationItem, NavigationItemIcon,
    SelectionList, SelectionOption, Switch, SwitchStateLabels, Theme,
};
pub use password::{
    PasswordBinding, PasswordError, PasswordErrorCode, PasswordModel, PasswordState,
    PasswordSubmission, SecretValue,
};
pub use view::{Control, EventStream, UserEvent, UserEventKind, View};

/// Optional localization integration: formats a catalog message with an
/// explicit LUWE locale context for use as host-supplied control text.
#[cfg(feature = "localization")]
pub fn localized_text(
    context: &luwe_sdk_locale::LocaleContext,
    bundle: &luwe_sdk_locale::CatalogBundle,
    message_id: &str,
    arguments: &[(&str, luwe_sdk_locale::Argument<'_>)],
) -> std::result::Result<String, luwe_sdk_locale::Error> {
    bundle
        .translate(context, message_id, arguments)
        .map(|translation| translation.text)
}

#[cfg(test)]
mod tests;
