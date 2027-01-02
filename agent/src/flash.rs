//! Agent-native flash command construction for J-Link Commander and probe-rs.
//!
//! The plugin only passes configuration; this module validates the artifact and
//! builds the backend process. It never talks to hardware itself: the regular
//! JobManager starts the process, streams output and handles cancel.

use serde_json::{json, Value};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn string(params: &Value, key: &str) -> String {
    params.get(key).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

fn parse_address(value: &str) -> Option<u64> {
    let text = value.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        text.parse::<u64>().ok()
    }
}

fn format_kind(file: &Path) -> Result<&'static str, String> {
    match file.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("elf") => Ok("elf"),
        Some("hex") => Ok("hex"),
        Some("bin") => Ok("bin"),
        _ => Err("Flash supports .elf, .hex and .bin artifacts only".to_string()),
    }
}

/// Finds an installed J-Link Commander executable without falling back to a
/// bare name (used by `probe.list` to report whether J-Link tools exist).
pub fn find_jlink_commander(params: &Value) -> Option<String> {
    let explicit = string(params, "jlink_commander");
    if !explicit.is_empty() && (Path::new(&explicit).is_file() || !explicit.contains(['/', '\\'])) {
        return Some(explicit);
    }
    if let Ok(env) = std::env::var("JLINK") {
        let trimmed = env.trim();
        if !trimmed.is_empty() && (Path::new(trimmed).is_file() || !trimmed.contains(['/', '\\'])) {
            return Some(trimmed.to_string());
        }
    }
    let name = if cfg!(windows) { "JLink.exe" } else { "JLinkExe" };
    let sibling = |server: &str| -> Option<String> {
        let parent = Path::new(server).parent()?;
        if parent.as_os_str().is_empty() {
            return None;
        }
        let candidate = parent.join(name);
        candidate.is_file().then(|| candidate.to_string_lossy().into_owned())
    };
    let configured_server = string(params, "jlink_gdbserver");
    if !configured_server.is_empty()
        && let Some(path) = sibling(&configured_server)
    {
        return Some(path);
    }
    if let Some(server) = crate::debug::find_jlink_gdbserver()
        && let Some(path) = sibling(&server)
    {
        return Some(path);
    }
    if let Some(dir) = crate::debug::find_jlink_install_dir() {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

fn jlink_commander(params: &Value, gdbserver: &str) -> String {
    let explicit = string(params, "jlink_commander");
    if !explicit.is_empty() {
        return explicit;
    }
    if let Ok(env) = std::env::var("JLINK") {
        let trimmed = env.trim();
        if !trimmed.is_empty() && (Path::new(trimmed).is_file() || !trimmed.contains(['/', '\\'])) {
            return trimmed.to_string();
        }
    }
    let name = if cfg!(windows) { "JLink.exe" } else { "JLinkExe" };
    let sibling = |server: &str| -> Option<String> {
        let parent = Path::new(server).parent()?;
        if parent.as_os_str().is_empty() {
            return None;
        }
        let candidate = parent.join(name);
        candidate.is_file().then(|| candidate.to_string_lossy().into_owned())
    };
    if let Some(path) = sibling(gdbserver) {
        return path;
    }
    // Auto-detected GDB server (env/SEGGER registry/standard install dir):
    // Commander lives next to it.
    if let Some(server) = crate::debug::find_jlink_gdbserver()
        && let Some(path) = sibling(&server)
    {
        return path;
    }
    if let Some(dir) = crate::debug::find_jlink_install_dir() {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    name.into()
}

/// Rejects values that could break out of a line-oriented J-Link Commander
/// command (line breaks, other control characters, or the `"` delimiter used
/// for quoted file paths).
fn validate_jlink_token(value: &str, field: &str) -> Result<(), (i32, String)> {
    if value.chars().any(|ch| ch.is_control() || ch == '"') {
        return Err((
            -32602,
            format!("J-Link {field} must not contain line breaks, control characters or quotes"),
        ));
    }
    Ok(())
}

fn jlink_script(
    file: &Path,
    format: &str,
    address: Option<u64>,
    reset: bool,
    run: bool,
    erase: bool,
) -> Result<String, (i32, String)> {
    let path = file.to_string_lossy();
    validate_jlink_token(&path, "artifact path")?;
    let path = path.replace('\\', "/");
    // Mirror the known-good EIDE J-Link Commander flow: interface/device/speed
    // are supplied on the command line and AutoConnect handles attaching, so
    // the script must not re-select the interface or issue an extra connect
    // (which can drop cJTAG/JTAGConf state on the real target).
    // Keep J-Link's standard pre-flash compare: it compares the existing flash
    // with the image and skips erase/program for identical sectors. Do not
    // force `SetCompareMode 0`, which would always reprogram the whole image.
    let mut lines = vec!["r".to_string(), "halt".to_string()];
    if erase {
        lines.push("erase".to_string());
    }
    if format == "bin" {
        let addr = address.unwrap_or(0x0800_0000);
        lines.push(format!("loadfile \"{path}\",0x{addr:X}"));
    } else {
        lines.push(format!("loadfile \"{path}\""));
    }
    if reset {
        lines.push("r".to_string());
    }
    if run {
        lines.push("go".to_string());
    }
    lines.push("exit".to_string());
    Ok(lines.join("\n") + "\n")
}

/// Parsed, backend-independent flash request shared by all flash backends.
pub struct FlashRequest<'a> {
    pub params: &'a Value,
    pub file: &'a Path,
    pub file_text: &'a str,
    pub format: &'a str,
    pub address: Option<u64>,
    pub protocol: &'a str,
    pub speed: u64,
    pub reset: bool,
    pub run: bool,
    pub erase: bool,
}

/// One flash implementation. `build_command` parses/validates the shared
/// request once and dispatches to the backend selected by `tool`.
pub trait FlashBackend: Send + Sync {
    fn key(&self) -> &'static str;
    fn build(&self, request: &FlashRequest<'_>) -> Result<Value, (i32, String)>;
}

pub struct JLinkFlashBackend;
pub struct ProbeRsFlashBackend;

pub fn flash_backend(tool: &str) -> Result<Box<dyn FlashBackend>, (i32, String)> {
    match tool {
        "jlink" => Ok(Box::new(JLinkFlashBackend)),
        "probe-rs" => Ok(Box::new(ProbeRsFlashBackend)),
        _ => Err((-32602, "flash.start needs tool 'jlink' or 'probe-rs'".into())),
    }
}

impl FlashBackend for ProbeRsFlashBackend {
    fn key(&self) -> &'static str {
        "probe-rs"
    }

    fn build(&self, request: &FlashRequest<'_>) -> Result<Value, (i32, String)> {
        if request.protocol == "cjtag" {
            return Err((
                -32602,
                "probe-rs does not support cJTAG; select the J-Link flash backend for cJTAG".into(),
            ));
        }
        let params = request.params;
        let program = {
            let value = string(params, "probe_rs");
            if value.is_empty() { "probe-rs".to_string() } else { value }
        };
        let requested_chip = string(params, "chip");
        let fallback_device = string(params, "device");
        let requested = if requested_chip.is_empty() { fallback_device } else { requested_chip };
        let mut chip = requested.clone();
        let mut chip_yaml = string(params, "chip_yaml");
        if !requested.is_empty() {
            let resolved = crate::device::resolve_probe_rs_chip(&requested, Some(params))
                .map_err(|error| (-32000, error))?;
            chip = resolved.chip;
            if chip_yaml.is_empty() {
                chip_yaml = resolved.yaml_path;
            }
        }
        let mut args: Vec<String> = vec!["download".into()];
        if !chip.is_empty() {
            args.push("--chip".into());
            args.push(chip);
        }
        if !chip_yaml.is_empty() {
            args.push("--chip-description-path".into());
            args.push(chip_yaml);
        }
        args.extend([
            "--protocol".into(),
            request.protocol.into(),
            "--speed".into(),
            request.speed.to_string(),
            "--non-interactive".into(),
            "--verify".into(),
        ]);
        if request.format == "bin" {
            args.push("--binary-format".into());
            args.push("bin".into());
            args.push("--base-address".into());
            args.push(format!("0x{:X}", request.address.unwrap_or(0)));
        }
        // ELF and HEX are auto-detected by probe-rs from the file itself.
        if request.erase {
            args.push("--chip-erase".into());
        }
        // probe-rs `download` exposes only a single `--reset` flag (reset the
        // target after programming); it has no independent reset-vs-run pair.
        // Treat either requested option as `--reset` and document that mapping
        // in the Config hint / UI notice rather than pretending they differ.
        if request.reset || request.run {
            args.push("--reset".into());
        }
        args.push(request.file_text.to_string());
        Ok(json!({
            "kind": "flash",
            "label": format!("Flash ({})", self.key()),
            "program": program,
            "args": args,
            "cleanup": [],
        }))
    }
}

impl FlashBackend for JLinkFlashBackend {
    fn key(&self) -> &'static str {
        "jlink"
    }

    fn build(&self, request: &FlashRequest<'_>) -> Result<Value, (i32, String)> {
        let params = request.params;
        let device = string(params, "device");
        if device.is_empty() {
            return Err((-32602, "J-Link flash needs 'device' (from the target pack or manual)".into()));
        }
        let protocol_arg = match request.protocol {
            "jtag" => "JTAG",
            "cjtag" => "cJTAG",
            _ => "SWD",
        };
        let program = jlink_commander(params, &string(params, "jlink_gdbserver"));
        if (program.contains('/') || program.contains('\\')) && !Path::new(&program).is_file() {
            return Err((
                -32000,
                format!(
                    "J-Link Commander not found at `{program}`. Install SEGGER J-Link or set JLINK / JLINK_GDBSERVER, or configure the J-Link GDB Server path in Config > Debug."
                ),
            ));
        }
        validate_jlink_token(&device, "device")?;
        let script = jlink_script(
            request.file,
            request.format,
            request.address,
            request.reset,
            request.run,
            request.erase,
        )?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let script_path = std::env::temp_dir()
            .join(format!("openidea-embedded-flash-{}-{stamp}.jlink", std::process::id()));
        std::fs::write(&script_path, script)
            .map_err(|error| (-32000, format!("cannot write J-Link flash script: {error}")))?;
        let script_text = script_path.to_string_lossy().into_owned();
        let mut args = vec![
            "-ExitOnError".to_string(),
            "1".to_string(),
            "-AutoConnect".to_string(),
            "1".to_string(),
            "-Device".to_string(),
            device,
            "-If".to_string(),
            protocol_arg.to_string(),
            "-Speed".to_string(),
            request.speed.to_string(),
            "-CommandFile".to_string(),
            script_text.clone(),
        ];
        if matches!(protocol_arg, "JTAG" | "cJTAG") {
            args.extend(["-JTAGConf".to_string(), "-1,-1".to_string()]);
        }
        Ok(json!({
            "kind": "flash",
            "label": format!("Flash ({})", self.key()),
            "program": program,
            "args": args,
            "cleanup": [script_text],
        }))
    }
}

/// Parses and validates the shared request, then builds the backend process.
/// Returns params for `JobManager::start`: program/args/kind/label/cleanup.
pub fn build_command(params: &Value) -> Result<Value, (i32, String)> {
    let root = std::env::current_dir()
        .map_err(|error| (-32000, format!("flash: cannot resolve project root: {error}")))?;
    build_command_for_root(&root, params)
}

/// Same as [`build_command`] with an explicit project root (used by tests and
/// callers that already resolved the workspace root).
pub fn build_command_for_root(root: &Path, params: &Value) -> Result<Value, (i32, String)> {
    let tool = string(params, "tool").to_ascii_lowercase();
    let backend = flash_backend(&tool)?;
    let raw_file = string(params, "file");
    if raw_file.is_empty() {
        return Err((-32602, "flash.start needs 'file'".into()));
    }
    let file = crate::artifact::resolve_project_artifact(root, &raw_file, "flash artifact")?;
    let file_text = file.to_string_lossy().into_owned();
    let format = format_kind(&file).map_err(|message| (-32602, message))?;
    let address = match params.get("address") {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => parse_address(s),
        _ => None,
    };
    if format == "bin" && address.is_none() {
        return Err((-32602, "Flashing a .bin needs an address (e.g. 0x08000000)".into()));
    }
    let protocol_raw = string(params, "protocol").to_ascii_lowercase();
    let protocol = match protocol_raw.as_str() {
        "jtag" => "jtag",
        "cjtag" | "cjt" => "cjtag",
        _ => "swd",
    };
    let speed = params.get("speed").and_then(Value::as_u64).unwrap_or(4000).clamp(100, 50_000);
    // `reset_run` is kept for compatibility with older callers; the plugin now
    // sends independent reset and run options.
    let legacy_reset_run = params.get("reset_run").and_then(Value::as_bool).unwrap_or(true);
    let reset = params.get("reset").and_then(Value::as_bool).unwrap_or(legacy_reset_run);
    let run = params.get("run").and_then(Value::as_bool).unwrap_or(legacy_reset_run);
    let erase = params.get("erase").and_then(Value::as_bool).unwrap_or(false);
    let request = FlashRequest {
        params,
        file: &file,
        file_text: &file_text,
        format,
        address,
        protocol,
        speed,
        reset,
        run,
        erase,
    };
    let mut built = backend.build(&request)?;
    // Flash tools (J-Link Commander, probe-rs download) can block on USB/probe
    // or target attach; bound the job so a hung tool is killed and reported.
    let timeout_ms = params
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .unwrap_or(120_000)
        .clamp(1_000, 3_600_000);
    built["timeoutMs"] = json!(timeout_ms);
    Ok(built)
}

/// Removes temporary files listed in a built flash command (used when
/// `JobManager::start` fails before taking ownership of them).
pub fn cleanup_files(built: &Value) {
    if let Some(list) = built.get("cleanup").and_then(Value::as_array) {
        for item in list {
            if let Some(path) = item.as_str() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn test_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("openidea-flash-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn temp_file(name: &str, content: &[u8]) -> PathBuf {
        let path = test_root().join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn build_for_test(params: &Value) -> Result<Value, (i32, String)> {
        build_command_for_root(&test_root(), params)
    }

    fn args_of(built: &Value) -> Vec<String> {
        built["args"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
    }

    fn repo_targets_dir() -> String {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("targets")
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn probe_rs_elf_builds_download_command() {
        let file = temp_file("app.elf", b"ELF");
        let built = build_for_test(&json!({
            "tool": "probe-rs",
            "file": file.to_string_lossy(),
            "chip": "HC32F460KETA",
            "pack_dirs": [repo_targets_dir()],
            "protocol": "swd",
            "speed": 4000,
            "reset": true,
            "run": true,
            "erase": false
        }))
        .unwrap();
        assert_eq!(built["program"], "probe-rs");
        assert_eq!(built["timeoutMs"], 120_000);
        let args = args_of(&built);
        assert_eq!(args[0], "download");
        assert!(args.contains(&"--chip".to_string()));
        assert!(args.contains(&"HC32F460KETA".to_string()));
        assert!(args.contains(&"--verify".to_string()));
        assert!(args.contains(&"--reset".to_string()));
        assert!(!args.contains(&"--binary-format".to_string()));
        assert!(!args.contains(&"--chip-erase".to_string()));
        assert_eq!(args.last().unwrap(), &file.to_string_lossy());

        // HC32F460 comes from an external target pack; Agent resolves its YAML
        // automatically when the user did not configure one.
        let yaml_pos = args.iter().position(|arg| arg == "--chip-description-path").unwrap();
        let yaml_path = &args[yaml_pos + 1];
        assert!(yaml_path.ends_with("HC32F460-Series.yaml"), "{yaml_path}");
        assert!(std::path::Path::new(yaml_path).is_file(), "{yaml_path}");
    }

    #[test]
    fn probe_rs_maps_stale_jlink_device_alias_to_variant_and_yaml() {
        let file = temp_file("app_alias.elf", b"ELF");
        let built = build_for_test(&json!({
            "tool": "probe-rs",
            "file": file.to_string_lossy(),
            "chip": "HC32F460xE",
            "pack_dirs": [repo_targets_dir()]
        }))
        .unwrap();
        let args = args_of(&built);
        assert!(args.contains(&"HC32F460KETA".to_string()), "{args:?}");
        assert!(!args.contains(&"HC32F460xE".to_string()), "{args:?}");
        let yaml_pos = args.iter().position(|arg| arg == "--chip-description-path").unwrap();
        assert!(args[yaml_pos + 1].ends_with("HC32F460-Series.yaml"));
    }

    #[test]
    fn probe_rs_resolves_ciu32l051_from_external_pack() {
        let file = temp_file("app_ciu32.elf", b"ELF");
        let built = build_for_test(&json!({
            "tool": "probe-rs",
            "file": file.to_string_lossy(),
            "chip": "CIU32L051K8Ux",
            "pack_dirs": [repo_targets_dir()],
            "speed": 1000
        }))
        .unwrap();
        let args = args_of(&built);
        let yaml_pos = args.iter().position(|arg| arg == "--chip-description-path").unwrap();
        let yaml_path = &args[yaml_pos + 1];
        assert!(yaml_path.ends_with("CIU32L0_Series.yaml"), "{yaml_path}");
        assert!(std::path::Path::new(yaml_path).is_file(), "{yaml_path}");
    }

    #[test]
    fn probe_rs_uses_explicit_chip_yaml_over_embedded_description() {
        let file = temp_file("app_explicit.elf", b"ELF");
        let built = build_for_test(&json!({
            "tool": "probe-rs",
            "file": file.to_string_lossy(),
            "chip": "HC32F460KETA",
            "chip_yaml": "custom/chip.yaml"
        }))
        .unwrap();
        let args = args_of(&built);
        let pos = args.iter().position(|arg| arg == "--chip-description-path").unwrap();
        assert_eq!(args[pos + 1], "custom/chip.yaml");
    }

    #[test]
    fn probe_rs_hex_is_passed_without_binary_format_and_honors_options() {
        let file = temp_file("app.hex", b":00000001FF");
        let built = build_for_test(&json!({
            "tool": "probe-rs",
            "file": file.to_string_lossy(),
            "chip": "X",
            "erase": true,
            "reset": false,
            "run": false
        }))
        .unwrap();
        let args = args_of(&built);
        assert!(!args.contains(&"--binary-format".to_string()));
        assert!(!args.contains(&"--reset".to_string()));
        assert!(args.contains(&"--chip-erase".to_string()));

        // probe-rs has one combined --reset flag: either requested option maps
        // to it; requesting both false omits it.
        for (reset, run) in [(true, false), (false, true), (true, true)] {
            let built = build_for_test(&json!({
                "tool": "probe-rs",
                "file": file.to_string_lossy(),
                "chip": "X",
                "reset": reset,
                "run": run
            }))
            .unwrap();
            assert!(
                args_of(&built).contains(&"--reset".to_string()),
                "reset={reset} run={run} should request probe-rs --reset"
            );
        }
    }

    #[test]
    fn probe_rs_bin_requires_and_uses_base_address() {
        let file = temp_file("app.bin", b"BIN");
        let missing = build_for_test(&json!({"tool":"probe-rs","file":file.to_string_lossy(),"chip":"X"}));
        assert!(missing.is_err());
        let built = build_for_test(&json!({
            "tool": "probe-rs",
            "file": file.to_string_lossy(),
            "chip": "X",
            "address": "0x08000000",
            "erase": true,
            "reset": true
        }))
        .unwrap();
        let args = args_of(&built);
        assert!(args.contains(&"bin".to_string()));
        assert!(args.contains(&"0x8000000".to_string()));
        assert!(args.contains(&"--chip-erase".to_string()));
        assert!(args.contains(&"--reset".to_string()));
    }

    #[test]
    fn rejects_unknown_artifact_formats() {
        let file = temp_file("app.txt", b"TXT");
        let result = build_for_test(&json!({"tool":"probe-rs","file":file.to_string_lossy(),"chip":"X"}));
        assert!(result.is_err());
    }

    #[test]
    fn rejects_project_external_artifact_before_command_build() {
        let base = std::env::temp_dir().join(format!(
            "openidea-flash-escape-test-{}",
            std::process::id()
        ));
        let project = base.join("project");
        let other = base.join("other");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let fixture = other.join("fixture.elf");
        std::fs::write(&fixture, b"ELF").unwrap();

        for params in [
            json!({"tool": "probe-rs", "file": "../other/fixture.elf", "chip": "X"}),
            json!({
                "tool": "jlink",
                "file": "../other/fixture.elf",
                "device": "X",
                "jlink_commander": "JLink.exe"
            }),
            json!({
                "tool": "probe-rs",
                "file": fixture.to_string_lossy(),
                "chip": "X"
            }),
        ] {
            let error = build_command_for_root(&project, &params).unwrap_err();
            assert!(
                error.1.contains("outside the project root"),
                "external artifact must fail closed: {error:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn flash_backend_factory_selects_and_rejects_backends() {
        assert_eq!(flash_backend("jlink").unwrap().key(), "jlink");
        assert_eq!(flash_backend("probe-rs").unwrap().key(), "probe-rs");
        let error = flash_backend("openocd").err().unwrap();
        assert_eq!(error.0, -32602);
        assert!(error.1.contains("jlink") && error.1.contains("probe-rs"), "{}", error.1);
    }

    #[test]
    fn jlink_elf_builds_script_and_cleanup() {
        let file = temp_file("app_jlink.elf", b"ELF");
        let gdbserver_name = if cfg!(windows) { "JLinkGDBServerCL.exe" } else { "JLinkGDBServerCL" };
        let commander_name = if cfg!(windows) { "JLink.exe" } else { "JLinkExe" };
        let gdbserver = temp_file(gdbserver_name, b"");
        let commander = file.parent().unwrap().join(commander_name);
        std::fs::write(&commander, b"").unwrap();
        let built = build_for_test(&json!({
            "tool": "jlink",
            "file": file.to_string_lossy(),
            "device": "HC32F460xE",
            "jlink_gdbserver": gdbserver.to_string_lossy(),
            "protocol": "swd",
            "speed": 4000,
            "reset": true,
            "run": true
        }))
        .unwrap();
        assert!(built["program"].as_str().unwrap().ends_with(commander_name));
        let args = args_of(&built);
        assert!(args.contains(&"HC32F460xE".to_string()));
        assert!(args.contains(&"SWD".to_string()));
        let cleanup = built["cleanup"].as_array().unwrap();
        assert_eq!(cleanup.len(), 1);
        let script_path = PathBuf::from(cleanup[0].as_str().unwrap());
        let script = std::fs::read_to_string(&script_path).unwrap();
        let lines: Vec<&str> = script.lines().collect();
        assert_eq!(lines[0], "r");
        assert_eq!(lines[1], "halt");
        assert!(script.contains("loadfile"));
        assert!(lines.contains(&"go"), "{script}");
        assert!(lines.contains(&"exit"), "{script}");
        assert!(!script.contains("connect"), "script must not add a second connect: {script}");
        assert!(!script.contains("si "), "script must not re-select the interface: {script}");
        assert!(args.windows(2).any(|pair| pair[0] == "-CommandFile" && pair[1] == script_path.to_string_lossy()));
        assert!(args.windows(2).any(|pair| pair[0] == "-Device" && pair[1] == "HC32F460xE"));
        let _ = std::fs::remove_file(script_path);
    }

    #[test]
    fn jlink_rejects_unsafe_artifact_path_and_device_fields() {
        for bad in ["bad\npath.elf", "bad\rpath.elf", "bad\"path.elf", "bad\0path.elf"] {
            assert!(validate_jlink_token(bad, "artifact path").is_err(), "accepted {bad:?}");
            assert!(validate_jlink_token(bad, "device").is_err(), "accepted {bad:?}");
        }
        assert!(validate_jlink_token("build/app.elf", "artifact path").is_ok());
        assert!(validate_jlink_token("HC32F460xE", "device").is_ok());

        let file = temp_file("app_jlink_safe.elf", b"ELF");
        for bad_device in ["HC32F460xE\nrun", "HC32F460xE\r\nrun", "HC32F460xE\"run"] {
            let result = build_for_test(&json!({
                "tool": "jlink",
                "file": file.to_string_lossy(),
                "device": bad_device,
                "jlink_commander": "JLink.exe"
            }));
            assert_eq!(result.unwrap_err().0, -32602, "accepted device {bad_device:?}");
        }
    }

    #[test]
    fn jlink_cjtag_flash_uses_jtagconf_and_cjtag_script() {
        let file = temp_file("app_jlink_cjtag.elf", b"ELF");
        let built = build_for_test(&json!({
            "tool": "jlink",
            "file": file.to_string_lossy(),
            "device": "GD32VW553HMQ6",
            "jlink_commander": "JLink.exe",
            "protocol": "cJTAG",
            "speed": 8000,
            "reset": true,
            "run": true
        }))
        .unwrap();
        let args = args_of(&built);
        let if_pos = args.iter().position(|arg| arg == "-If").unwrap();
        assert_eq!(args[if_pos + 1], "cJTAG");
        assert!(args.windows(2).any(|pair| pair[0] == "-JTAGConf" && pair[1] == "-1,-1"), "{args:?}");
        assert!(args.windows(2).any(|pair| pair[0] == "-CommandFile" && pair[1] == built["cleanup"][0].as_str().unwrap()));
        let cleanup = built["cleanup"][0].as_str().unwrap();
        let script = std::fs::read_to_string(cleanup).unwrap();
        assert!(!script.contains("si "), "interface is set by -If CLI: {script}");
        assert!(!script.contains("connect"), "AutoConnect handles attach: {script}");
        assert!(script.lines().any(|line| line == "halt"), "{script}");
        assert!(script.lines().any(|line| line == "go"), "{script}");
        assert!(script.contains("loadfile"));
        let _ = std::fs::remove_file(cleanup);
    }

    #[test]
    fn jlink_script_keeps_standard_pre_flash_compare() {
        let file = temp_file("app_jlink_compare.elf", b"ELF");
        let built = build_for_test(&json!({
            "tool": "jlink",
            "file": file.to_string_lossy(),
            "device": "GD32VW553HMQ6",
            "jlink_commander": "JLink.exe",
            "protocol": "cjtag",
            "speed": 8000
        }))
        .unwrap();
        let cleanup = built["cleanup"][0].as_str().unwrap();
        let script = std::fs::read_to_string(cleanup).unwrap();
        let lines: Vec<&str> = script.lines().collect();
        assert_eq!(lines.first().copied(), Some("r"), "{script}");
        assert_eq!(lines.get(1).copied(), Some("halt"), "{script}");
        assert!(!script.contains("SetCompareMode"), "standard pre-flash compare must not be disabled: {script}");
        assert!(lines.iter().any(|line| line.starts_with("loadfile")), "loadfile missing: {script}");
        let _ = std::fs::remove_file(cleanup);
    }

    #[test]
    fn probe_rs_rejects_cjtag_flash_instead_of_falling_back_to_swd() {
        let file = temp_file("app_probe_cjtag.elf", b"ELF");
        let error = build_for_test(&json!({
            "tool": "probe-rs",
            "file": file.to_string_lossy(),
            "chip": "X",
            "protocol": "cjtag"
        }))
        .unwrap_err();
        assert_eq!(error.0, -32602);
        assert!(error.1.contains("cJTAG") && error.1.contains("J-Link"), "{}", error.1);
    }

    #[test]
    fn jlink_bin_script_uses_loadfile_with_address_and_can_skip_reset_run() {
        let file = temp_file("app_jlink.bin", b"BIN");
        let built = build_for_test(&json!({
            "tool": "jlink",
            "file": file.to_string_lossy(),
            "device": "X",
            "address": 0x08000000u64,
            "jlink_commander": "JLink.exe",
            "erase": true,
            "reset": false,
            "run": false
        }))
        .unwrap();
        let cleanup = built["cleanup"][0].as_str().unwrap();
        let script = std::fs::read_to_string(cleanup).unwrap();
        assert!(script.contains("loadfile"));
        assert!(script.contains(",0x8000000"));
        assert!(script.contains("erase"));
        assert!(!script.lines().any(|line| line == "go"));
        let lines: Vec<&str> = script.lines().collect();
        let load_index = lines.iter().position(|line| line.starts_with("loadfile")).unwrap();
        assert!(!lines[load_index + 1..].iter().any(|line| *line == "r"));
        let _ = std::fs::remove_file(cleanup);
    }
}
