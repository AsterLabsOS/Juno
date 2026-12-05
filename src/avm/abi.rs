//! The Aster VM host ABI as seen by the compiler.
//!
//! This table is the target contract. It mirrors `astervm/src/host.rs` in the
//! AsterVM tree. A capability is never granted here: the VM checks every import
//! on every call, and a missing grant blocks the calling process thread while a
//! trusted consent sheet is shown. Compiling against this table only proves the
//! call is representable; it is not a security boundary.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const PERMISSION_UI_WINDOW: &str = "ui.window";
pub const PERMISSION_LOG_WRITE: &str = "log.write";
pub const PERMISSION_CLOCK_COARSE: &str = "clock.coarse";
pub const PERMISSION_NOTIFICATIONS_POST: &str = "notifications.post";
pub const PERMISSION_NETWORK_REQUEST: &str = "network.request";
pub const PERMISSION_FILES_READ: &str = "files.read";
pub const PERMISSION_FILES_WRITE: &str = "files.write";
pub const PERMISSION_FILES_CREATE: &str = "files.create";
pub const PERMISSION_FILES_DELETE: &str = "files.delete";
pub const PERMISSION_CLIPBOARD_READ: &str = "clipboard.read";
pub const PERMISSION_CLIPBOARD_WRITE: &str = "clipboard.write";
pub const PERMISSION_LOCATION_READ: &str = "location.read";
pub const PERMISSION_CAMERA_CAPTURE: &str = "camera.capture";
pub const PERMISSION_SCREEN_CAPTURE: &str = "screen.capture";
pub const PERMISSION_PROCESS_ENV: &str = "process.env";

