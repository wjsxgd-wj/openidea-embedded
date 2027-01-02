//! Debug backend abstraction (J-Link / probe-rs) and GDB-server launch helpers.

use serde_json::Value;
use std::path::Path;

/// How the Agent detects that a GDB server is ready for the GDB client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ServerReadiness {
    /// Connect once to loopback; JLinkGDBServerCL accepts later connections.
    TcpProbe,
    /// Wait for a startup log line; probe-rs treats the first TCP connection
    /// as the real GDB client, so probing would consume it.
    LogLine,
}

/// Backend-specific GDB server launch data.
#[derive(Debug)]
pub(super) struct DebugServerSpec {
    pub(super) program: String,
    pub(super) args: Vec<String>,
    pub(super) probe_rs_program: Option<String>,
    pub(super) chip: Option<String>,
    pub(super) chip_yaml: Option<String>,
    pub(super) protocol: String,
}

/// One debug backend: GDB server launch, reset/halt sequence and GDB `load`
/// strategy. Adding another backend (OpenOCD, ST-Link, ...) is a new impl plus
/// a factory arm instead of new `if backend ==` branches in `DebugManager`.
pub(super) trait DebugBackend: Send + Sync {
    fn key(&self) -> &'static str;
    fn default_port(&self) -> u16;
    fn server_spec(
        &self,
        params: &Value,
        protocol: &str,
        speed: u64,
        port: u16,
        reset_halt: bool,
    ) -> Result<DebugServerSpec, (i32, String)>;
    fn readiness(&self) -> ServerReadiness;
    /// Backend-specific reset+halt monitor sequence. JLinkGDBServer rejects
    /// `monitor reset halt` ("Expected an decimal digit"), so J-Link uses two
    /// supported commands; probe-rs' stub supports the combined command.
    fn reset_halt_commands(&self) -> Vec<String>;
    /// Whether `load + reset_halt` is performed by a native pre-flash before
    /// launching the GDB server (probe-rs) instead of GDB `load`.
    fn uses_native_preflash(&self, _load: bool, _reset_halt: bool) -> bool {
        false
    }
    fn uses_gdb_load(&self, load: bool, reset_halt: bool) -> bool {
        load && !self.uses_native_preflash(load, reset_halt)
    }
    fn sends_startup_reset(&self) -> bool {
        false
    }
    fn resets_after_gdb_load(&self) -> bool {
        false
    }
    fn halt_fallback_command(&self) -> Option<&'static str> {
        None
    }
}

struct JLinkDebugBackend;
struct ProbeRsDebugBackend;

pub(super) fn debug_backend(name: &str) -> Result<Box<dyn DebugBackend>, (i32, String)> {
    match name.trim().to_ascii_lowercase().as_str() {
        "" | "jlink" => Ok(Box::new(JLinkDebugBackend)),
        "probe-rs" | "probers" => Ok(Box::new(ProbeRsDebugBackend)),
        other => Err((
            -32602,
            format!("debug.start: unsupported backend `{other}` (supported: jlink, probe-rs)"),
        )),
    }
}

impl DebugBackend for JLinkDebugBackend {
    fn key(&self) -> &'static str {
        "jlink"
    }

    fn default_port(&self) -> u16 {
        2331
    }

    fn server_spec(
        &self,
        params: &Value,
        protocol: &str,
        speed: u64,
        port: u16,
        _reset_halt: bool,
    ) -> Result<DebugServerSpec, (i32, String)> {
        let configured = param_str(params, "jlink_gdbserver");
        let program = if configured.is_empty() {
            find_jlink_gdbserver().unwrap_or_else(|| "JLinkGDBServerCL".into())
        } else {
            configured
        };
        let device = param_str(params, "device");
        if device.is_empty() {
            return Err((
                -32602,
                "debug.start needs 'device' (J-Link device name from the target pack)".into(),
            ));
        }
        Ok(DebugServerSpec {
            program,
            args: jlink_gdbserver_args(&device, protocol, speed, port),
            probe_rs_program: None,
            chip: None,
            chip_yaml: None,
            protocol: protocol.to_ascii_lowercase(),
        })
    }

    fn readiness(&self) -> ServerReadiness {
        ServerReadiness::TcpProbe
    }

    fn reset_halt_commands(&self) -> Vec<String> {
        vec![
            "-interpreter-exec console \"monitor reset\"".into(),
            "-interpreter-exec console \"monitor halt\"".into(),
        ]
    }

    fn sends_startup_reset(&self) -> bool {
        true
    }

    fn resets_after_gdb_load(&self) -> bool {
        true
    }

    fn halt_fallback_command(&self) -> Option<&'static str> {
        Some("-interpreter-exec console \"monitor halt\"")
    }
}

