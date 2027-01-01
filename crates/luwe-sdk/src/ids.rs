use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::{error_for, UiError, UiErrorKind};

/// Monotonic model revision owned by the host application.
pub type Revision = i64;

/// Revision of the effective presentation result of one surface or window.
pub type PresentationRevision = u64;

static NEXT_RUNTIME_ID: AtomicU64 = AtomicU64::new(1);

/// Identifier of one runtime instance. Identifiers from another runtime are
/// rejected with `WrongRuntime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuntimeId(u64);

impl RuntimeId {
    pub(crate) fn allocate() -> Self {
        Self(NEXT_RUNTIME_ID.fetch_add(1, Ordering::Relaxed))
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SurfaceId {
    pub runtime_id: RuntimeId,
    pub value: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId {
    pub runtime_id: RuntimeId,
    pub value: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewId {
    pub runtime_id: RuntimeId,
    pub value: u64,
}

/// Stable identifier of a node inside a view model.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(String);

impl NodeId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Opaque handle to a bound control inside a view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlHandle {
    pub node_id: NodeId,
    pub view_id: ViewId,
    pub generation: u64,
}

/// Identifier of a resource registered with a runtime.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceId(String);

impl ResourceId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn validate(&self) -> Result<(), UiError> {
        let value = self.as_str();
        if value.is_empty() || value.len() > 128 || value.contains('\0') {
            return Err(error_for(
                "register_resource",
                value,
                UiErrorKind::ResourceInvalid,
            ));
        }
        Ok(())
    }
}

impl fmt::Display for ResourceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Opaque handle to a registered resource. The generation changes whenever a
/// resource is replaced, so stale handles are rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceHandle {
    pub resource_id: ResourceId,
    pub generation: u64,
}

/// Opaque runtime-scoped window handle.
#[derive(Clone)]
pub struct WindowHandle {
    pub(crate) shared: std::sync::Arc<crate::runtime::RuntimeShared>,
    pub(crate) id: WindowId,
    pub(crate) generation: u64,
}

impl fmt::Debug for WindowHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WindowHandle")
            .field("id", &self.id)
            .finish()
    }
}

/// Opaque runtime-scoped surface handle.
#[derive(Clone)]
pub struct SurfaceHandle {
    pub(crate) shared: std::sync::Arc<crate::runtime::RuntimeShared>,
    pub(crate) id: SurfaceId,
    pub(crate) generation: u64,
}

impl fmt::Debug for SurfaceHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SurfaceHandle")
            .field("id", &self.id)
            .finish()
    }
}
