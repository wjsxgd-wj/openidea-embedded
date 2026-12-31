//! Workbench configuration: everything project-specific is either detected
//! from the open project or edited by the user, never hard-coded.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const ELF_PATTERN_WITH_PRESET: &str = "{build_dir}/{preset}/*.elf";
pub const ELF_PATTERN_PLAIN: &str = "{build_dir}/*.elf";
pub const QUICK_COMMANDS_FORMAT: &str = "openidea-embedded-quick-commands";

/// Optional per-breakpoint behavior. Kept in a map keyed by the saved location
/// so existing `debug_breakpoints: Vec<String>` configs migrate without a
/// format break.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BreakpointMeta {
    /// GDB condition expression (`-break-insert -c`).
    pub condition: String,
    /// Literal log message; printed by `silent` + `printf` + `continue`.
    pub log_message: String,
    /// Disabled breakpoints are inserted with `-d` and still listed/marked.
    pub enabled: bool,
}

impl Default for BreakpointMeta {
    fn default() -> Self {
        Self { condition: String::new(), log_message: String::new(), enabled: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickCommand {
    pub name: String,
    pub text: String,
    pub ending: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    /// Active profile/preset used for the next task. When the project defines
    /// CMake `buildPresets` with different names from its configure presets,
    /// this is the build preset; otherwise it is the configure preset.
    pub preset: String,
    /// Optional explicit CMake configure preset (`{configure_preset}`). Empty
    /// means the active `preset` is used for Configure for compatibility.
    pub configure_preset: String,
    /// Preset remembered as the project default (the star in the workbench).
    pub default_preset: String,
    /// Manually entered preset names remembered for this project (detected
    /// CMake presets are supplied separately by project inspection).
    pub saved_presets: Vec<String>,
    /// Recently selected presets (most recent first, shown first in suggestions).
    pub preset_history: Vec<String>,
    /// Target profile name chosen in Config, or a manually typed target/chip name.
    pub target_profile: String,
    /// Recently selected target profile/chip names (most recent first, shown
    /// first in suggestions).
    pub target_history: Vec<String>,
    /// Build toolchain family: "auto" | "arm" | "riscv" | "custom".
    pub toolchain_family: String,
    /// Optional explicit GCC executable path (selected from detection or typed).
    pub toolchain_gcc: String,
    pub build_dir: String,
    pub elf_pattern: String,
    /// Preferred artifact from the detected matches; empty means the first match.
    pub elf_file: String,
    pub configure_cmd: String,
    /// Optional Kconfig task (e.g. RT-Thread `menuconfig`). Empty hides the button.
    pub menuconfig_cmd: String,
    /// Optional static-analysis command (for example cppcheck/clang-tidy with
    /// GCC-style `file:line: message` output). Empty hides the Analyze button.
    pub analyze_cmd: String,
    pub build_cmd: String,
    pub rebuild_cmd: String,
    pub clean_cmd: String,
    /// Custom flash command used by the "command" method (legacy projects).
    pub flash_cmd: String,
    /// Flash method: "command" | "auto" | "jlink" | "probe-rs".
    /// "auto" follows `debug_backend`; default "command" keeps existing projects
    /// on their configured script/target unchanged.
    pub flash_backend: String,
    /// Preferred flash artifact relative to the project; empty uses the Debug
    /// ELF selection. Supports .elf, .hex and .bin.
    pub flash_file: String,
    /// Load address for .bin artifacts (for example 0x08000000).
    pub flash_address: String,
    /// Erase the whole chip before programming.
    pub flash_erase: bool,
    /// Reset the target after programming.
    pub flash_reset: bool,
    /// Run after programming (J-Link `g`, probe-rs reset/run).
    pub flash_run: bool,
    /// Program used for "detect probe" (`<program> list`).
    pub probe_rs_program: String,
    pub serial_port: String,
    pub serial_baud: u32,
    /// Recently committed serial baud rates (custom values offered in the ▾ menu).
    pub serial_baud_history: Vec<u32>,
    /// `mcu-tools.toml` project metadata defaults have been applied once. Once
    /// true, later loads never overwrite saved user choices (including values
    /// that happen to equal the built-in defaults).
    pub mcu_tools_prefilled: bool,
    /// Serial data bits: 5 | 6 | 7 | 8 (default 8).
    pub serial_data_bits: u8,
    /// Serial parity: "none" | "even" | "odd".
    pub serial_parity: String,
    /// Serial stop bits: "1" | "2".
    pub serial_stop_bits: String,
    /// Serial flow control: "none" | "software" (XON/XOFF) | "hardware" (RTS/CTS).
    pub serial_flow_control: String,
    /// Assert DTR on open (some boards use DTR for reset/boot; default true).
    pub serial_dtr: bool,
    /// Assert RTS on open when hardware flow control is off (default true).
    pub serial_rts: bool,
    /// Appended to every line sent to the serial port: "\r\n", "\n", "\r" or "".
    pub serial_line_ending: String,
    /// Minimum gap between queued serial TX payloads, in milliseconds.
    /// Back-to-back quick commands otherwise overrun some MCU UART/line buffers.
    pub serial_command_gap_ms: u32,
    /// Wait for this much RX silence before sending the next queued payload.
    /// Prevents sending while the MCU is still printing/echoing and may be
    /// unable to service its UART receive interrupt.
    pub serial_idle_ms: u32,
    /// Where the serial pane sits inside the Embedded page: "right" | "bottom" | "tab".
    pub serial_position: String,
    /// Automatically retry opening the serial port after an unexpected
    /// disconnect (USB-CDC reset, cable replug). Manual Disconnect never retries.
    pub serial_auto_reconnect: bool,
    /// Show the quick-command column next to the serial terminal.
    pub serial_quick_visible: bool,
    /// User-defined serial quick commands; `ending` is "CRLF" | "LF" | "NONE".
    pub serial_quick_commands: Vec<QuickCommand>,
    /// In-plugin debugging backend: "jlink" (J-Link GDBServer) | "probe-rs".
    pub debug_backend: String,
    pub jlink_device: String,
    pub jlink_gdbserver: String,
    pub probe_rs_chip: String,
    pub probe_rs_chip_yaml: String,
    pub debug_protocol: String,
    /// SWD/JTAG speed in kHz.
    pub debug_speed: u32,
    /// GDB server port; 0 auto-picks a free loopback port (preferring 2331 J-Link, 1337 probe-rs).
    pub debug_port: u32,
    pub gdb_path: String,
    /// Build before starting a debug session (Build → Refresh ELF → Debug).
    pub debug_build_before_start: bool,
    /// Download the ELF before debugging.
    pub debug_load: bool,
    /// Reset and halt the core when the debugger attaches.
    pub debug_reset_halt: bool,
    /// After attaching/loading, set a temporary breakpoint at main and continue.
    pub debug_run_to_main: bool,
    /// GDB breakpoint locations saved per project ("main", "src/main.c:75").
    /// Applied before the first continue, so breakpoints added before debugging work.
    pub debug_breakpoints: Vec<String>,
    /// Conditions / log messages / enabled flags keyed by breakpoint location.
    pub debug_breakpoint_meta: BTreeMap<String, BreakpointMeta>,
    /// Watch expressions evaluated when the target is paused.
    pub debug_watch: Vec<String>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            preset: String::new(),
            configure_preset: String::new(),
            default_preset: String::new(),
            saved_presets: Vec::new(),
            preset_history: Vec::new(),
            target_profile: String::new(),
            target_history: Vec::new(),
            toolchain_family: "auto".into(),
            toolchain_gcc: String::new(),
            build_dir: "build".into(),
            elf_pattern: ELF_PATTERN_PLAIN.into(),
            elf_file: String::new(),
            configure_cmd: "cmake -S . -B {build_dir}".into(),
            menuconfig_cmd: String::new(),
            analyze_cmd: String::new(),
            build_cmd: "cmake --build {build_dir}".into(),
            rebuild_cmd: "cmake --build {build_dir} --clean-first".into(),
            clean_cmd: "cmake --build {build_dir} --target clean".into(),
            flash_cmd: "cmake --build {build_dir} --target flash".into(),
            flash_backend: "command".into(),
            flash_file: String::new(),
            flash_address: String::new(),
            flash_erase: false,
            flash_reset: true,
            flash_run: true,
            probe_rs_program: "probe-rs".into(),
            serial_port: String::new(),
            serial_baud: 115200,
            serial_baud_history: Vec::new(),
            mcu_tools_prefilled: false,
            serial_data_bits: 8,
            serial_parity: "none".into(),
            serial_stop_bits: "1".into(),
            serial_flow_control: "none".into(),
            serial_dtr: true,
            serial_rts: true,
            serial_line_ending: "\r\n".into(),
            serial_command_gap_ms: 60,
            serial_idle_ms: 50,
            serial_position: "right".into(),
            serial_auto_reconnect: false,
            serial_quick_visible: true,
            serial_quick_commands: Vec::new(),
            debug_backend: "jlink".into(),
            jlink_device: String::new(),
            jlink_gdbserver: String::new(),
            probe_rs_chip: String::new(),
            probe_rs_chip_yaml: String::new(),
            debug_protocol: "swd".into(),
            debug_speed: 8000,
            debug_port: 0,
            gdb_path: "arm-none-eabi-gdb".into(),
            debug_build_before_start: false,
            debug_load: true,
            debug_reset_halt: true,
            debug_run_to_main: true,
            debug_breakpoints: Vec::new(),
            debug_breakpoint_meta: BTreeMap::new(),
            debug_watch: Vec::new(),
        }
    }
}

/// Preset-based CMake templates used when the project has `CMakePresets.json` presets.
pub fn preset_commands() -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    (
        "cmake --preset {preset}",
        "cmake --build --preset {preset}",
        "cmake --build --preset {preset} --clean-first",
        "cmake --build --preset {preset} --target clean",
        "cmake --build --preset {preset} --target flash",
    )
}

