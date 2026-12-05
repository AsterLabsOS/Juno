//! A deterministic TOML subset for Aster app manifests.
//!
//! The manifest is a declaration, never a grant. It is parsed before any
//! bytecode runs and is the complete list of permissions the app may request.

use crate::avm::abi::PERMISSION_CATALOG;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Debug, Default)]
pub struct PermissionRequest {
    pub kind: String,
    pub reason: String,
    pub scope: Option<String>,
    pub destinations: Vec<String>,
    pub methods: Vec<String>,
    pub max_request_bytes: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub publisher_key: Option<String>,
    pub entry: String,
    pub runtime: String,
    pub min_os: String,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub license: Option<String>,
    pub icon: Option<String>,
    pub background: bool,
    pub minimum_memory: Option<u64>,
    pub maximum_memory: Option<u64>,
    pub permissions: Vec<PermissionRequest>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestError {
    pub line: usize,
    pub message: &'static str,
}

impl ManifestError {
    fn new(line: usize, message: &'static str) -> Self {
        Self { line, message }
    }
}

impl core::fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "manifest line {}: {}", self.line, self.message)
    }
}

pub fn parse(text: &str) -> Result<Manifest, ManifestError> {
    let mut manifest = Manifest {
        manifest_version: 0,
        id: String::new(),
        name: String::new(),
        version: String::new(),
        publisher: String::new(),
        publisher_key: None,
        entry: String::new(),
        runtime: String::new(),
        min_os: String::new(),
        description: None,
        homepage: None,
        license: None,
        icon: None,
        background: false,
        minimum_memory: None,
        maximum_memory: None,
        permissions: Vec::new(),
    };

    let mut lines = text.lines().enumerate();
    let mut in_permissions = false;
    while let Some((index, current)) = lines.next() {
        let line_number = index + 1;
        let raw = strip_comment(current);
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }

        if line.starts_with("[[") {
            if !line.ends_with("]]") {
                return Err(ManifestError::new(line_number, "bad table header"));
            }
            let name = line[2..line.len() - 2].trim();
            if name != "permissions" {
                return Err(ManifestError::new(line_number, "unknown table"));
            }
            in_permissions = true;
            manifest.permissions.push(PermissionRequest::default());
            continue;
        }
        if line.starts_with('[') {
            return Err(ManifestError::new(line_number, "unsupported table"));
        }

        let (key, value_start) = match split_key_value(line) {
            Some(pair) => pair,
            None => return Err(ManifestError::new(line_number, "expected key = value")),
        };

        let mut value = value_start.trim().to_string();
        if value.starts_with('[') && !balanced(&value) {
            for (_, continuation) in lines.by_ref() {
                value.push(' ');
                value.push_str(strip_comment(continuation).trim());
                if balanced(&value) {
                    break;
                }
            }
            if !balanced(&value) {
                return Err(ManifestError::new(line_number, "unterminated array"));
            }
        }

        if in_permissions {
            let request = manifest
                .permissions
                .last_mut()
                .ok_or(ManifestError::new(line_number, "permission table missing"))?;
            match key {
                "kind" => request.kind = parse_string(&value, line_number)?,
                "reason" => request.reason = parse_string(&value, line_number)?,
                "scope" => request.scope = Some(parse_string(&value, line_number)?),
                "destinations" => request.destinations = parse_string_array(&value, line_number)?,
                "methods" => request.methods = parse_string_array(&value, line_number)?,
                "max_request_bytes" => {
                    request.max_request_bytes = Some(parse_u64(&value, line_number)?)
                }
                _ => return Err(ManifestError::new(line_number, "unknown permission key")),
            }
        } else {
            match key {
                "manifest-version" => {
                    manifest.manifest_version = parse_u64(&value, line_number)? as u32
                }
                "id" => manifest.id = parse_string(&value, line_number)?,
                "name" => manifest.name = parse_string(&value, line_number)?,
                "version" => manifest.version = parse_string(&value, line_number)?,
                "publisher" => manifest.publisher = parse_string(&value, line_number)?,
                "publisher-key" => {
                    manifest.publisher_key = Some(parse_string(&value, line_number)?)
                }
                "entry" => manifest.entry = parse_string(&value, line_number)?,
                "runtime" => manifest.runtime = parse_string(&value, line_number)?,
                "min-os" => manifest.min_os = parse_string(&value, line_number)?,
                "description" => manifest.description = Some(parse_string(&value, line_number)?),
                "homepage" => manifest.homepage = Some(parse_string(&value, line_number)?),
                "license" => manifest.license = Some(parse_string(&value, line_number)?),
                "icon" => manifest.icon = Some(parse_string(&value, line_number)?),
                "background" => manifest.background = parse_bool(&value, line_number)?,
                "minimum-memory" => manifest.minimum_memory = Some(parse_u64(&value, line_number)?),
                "maximum-memory" => manifest.maximum_memory = Some(parse_u64(&value, line_number)?),
                _ => return Err(ManifestError::new(line_number, "unknown top-level key")),
            }
        }
    }

    validate(&manifest)?;
    Ok(manifest)
}

