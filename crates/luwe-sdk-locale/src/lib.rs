//! LUWE application SDK localization library.
//!
//! The crate is headless: it never links GTK, a session bus or a graphical
//! stack. All CLDR/tzdb data is read from the fixed root
//! `/usr/share/luwe-sdk/data` and every version directory is verified against
//! its manifest before use.

mod bcp47;
mod catalog;
mod context;
mod data;
mod decimal;
mod elements;
mod error;
mod format;
mod mf2;
mod regions;
mod sha256;
mod version;

pub use catalog::{Argument, CatalogBundle, CatalogLoadResult, Diagnostic, Translation};
pub use context::{DataVersions, FormattedDateTime, FormattedNumber, LocaleContext, NumberValue};
pub use decimal::Decimal;
pub use elements::{DateStyle, HourCycle, Instant, NumberStyle, PluralCategory, TimeStyle};
pub use error::{Error, ErrorCode, Result};
pub use version::{Library, VersionInfo, MF2_SYNTAX_VERSION};

#[cfg(test)]
mod tests;
