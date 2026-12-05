//! Compilation target metadata.

/// How the target runtime manages object lifetime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryModel {
    /// The runtime owns a tracing collector. Juno emits opaque references and
    /// has no allocate, free, or pointer syntax.
    TracingGc,
}

/// How capability checks interact with the caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionModel {
    /// The VM checks the permission on the calling process thread. A missing
    /// grant blocks that thread until the trusted consent sheet resolves. No
    /// other language or service needs a special compatibility path.
    BlockingThread,
}

#[derive(Clone, Copy, Debug)]
pub struct TargetInfo {
    pub name: &'static str,
    pub runtime: &'static str,
    pub memory_model: MemoryModel,
    pub permission_model: PermissionModel,
    pub description: &'static str,
}

pub const TARGETS: &[TargetInfo] = &[TargetInfo {
    name: "aster",
    runtime: "avm1",
    memory_model: MemoryModel::TracingGc,
    permission_model: PermissionModel::BlockingThread,
    description: "Aster AVM1 bytecode; permissions are checked by the VM per host call",
}];

pub fn find(name: &str) -> Option<TargetInfo> {
    TARGETS.iter().copied().find(|target| target.name == name)
}
