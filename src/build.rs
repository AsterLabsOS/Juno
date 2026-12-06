//! Project layout, manifest validation, and package writing.

use crate::ast::{Block, CallArg, Expr, Function, Import, Param, Pattern, Program, Span, Stmt, Ty};
use crate::avm::manifest::{Manifest, parse as parse_manifest};
use crate::avm::package;
use crate::compilation::{self, CompiledModule};
use crate::config::ProjectConfig;
use crate::error::Error;
use crate::sdk::{self, Sdk};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub struct BuildOptions {
    pub sdk_root: PathBuf,
    pub out: Option<PathBuf>,
}

pub struct BuildOutput {
    pub package: PathBuf,
    pub module_bytes: usize,
    pub package_bytes: usize,
    pub permissions: Vec<String>,
}

pub fn compile_source(source: &str, sdk: &Sdk) -> Result<CompiledModule, Error> {
    compile_source_with_config(source, sdk, &ProjectConfig::default())
}

pub fn compile_source_with_config(
    source: &str,
    sdk: &Sdk,
    config: &ProjectConfig,
) -> Result<CompiledModule, Error> {
    let program = crate::parser::parse_with_jsx(source, &config.jsx())?;
    compilation::compile(&program, sdk, config)
}

/// Compile one source file and every relative user module it imports.
pub fn compile_project(
    entry: &Path,
    sdk: &Sdk,
    config: &ProjectConfig,
) -> Result<CompiledModule, Error> {
    let program = load_program(entry, sdk, config)?;
    compilation::compile(&program, sdk, config)
}

fn load_program(entry: &Path, sdk: &Sdk, config: &ProjectConfig) -> Result<Program, Error> {
    let mut merged = Program {
        imports: Vec::new(),
        types: Vec::new(),
        functions: Vec::new(),
        classes: Vec::new(),
        enums: Vec::new(),
        namespaces: Vec::new(),
    };
    let mut visited = BTreeSet::new();
    let mut parsed = BTreeMap::new();
    visit_module(
        entry,
        sdk,
        config,
        &mut visited,
        &mut parsed,
        &mut merged,
        true,
    )?;
    Ok(merged)
}

