//! The Aster target: AVM1 bytecode and the VM's capability contract.
//!
//! The target does not implement permissions. It records which capabilities a
//! module uses and leaves enforcement to the Aster VM. The VM checks each host
//! import on the calling process thread; a missing grant blocks that thread
//! while the trusted consent sheet is shown.

pub mod codegen;

/// The VM host catalogue used to validate SDK imports and JSX linker symbols.
pub mod abi {
    pub use crate::avm::abi::*;
}

pub use codegen::{CompiledModule, compile};