fn validate(manifest: &Manifest) -> Result<(), ManifestError> {
    if manifest.manifest_version != 1 {
        return Err(ManifestError::new(0, "unsupported manifest version"));
    }
    if manifest.id.is_empty()
        || manifest.name.is_empty()
        || manifest.version.is_empty()
        || manifest.publisher.is_empty()
        || manifest.entry.is_empty()
        || manifest.runtime.is_empty()
        || manifest.min_os.is_empty()
    {
        return Err(ManifestError::new(0, "missing required field"));
    }
    if !manifest.id.contains('.') {
        return Err(ManifestError::new(0, "id must be reverse-DNS"));
    }
    if !manifest.entry.contains('.') {
        return Err(ManifestError::new(0, "entry must be module.export"));
    }
    for permission in &manifest.permissions {
        if !PERMISSION_CATALOG.contains(&permission.kind.as_str()) {
            return Err(ManifestError::new(
                0,
                "permission kind is not in the catalog",
            ));
        }
        if permission.reason.is_empty() {
            return Err(ManifestError::new(0, "permission reason is required"));
        }
        if permission.kind == "network.request" {
            if permission.destinations.is_empty() {
                return Err(ManifestError::new(
                    0,
                    "network permission needs destinations",
                ));
            }
            for destination in &permission.destinations {
                if !destination.starts_with("https://") {
                    return Err(ManifestError::new(0, "network destination must use https"));
                }
            }
        }
    }
    Ok(())
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut quoted = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'#' if !quoted => return &line[..index],
            _ => {}
        }
    }
    line
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    let mut quoted = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'=' if !quoted => {
                return Some((line[..index].trim(), &line[index + 1..]));
            }
            _ => {}
        }
    }
    None
}

fn balanced(value: &str) -> bool {
    let mut depth = 0i32;
    let mut quoted = false;
    let mut escaped = false;
    for byte in value.bytes() {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'[' if !quoted => depth += 1,
            b']' if !quoted => depth -= 1,
            _ => {}
        }
    }
    depth == 0
}

fn parse_string(value: &str, line: usize) -> Result<String, ManifestError> {
    let value = value.trim();
    if !value.starts_with('"') || !value.ends_with('"') || value.len() < 2 {
        return Err(ManifestError::new(line, "expected quoted string"));
    }
    let inner = &value[1..value.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            _ => return Err(ManifestError::new(line, "invalid escape")),
        }
    }
    Ok(out)
}

fn parse_bool(value: &str, line: usize) -> Result<bool, ManifestError> {
    match value.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ManifestError::new(line, "expected boolean")),
    }
}

fn parse_u64(value: &str, line: usize) -> Result<u64, ManifestError> {
    value
        .trim()
        .replace('_', "")
        .parse()
        .map_err(|_| ManifestError::new(line, "expected integer"))
}

fn parse_string_array(value: &str, line: usize) -> Result<Vec<String>, ManifestError> {
    let value = value.trim();
    if !value.starts_with('[') || !value.ends_with(']') {
        return Err(ManifestError::new(line, "expected string array"));
    }
    let inner = &value[1..value.len() - 1];
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    let bytes = inner.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b',' if !quoted => {
                let item = inner[start..index].trim();
                if !item.is_empty() {
                    out.push(parse_string(item, line)?);
                }
                start = index + 1;
            }
            _ => {}
        }
    }
    let last = inner[start..].trim();
    if !last.is_empty() {
        out.push(parse_string(last, line)?);
    }
    Ok(out)
}
