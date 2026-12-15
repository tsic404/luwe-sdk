use std::path::Path;

use crate::data::{fixed_root, installed_versions, CLDR_KIND, TZDB_KIND};

pub const MF2_SYNTAX_VERSION: &str = "MF2 2.0";

/// Library and installed data metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionInfo {
    pub crate_version: String,
    pub api_version: String,
    pub mf2_syntax_version: String,
    pub cldr_versions: Vec<String>,
    pub tzdb_versions: Vec<String>,
}

pub struct Library;

impl Library {
    /// Reports the crate/API version, the fixed MF2 syntax version and the
    /// CLDR/tzdb versions that are installed and pass manifest verification.
    pub fn version() -> VersionInfo {
        version_with_root(&fixed_root())
    }
}

pub(crate) fn version_with_root(root: &Path) -> VersionInfo {
    VersionInfo {
        crate_version: env!("CARGO_PKG_VERSION").to_string(),
        api_version: env!("CARGO_PKG_VERSION").to_string(),
        mf2_syntax_version: MF2_SYNTAX_VERSION.to_string(),
        cldr_versions: installed_versions(root, CLDR_KIND),
        tzdb_versions: installed_versions(root, TZDB_KIND),
    }
}