fn visit_module(
    path: &Path,
    sdk: &Sdk,
    config: &ProjectConfig,
    visited: &mut BTreeSet<PathBuf>,
    parsed: &mut BTreeMap<PathBuf, Program>,
    merged: &mut Program,
    is_root: bool,
) -> Result<(), Error> {
    let canonical = path
        .canonicalize()
        .map_err(|error| Error::plain(format!("cannot read module {}: {error}", path.display())))?;
    if !visited.insert(canonical.clone()) {
        return Ok(());
    }
    let source = fs::read_to_string(&canonical)
        .map_err(|error| Error::plain(format!("cannot read {}: {error}", canonical.display())))?;
    let mut program = crate::parser::parse_with_jsx(&source, &config.jsx()).map_err(|error| {
        Error::at(
            error.line,
            error.column,
            format!("{}: {}", canonical.display(), error.message),
        )
    })?;

    let mut remove = Vec::new();
    let mut user_namespaces = Vec::new();
    for (index, import) in program.imports.iter().enumerate() {
        let child_path = if is_relative_module(&import.module) {
            Some(resolve_module(&canonical, &import.module))
        } else {
            resolve_library_module(sdk, &import.module)
        };
        let Some(child_path) = child_path else {
            continue;
        };
        if child_path.extension().and_then(|ext| ext.to_str()) == Some("css") {
            let css = fs::read_to_string(&child_path).map_err(|error| {
                Error::plain(format!("cannot read stylesheet {}: {error}", child_path.display()))
            })?;
            if import.names.is_empty() {
                return Err(Error::new(
                    import.span,
                    "stylesheet imports need a named `css` or `styles` import",
                ));
            }
            for name in &import.names {
                if name.imported != "css" && name.imported != "styles" {
                    return Err(Error::new(
                        name.span,
                        format!(
                            "stylesheet '{}' only exports `css` or `styles`",
                            import.module
                        ),
                    ));
                }
                program.functions.push(styles_function(&name.local, &css, name.span));
            }
            remove.push(index);
            continue;
        }
        if let Some(namespace) = &import.namespace {
            user_namespaces.push((namespace.clone(), import.span));
        }
        visit_module(&child_path, sdk, config, visited, parsed, merged, false)?;
        let child = parsed.get(&child_path.canonicalize().map_err(|error| {
            Error::plain(format!("cannot resolve {}: {error}", child_path.display()))
        })?);
        let child = child.ok_or_else(|| {
            Error::new(
                import.span,
                format!(
                    "cyclic user module import involving {}",
                    child_path.display()
                ),
            )
        })?;
        for name in &import.names {
            let function = child
                .functions
                .iter()
                .find(|function| function.name == name.imported);
            let class = child
                .classes
                .iter()
                .any(|class| class.name == name.imported);
            let enumeration = child
                .enums
                .iter()
                .any(|enumeration| enumeration.name == name.imported);
            let alias = child.types.iter().any(|alias| alias.name == name.imported);
            if function.is_none() && !class && !enumeration && !alias {
                return Err(Error::new(
                    name.span,
                    format!(
                        "module '{}' does not declare '{}'",
                        import.module, name.imported
                    ),
                ));
            }
            if name.local != name.imported {
                if let Some(function) = function {
                    if function.params.iter().any(|param| param.rest) {
                        program
                            .functions
                            .push(clone_function_as(&name.local, function, name.span));
                    } else {
                        program
                            .functions
                            .push(alias_wrapper(&name.local, function, name.span));
                    }
                } else {
                    return Err(Error::new(
                        name.span,
                        "only functions can be re-exported under a different name",
                    ));
                }
            }
        }
        remove.push(index);
    }
    for index in remove.into_iter().rev() {
        program.imports.remove(index);
    }
    for (namespace, span) in user_namespaces {
        program.imports.push(Import {
            module: "@user".to_string(),
            names: Vec::new(),
            namespace: Some(namespace),
            span,
        });
    }

    parsed.insert(canonical, program.clone());
    merged.imports.extend(program.imports);
    merged.types.extend(program.types);
    if is_root {
        merged.functions.extend(program.functions);
    } else {
        // Imported modules contribute callable functions, not module exports.
        // Only the entry module's own exports are the package entry points.
        merged
            .functions
            .extend(program.functions.into_iter().map(|mut function| {
                function.exported = false;
                function
            }));
    }
    merged.classes.extend(program.classes);
    merged.enums.extend(program.enums);
    merged.namespaces.extend(program.namespaces);
    Ok(())
}

/// Turn a stylesheet import into a zero-argument function returning its text.
/// This keeps CSS in ordinary sidecar files while the AVM only ever receives
/// strings through the normal function-call path.
fn styles_function(local: &str, css: &str, span: Span) -> Function {
    Function {
        name: local.to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        ret: Ty::String,
        body: Some(Block {
            statements: vec![Stmt::Return {
                value: Some(Expr::Str(css.to_string(), span)),
                span,
            }],
            span,
        }),
        exported: false,
        external: false,
        is_async: false,
        decorators: Vec::new(),
        span,
    }
}

fn is_relative_module(module: &str) -> bool {
    module.starts_with("./")
        || module.starts_with("../")
        || (module.ends_with(".juno") && !module.contains(':'))
}

fn resolve_module(importer: &Path, module: &str) -> PathBuf {
    let base = importer.parent().unwrap_or_else(|| Path::new("."));
    let mut path = base.join(module);
    if path.extension().is_none() {
        path.set_extension("juno");
    }
    path
}

/// Resolve a framework source module such as `aster:ui` to `<sdk>/lib/ui.juno`.
fn resolve_library_module(sdk: &Sdk, module: &str) -> Option<PathBuf> {
    let name = module.strip_prefix("aster:")?;
    if name.is_empty()
        || name.starts_with('/')
        || name.split('/').any(|part| part == ".." || part.is_empty())
    {
        return None;
    }
    let mut path = sdk.library_root().join(name);
    if path.extension().is_none() {
        path.set_extension("juno");
    }
    Some(path)
}

