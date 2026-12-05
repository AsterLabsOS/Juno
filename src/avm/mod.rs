//! AVM1 format support used by the Aster target.
//!
//! Juno is self-contained: this module vendors the parts of the Aster VM contract
//! that a compiler needs to emit a loadable module and package. The Aster target
//! owns the import catalogue; the VM remains the runtime authority.

pub mod abi;
pub mod asm;
pub mod format;
pub mod isa;
pub mod manifest;
pub mod package;
