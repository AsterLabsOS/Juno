//! The `juno` command-line compiler.

use junolang::{BuildOptions, Error, ProjectConfig, Sdk};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("juno: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Error> {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "help".to_string());
    let rest: Vec<String> = args.collect();

    match command.as_str() {
        "build" => build_command(&rest),
        "check" => check_command(&rest),
        "sdk" => sdk_command(&rest),
        "init" => init_command(&rest),
        "targets" => targets_command(),
        "version" | "--version" | "-V" => {
            version();
            Ok(())
        }
        "help" | "--help" | "-h" => {
            help();
            Ok(())
        }
        other => Err(Error::plain(format!(
            "unknown command '{other}'. Try `juno help`."
        ))),
    }
}

fn build_command(args: &[String]) -> Result<(), Error> {
    let mut project = None;
    let mut out = None;
    let mut sdk = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--out" => {
                index += 1;
                out = Some(PathBuf::from(
                    args.get(index)
                        .ok_or_else(|| Error::plain("--out needs a path"))?,
                ));
            }
            "--sdk" => {
                index += 1;
                sdk = Some(PathBuf::from(
                    args.get(index)
                        .ok_or_else(|| Error::plain("--sdk needs a directory"))?,
                ));
            }
            other if other.starts_with('-') => {
                return Err(Error::plain(format!("unknown build option '{other}'")));
            }
            other => project = Some(PathBuf::from(other)),
        }
        index += 1;
    }
    let project = project.ok_or_else(|| Error::plain("build needs a project directory"))?;
    let sdk_root = find_sdk(sdk.as_deref(), &project)?;
    let output = junolang::build_project(&project, &BuildOptions { sdk_root, out })?;
    println!("built {}", output.package.display());
    println!(
        "  module {} bytes, package {} bytes",
        output.module_bytes, output.package_bytes
    );
    if output.permissions.is_empty() {
        println!("  permissions: none");
    } else {
        println!("  permissions: {}", output.permissions.join(", "));
    }
    Ok(())
}

fn check_command(args: &[String]) -> Result<(), Error> {
    let mut target = None;
    let mut sdk = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--sdk" => {
                index += 1;
                sdk = Some(PathBuf::from(
                    args.get(index)
                        .ok_or_else(|| Error::plain("--sdk needs a directory"))?,
                ));
            }
            other if other.starts_with('-') => {
                return Err(Error::plain(format!("unknown check option '{other}'")));
            }
            other => target = Some(PathBuf::from(other)),
        }
        index += 1;
    }
    let target = target.ok_or_else(|| Error::plain("check needs a file or project directory"))?;
    let sdk_root = find_sdk(sdk.as_deref(), &target)?;
    let sdk = junolang::sdk::load(&sdk_root)?;
    let config = config_for(&target)?;
    let source_file = if target.is_dir() {
        junolang::build::source_path(&target)?
    } else {
        target
    };
    let compiled = junolang::build::compile_project(&source_file, &sdk, &config)?;
    println!(
        "ok {} ({} bytes of AVM1, target {})",
        source_file.display(),
        compiled.module.len(),
        config.target
    );
    if !compiled.permissions.is_empty() {
        println!("  uses: {}", compiled.permissions.join(", "));
    }
    Ok(())
}

fn sdk_command(args: &[String]) -> Result<(), Error> {
    let mut root = None;
    if let Some(first) = args.first()
        && first == "--sdk"
    {
        root = Some(PathBuf::from(
            args.get(1)
                .ok_or_else(|| Error::plain("--sdk needs a directory"))?,
        ));
    }
    let root = find_sdk(root.as_deref(), &env::current_dir().unwrap_or_default())?;
    let sdk: Sdk = junolang::sdk::load(&root)?;
    for interface in sdk.modules() {
        println!(
            "{}  (target interface {})",
            interface.module, interface.interface
        );
        for function in interface.functions.values() {
            let params = function
                .params
                .iter()
                .map(|ty| ty.name())
                .collect::<Vec<_>>()
                .join(", ");
            println!(
                "  fn {}({params}) -> {}",
                function.name,
                function.ret.name()
            );
        }
    }
    Ok(())
}

fn version() {
    const VERSION: &str = match option_env!("JUNO_RELEASE_VERSION") {
        Some(version) => version,
        None => env!("CARGO_PKG_VERSION"),
    };
    println!("juno {VERSION}");
}

fn targets_command() -> Result<(), Error> {
    for target in junolang::compilation::available_targets() {
        println!(
            "{}  runtime {}  memory {:?}  permissions {:?}",
            target.name, target.runtime, target.memory_model, target.permission_model
        );
        println!("  {}", target.description);
    }
    Ok(())
}

