//! Target selection and the compiler pipeline.

pub mod target;
pub mod targets;

pub use targets::aster::CompiledModule;

use crate::ast::Program;
use crate::config::ProjectConfig;
use crate::error::Error;
use crate::sdk::Sdk;

/// Compile a parsed program with the project's configured target.
pub fn compile(
    program: &Program,
    sdk: &Sdk,
    config: &ProjectConfig,
) -> Result<CompiledModule, Error> {
    match config.target.as_str() {
        "aster" => targets::aster::compile(program, sdk),
        other => Err(Error::plain(format!(
            "unknown compilation target '{other}'; this Juno build supports: {}",
            target::TARGETS
                .iter()
                .map(|target| target.name)
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

pub fn available_targets() -> &'static [target::TargetInfo] {
    target::TARGETS
}