fn clone_function_as(local: &str, imported: &Function, span: Span) -> Function {
    Function {
        name: local.to_string(),
        type_params: imported.type_params.clone(),
        params: imported.params.clone(),
        ret: imported.ret.clone(),
        body: imported.body.clone(),
        exported: false,
        external: false,
        is_async: imported.is_async,
        decorators: imported.decorators.clone(),
        span,
    }
}

fn alias_wrapper(local: &str, imported: &Function, span: Span) -> Function {
    let mut wrapper_params = Vec::new();
    let mut args = Vec::new();
    for (index, param) in imported.params.iter().enumerate() {
        let (name, default) = match &param.pattern {
            Pattern::Name(name, _) => (name.clone(), param.default.clone()),
            _ => (format!("__arg{index}"), None),
        };
        wrapper_params.push(Param {
            pattern: Pattern::Name(name.clone(), param.span),
            ty: param.ty.clone(),
            default,
            rest: false,
            span: param.span,
        });
        args.push(CallArg::Value(Expr::Var(name, param.span)));
    }
    let call = Expr::Call {
        callee: Box::new(Expr::Var(imported.name.clone(), span)),
        args,
        type_args: Vec::new(),
        optional: false,
        span,
    };
    let value = if imported.is_async {
        Expr::Await {
            value: Box::new(call),
            span,
        }
    } else {
        call
    };
    Function {
        name: local.to_string(),
        type_params: imported.type_params.clone(),
        params: wrapper_params,
        ret: imported.ret.clone(),
        body: Some(Block {
            statements: vec![Stmt::Return {
                value: Some(value),
                span,
            }],
            span,
        }),
        exported: false,
        external: false,
        is_async: imported.is_async,
        decorators: imported.decorators.clone(),
        span,
    }
}

pub fn source_path(project: &Path) -> Result<PathBuf, Error> {
    let candidates = [
        project.join("src").join("main.juno"),
        project.join("src").join("app.juno"),
        project.join("src").join("index.juno"),
        project.join("app.juno"),
        project.join("main.juno"),
    ];
    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(Error::plain(format!(
        "no source found in {}; expected src/main.juno, src/app.juno, or app.juno",
        project.display()
    )))
}

pub fn build_project(project: &Path, options: &BuildOptions) -> Result<BuildOutput, Error> {
    let manifest_path = project.join("manifest.toml");
    let manifest_text = fs::read_to_string(&manifest_path).map_err(|error| {
        Error::plain(format!("cannot read {}: {error}", manifest_path.display()))
    })?;
    let manifest = parse_manifest(&manifest_text).map_err(|error| {
        Error::at(
            error.line,
            0,
            format!("{}: {}", manifest_path.display(), error.message),
        )
    })?;

    let config = ProjectConfig::load(project)?;
    let target = compilation::target::find(&config.target).ok_or_else(|| {
        Error::plain(format!(
            "unknown target '{}'; available targets: {}",
            config.target,
            compilation::target::TARGETS
                .iter()
                .map(|target| target.name)
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })?;
    if manifest.runtime != target.runtime {
        return Err(Error::plain(format!(
            "target '{}' produces {}, but the manifest declares runtime '{}'",
            config.target, target.runtime, manifest.runtime
        )));
    }

    let sdk = sdk::load(&options.sdk_root)?;
    let source_file = source_path(project)?;
    let compiled = compile_project(&source_file, &sdk, &config)?;
    let (module_name, module_path) = validate_package(&manifest, &compiled)?;

    // Assets are ordinary package files under `assets/`. They are not
    // unpacked or loaded with the module; the host returns one on demand.
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("manifest.toml".to_string(), manifest_text.into_bytes()),
        (module_path, compiled.module.clone()),
    ];
    files.extend(collect_assets(project)?);
    let entries: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    let package = package::build(&entries, true);

    let package_path = options.out.clone().unwrap_or_else(|| {
        project
            .join("build")
            .join(format!("{}.avmpkg", manifest.id))
    });
    if let Some(parent) = package_path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            Error::plain(format!("cannot create {}: {error}", parent.display()))
        })?;
    }
    fs::write(&package_path, &package).map_err(|error| {
        Error::plain(format!("cannot write {}: {error}", package_path.display()))
    })?;

    let _ = module_name;
    Ok(BuildOutput {
        package: package_path,
        module_bytes: compiled.module.len(),
        package_bytes: package.len(),
        permissions: compiled.permissions,
    })
}

