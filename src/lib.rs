#![forbid(unsafe_code)]

//! Juno: a JavaScript-like application language.
//!
//! Juno compiles ahead of time to verified AVM1 bytecode for the Aster target.
//! The OS never sees source. Imports resolve through an SDK and must match the
//! target's VM host contract; the VM remains the only component that grants and
//! checks permissions at runtime.
//!
//! Language highlights:
//!
//! - JavaScript-like syntax: `function`, `let`, `const`, lowercase primitives;
//! - automatic memory management: references are opaque and the target runtime
//!   owns allocation, lifetime, and collection;
//! - structural types, including `type User = Base & { username: string }`;
//! - JSX that lowers to the UI factory configured in `juno.json`.

extern crate alloc;

pub mod ast;
pub mod avm;
pub mod build;
pub mod compilation;
pub mod config;
pub mod error;
pub mod lexer;
pub mod parser;
pub mod sdk;
pub mod types;

pub use ast::{Program, Span, Ty};
pub use build::{BuildOptions, BuildOutput, build_package, build_project, compile_source};
pub use compilation::CompiledModule;
pub use config::ProjectConfig;
pub use error::Error;
pub use sdk::Sdk;

#[cfg(test)]
mod tests;