/// The closed permission catalog accepted by a manifest.
pub const PERMISSION_CATALOG: &[&str] = &[
    PERMISSION_UI_WINDOW,
    PERMISSION_LOG_WRITE,
    PERMISSION_CLOCK_COARSE,
    "files.read",
    "files.write",
    "files.create",
    "files.delete",
    PERMISSION_NETWORK_REQUEST,
    "camera.capture",
    "microphone.capture",
    "location.read",
    "screen.capture",
    "clipboard.read",
    "clipboard.write",
    PERMISSION_NOTIFICATIONS_POST,
    "contacts.read",
    "calendar.read",
    "photos.read",
    "usb.access",
    "bluetooth.access",
    "printing.print",
    "input.monitor",
    "automation.control",
    "accessibility.control",
    PERMISSION_PROCESS_ENV,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostResult {
    Unit,
    I32,
    I64,
    Bool,
    String,
    /// A managed heap reference. The Aster UI linker uses this for elements.
    AnyRef,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostSpec {
    pub permission: Option<&'static str>,
    pub params: usize,
    pub result: HostResult,
}

/// Resolve a normal SDK import to its VM host entry.
pub fn resolve(interface: &str, method: &str) -> Option<HostSpec> {
    let (permission, params, result) = match (interface, method) {
        ("aster.log", "write") => (Some(PERMISSION_LOG_WRITE), 1, HostResult::Unit),
        ("aster.ui", "width") => (Some(PERMISSION_UI_WINDOW), 0, HostResult::I32),
        ("aster.ui", "height") => (Some(PERMISSION_UI_WINDOW), 0, HostResult::I32),
        ("aster.ui", "clear") => (Some(PERMISSION_UI_WINDOW), 1, HostResult::Unit),
        ("aster.ui", "fill_rect") => (Some(PERMISSION_UI_WINDOW), 5, HostResult::Unit),
        ("aster.ui", "fill_round_rect") => (Some(PERMISSION_UI_WINDOW), 6, HostResult::Unit),
        ("aster.ui", "text") => (Some(PERMISSION_UI_WINDOW), 5, HostResult::Unit),
        ("aster.ui", "present") => (Some(PERMISSION_UI_WINDOW), 0, HostResult::Unit),
        ("aster.notify", "post") => (Some(PERMISSION_NOTIFICATIONS_POST), 2, HostResult::Unit),
        ("aster.net", "request") => (Some(PERMISSION_NETWORK_REQUEST), 1, HostResult::I32),
        ("aster.net", "get") => (Some(PERMISSION_NETWORK_REQUEST), 1, HostResult::String),
        ("aster.net", "post") => (Some(PERMISSION_NETWORK_REQUEST), 2, HostResult::String),
        ("aster.clock", "coarse_ms") => (Some(PERMISSION_CLOCK_COARSE), 0, HostResult::I64),
        ("aster.clock", "monotonic_ms") => (Some(PERMISSION_CLOCK_COARSE), 0, HostResult::I64),
        ("aster.fs", "read_text") => (Some(PERMISSION_FILES_READ), 1, HostResult::String),
        ("aster.fs", "write_text") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Unit),
        ("aster.fs", "exists") => (Some(PERMISSION_FILES_READ), 1, HostResult::Bool),
        ("aster.fs", "remove") => (Some(PERMISSION_FILES_DELETE), 1, HostResult::Bool),
        ("aster.fs", "list") => (Some(PERMISSION_FILES_READ), 1, HostResult::String),
        ("aster.fs", "size") => (Some(PERMISSION_FILES_READ), 1, HostResult::I64),
        ("aster.fs", "create_dir") => (Some(PERMISSION_FILES_CREATE), 1, HostResult::Unit),
        ("aster.clipboard", "read_text") => {
            (Some(PERMISSION_CLIPBOARD_READ), 0, HostResult::String)
        }
        ("aster.clipboard", "write_text") => {
            (Some(PERMISSION_CLIPBOARD_WRITE), 1, HostResult::Unit)
        }
        ("aster.location", "get") => (Some(PERMISSION_LOCATION_READ), 0, HostResult::String),
        ("aster.camera", "capture") => (Some(PERMISSION_CAMERA_CAPTURE), 0, HostResult::String),
        ("aster.screen", "capture") => (Some(PERMISSION_SCREEN_CAPTURE), 0, HostResult::String),
        ("aster.os", "platform") => (None, 0, HostResult::String),
        ("aster.os", "arch") => (None, 0, HostResult::String),
        ("aster.os", "hostname") => (None, 0, HostResult::String),
        ("aster.os", "homedir") => (None, 0, HostResult::String),
        ("aster.os", "tmpdir") => (None, 0, HostResult::String),
        ("aster.os", "uptime") => (None, 0, HostResult::I64),
        ("aster.os", "total_memory") => (None, 0, HostResult::I64),
        ("aster.os", "free_memory") => (None, 0, HostResult::I64),
        ("aster.os", "cpus") => (None, 0, HostResult::AnyRef),
        ("aster.os", "user_info") => (None, 0, HostResult::AnyRef),
        ("aster.path", "join") => (None, 2, HostResult::String),
        ("aster.path", "basename") => (None, 1, HostResult::String),
        ("aster.path", "dirname") => (None, 1, HostResult::String),
        ("aster.path", "extname") => (None, 1, HostResult::String),
        ("aster.path", "normalize") => (None, 1, HostResult::String),
        ("aster.path", "is_absolute") => (None, 1, HostResult::Bool),
        ("aster.path", "sep") => (None, 0, HostResult::String),
        ("aster.process", "argv") => (None, 0, HostResult::AnyRef),
        ("aster.process", "env_get") => (Some(PERMISSION_PROCESS_ENV), 1, HostResult::String),
        ("aster.process", "env_set") => (Some(PERMISSION_PROCESS_ENV), 2, HostResult::Unit),
        ("aster.process", "cwd") => (None, 0, HostResult::String),
        ("aster.process", "chdir") => (None, 1, HostResult::Bool),
        ("aster.process", "pid") => (None, 0, HostResult::I32),
        ("aster.random", "bytes") => (None, 1, HostResult::String),
        ("aster.random", "number") => (None, 1, HostResult::I64),
        ("aster.fs", "is_file") => (Some(PERMISSION_FILES_READ), 1, HostResult::Bool),
        ("aster.fs", "is_dir") => (Some(PERMISSION_FILES_READ), 1, HostResult::Bool),
        ("aster.fs", "rename") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Bool),
        ("aster.fs", "copy") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Bool),
        ("aster.fs", "append_text") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Unit),
        ("aster.net", "fetch") => (Some(PERMISSION_NETWORK_REQUEST), 3, HostResult::AnyRef),
        _ => return None,
    };
    Some(HostSpec {
        permission,
        params,
        result,
    })
}

/// A symbol that the OS linker supplies rather than the current VM host table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkerSymbol {
    pub path: &'static str,
    pub interface: &'static str,
    pub method: &'static str,
    pub permission: Option<&'static str>,
    pub params: usize,
    pub result: HostResult,
}

/// UI factory symbols used by JSX lowering.
///
/// These are intentionally *not* implemented by Juno. The Aster OS project
/// provides them through its linker. `create_element` and `create_fragment`
/// receive their variadic children packed into one managed array because AVM
/// host imports have a fixed arity.
pub const LINKER_SYMBOLS: &[LinkerSymbol] = &[
    LinkerSymbol {
        path: "AsterUI.createElement",
        interface: "aster.ui",
        method: "create_element",
        permission: Some(PERMISSION_UI_WINDOW),
        params: 3,
        result: HostResult::AnyRef,
    },
    LinkerSymbol {
        path: "AsterUI.createFragment",
        interface: "aster.ui",
        method: "create_fragment",
        permission: Some(PERMISSION_UI_WINDOW),
        params: 1,
        result: HostResult::AnyRef,
    },
];

pub fn resolve_linker(path: &str) -> Option<LinkerSymbol> {
    LINKER_SYMBOLS
        .iter()
        .copied()
        .find(|symbol| symbol.path == path)
}

/// Split a dotted JSX factory path such as `AsterUI.createElement`.
pub fn split_path(path: &str) -> Vec<String> {
    path.split('.')
        .filter(|part| !part.is_empty())
        .map(ToString::to_string)
        .collect()
}