fn plain_commands() -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    (
        "cmake -S . -B {build_dir}",
        "cmake --build {build_dir}",
        "cmake --build {build_dir} --clean-first",
        "cmake --build {build_dir} --target clean",
        "cmake --build {build_dir} --target flash",
    )
}

/// Returns the configured commands clamped to sane values (called on every save).
pub fn sanitize(mut config: ProjectConfig) -> ProjectConfig {
    let clean = |s: String, max: usize| s.trim().chars().take(max).collect::<String>();
    config.preset = clean(config.preset, 128);
    config.configure_preset = clean(config.configure_preset, 128);
    config.default_preset = clean(config.default_preset, 128);
    let saved_presets = std::mem::take(&mut config.saved_presets);
    config.saved_presets = saved_presets
        .into_iter()
        .map(|name| clean(name, 128))
        .filter(|name| !name.is_empty())
        .fold(Vec::new(), |mut acc, name| {
            if acc.len() < 32 && !acc.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&name)) {
                acc.push(name);
            }
            acc
        });
    let mut preset_history = Vec::new();
    for value in std::mem::take(&mut config.preset_history) {
        let name = clean(value, 128);
        if !name.is_empty()
            && preset_history.len() < 16
            && !preset_history
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&name))
        {
            preset_history.push(name);
        }
    }
    config.preset_history = preset_history;
    config.target_profile = clean(config.target_profile, 200);
    let mut target_history = Vec::new();
    for value in std::mem::take(&mut config.target_history) {
        let name = clean(value, 200);
        if !name.is_empty()
            && target_history.len() < 16
            && !target_history
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&name))
        {
            target_history.push(name);
        }
    }
    config.target_history = target_history;
    config.toolchain_family = match config.toolchain_family.trim().to_ascii_lowercase().as_str() {
        "arm" => "arm".into(),
        "riscv" | "risc-v" => "riscv".into(),
        "custom" => "custom".into(),
        _ => "auto".into(),
    };
    config.toolchain_gcc = clean(config.toolchain_gcc, 500);
    config.build_dir = clean(config.build_dir, 260);
    config.elf_file = clean(config.elf_file, 500);
    if config.build_dir.is_empty() {
        config.build_dir = "build".into();
    }
    config.elf_pattern = clean(config.elf_pattern, 260);
    for command in [
        &mut config.configure_cmd,
        &mut config.menuconfig_cmd,
        &mut config.analyze_cmd,
        &mut config.build_cmd,
        &mut config.rebuild_cmd,
        &mut config.clean_cmd,
        &mut config.flash_cmd,
    ] {
        *command = clean(std::mem::take(command), 1000);
    }
    config.flash_backend = match config.flash_backend.trim().to_ascii_lowercase().as_str() {
        "auto" => "auto".into(),
        "jlink" => "jlink".into(),
        "probe-rs" | "probers" => "probe-rs".into(),
        _ => "command".into(),
    };
    config.flash_file = clean(config.flash_file, 500);
    config.flash_address = clean(config.flash_address, 32);
    config.probe_rs_program = clean(config.probe_rs_program, 260);
    if config.probe_rs_program.is_empty() {
        config.probe_rs_program = "probe-rs".into();
    }
    config.serial_port = clean(config.serial_port, 64);
    config.serial_baud = config.serial_baud.clamp(300, 4_000_000);
    let mut baud_history = Vec::new();
    for value in std::mem::take(&mut config.serial_baud_history) {
        if (300..=4_000_000).contains(&value) && !baud_history.contains(&value) && baud_history.len() < 32 {
            baud_history.push(value);
        }
    }
    baud_history.retain(|value| *value != config.serial_baud);
    baud_history.insert(0, config.serial_baud);
    baud_history.truncate(32);
    config.serial_baud_history = baud_history;
    config.serial_data_bits = match config.serial_data_bits {
        5..=8 => config.serial_data_bits,
        _ => 8,
    };
    config.serial_parity = match config.serial_parity.trim().to_ascii_lowercase().as_str() {
        "even" => "even".into(),
        "odd" => "odd".into(),
        _ => "none".into(),
    };
    config.serial_stop_bits = match config.serial_stop_bits.trim().to_ascii_lowercase().as_str() {
        "2" | "2.0" | "two" => "2".into(),
        _ => "1".into(),
    };
    config.serial_flow_control = match config.serial_flow_control.trim().to_ascii_lowercase().as_str() {
        "software" | "xonxoff" | "x_on_xoff" => "software".into(),
        "hardware" | "rtscts" | "rts_cts" => "hardware".into(),
        _ => "none".into(),
    };
    config.serial_command_gap_ms = config.serial_command_gap_ms.min(5000);
    config.serial_idle_ms = config.serial_idle_ms.min(5000);
    config.serial_line_ending = match config.serial_line_ending.as_str() {
        "\\n" | "\n" => "\n".into(),
        "\\r" | "\r" => "\r".into(),
        "" => String::new(),
        _ => "\r\n".into(),
    };
    config.serial_position = match config.serial_position.as_str() {
        "bottom" => "bottom".into(),
        "tab" => "tab".into(),
        _ => "right".into(),
    };
    config.serial_quick_commands = config
        .serial_quick_commands
        .into_iter()
        .take(64)
        .map(|command| QuickCommand {
            name: clean(command.name, 64),
            text: clean(command.text, 500),
            ending: match command.ending.as_str() {
                "LF" => "LF".into(),
                "NONE" => "NONE".into(),
                _ => "CRLF".into(),
            },
        })
        .filter(|command| !command.text.is_empty() || !command.name.is_empty())
        .collect();
    config.debug_backend = if config.debug_backend.eq_ignore_ascii_case("probe-rs") {
        "probe-rs".into()
    } else {
        "jlink".into()
    };
    config.jlink_device = clean(config.jlink_device, 128);
    config.jlink_gdbserver = clean(config.jlink_gdbserver, 400);
    config.probe_rs_chip = clean(config.probe_rs_chip, 128);
    config.probe_rs_chip_yaml = clean(config.probe_rs_chip_yaml, 400);
    config.debug_protocol = match config.debug_protocol.trim().to_ascii_lowercase().as_str() {
        "jtag" => "jtag".into(),
        "cjtag" | "cjt" => "cjtag".into(),
        _ => "swd".into(),
    };
    config.debug_speed = config.debug_speed.clamp(100, 50_000);
    config.debug_port = if (1024..=65_535).contains(&config.debug_port) { config.debug_port } else { 0 };
    config.gdb_path = clean(config.gdb_path, 400);
    if config.gdb_path.is_empty() {
        config.gdb_path = "arm-none-eabi-gdb".into();
    }
    config.debug_breakpoints = config
        .debug_breakpoints
        .into_iter()
        .map(|s| s.trim().chars().take(200).collect::<String>())
        .filter(|s| !s.is_empty())
        .fold(Vec::new(), |mut acc, item| {
            if !acc.contains(&item) && acc.len() < 64 {
                acc.push(item);
            }
            acc
        });
    let locations = config.debug_breakpoints.clone();
    config.debug_breakpoint_meta.retain(|location, _| locations.contains(location));
    for meta in config.debug_breakpoint_meta.values_mut() {
        meta.condition = meta.condition.trim().chars().take(200).collect::<String>();
        meta.log_message = meta.log_message.trim().chars().take(300).collect::<String>();
    }
    config.debug_watch = config
        .debug_watch
        .into_iter()
        .map(|expr| expr.trim().chars().take(200).collect::<String>())
        .filter(|expr| !expr.is_empty())
        .fold(Vec::new(), |mut acc, item| {
            if !acc.contains(&item) && acc.len() < 32 {
                acc.push(item);
            }
            acc
        });
    config
}