impl DebugBackend for ProbeRsDebugBackend {
    fn key(&self) -> &'static str {
        "probe-rs"
    }

    fn default_port(&self) -> u16 {
        1337
    }

    fn server_spec(
        &self,
        params: &Value,
        protocol: &str,
        speed: u64,
        port: u16,
        reset_halt: bool,
    ) -> Result<DebugServerSpec, (i32, String)> {
        if protocol.eq_ignore_ascii_case("cjtag") || protocol.eq_ignore_ascii_case("cjt") {
            return Err((
                -32602,
                "probe-rs does not support cJTAG; select the J-Link debug backend for cJTAG".into(),
            ));
        }
        let program = non_empty(param_str(params, "probe_rs"), "probe-rs");
        let requested_chip = param_str(params, "chip");
        let fallback_device = param_str(params, "device");
        let requested = if requested_chip.is_empty() { fallback_device } else { requested_chip };
        let mut chip = String::new();
        let mut chip_yaml = param_str(params, "chip_yaml");
        if !requested.is_empty() {
            let resolved = crate::device::resolve_probe_rs_chip(&requested, Some(params))
                .map_err(|error| (-32000, format!("debug: {error}")))?;
            chip = resolved.chip;
            if chip_yaml.is_empty() {
                chip_yaml = resolved.yaml_path;
            }
        }
        let mut args: Vec<String> = vec!["gdb".into()];
        if !chip.is_empty() {
            args.push("--chip".into());
            args.push(chip.clone());
        }
        if !chip_yaml.is_empty() {
            args.push("--chip-description-path".into());
            args.push(chip_yaml.clone());
        }
        let proto = match protocol.to_ascii_lowercase().as_str() {
            "jtag" => "jtag",
            _ => "swd",
        };
        args.push("--non-interactive".into());
        args.extend(["--protocol".into(), proto.into(), "--speed".into(), speed.to_string()]);
        args.push("--gdb-connection-string".into());
        args.push(format!("127.0.0.1:{port}"));
        if reset_halt {
            args.push("--reset-halt".into());
        }
        Ok(DebugServerSpec {
            program: program.clone(),
            args,
            probe_rs_program: Some(program),
            chip: Some(chip),
            chip_yaml: Some(chip_yaml),
            protocol: proto.to_string(),
        })
    }

    fn readiness(&self) -> ServerReadiness {
        ServerReadiness::LogLine
    }

    fn reset_halt_commands(&self) -> Vec<String> {
        vec!["-interpreter-exec console \"monitor reset halt\"".into()]
    }

    /// probe-rs `gdb` resets/halts when the server starts (with `--reset-halt`),
    /// before GDB connects. Flashing through GDB `load` afterwards leaves the
    /// core with stale reset state (SP/PC/VTOR) and can immediately fault when
    /// running the new image. Flash natively with `probe-rs download` first,
    /// then let the fresh GDB server start with `--reset-halt`.
    fn uses_native_preflash(&self, load: bool, reset_halt: bool) -> bool {
        load && reset_halt
    }
}

