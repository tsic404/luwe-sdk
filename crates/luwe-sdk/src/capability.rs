use std::collections::BTreeMap;

use crate::error::{error_for, UiError, UiErrorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    WindowContainersLayout,
    Accessibility,
    Ime,
    Clipboard,
    DragDrop,
    CustomCanvas,
    SystemIntegration,
    ThemesResources,
    ProtectedInput,
}

impl Capability {
    pub const ALL: [Capability; 9] = [
        Capability::WindowContainersLayout,
        Capability::Accessibility,
        Capability::Ime,
        Capability::Clipboard,
        Capability::DragDrop,
        Capability::CustomCanvas,
        Capability::SystemIntegration,
        Capability::ThemesResources,
        Capability::ProtectedInput,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Capability::WindowContainersLayout => "Window/containers/layout",
            Capability::Accessibility => "Accessibility",
            Capability::Ime => "IME",
            Capability::Clipboard => "Clipboard",
            Capability::DragDrop => "Drag/drop",
            Capability::CustomCanvas => "Custom canvas",
            Capability::SystemIntegration => "System integration",
            Capability::ThemesResources => "Themes/resources",
            Capability::ProtectedInput => "Protected input",
        }
    }
}

/// Neutral fallback an application declares for an optional capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityFallback {
    DisableAction,
    HideAffordance,
    UseSolidSurface,
    ReportUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityRequirement {
    Required,
    Optional { fallback: CapabilityFallback },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityRequest {
    pub capability: Capability,
    pub requirement: CapabilityRequirement,
}

impl CapabilityRequest {
    pub fn required(capability: Capability) -> Self {
        Self {
            capability,
            requirement: CapabilityRequirement::Required,
        }
    }

    pub fn optional(capability: Capability, fallback: CapabilityFallback) -> Self {
        Self {
            capability,
            requirement: CapabilityRequirement::Optional { fallback },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CapabilityParameters {
    pub clipboard_formats: Vec<String>,
    pub drag_actions: Vec<String>,
    pub canvas_modes: Vec<String>,
    pub ime_composition: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitySupport {
    pub supported: bool,
    pub version: u32,
    pub parameters: CapabilityParameters,
}

impl CapabilitySupport {
    pub fn supported(version: u32) -> Self {
        Self {
            supported: true,
            version,
            parameters: CapabilityParameters::default(),
        }
    }

    pub fn unsupported() -> Self {
        Self {
            supported: false,
            version: 0,
            parameters: CapabilityParameters::default(),
        }
    }

    pub fn with_parameters(mut self, parameters: CapabilityParameters) -> Self {
        self.parameters = parameters;
        self
    }
}

/// Immutable typed and versioned capability report of one backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendCapabilities {
    api_version: u32,
    entries: BTreeMap<Capability, CapabilitySupport>,
}

impl BackendCapabilities {
    pub fn new(api_version: u32) -> Self {
        Self {
            api_version,
            entries: BTreeMap::new(),
        }
    }

    pub fn with(mut self, capability: Capability, support: CapabilitySupport) -> Self {
        self.entries.insert(capability, support);
        self
    }

    pub fn api_version(&self) -> u32 {
        self.api_version
    }

    pub fn support(&self, capability: Capability) -> CapabilitySupport {
        self.entries
            .get(&capability)
            .cloned()
            .unwrap_or_else(CapabilitySupport::unsupported)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityOutcome {
    Available {
        version: u32,
        parameters: CapabilityParameters,
    },
    Unavailable {
        reason: String,
        fallback: Option<CapabilityFallback>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedCapability {
    pub capability: Capability,
    pub requirement: CapabilityRequirement,
    pub outcome: CapabilityOutcome,
}

/// Deterministic negotiation result for one runtime instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityProfile {
    api_version: u32,
    capabilities: Vec<ResolvedCapability>,
}

impl CapabilityProfile {
    pub fn api_version(&self) -> u32 {
        self.api_version
    }

    pub fn capabilities(&self) -> &[ResolvedCapability] {
        &self.capabilities
    }

    pub fn get(&self, capability: Capability) -> Option<&ResolvedCapability> {
        self.capabilities
            .iter()
            .find(|entry| entry.capability == capability)
    }

    pub fn is_available(&self, capability: Capability) -> bool {
        matches!(
            self.get(capability).map(|entry| &entry.outcome),
            Some(CapabilityOutcome::Available { .. })
        )
    }
}

pub(crate) fn negotiate(
    backend: &BackendCapabilities,
    requests: &[CapabilityRequest],
) -> Result<CapabilityProfile, UiError> {
    let mut explicit: BTreeMap<Capability, CapabilityRequirement> = BTreeMap::new();
    for request in requests {
        explicit
            .entry(request.capability)
            .and_modify(|existing| {
                if request.requirement == CapabilityRequirement::Required {
                    *existing = CapabilityRequirement::Required;
                }
            })
            .or_insert(request.requirement);
    }
    let mut capabilities = Vec::with_capacity(Capability::ALL.len());
    for capability in Capability::ALL {
        let requirement = explicit
            .remove(&capability)
            .unwrap_or(CapabilityRequirement::Optional {
                fallback: CapabilityFallback::ReportUnavailable,
            });
        let support = backend.support(capability);
        let outcome = if support.supported {
            CapabilityOutcome::Available {
                version: support.version,
                parameters: support.parameters,
            }
        } else {
            match requirement {
                CapabilityRequirement::Required => {
                    return Err(error_for(
                        "negotiate_capabilities",
                        capability.label(),
                        UiErrorKind::CapabilityUnavailable,
                    ));
                }
                CapabilityRequirement::Optional { fallback } => CapabilityOutcome::Unavailable {
                    reason: format!("{} is unavailable on this backend", capability.label()),
                    fallback: Some(fallback),
                },
            }
        };
        capabilities.push(ResolvedCapability {
            capability,
            requirement,
            outcome,
        });
    }
    Ok(CapabilityProfile {
        api_version: backend.api_version(),
        capabilities,
    })
}