/// Read `<project>/assets` into package entries named `assets/<relative>`.
///
/// The directory is optional. Assets are capped so a stray large file cannot
/// turn a small app package into an accidental disk image.
fn collect_assets(project: &Path) -> Result<Vec<(String, Vec<u8>)>, Error> {
    const MAX_ASSET_BYTES: usize = 32 * 1024 * 1024;
    let root = project.join("assets");
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut assets = Vec::new();
    let mut total = 0usize;
    walk_assets(&root, Path::new(""), &mut assets, &mut total)?;
    if total > MAX_ASSET_BYTES {
        return Err(Error::plain(format!(
            "assets exceed {MAX_ASSET_BYTES} bytes"
        )));
    }
    Ok(assets)
}

fn walk_assets(
    root: &Path,
    relative: &Path,
    assets: &mut Vec<(String, Vec<u8>)>,
    total: &mut usize,
) -> Result<(), Error> {
    let directory = root.join(relative);
    let mut entries: Vec<_> = fs::read_dir(&directory)
        .map_err(|error| Error::plain(format!("cannot read {}: {error}", directory.display())))?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|name| name.to_str());
        let Some(name) = name else {
            continue;
        };
        let next = relative.join(name);
        if path.is_dir() {
            walk_assets(root, &next, assets, total)?;
        } else if path.is_file() {
            let data = fs::read(&path).map_err(|error| {
                Error::plain(format!("cannot read {}: {error}", path.display()))
            })?;
            *total = (*total).saturating_add(data.len());
            let key = next.to_string_lossy().replace('\\', "/");
            assets.push((format!("assets/{key}"), data));
        }
    }
    Ok(())
}

/// Build a package from in-memory inputs. Used by build scripts and tests.
pub fn build_package(source: &str, manifest_text: &str, sdk_root: &Path) -> Result<Vec<u8>, Error> {
    let sdk = sdk::load(sdk_root)?;
    let config = ProjectConfig::default();
    let compiled = compile_source_with_config(source, &sdk, &config)?;
    let manifest =
        parse_manifest(manifest_text).map_err(|error| Error::at(error.line, 0, error.message))?;
    let (_, module_path) = validate_package(&manifest, &compiled)?;
    Ok(package::build(
        &[
            ("manifest.toml", manifest_text.as_bytes()),
            (module_path.as_str(), compiled.module.as_slice()),
        ],
        true,
    ))
}

fn validate_package(
    manifest: &Manifest,
    compiled: &CompiledModule,
) -> Result<(String, String), Error> {
    if !compiled.exports.iter().any(|export| export == "main") {
        return Err(Error::plain(
            "compiled module does not export `main`; add `export function main() { ... }`",
        ));
    }
    let (module_name, export_name) = manifest
        .entry
        .split_once('.')
        .ok_or_else(|| Error::plain("manifest entry must be module.export"))?;
    if !compiled.exports.iter().any(|export| export == export_name) {
        return Err(Error::plain(format!(
            "manifest entry '{}' names an export the module does not provide",
            manifest.entry
        )));
    }
    if module_name.is_empty()
        || !module_name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Err(Error::plain("manifest entry module name is invalid"));
    }

    for permission in &compiled.permissions {
        if !manifest
            .permissions
            .iter()
            .any(|declared| &declared.kind == permission)
        {
            return Err(Error::plain(format!(
                "the app calls a {permission} capability but the manifest does not declare it; add a [[permissions]] entry with kind = \"{permission}\""
            )));
        }
    }

    let module_path = format!("modules/{module_name}.avmb");
    Ok((module_name.to_string(), module_path))
}
