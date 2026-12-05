//! The standard SDK: Juno declarations mapped onto target host interfaces.

use crate::ast::Ty;
use crate::error::Error;
use crate::parser::parse_externs;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Sdk {
    modules: BTreeMap<String, Interface>,
    root: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Interface {
    pub module: String,
    pub interface: String,
    pub functions: BTreeMap<String, SdkFunction>,
}

#[derive(Clone, Debug)]
pub struct SdkFunction {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
}

impl Sdk {
    pub fn interface(&self, module: &str) -> Option<&Interface> {
        self.modules.get(module)
    }

    pub fn modules(&self) -> impl Iterator<Item = &Interface> {
        self.modules.values()
    }

    /// Source-only framework libraries live beside the declarations, under
    /// `<sdk>/lib`. `import ... from "aster:ui"` resolves to `lib/ui.juno`.
    pub fn library_root(&self) -> PathBuf {
        self.root.join("lib")
    }
}

/// Load every `<sdk>/os/*.juno` declaration file.
///
/// The file stem is the module suffix: `sdk/os/fs.juno` declares `os:fs` and
/// maps to the target interface `aster.fs`.
pub fn load(root: &Path) -> Result<Sdk, Error> {
    let os = root.join("os");
    let entries = fs::read_dir(&os).map_err(|error| {
        Error::plain(format!(
            "cannot read SDK directory {}: {error}",
            os.display()
        ))
    })?;
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| Error::plain(format!("cannot read SDK entry: {error}")))?
            .path();
        if path
            .extension()
            .is_some_and(|extension| extension == "juno")
        {
            files.push(path);
        }
    }
    files.sort();

    let mut modules = BTreeMap::new();
    for path in files {
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| Error::plain(format!("invalid SDK file name {}", path.display())))?;
        let source = fs::read_to_string(&path)
            .map_err(|error| Error::plain(format!("cannot read {}: {error}", path.display())))?;
        let functions = parse_externs(&source).map_err(|error| {
            Error::at(
                error.line,
                error.column,
                format!("{}: {}", path.display(), error.message),
            )
        })?;
        let module = format!("os:{stem}");
        let interface = format!("aster.{stem}");
        let mut by_name = BTreeMap::new();
        for function in functions {
            let name = function.name.clone();
            if by_name
                .insert(
                    name.clone(),
                    SdkFunction {
                        name,
                        params: function
                            .params
                            .iter()
                            .map(|param| param.ty.clone())
                            .collect(),
                        ret: function.ret,
                    },
                )
                .is_some()
            {
                return Err(Error::new(
                    function.span,
                    format!("duplicate SDK function '{}'", function.name),
                ));
            }
        }
        modules.insert(
            module.clone(),
            Interface {
                module,
                interface,
                functions: by_name,
            },
        );
    }

    if modules.is_empty() {
        return Err(Error::plain(format!(
            "no SDK declarations found under {}",
            os.display()
        )));
    }

    Ok(Sdk {
        modules,
        root: root.to_path_buf(),
    })
}

/// Locate a workspace SDK by walking up from `start`.
pub fn discover(start: &Path) -> Option<PathBuf> {
    let mut current = start;
    loop {
        let candidate = current.join("sdk");
        if candidate.join("os").is_dir() {
            return Some(candidate);
        }
        current = current.parent()?;
    }
}