pub(super) fn param_str(params: &Value, key: &str) -> String {
    params.get(key).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

pub(super) fn non_empty(value: String, fallback: &str) -> String {
    if value.is_empty() { fallback.to_string() } else { value }
}

/// probe-rs prints its GDB stub startup line once it is listening. Used instead
/// of a TCP probe connection so the single real GDB client is not consumed.
pub(super) fn probe_rs_server_ready(log: &str, port: u16) -> bool {
    log.contains("GDB stub")
        || log.contains("Firing up")
        || log.contains(&format!("127.0.0.1:{port}"))
        || log.contains(&format!("localhost:{port}"))
}

/// True when the Agent can bind the loopback port. On Windows this also rejects
/// ports inside an excluded/reserved port range (WSAEACCES), which is why the
/// default probe-rs port 1337 sometimes cannot be used.
fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

pub(super) fn pick_free_port(preferred: u16) -> Option<u16> {
    if port_is_free(preferred) {
        return Some(preferred);
    }
    for port in 2331..=2400 {
        if port != preferred && port_is_free(port) {
            return Some(port);
        }
    }
    for port in 1024..=65535 {
        if port != preferred && !(2331..=2400).contains(&port) && port_is_free(port) {
            return Some(port);
        }
    }
    None
}

/// Locates the SEGGER J-Link installation directory without hard-coding a
/// machine-specific path. Prefers environment hints, then the official Windows
/// installer registry values (`HKLM/HKCU \ SOFTWARE \ SEGGER \ J-Link \ InstallPath`),
/// then standard install folders.
/// Arguments for `JLinkGDBServerCL`. `-LocalhostOnly 1` makes the server bind
/// loopback only (SEGGER otherwise listens on all interfaces on Linux/macOS),
/// matching the Agent's own GDB client which connects to `127.0.0.1`.
pub(super) fn jlink_gdbserver_args(device: &str, protocol: &str, speed: u64, port: u16) -> Vec<String> {
    let interface = match protocol.to_ascii_lowercase().as_str() {
        "jtag" => "JTAG",
        "cjtag" | "cjt" => "cJTAG",
        _ => "SWD",
    };
    let mut args: Vec<String> = vec![
        "-select".into(),
        "USB".into(),
        "-device".into(),
        device.into(),
        "-if".into(),
        interface.into(),
        "-speed".into(),
        speed.to_string(),
        "-port".into(),
        port.to_string(),
        "-LocalhostOnly".into(),
        "1".into(),
        "-nogui".into(),
    ];
    if matches!(interface, "JTAG" | "cJTAG") {
        args.extend(["-JTAGConf".into(), "-1,-1".into()]);
    }
    args
}

pub fn find_jlink_install_dir() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("JLINK_INSTALL_PATH") {
        let path = std::path::PathBuf::from(path.trim());
        if path.is_dir() {
            return Some(path);
        }
    }
    if let Ok(path) = std::env::var("JLINK_GDBSERVER") {
        let path = std::path::PathBuf::from(path.trim());
        if path.is_file()
            && let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty())
        {
            return Some(parent.to_path_buf());
        }
    }
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let roots = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER];
        let subkeys = [r"SOFTWARE\SEGGER\J-Link", r"SOFTWARE\WOW6432Node\SEGGER\J-Link"];
        for root in roots {
            for subkey in subkeys {
                let Ok(key) = RegKey::predef(root).open_subkey(subkey) else { continue };
                if let Ok(value) = key.get_value::<String, _>("InstallPath") {
                    let path = std::path::PathBuf::from(value.trim().trim_matches('"'));
                    if path.is_dir() {
                        return Some(path);
                    }
                }
            }
        }
    }
    let candidates = [
        r"C:/Program Files/SEGGER/JLink",
        r"C:/Program Files (x86)/SEGGER/JLink",
        r"C:/Program Files/SEGGER/JLink_V950",
        r"C:/Program Files (x86)/SEGGER/JLink_V950",
    ];
    candidates
        .iter()
        .map(std::path::PathBuf::from)
        .find(|path| path.is_dir())
}

pub fn find_jlink_gdbserver() -> Option<String> {
    if let Ok(path) = std::env::var("JLINK_GDBSERVER") {
        if Path::new(path.trim()).is_file() {
            return Some(path);
        }
    }
    let server_name = if cfg!(windows) { "JLinkGDBServerCL.exe" } else { "JLinkGDBServerCL" };
    if let Some(dir) = find_jlink_install_dir() {
        let candidate = dir.join(server_name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    if let Ok(path) = std::env::var("JLINK") {
        let path = Path::new(path.trim());
        if path.is_file()
            && let Some(dir) = path.parent()
        {
            let candidate = dir.join(server_name);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    let candidates = [
        r"C:/Program Files/SEGGER/JLink/JLinkGDBServerCL.exe",
        r"C:/Program Files (x86)/SEGGER/JLink/JLinkGDBServerCL.exe",
    ];
    candidates.iter().find(|path| Path::new(path).is_file()).map(|path| (*path).to_string())
}
