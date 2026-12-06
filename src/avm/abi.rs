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
pub const PERMISSION_ACCOUNT_READ: &str = "account.read";
pub const PERMISSION_ASSETS_READ: &str = "assets.read";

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
    PERMISSION_ACCOUNT_READ,
    PERMISSION_ASSETS_READ,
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
        ("aster.ui", "window") => (Some(PERMISSION_UI_WINDOW), 5, HostResult::Unit),
        ("aster.ui", "tree") => (Some(PERMISSION_UI_WINDOW), 1, HostResult::Unit),
        ("aster.ui", "stylesheet") => (Some(PERMISSION_UI_WINDOW), 1, HostResult::Unit),
        ("aster.ui", "wait_event") => (Some(PERMISSION_UI_WINDOW), 0, HostResult::AnyRef),
        ("aster.ui", "clear") => (Some(PERMISSION_UI_WINDOW), 1, HostResult::Unit),
        ("aster.ui", "fill_rect") => (Some(PERMISSION_UI_WINDOW), 5, HostResult::Unit),
        ("aster.ui", "fill_round_rect") => (Some(PERMISSION_UI_WINDOW), 6, HostResult::Unit),
        ("aster.ui", "text") => (Some(PERMISSION_UI_WINDOW), 5, HostResult::Unit),
        ("aster.ui", "present") => (Some(PERMISSION_UI_WINDOW), 0, HostResult::Unit),
        ("aster.ui", "edit_text") => (Some(PERMISSION_UI_WINDOW), 5, HostResult::Unit),
        ("aster.ui", "input_key") => (Some(PERMISSION_UI_WINDOW), 5, HostResult::AnyRef),
        ("aster.notify", "post") => (Some(PERMISSION_NOTIFICATIONS_POST), 2, HostResult::Unit),
        ("aster.net", "request") => (Some(PERMISSION_NETWORK_REQUEST), 1, HostResult::I32),
        ("aster.net", "get") => (Some(PERMISSION_NETWORK_REQUEST), 1, HostResult::String),
        ("aster.net", "post") => (Some(PERMISSION_NETWORK_REQUEST), 2, HostResult::String),
        ("aster.clock", "coarse_ms") => (Some(PERMISSION_CLOCK_COARSE), 0, HostResult::I64),
        ("aster.clock", "monotonic_ms") => (Some(PERMISSION_CLOCK_COARSE), 0, HostResult::I64),

        ("aster.clipboard", "read_text") => {
            (Some(PERMISSION_CLIPBOARD_READ), 0, HostResult::String)
        }
        ("aster.clipboard", "write_text") => {
            (Some(PERMISSION_CLIPBOARD_WRITE), 1, HostResult::Unit)
        }
        ("aster.location", "get") => (Some(PERMISSION_LOCATION_READ), 0, HostResult::String),
        ("aster.camera", "capture") => (Some(PERMISSION_CAMERA_CAPTURE), 0, HostResult::String),
        ("aster.screen", "capture") => (Some(PERMISSION_SCREEN_CAPTURE), 0, HostResult::String),
        // App-owned configuration exposed to the app and the Settings menu.
        ("aster.settings", "getApplicationSettings") => (None, 0, HostResult::AnyRef),
        ("aster.settings", "setApplicationSetting") => (None, 2, HostResult::Unit),
        ("aster.settings", "listApplicationSettings") => (None, 0, HostResult::AnyRef),
        // Physical component inventory for the system-information app.
        ("aster.hardware", "info") => (None, 0, HostResult::AnyRef),
        ("aster.os", "platform") => (None, 0, HostResult::String),
        ("aster.os", "arch") => (None, 0, HostResult::String),
        ("aster.os", "hostname") => (None, 0, HostResult::String),
        ("aster.os", "homedir") => (Some(PERMISSION_ACCOUNT_READ), 0, HostResult::String),
        ("aster.assets", "getPackageAsset") => {
            (Some(PERMISSION_ASSETS_READ), 1, HostResult::String)
        }
        ("aster.assets", "getPackageAssetBytes") => {
            (Some(PERMISSION_ASSETS_READ), 1, HostResult::AnyRef)
        }
        ("aster.runtime", "kind") => (None, 1, HostResult::I32),
        ("aster.runtime", "ui") => (None, 0, HostResult::AnyRef),
        ("aster.account", "currentUser") => (Some(PERMISSION_ACCOUNT_READ), 0, HostResult::AnyRef),
        ("aster.os", "tmpdir") => (None, 0, HostResult::String),
        ("aster.os", "uptime") => (None, 0, HostResult::I64),
        ("aster.os", "cpus") => (None, 0, HostResult::AnyRef),
        ("aster.path", "join") => (None, 2, HostResult::String),
        ("aster.path", "basename") => (None, 1, HostResult::String),
        ("aster.path", "dirname") => (None, 1, HostResult::String),
        ("aster.path", "extname") => (None, 1, HostResult::String),
        ("aster.path", "normalize") => (None, 1, HostResult::String),

        ("aster.path", "isAbsolute") => (None, 1, HostResult::Bool),
        ("aster.path", "sep") => (None, 0, HostResult::String),
        ("aster.process", "argv") => (None, 0, HostResult::AnyRef),

        ("aster.process", "cwd") => (None, 0, HostResult::String),
        ("aster.process", "chdir") => (None, 1, HostResult::Bool),
        ("aster.process", "pid") => (None, 0, HostResult::I32),

        ("aster.random", "randomBytes") => (None, 1, HostResult::String),
        ("aster.random", "randomInt") => (None, 1, HostResult::I64),

        ("aster.net", "fetch") => (Some(PERMISSION_NETWORK_REQUEST), 3, HostResult::AnyRef),
        ("aster.fs", "readFileSync") => (Some(PERMISSION_FILES_READ), 1, HostResult::String),
        ("aster.fs", "writeFileSync") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Unit),
        ("aster.fs", "appendFileSync") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Unit),
        ("aster.fs", "existsSync") => (Some(PERMISSION_FILES_READ), 1, HostResult::Bool),
        ("aster.fs", "accessSync") => (Some(PERMISSION_FILES_READ), 1, HostResult::Bool),
        ("aster.fs", "renameSync") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Bool),
        ("aster.fs", "copyFileSync") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Bool),
        ("aster.fs", "unlinkSync") => (Some(PERMISSION_FILES_DELETE), 1, HostResult::Bool),
        ("aster.fs", "rmSync") => (Some(PERMISSION_FILES_DELETE), 1, HostResult::Bool),
        ("aster.fs", "rmdirSync") => (Some(PERMISSION_FILES_DELETE), 1, HostResult::Bool),
        ("aster.fs", "mkdirSync") => (Some(PERMISSION_FILES_CREATE), 1, HostResult::Unit),
        ("aster.fs", "readdirSync") => (Some(PERMISSION_FILES_READ), 1, HostResult::AnyRef),
        ("aster.fs", "statSync") => (Some(PERMISSION_FILES_READ), 1, HostResult::AnyRef),
        ("aster.fs", "lstatSync") => (Some(PERMISSION_FILES_READ), 1, HostResult::AnyRef),
        ("aster.fs", "realpathSync") => (Some(PERMISSION_FILES_READ), 1, HostResult::String),
        ("aster.fs", "truncateSync") => (Some(PERMISSION_FILES_WRITE), 2, HostResult::Unit),
        ("aster.path", "relative") => (None, 2, HostResult::String),
        ("aster.path", "resolve") => (None, 1, HostResult::String),
        ("aster.path", "delimiter") => (None, 0, HostResult::String),
        ("aster.path", "toNamespacedPath") => (None, 1, HostResult::String),
        ("aster.os", "totalmem") => (None, 0, HostResult::I64),
        ("aster.os", "freemem") => (None, 0, HostResult::I64),
        ("aster.os", "userInfo") => (Some(PERMISSION_ACCOUNT_READ), 0, HostResult::AnyRef),
        ("aster.os", "release") => (None, 0, HostResult::String),
        ("aster.os", "type") => (None, 0, HostResult::String),
        ("aster.os", "machine") => (None, 0, HostResult::String),
        ("aster.os", "endianness") => (None, 0, HostResult::String),
        ("aster.os", "version") => (None, 0, HostResult::String),
        ("aster.os", "devNull") => (None, 0, HostResult::String),
        ("aster.os", "EOL") => (None, 0, HostResult::String),
        ("aster.os", "availableParallelism") => (None, 0, HostResult::I32),
        ("aster.os", "loadavg") => (None, 0, HostResult::AnyRef),
        ("aster.os", "networkInterfaces") => (None, 0, HostResult::AnyRef),
        ("aster.process", "env") => (Some(PERMISSION_PROCESS_ENV), 0, HostResult::AnyRef),
        ("aster.process", "argv0") => (None, 0, HostResult::String),
        ("aster.process", "execPath") => (None, 0, HostResult::String),
        ("aster.process", "execArgv") => (None, 0, HostResult::AnyRef),
        ("aster.process", "ppid") => (None, 0, HostResult::I32),
        ("aster.process", "platform") => (None, 0, HostResult::String),
        ("aster.process", "version") => (None, 0, HostResult::String),
        ("aster.process", "uptime") => (None, 0, HostResult::I64),
        ("aster.process", "hrtime") => (None, 0, HostResult::AnyRef),
        ("aster.process", "memoryUsage") => (None, 0, HostResult::AnyRef),
        ("aster.process", "cpuUsage") => (None, 0, HostResult::AnyRef),
        ("aster.process", "title") => (None, 0, HostResult::String),
        ("aster.process", "umask") => (None, 0, HostResult::I32),
        ("aster.crypto", "randomUUID") => (None, 0, HostResult::String),
        ("aster.crypto", "timingSafeEqual") => (None, 2, HostResult::Bool),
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