fn init_command(args: &[String]) -> Result<(), Error> {
    let mut directory = None;
    let mut id = None;
    let mut name = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--id" => {
                index += 1;
                id = Some(
                    args.get(index)
                        .ok_or_else(|| Error::plain("--id needs a value"))?
                        .clone(),
                );
            }
            "--name" => {
                index += 1;
                name = Some(
                    args.get(index)
                        .ok_or_else(|| Error::plain("--name needs a value"))?
                        .clone(),
                );
            }
            other if other.starts_with('-') => {
                return Err(Error::plain(format!("unknown init option '{other}'")));
            }
            other => directory = Some(PathBuf::from(other)),
        }
        index += 1;
    }
    let directory = directory.ok_or_else(|| Error::plain("init needs a directory"))?;
    let folder = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::plain("directory needs a name"))?
        .to_string();
    let clean: String = folder
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let id = id.unwrap_or_else(|| format!("com.example.{clean}"));
    let name = name.unwrap_or(folder);
    let manifest = format!(
        "manifest-version = 1\n\
         id = \"{id}\"\n\
         name = \"{name}\"\n\
         version = \"0.1.0\"\n\
         publisher = \"Development\"\n\
         entry = \"app.main\"\n\
         runtime = \"avm1\"\n\
         min-os = \"0.1\"\n\
         description = \"A Juno application.\"\n\
         maximum-memory = 16777216\n\
         \n\
         [[permissions]]\n\
         kind = \"ui.window\"\n\
         reason = \"Draw the app window\"\n\
         \n\
         [[permissions]]\n\
         kind = \"log.write\"\n\
         reason = \"Write developer diagnostics\"\n"
    );
    let config = "{\n\
                  \x20 \"target\": \"aster\",\n\
                  \x20 \"ui\": {\n\
                  \x20   \"factory\": \"AsterUI.createElement\",\n\
                  \x20   \"fragment\": \"AsterUI.createFragment\"\n\
                  \x20 }\n\
                  }\n";
    let source = "import { width, height, clear, text, present } from \"os:ui\";\n\
                  import { write } from \"os:log\";\n\
                  \n\
                  export function main(): number {\n\
                  \x20 const cx = width() / 2;\n\
                  \x20 const cy = height() / 2;\n\
                  \n\
                  \x20 clear(0x0d1117);\n\
                  \x20 text(cx - 72, cy, 2, 0xf2f2f2, \"Hello, Aster\");\n\
                  \x20 present();\n\
                  \x20 write(\"hello: drew frame\");\n\
                  \x20 return 0;\n\
                  }\n";
    fs::create_dir_all(&directory)
        .map_err(|error| Error::plain(format!("cannot create {}: {error}", directory.display())))?;
    let src = directory.join("src");
    fs::create_dir_all(&src)
        .map_err(|error| Error::plain(format!("cannot create {}: {error}", src.display())))?;
    let manifest_path = directory.join("manifest.toml");
    let config_path = directory.join("juno.json");
    let source_path = src.join("main.juno");
    let readme_path = directory.join("README.md");
    for path in [&manifest_path, &config_path, &source_path, &readme_path] {
        if path.exists() {
            return Err(Error::plain(format!(
                "{} already exists; refusing to overwrite it",
                path.display()
            )));
        }
    }
    fs::write(&manifest_path, manifest).map_err(|error| {
        Error::plain(format!("cannot write {}: {error}", manifest_path.display()))
    })?;
    fs::write(&config_path, config).map_err(|error| {
        Error::plain(format!("cannot write {}: {error}", config_path.display()))
    })?;
    fs::write(&source_path, source).map_err(|error| {
        Error::plain(format!("cannot write {}: {error}", source_path.display()))
    })?;
    fs::write(
        &readme_path,
        format!(
            "# {name}\n\n\
             A Juno application for Aster.\n\n\
             ```text\n\
             juno check .\n\
             juno build .\n\
             ```\n\n\
             `juno.json` selects the `aster` target and the UI factory used by JSX.\n\
             The package is written to `build/{id}.avmpkg`.\n"
        ),
    )
    .map_err(|error| Error::plain(format!("cannot write {}: {error}", readme_path.display())))?;
    println!("created {}", directory.display());
    println!("  {id}  entry app.main");
    println!("  next: juno build {}", directory.display());
    Ok(())
}

fn config_for(target: &Path) -> Result<ProjectConfig, Error> {
    if target.is_dir() {
        ProjectConfig::load_or_default(target)
    } else {
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        ProjectConfig::load_or_default(parent)
    }
}

fn find_sdk(explicit: Option<&Path>, near: &Path) -> Result<PathBuf, Error> {
    if let Some(root) = explicit {
        return Ok(root.to_path_buf());
    }
    if let Some(root) = env::var_os("JUNO_SDK") {
        return Ok(PathBuf::from(root));
    }
    let start = if near.is_dir() {
        near
    } else {
        near.parent().unwrap_or(near)
    };
    junolang::sdk::discover(start).ok_or_else(|| {
        Error::plain(
            "cannot find the SDK; pass --sdk <dir> or set JUNO_SDK to the repository's sdk/ directory",
        )
    })
}

fn help() {
    println!(
        "juno — compile JavaScript-like Aster apps to AVM1\n\
         \n\
         Usage:\n\
           juno build <project> [--out <file>] [--sdk <dir>]\n\
           juno check <file-or-project> [--sdk <dir>]\n\
           juno sdk [--sdk <dir>]\n\
           juno targets\n\
           juno version\n\
           juno init <project> [--id <reverse.dns>] [--name <name>]\n\
         \n\
         A project contains juno.json, manifest.toml, and src/main.juno.\n\
         juno.json selects the target (aster) and the JSX UI factory.\n\
         Imports resolve through the SDK and must map to a VM host import.\n\
         The VM, not the compiler, enforces every permission at runtime.\n\
         \n\
         Language: function, let, const, structural object types, `&`\n\
         intersections, arrays, and JSX. Memory is managed by the target\n\
         runtime; Juno has no pointer, allocate, or free syntax."
    );
}