/// Serial quick commands JSON export shared between projects/workspaces.
pub fn export_quick_commands_json(commands: &[QuickCommand]) -> String {
    let sanitized = sanitize(ProjectConfig {
        serial_quick_commands: commands.to_vec(),
        ..Default::default()
    })
    .serial_quick_commands;
    serde_json::to_string_pretty(&serde_json::json!({
        "format": QUICK_COMMANDS_FORMAT,
        "version": 1,
        "commands": sanitized,
    }))
    .unwrap_or_else(|_| "{}".into())
}

/// Parses an exported/pasted quick-command document and merges it into the
/// current list. Entries with the same text+ending are skipped (re-import is
/// idempotent); the combined list stays within the 64-item config limit.
/// Returns `(merged, added, skipped)`.
pub fn merge_quick_commands(
    current: &[QuickCommand],
    text: &str,
) -> Result<(Vec<QuickCommand>, usize, usize), String> {
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("Import text is empty".into());
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|error| format!("Invalid quick-command JSON: {error}"))?;
    let items = match &value {
        Value::Array(items) => items.clone(),
        Value::Object(map) => {
            if let Some(format) = map.get("format").and_then(Value::as_str)
                && format != QUICK_COMMANDS_FORMAT
            {
                return Err(format!(
                    "Unsupported quick-command format `{format}` (expected `{QUICK_COMMANDS_FORMAT}`)"
                ));
            }
            if let Some(version) = map.get("version").and_then(Value::as_u64)
                && version > 1
            {
                return Err(format!("Unsupported quick-command version {version}"));
            }
            map.get("commands")
                .and_then(Value::as_array)
                .cloned()
                .ok_or("JSON object has no `commands` array")?
        }
        _ => return Err("Quick-command JSON must be an array or an object with `commands`".into()),
    };
    let clean = |s: &str, max: usize| s.trim().chars().take(max).collect::<String>();
    let sanitized: Vec<QuickCommand> = items
        .into_iter()
        .take(4096)
        .filter_map(|item| {
            let object = item.as_object()?;
            let text = clean(object.get("text")?.as_str()?, 500);
            if text.is_empty() {
                return None;
            }
            let name = clean(object.get("name").and_then(Value::as_str).unwrap_or(""), 64);
            let ending = match object.get("ending").and_then(Value::as_str).unwrap_or("CRLF") {
                "LF" => "LF",
                "NONE" => "NONE",
                _ => "CRLF",
            };
            Some(QuickCommand { name, text, ending: ending.to_string() })
        })
        .collect();
    let mut merged = current.to_vec();
    let mut added = 0usize;
    let mut skipped = 0usize;
    for command in sanitized {
        if merged
            .iter()
            .any(|existing| existing.text == command.text && existing.ending == command.ending)
        {
            skipped += 1;
        } else if merged.len() >= 64 {
            skipped += 1;
        } else {
            merged.push(command);
            added += 1;
        }
    }
    Ok((merged, added, skipped))
}

/// Fills a fresh (or untouched) configuration with what was detected in the
/// project. Templates the user already changed are never overwritten.
pub fn apply_detected(mut config: ProjectConfig, detected: &Value, has_kconfig: bool) -> ProjectConfig {
    let presets: Vec<String> = detected["presets"]
        .as_array()
        .map(|items| items.iter().filter_map(|p| p["name"].as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let active = detected["activeProfile"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let build_presets = detected["buildPresets"].as_array().cloned().unwrap_or_default();
    let build_names: Vec<String> = build_presets
        .iter()
        .filter_map(|preset| preset["name"].as_str().map(str::to_owned))
        .collect();
    // A project whose build presets have names different from its configure
    // presets (e.g. one configure preset `default` + build presets
    // `all`/`dtrx`/`dttx`) uses build presets as selectable profiles and keeps
    // the configure preset separately in `configure_preset`.
    let use_build_profiles = !build_names.is_empty()
        && (build_names.iter().any(|name| !presets.iter().any(|known| known == name))
            || (presets.len() == 1 && build_names.len() > 1));
    let profiles: Vec<String> = if use_build_profiles { build_names.clone() } else { presets.clone() };
    let has_presets = !profiles.is_empty();

    if has_presets {
        let pick = active
            .filter(|profile| profiles.iter().any(|known| known == profile))
            .unwrap_or_else(|| profiles[0].clone());
        if config.default_preset.is_empty() || !profiles.contains(&config.default_preset) {
            config.default_preset = pick.clone();
        }
        if config.preset.is_empty() || !profiles.contains(&config.preset) {
            config.preset = config.default_preset.clone();
        }
        if config.elf_pattern == ELF_PATTERN_PLAIN {
            config.elf_pattern = ELF_PATTERN_WITH_PRESET.into();
        }
        let defaults = ProjectConfig::default();
        let (configure, build, rebuild, clean, flash) = preset_commands();
        if use_build_profiles {
            let configure_name = build_presets
                .iter()
                .find(|preset| preset["name"].as_str() == Some(config.preset.as_str()))
                .and_then(|preset| preset["configurePreset"].as_str())
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .or_else(|| presets.first().cloned())
                .unwrap_or_default();
            if config.configure_preset.is_empty() || !presets.iter().any(|known| known == &config.configure_preset) {
                config.configure_preset = configure_name;
            }
            if config.configure_cmd == defaults.configure_cmd || config.configure_cmd == "cmake --preset {preset}" {
                config.configure_cmd = "cmake --preset {configure_preset}".into();
            }
        } else if config.configure_cmd == defaults.configure_cmd {
            config.configure_cmd = configure.into();
        }
        if config.build_cmd == defaults.build_cmd {
            config.build_cmd = build.into();
        }
        if config.rebuild_cmd == defaults.rebuild_cmd {
            config.rebuild_cmd = rebuild.into();
        }
        if config.clean_cmd == defaults.clean_cmd {
            config.clean_cmd = clean.into();
        }
        if config.flash_cmd == defaults.flash_cmd {
            config.flash_cmd = flash.into();
        }
    } else {
        let (configure, build, rebuild, clean, flash) = plain_commands();
        let defaults = ProjectConfig::default();
        if config.configure_cmd == defaults.configure_cmd {
            config.configure_cmd = configure.into();
        }
        if config.build_cmd == defaults.build_cmd {
            config.build_cmd = build.into();
        }
        if config.rebuild_cmd == defaults.rebuild_cmd {
            config.rebuild_cmd = rebuild.into();
        }
        if config.clean_cmd == defaults.clean_cmd {
            config.clean_cmd = clean.into();
        }
        if config.flash_cmd == defaults.flash_cmd {
            config.flash_cmd = flash.into();
        }
    }

    // Optional hints from a companion `mcu-tools.toml`, when present.
    if let Some(dir) = detected["mcuTools"]["buildDir"].as_str().filter(|s| !s.is_empty())
        && config.build_dir == "build"
    {
        config.build_dir = dir.to_owned();
    }
    if let Some(pattern) = detected["mcuTools"]["elfPattern"]
        .as_str()
        .filter(|s| !s.is_empty() && is_safe_project_path(s))
        && matches!(config.elf_pattern.as_str(), ELF_PATTERN_PLAIN | ELF_PATTERN_WITH_PRESET)
    {
        config.elf_pattern = pattern.to_owned();
    }

    // Optional project-level debug/flash metadata in `mcu-tools.toml`. These
    // are loops/generic defaults (no chip hardcoding); user-edited values that
    // differ from the defaults are preserved.
    let mcu = &detected["mcuTools"];
    let mcu_defaults = ProjectConfig::default();
    if config.debug_backend == "jlink"
        && let Some(backend) = mcu["debugBackend"].as_str().map(|s| s.trim().to_ascii_lowercase())
        && backend == "probe-rs"
    {
        config.debug_backend = "probe-rs".into();
    }
    if config.jlink_device.is_empty()
        && let Some(device) = mcu["debugDevice"].as_str().map(str::trim).filter(|s| !s.is_empty())
    {
        config.jlink_device = device.to_owned();
    }
    if config.probe_rs_chip.is_empty()
        && let Some(chip) = mcu["debugProbeRsChip"].as_str().map(str::trim).filter(|s| !s.is_empty())
    {
        config.probe_rs_chip = chip.to_owned();
    }
    if config.debug_protocol == mcu_defaults.debug_protocol
        && let Some(protocol) = mcu["debugProtocol"].as_str().map(|s| s.trim().to_ascii_lowercase())
    {
        config.debug_protocol = match protocol.as_str() {
            "jtag" => "jtag".into(),
            "cjtag" | "cjt" => "cjtag".into(),
            "swd" => "swd".into(),
            _ => config.debug_protocol,
        };
    }
    if config.debug_speed == mcu_defaults.debug_speed
        && let Some(speed) = mcu["debugSpeed"].as_u64()
    {
        config.debug_speed = speed.clamp(100, 50_000) as u32;
    }
    if config.flash_backend == mcu_defaults.flash_backend
        && let Some(backend) = mcu["flashBackend"].as_str().map(|s| s.trim().to_ascii_lowercase())
    {
        config.flash_backend = match backend.as_str() {
            "auto" => "auto".into(),
            "jlink" => "jlink".into(),
            "probe-rs" | "probers" => "probe-rs".into(),
            "command" | "cmake" => "command".into(),
            _ => config.flash_backend,
        };
    }
    if config.flash_file.is_empty()
        && let Some(file) = mcu["flashFile"].as_str().map(str::trim).filter(|s| !s.is_empty() && is_safe_project_path(s))
    {
        config.flash_file = file.to_owned();
    }
    if config.flash_address.is_empty()
        && let Some(address) = mcu["flashAddress"].as_str().map(str::trim).filter(|s| !s.is_empty())
    {
        config.flash_address = address.to_owned();
    }
    if config.flash_erase == mcu_defaults.flash_erase
        && let Some(erase) = mcu["flashErase"].as_bool()
    {
        config.flash_erase = erase;
    }
    if config.flash_reset == mcu_defaults.flash_reset
        && let Some(reset) = mcu["flashReset"].as_bool()
    {
        config.flash_reset = reset;
    }
    if config.flash_run == mcu_defaults.flash_run
        && let Some(run) = mcu["flashRun"].as_bool()
    {
        config.flash_run = run;
    }

    // A Kconfig file at the project root suggests a `menuconfig` build target.
    // Without presets the plain CMake form is used; the user can edit or clear it.
    if has_kconfig && config.menuconfig_cmd.is_empty() {
        config.menuconfig_cmd = if has_presets {
            "cmake --build --preset {preset} --target menuconfig".into()
        } else {
            "cmake --build {build_dir} --target menuconfig".into()
        };
    }

    // Debug defaults guessed from .vscode/launch.json, mcu-tools.toml and the
    // project's own probe-rs chip description (all optional).
    let hints = &detected["debugHints"];
    let text = |key: &str| hints.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_owned);
    let backend_hint = text("launchBackend")
        .or_else(|| text("mcuDebugBackend"))
        .or_else(|| mcu["debugBackend"].as_str().map(str::to_owned));
    if config.debug_backend == "jlink"
        && backend_hint.as_deref() == Some("probe-rs")
    {
        config.debug_backend = "probe-rs".into();
    }
    if config.jlink_device.is_empty() {
        if let Some(device) = text("launchDevice") {
            config.jlink_device = device;
        }
    }
    if config.jlink_gdbserver.is_empty() {
        if let Some(path) = text("jlinkGdbserver") {
            config.jlink_gdbserver = path;
        }
    }
    if config.probe_rs_chip.is_empty() {
        if let Some(chip) = text("probeRsChip") {
            config.probe_rs_chip = chip;
        }
    }
    if config.probe_rs_chip_yaml.is_empty() {
        if let Some(yaml) = text("probeRsChipYaml") {
            config.probe_rs_chip_yaml = yaml;
        }
    }
    config
}

/// Fills metadata-derived fields that are currently empty without touching any
/// explicit user choices (such as an explicitly selected SWD protocol or a
/// manually edited device). Used on later project inspections after a plugin
/// reinstall or storage reset has left only empty fields behind.
///
/// When every target identity field is empty the state was clearly reset (for
/// example by a plugin reinstall), so the remaining protocol/speed/flash
/// metadata is restored in the same pass. If only one field is empty, only
/// that field is filled; explicit choices in the other fields stay untouched.
pub fn fill_empty_mcu_metadata(config: &mut ProjectConfig, detected: &Value) -> bool {
    let mcu = &detected["mcuTools"];
    if !mcu.is_object() || mcu.get("present").and_then(Value::as_bool) == Some(false) {
        return false;
    }
    let target_was_empty = config.target_profile.trim().is_empty();
    let jlink_was_empty = config.jlink_device.trim().is_empty();
    let chip_was_empty = config.probe_rs_chip.trim().is_empty();
    let all_identity_empty = target_was_empty && jlink_was_empty && chip_was_empty;
    let mut filled_any = false;
    if target_was_empty
        && let Some(device) = mcu["debugDevice"].as_str().map(str::trim).filter(|s| !s.is_empty())
    {
        config.target_profile = device.to_owned();
        filled_any = true;
    }
    if jlink_was_empty
        && let Some(device) = mcu["debugDevice"].as_str().map(str::trim).filter(|s| !s.is_empty())
    {
        config.jlink_device = device.to_owned();
        filled_any = true;
    }
    if chip_was_empty
        && let Some(chip) = mcu["debugProbeRsChip"].as_str().map(str::trim).filter(|s| !s.is_empty())
    {
        config.probe_rs_chip = chip.to_owned();
        filled_any = true;
    }
    // Only a complete loss of target identity fields triggers full metadata
    // recovery. A partially empty config (for example probe_rs_chip empty while
    // J-Link target/device and an explicit SWD protocol are set) must not have
    // its explicit protocol/speed/flash settings overwritten.
    let recovered = all_identity_empty && filled_any;
    if recovered {
        if let Some(protocol) = mcu["debugProtocol"].as_str().map(|s| s.trim().to_ascii_lowercase()) {
            config.debug_protocol = match protocol.as_str() {
                "jtag" => "jtag".into(),
                "cjtag" | "cjt" => "cjtag".into(),
                "swd" => "swd".into(),
                _ => config.debug_protocol.clone(),
            };
        }
        if let Some(speed) = mcu["debugSpeed"].as_u64() {
            config.debug_speed = speed.clamp(100, 50_000) as u32;
        }
        if let Some(backend) = mcu["flashBackend"].as_str().map(|s| s.trim().to_ascii_lowercase()) {
            config.flash_backend = match backend.as_str() {
                "auto" => "auto".into(),
                "jlink" => "jlink".into(),
                "probe-rs" | "probers" => "probe-rs".into(),
                "command" | "cmake" => "command".into(),
                _ => config.flash_backend.clone(),
            };
        }
        if let Some(file) = mcu["flashFile"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && is_safe_project_path(s))
        {
            config.flash_file = file.to_owned();
        }
        if let Some(address) = mcu["flashAddress"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            config.flash_address = address.to_owned();
        }
        if let Some(erase) = mcu["flashErase"].as_bool() {
            config.flash_erase = erase;
        }
        if let Some(reset) = mcu["flashReset"].as_bool() {
            config.flash_reset = reset;
        }
        if let Some(run) = mcu["flashRun"].as_bool() {
            config.flash_run = run;
        }
        config.mcu_tools_prefilled = true;
    }
    recovered
}

/// Explicitly applies all project `mcu-tools.toml` debug/flash/build metadata.
/// Used only when the user clicks **Apply project metadata**; unlike the
/// first-run prefill this intentionally overwrites the matching fields.
pub fn apply_mcu_tools_metadata(mut config: ProjectConfig, detected: &Value) -> ProjectConfig {
    let mcu = &detected["mcuTools"];
    if !mcu.is_object() || mcu.get("present").and_then(Value::as_bool) == Some(false) {
        return config;
    }
    if let Some(dir) = mcu["buildDir"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        config.build_dir = dir.to_owned();
    }
    if let Some(pattern) = mcu["elfPattern"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && is_safe_project_path(s))
    {
        config.elf_pattern = pattern.to_owned();
    }
    if let Some(backend) = mcu["debugBackend"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        config.debug_backend = if backend.eq_ignore_ascii_case("probe-rs") {
            "probe-rs".into()
        } else {
            "jlink".into()
        };
    }
    if let Some(device) = mcu["debugDevice"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        config.jlink_device = device.to_owned();
        config.target_profile = device.to_owned();
    }
    if let Some(chip) = mcu["debugProbeRsChip"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        config.probe_rs_chip = chip.to_owned();
    }
    if let Some(protocol) = mcu["debugProtocol"].as_str().map(|s| s.trim().to_ascii_lowercase()) {
        config.debug_protocol = match protocol.as_str() {
            "jtag" => "jtag".into(),
            "cjtag" | "cjt" => "cjtag".into(),
            "swd" => "swd".into(),
            _ => config.debug_protocol,
        };
    }
    if let Some(speed) = mcu["debugSpeed"].as_u64() {
        config.debug_speed = speed.clamp(100, 50_000) as u32;
    }
    if let Some(backend) = mcu["flashBackend"].as_str().map(|s| s.trim().to_ascii_lowercase()) {
        config.flash_backend = match backend.as_str() {
            "auto" => "auto".into(),
            "jlink" => "jlink".into(),
            "probe-rs" | "probers" => "probe-rs".into(),
            "command" | "cmake" => "command".into(),
            _ => config.flash_backend,
        };
    }
    if let Some(file) = mcu["flashFile"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && is_safe_project_path(s))
    {
        config.flash_file = file.to_owned();
    }
    if let Some(address) = mcu["flashAddress"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        config.flash_address = address.to_owned();
    }
    if let Some(erase) = mcu["flashErase"].as_bool() {
        config.flash_erase = erase;
    }
    if let Some(reset) = mcu["flashReset"].as_bool() {
        config.flash_reset = reset;
    }
    if let Some(run) = mcu["flashRun"].as_bool() {
        config.flash_run = run;
    }
    config.mcu_tools_prefilled = true;
    config
}

/// Replaces `{name}` placeholders in a single pass (inserted values are never
/// scanned again for placeholders).
pub fn substitute(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(close) = after.find('}') {
            let name = &after[..close];
            if let Some((_, value)) = vars.iter().find(|(key, _)| *key == name) {
                out.push_str(value);
                rest = &after[close + 1..];
                continue;
            }
            out.push('{');
            rest = after;
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Splits a command line into argv. Single and double quotes group words; there
/// is no shell expansion (programs are started directly).
pub fn split_command(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for ch in line.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
                started = true;
            }
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                started = true;
            }
            None if ch.is_whitespace() => {
                if started || !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            None => {
                current.push(ch);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err(format!("Unterminated quote in command: {line}"));
    }
    if started || !current.is_empty() {
        words.push(current);
    }
    Ok(words)
}

/// Expands placeholders and splits into `(program, args)` for `job.start`.
///
/// The template is split into words **before** values are substituted, so a
/// value taken from project data (for example a CMake preset name containing
/// spaces and quotes) always stays inside a single argument and can never add
/// extra arguments.
pub fn build_command(template: &str, vars: &[(&str, &str)]) -> Result<(String, Vec<String>), String> {
    let mut words: Vec<String> = split_command(template.trim())?
        .into_iter()
        .map(|word| substitute(&word, vars))
        .collect();
    if words.is_empty() {
        return Err("Command is empty; fill it in under Project configuration".to_string());
    }
    let program = words.remove(0);
    Ok((program, words))
}

/// Build-directory wildcard used to list .elf/.hex/.bin artifacts next to the
/// configured ELF pattern (for example `build/SS10/*.elf` -> `build/SS10/*`).
pub fn artifact_pattern_of(config: &ProjectConfig) -> String {
    let elf = elf_pattern_of(config);
    match elf.rsplit_once('/') {
        Some((directory, _)) if !directory.is_empty() => format!("{directory}/*"),
        _ => "*".into(),
    }
}

/// Returns the Agent-native flash backend selected by the configuration, or
/// `None` when the custom flash command should be used.
pub fn native_flash_tool(config: &ProjectConfig) -> Option<&'static str> {
    match config.flash_backend.as_str() {
        "jlink" => Some("jlink"),
        "probe-rs" => Some("probe-rs"),
        "auto" => Some(if config.debug_backend == "probe-rs" { "probe-rs" } else { "jlink" }),
        _ => None,
    }
}

/// Project configuration must never point Debug/Flash at files outside the
/// project root. Absolute paths, drive-prefixed paths, control characters and
/// `..` path segments are rejected; the Agent repeats the check canonically
/// (including symlinks) before building any debug or flash command.
pub fn is_safe_project_path(raw: &str) -> bool {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() {
        return true;
    }
    if normalized.chars().any(char::is_control) {
        return false;
    }
    if normalized.starts_with('/') || normalized.as_bytes().get(1) == Some(&b':') {
        return false;
    }
    !normalized.split('/').any(|part| part == "..")
}

/// Effective configure preset: explicit `configure_preset` when set, else the
/// active preset (backwards compatible with same-name configure/build presets).
pub fn effective_configure_preset(config: &ProjectConfig) -> &str {
    let explicit = config.configure_preset.trim();
    if explicit.is_empty() { config.preset.as_str() } else { explicit }
}

/// Resolves the configured ELF pattern into a project-relative path pattern.
pub fn elf_pattern_of(config: &ProjectConfig) -> String {
    let configure_preset = effective_configure_preset(config);
    substitute(
        &config.elf_pattern,
        &[
            ("build_dir", config.build_dir.as_str()),
            ("preset", config.preset.as_str()),
            ("configure_preset", configure_preset),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn build_presets_use_separate_configure_preset() {
        let detected = json!({
            "presets": [{"name": "default"}],
            "buildPresets": [
                {"name": "all", "configurePreset": "default"},
                {"name": "dtrx", "configurePreset": "default", "targets": ["AiReady_DTRX"]},
                {"name": "dttx", "configurePreset": "default", "targets": ["AiReady_DTTX"]}
            ],
            "mcuTools": {"buildDir": "build", "elfPattern": "{build_dir}/*/AiReady_*.elf"}
        });
        let config = apply_detected(ProjectConfig::default(), &detected, false);
        assert_eq!(config.preset, "all");
        assert_eq!(config.default_preset, "all");
        assert_eq!(config.configure_preset, "default");
        assert_eq!(config.configure_cmd, "cmake --preset {configure_preset}");
        assert_eq!(config.build_cmd, "cmake --build --preset {preset}");
        assert_eq!(config.elf_pattern, "{build_dir}/*/AiReady_*.elf");

        let selected = apply_detected(
            ProjectConfig { preset: "dtrx".into(), configure_preset: "default".into(), ..Default::default() },
            &detected,
            false,
        );
        assert_eq!(selected.preset, "dtrx");
        assert_eq!(selected.configure_preset, "default");
        assert_eq!(effective_configure_preset(&selected), "default");
        assert_eq!(
            build_command("cmake --preset {configure_preset}", &[("configure_preset", effective_configure_preset(&selected))])
                .unwrap()
                .1,
            vec!["--preset".to_string(), "default".to_string()]
        );

        // Old auto-filled configs are migrated to the explicit configure preset.
        let migrated = apply_detected(
            ProjectConfig {
                preset: "default".into(),
                default_preset: "default".into(),
                configure_cmd: "cmake --preset {preset}".into(),
                build_cmd: "cmake --build --preset {preset}".into(),
                ..Default::default()
            },
            &detected,
            false,
        );
        assert_eq!(migrated.preset, "all");
        assert_eq!(migrated.configure_preset, "default");
        assert_eq!(migrated.configure_cmd, "cmake --preset {configure_preset}");
    }

    #[test]
    fn unsafe_detected_elf_pattern_is_not_adopted() {
        let detected = json!({
            "presets": [{"name": "Debug"}],
            "mcuTools": {"buildDir": "build", "elfPattern": "../other/fixture.elf"}
        });
        let config = apply_detected(ProjectConfig::default(), &detected, false);
        assert_eq!(config.elf_pattern, ELF_PATTERN_WITH_PRESET);
        assert!(!is_safe_project_path("../other/fixture.elf"));
        assert!(!is_safe_project_path("C:/outside/app.elf"));
        assert!(!is_safe_project_path("/outside/app.elf"));
        assert!(!is_safe_project_path("build\\..\\..\\outside.elf"));
        assert!(is_safe_project_path("build/Debug/app.elf"));
        assert!(is_safe_project_path("{build_dir}/{preset}/*.elf"));
    }

    fn detected_with_presets() -> Value {
        json!({
            "presets": [{"name": "alpha"}, {"name": "beta"}],
            "activeProfile": "beta",
            "mcuTools": {"buildDir": "out", "elfPattern": "out/{preset}/app.elf"}
        })
    }

    #[test]
    fn first_run_uses_detected_values() {
        let config = apply_detected(ProjectConfig::default(), &detected_with_presets(), true);
        assert_eq!(config.preset, "beta");
        assert_eq!(config.default_preset, "beta");
        assert_eq!(config.build_dir, "out");
        assert_eq!(config.elf_pattern, "out/{preset}/app.elf");
        assert_eq!(config.build_cmd, "cmake --build --preset {preset}");
        assert_eq!(config.flash_cmd, "cmake --build --preset {preset} --target flash");
        assert_eq!(config.menuconfig_cmd, "cmake --build --preset {preset} --target menuconfig");
    }

    #[test]
    fn projects_without_presets_get_plain_cmake_defaults() {
        let config = apply_detected(ProjectConfig::default(), &json!({"presets": []}), false);
        assert_eq!(config.preset, "");
        assert_eq!(config.build_cmd, "cmake --build {build_dir}");
        assert_eq!(config.elf_pattern, ELF_PATTERN_PLAIN);
        assert_eq!(config.menuconfig_cmd, "");
    }

    #[test]
    fn kconfig_without_presets_gets_the_plain_menuconfig_template() {
        let config = apply_detected(ProjectConfig::default(), &json!({"presets": []}), true);
        assert_eq!(config.menuconfig_cmd, "cmake --build {build_dir} --target menuconfig");
    }

    #[test]
    fn user_edited_commands_are_kept_on_redetect() {
        let mut config = ProjectConfig::default();
        config.build_cmd = "ninja -C {build_dir}".into();
        config.default_preset = "alpha".into();
        config.menuconfig_cmd = "make menuconfig".into();
        let config = apply_detected(config, &detected_with_presets(), true);
        assert_eq!(config.build_cmd, "ninja -C {build_dir}");
        assert_eq!(config.default_preset, "alpha");
        assert_eq!(config.preset, "alpha");
        assert_eq!(config.menuconfig_cmd, "make menuconfig");
    }

    #[test]
    fn expands_placeholders_and_quotes() {
        let (program, args) =
            build_command("cmake --build --preset \"{preset}\" --target flash", &[("preset", "SS10")]).unwrap();
        assert_eq!(program, "cmake");
        assert_eq!(args, ["--build", "--preset", "SS10", "--target", "flash"]);
    }

    #[test]
    fn preset_names_with_spaces_and_quotes_stay_one_argument() {
        let preset = "evil\" --fresh --toolchain other";
        let vars = [("preset", preset), ("build_dir", "build"), ("elf", "build/app.elf")];
        let (configure, build, rebuild, clean, flash) = preset_commands();

        let (program, args) = build_command(configure, &vars).unwrap();
        assert_eq!(program, "cmake");
        assert_eq!(args, ["--preset", preset]);

        let (_, args) = build_command(build, &vars).unwrap();
        assert_eq!(args, ["--build", "--preset", preset]);

        let (_, args) = build_command(rebuild, &vars).unwrap();
        assert_eq!(args, ["--build", "--preset", preset, "--clean-first"]);

        let (_, args) = build_command(clean, &vars).unwrap();
        assert_eq!(args, ["--build", "--preset", preset, "--target", "clean"]);

        let (_, args) = build_command(flash, &vars).unwrap();
        assert_eq!(args, ["--build", "--preset", preset, "--target", "flash"]);

        let spaced = "name with spaces and \"quotes\"";
        let (_, args) = build_command("cmake --preset {preset}", &[("preset", spaced)]).unwrap();
        assert_eq!(args, ["--preset", spaced]);
    }

    #[test]
    fn substituted_values_are_not_expanded_again() {
        let (_, args) = build_command(
            "cmake --preset {preset}",
            &[("preset", "name-{build_dir}"), ("build_dir", "build")],
        )
        .unwrap();
        assert_eq!(args, ["--preset", "name-{build_dir}"]);
    }

    #[test]
    fn rejects_empty_and_unterminated_commands() {
        assert!(build_command("   ", &[]).is_err());
        assert!(build_command("cmake \"unterminated", &[]).is_err());
    }

    #[test]
    fn sanitize_clamps_baud_and_line_endings() {
        let config = sanitize(ProjectConfig { serial_baud: 5, serial_line_ending: "\\n".into(), ..Default::default() });
        assert_eq!(config.serial_baud, 300);
        assert_eq!(config.serial_line_ending, "\n");
        let config = sanitize(ProjectConfig { serial_baud: 99_000_000, ..Default::default() });
        assert_eq!(config.serial_baud, 4_000_000);
    }

    #[test]
    fn quick_commands_export_import_roundtrip_and_merge() {
        let commands = vec![
            QuickCommand { name: "help".into(), text: "help".into(), ending: "CRLF".into() },
            QuickCommand { name: "reset".into(), text: "reset".into(), ending: "LF".into() },
        ];
        let exported = export_quick_commands_json(&commands);
        assert!(exported.contains(QUICK_COMMANDS_FORMAT));
        let (merged, added, skipped) = merge_quick_commands(&commands[..1], &exported).unwrap();
        assert_eq!(added, 1);
        assert_eq!(skipped, 1);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[1].text, "reset");
        assert_eq!(merged[1].ending, "LF");
        // Re-importing is idempotent.
        let (again, added, skipped) = merge_quick_commands(&merged, &exported).unwrap();
        assert_eq!(added, 0);
        assert_eq!(skipped, 2);
        assert_eq!(again.len(), 2);

        // Bare array is accepted; unknown ending/oversized fields are sanitized.
        let bare = r#"[{"name":"  ","text":"  ping  ","ending":"weird"},{"name":"empty","text":" "}]"#;
        let (merged, added, _) = merge_quick_commands(&[], bare).unwrap();
        assert_eq!(added, 1);
        assert_eq!(merged[0].text, "ping");
        assert_eq!(merged[0].ending, "CRLF");

        // Limit is 64 total; extras are counted as skipped.
        let many = json!({
            "format": QUICK_COMMANDS_FORMAT,
            "commands": (0..70).map(|i| json!({"name": format!("c{i}"), "text": format!("cmd{i}"), "ending": "CRLF"})).collect::<Vec<_>>()
        })
        .to_string();
        let (merged, added, skipped) = merge_quick_commands(&[], &many).unwrap();
        assert_eq!(merged.len(), 64);
        assert_eq!(added, 64);
        assert_eq!(skipped, 6);

        assert!(merge_quick_commands(&[], "").is_err());
        assert!(merge_quick_commands(&[], "not json").is_err());
        assert!(merge_quick_commands(&[], r#"{"format":"other","commands":[]}"#).is_err());
        assert!(merge_quick_commands(&[], r#"{"version":2,"commands":[]}"#).is_err());
    }

    #[test]
    fn sanitize_serial_line_options_and_defaults() {
        let defaults = ProjectConfig::default();
        assert_eq!(defaults.serial_data_bits, 8);
        assert_eq!(defaults.serial_parity, "none");
        assert_eq!(defaults.serial_stop_bits, "1");
        assert_eq!(defaults.serial_flow_control, "none");
        assert!(defaults.serial_dtr);
        assert!(defaults.serial_rts);

        let config = sanitize(ProjectConfig {
            serial_baud: 57600,
            serial_data_bits: 7,
            serial_parity: " EVEN ".into(),
            serial_stop_bits: "two".into(),
            serial_flow_control: "RTSCTS".into(),
            serial_dtr: false,
            serial_rts: false,
            ..Default::default()
        });
        assert_eq!(config.serial_data_bits, 7);
        assert_eq!(config.serial_parity, "even");
        assert_eq!(config.serial_stop_bits, "2");
        assert_eq!(config.serial_flow_control, "hardware");
        assert!(!config.serial_dtr);
        assert!(!config.serial_rts);

        let xon = sanitize(ProjectConfig {
            serial_parity: "ODD".into(),
            serial_flow_control: "xonxoff".into(),
            ..Default::default()
        });
        assert_eq!(xon.serial_parity, "odd");
        assert_eq!(xon.serial_flow_control, "software");

        let invalid = sanitize(ProjectConfig {
            serial_data_bits: 4,
            serial_parity: "mark".into(),
            serial_stop_bits: "1.5".into(),
            serial_flow_control: "dsr".into(),
            ..Default::default()
        });
        assert_eq!(invalid.serial_data_bits, 8);
        assert_eq!(invalid.serial_parity, "none");
        assert_eq!(invalid.serial_stop_bits, "1");
        assert_eq!(invalid.serial_flow_control, "none");

        let old = json!({ "serial_port": "COM3", "serial_baud": 115200 });
        let migrated: ProjectConfig = serde_json::from_value(old).unwrap();
        assert_eq!(migrated.serial_data_bits, 8);
        assert_eq!(migrated.serial_parity, "none");
        assert_eq!(migrated.serial_stop_bits, "1");
        assert_eq!(migrated.serial_flow_control, "none");
        assert!(migrated.serial_dtr);
        assert!(migrated.serial_rts);
        assert!(migrated.serial_baud_history.is_empty());
    }

    #[test]
    fn sanitize_remembers_valid_deduped_baud_history() {
        let mut history = vec![250_000, 250_000, 99, 4_000_001, 921_600];
        history.extend((0..40).map(|index| 1_000 + index));
        let config = sanitize(ProjectConfig {
            serial_baud: 5,
            serial_baud_history: history,
            ..Default::default()
        });
        assert_eq!(config.serial_baud, 300);
        assert_eq!(config.serial_baud_history[0], 300);
        assert!(config.serial_baud_history.contains(&250_000));
        assert!(config.serial_baud_history.contains(&921_600));
        assert!(!config.serial_baud_history.contains(&99));
        assert!(!config.serial_baud_history.contains(&4_000_001));
        assert_eq!(config.serial_baud_history.iter().filter(|v| **v == 250_000).count(), 1);
        assert!(config.serial_baud_history.len() <= 32);
    }

    #[test]
    fn debug_breakpoints_are_trimmed_deduplicated_and_bounded() {
        let config = sanitize(ProjectConfig {
            debug_breakpoints: vec![
                " main ".into(),
                "main".into(),
                "".into(),
                "src/main.c:75".into(),
                "src/main.c:75".into(),
            ],
            ..Default::default()
        });
        assert_eq!(config.debug_breakpoints, vec!["main", "src/main.c:75"]);
    }

    #[test]
    fn debug_hints_prefill_backend_device_and_probe_rs_chip() {
        let detected = json!({
            "presets": [],
            "debugHints": {
                "launchBackend": "jlink",
                "launchDevice": "HC32F460xE",
                "jlinkGdbserver": "C:/Tools/SEGGER/JLink/JLinkGDBServerCL.exe",
                "probeRsChip": "HC32F460KETA",
                "probeRsChipYaml": "chips/hc32f460/probe-rs/HC32F460-Series.yaml"
            }
        });
        let config = apply_detected(ProjectConfig::default(), &detected, false);
        assert_eq!(config.debug_backend, "jlink");
        assert_eq!(config.jlink_device, "HC32F460xE");
        assert_eq!(config.jlink_gdbserver, "C:/Tools/SEGGER/JLink/JLinkGDBServerCL.exe");
        assert_eq!(config.probe_rs_chip, "HC32F460KETA");
        assert_eq!(config.probe_rs_chip_yaml, "chips/hc32f460/probe-rs/HC32F460-Series.yaml");

        let probe = json!({"presets": [], "debugHints": {"launchBackend": "probe-rs"}});
        assert_eq!(apply_detected(ProjectConfig::default(), &probe, false).debug_backend, "probe-rs");
    }

    #[test]
    fn sanitize_preserves_custom_preset_and_target_profile() {
        let config = sanitize(ProjectConfig {
            preset: "  riscv-custom  ".into(),
            saved_presets: vec![
                "  custom-preset  ".into(),
                "Custom-Preset".into(),
                "".into(),
                "debug-rv".into(),
            ],
            preset_history: vec![
                "  all-release  ".into(),
                "ALL-RELEASE".into(),
                "".into(),
                "all".into(),
            ],
            target_profile: "  demo-rv32  ".into(),
            target_history: vec![
                "  GD32VW553HMQ6  ".into(),
                "gd32vw553hmq6".into(),
                "EFM32TG11B140F64GQ48".into(),
            ],
            toolchain_family: "  RISC-V  ".into(),
            toolchain_gcc: "  C:/Tools/riscv/bin/riscv-none-elf-gcc.exe  ".into(),
            ..Default::default()
        });
        assert_eq!(config.preset, "riscv-custom");
        assert_eq!(config.saved_presets, vec!["custom-preset", "debug-rv"]);
        assert_eq!(config.preset_history, vec!["all-release", "all"]);
        assert_eq!(config.target_profile, "demo-rv32");
        assert_eq!(config.target_history, vec!["GD32VW553HMQ6", "EFM32TG11B140F64GQ48"]);
        assert_eq!(config.toolchain_family, "riscv");
        assert_eq!(config.toolchain_gcc, "C:/Tools/riscv/bin/riscv-none-elf-gcc.exe");
        let unknown = sanitize(ProjectConfig { toolchain_family: "mips".into(), ..Default::default() });
        assert_eq!(unknown.toolchain_family, "auto");
    }

    #[test]
    fn sanitize_clamps_debug_fields() {
        let config = sanitize(ProjectConfig {
            debug_backend: "Probe-RS".into(),
            debug_protocol: "JTAG".into(),
            debug_speed: 999_999,
            debug_port: 80,
            serial_position: "weird".into(),
            gdb_path: "  ".into(),
            ..Default::default()
        });
        assert_eq!(config.debug_backend, "probe-rs");
        assert_eq!(config.debug_protocol, "jtag");
        assert_eq!(config.debug_speed, 50_000);
        assert_eq!(config.debug_port, 0);
        assert_eq!(config.serial_position, "right");
        assert_eq!(config.gdb_path, "arm-none-eabi-gdb");

        let cjtag = sanitize(ProjectConfig { debug_protocol: " cJTAG ".into(), ..Default::default() });
        assert_eq!(cjtag.debug_protocol, "cjtag");
    }

    #[test]
    fn mcu_tools_metadata_prefills_cjtag_jlink_and_flash_settings() {
        let detected = json!({
            "presets": [{"name": "default"}],
            "buildPresets": [
                {"name": "all", "configurePreset": "default"},
                {"name": "dtrx", "configurePreset": "default"},
                {"name": "dttx", "configurePreset": "default"}
            ],
            "mcuTools": {
                "buildDir": "build",
                "elfPattern": "{build_dir}/*/AiReady_*.elf",
                "debugBackend": "jlink",
                "debugDevice": "GD32VW553HMQ6",
                "debugProtocol": "cJTAG",
                "debugSpeed": 6000,
                "flashBackend": "jlink",
                "flashFile": "build/DTRX/AiReady_DTRX.elf",
                "flashAddress": "0x08000000",
                "flashErase": true,
                "flashReset": false,
                "flashRun": true
            }
        });
        let config = sanitize(apply_detected(ProjectConfig::default(), &detected, false));
        assert_eq!(config.debug_backend, "jlink");
        assert_eq!(config.jlink_device, "GD32VW553HMQ6");
        assert_eq!(config.debug_protocol, "cjtag");
        assert_eq!(config.debug_speed, 6000);
        assert_eq!(config.flash_backend, "jlink");
        assert_eq!(config.flash_file, "build/DTRX/AiReady_DTRX.elf");
        assert_eq!(config.flash_address, "0x08000000");
        assert!(config.flash_erase);
        assert!(!config.flash_reset);
        assert!(config.flash_run);
        assert_eq!(native_flash_tool(&config), Some("jlink"));

        // Unsafe project-relative artifact paths are ignored.
        let unsafe_detected = json!({
            "presets": [],
            "mcuTools": {"flashFile": "../outside/fixture.elf"}
        });
        let ignored = apply_detected(ProjectConfig::default(), &unsafe_detected, false);
        assert_eq!(ignored.flash_file, "");
    }

    #[test]
    fn build_command_substitutes_toolchain_placeholders() {
        let (program, args) = build_command(
            "cmake -S . -B {build_dir} -DCMAKE_C_COMPILER={cc} -DCMAKE_CXX_COMPILER={cxx} --debugger={gdb}",
            &[
                ("build_dir", "build-rv"),
                ("cc", "C:/Tools/riscv-none-elf-gcc.exe"),
                ("cxx", "C:/Tools/riscv-none-elf-g++.exe"),
                ("gdb", "C:/Tools/riscv-none-elf-gdb.exe"),
            ],
        )
        .unwrap();
        assert_eq!(program, "cmake");
        assert!(args.contains(&"build-rv".to_string()));
        assert!(args.contains(&"-B".to_string()));
        assert!(args.contains(&"-DCMAKE_C_COMPILER=C:/Tools/riscv-none-elf-gcc.exe".to_string()));
        assert!(args.contains(&"-DCMAKE_CXX_COMPILER=C:/Tools/riscv-none-elf-g++.exe".to_string()));
        assert!(args.contains(&"--debugger=C:/Tools/riscv-none-elf-gdb.exe".to_string()));
    }

    #[test]
    fn elf_pattern_substitutes_build_dir_and_preset() {
        let mut config = ProjectConfig::default();
        config.build_dir = "build".into();
        config.preset = "SS10_V11".into();
        config.elf_pattern = ELF_PATTERN_WITH_PRESET.into();
        assert_eq!(elf_pattern_of(&config), "build/SS10_V11/*.elf");
    }

    #[test]
    fn legacy_config_json_migrates_flash_defaults_without_losing_custom_command() {
        let old = json!({
            "preset": "SS10",
            "flash_cmd": "python tools/flash_jlink.py",
            "debug_backend": "jlink"
        });
        let config: ProjectConfig = serde_json::from_value(old).unwrap();
        assert_eq!(config.flash_backend, "command");
        assert_eq!(config.flash_cmd, "python tools/flash_jlink.py");
        assert!(config.debug_breakpoint_meta.is_empty());
        assert!(config.debug_watch.is_empty());
        assert_eq!(config.flash_file, "");
        assert_eq!(config.flash_address, "");
        assert!(!config.flash_erase);
        assert!(config.flash_reset);
        assert!(config.flash_run);
        assert!(!config.debug_build_before_start);
        assert!(native_flash_tool(&config).is_none());
    }

    #[test]
    fn artifact_pattern_lists_the_elf_output_directory() {
        let mut config = ProjectConfig::default();
        config.preset = "Debug".into();
        config.elf_pattern = "{build_dir}/Debug/*.elf".into();
        assert_eq!(artifact_pattern_of(&config), "build/Debug/*");
        config.elf_pattern = "app.elf".into();
        assert_eq!(artifact_pattern_of(&config), "*");
    }

    #[test]
    fn breakpoint_meta_and_watch_are_trimmed_and_bounded() {
        let mut meta = BTreeMap::new();
        meta.insert(
            "main".into(),
            BreakpointMeta { condition: " count > 3 ".into(), log_message: " hit ".into(), enabled: false },
        );
        meta.insert("stale".into(), BreakpointMeta::default());
        let config = sanitize(ProjectConfig {
            debug_breakpoints: vec!["main".into(), "src/a.c:1".into()],
            debug_breakpoint_meta: meta,
            debug_watch: vec![" count ".into(), "count".into(), " ".into(), "ptr->x".into()],
            ..Default::default()
        });
        assert!(config.debug_breakpoint_meta.contains_key("main"));
        assert!(!config.debug_breakpoint_meta.contains_key("stale"));
        assert_eq!(config.debug_breakpoint_meta["main"].condition, "count > 3");
        assert_eq!(config.debug_breakpoint_meta["main"].log_message, "hit");
        assert!(!config.debug_breakpoint_meta["main"].enabled);
        assert_eq!(config.debug_watch, vec!["count", "ptr->x"]);
    }

    #[test]
    fn sanitize_clamps_flash_method_and_selects_native_tools() {
        let config = sanitize(ProjectConfig {
            flash_backend: "Probe-RS".into(),
            flash_file: " build/Debug/app.hex ".into(),
            flash_address: " 0x08000000 ".into(),
            ..Default::default()
        });
        assert_eq!(config.flash_backend, "probe-rs");
        assert_eq!(config.flash_file, "build/Debug/app.hex");
        assert_eq!(config.flash_address, "0x08000000");
        assert_eq!(native_flash_tool(&config), Some("probe-rs"));

        let auto_jlink = sanitize(ProjectConfig { flash_backend: "auto".into(), ..Default::default() });
        assert_eq!(native_flash_tool(&auto_jlink), Some("jlink"));
        let auto_probe = sanitize(ProjectConfig {
            flash_backend: "auto".into(),
            debug_backend: "probe-rs".into(),
            ..Default::default()
        });
        assert_eq!(native_flash_tool(&auto_probe), Some("probe-rs"));

        let odd = sanitize(ProjectConfig { flash_backend: "shell".into(), ..Default::default() });
        assert_eq!(odd.flash_backend, "command");
        assert!(native_flash_tool(&odd).is_none());
    }
}
