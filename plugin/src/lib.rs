mod config;
mod scaffold;

use config::{
    apply_detected, apply_mcu_tools_metadata, artifact_pattern_of, build_command,
    effective_configure_preset, elf_pattern_of, export_quick_commands_json, fill_empty_mcu_metadata,
    is_safe_project_path, merge_quick_commands, native_flash_tool, sanitize, BreakpointMeta,
    ProjectConfig,
};
use openidea_plugin::{
    host::{self, Child, Command},
    register_plugin, DecorationColors, Error, Event, FileDialog, FileFilter, Invocation, LogLevel,
    Plugin, Position, Range, StyledDecoration, views::{Body, View, ViewEvent, Viewport, Views},
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Instant;

/// Must match the `process:<program>` capability in plugin.toml. The user pins
/// the real executable (openidea-embedded-agent.exe) in Settings -> Plugins.
const AGENT_PROGRAM: &str = "openidea-embedded-agent";
/// Where users download the companion Agent executable.
const AGENT_DOWNLOAD_URL: &str = "https://github.com/wjsxgd-wj/openidea-embedded/releases";
const AGENT_HELP: &str = "Download the companion OpenIDEA Embedded Agent from https://github.com/wjsxgd-wj/openidea-embedded/releases, then grant process:openidea-embedded-agent and select the executable in Settings > Plugins.";
/// Semver from Cargo plus the 3-digit build segment bumped by `scripts/release.ps1`.
fn plugin_version() -> String {
    format!("{}.{}", env!("CARGO_PKG_VERSION"), include_str!("../../BUILD_NUMBER").trim())
}
/// The single Embedded tool window: toolbar, status strip, configuration column,
/// output/debug panes and the serial pane all live in this one web view.
const WORKBENCH_VIEW: &str = "embedded.workbench";
/// `host::schedule` rejects delays below 250 ms, so the Agent poll timer uses
/// exactly that; an invalid delay would silently leave us without timers.
/// Stdout polling is the single transport: the old loopback WebSocket relay
/// was unreliable on OpenIDEA 0.1.62 and has been removed. Page-driven
/// `serial.tick` polling on stdout is fast for serial; the 250 ms timer handles
/// jobs/debug and runs even when the page is hidden.
const POLL_MS: u32 = 250;
const POLL_TIMER_PREFIX: &str = "embedded.poll.";
const OUTPUT_CHANNEL: &str = "embedded-serial";
const SERIAL_LOG_CAP: usize = 2 * 1024 * 1024;
const SNAPSHOT_LOG_CAP: usize = 128 * 1024;
const DEBUG_CONSOLE_CAP: usize = 128 * 1024;

// ---------------------------------------------------------------------------
// Posting to the web view
// ---------------------------------------------------------------------------

fn post_to(view: &str, value: &Value) {
    if let Err(error) = host::post_view_message(view, &value.to_string()) {
        host::log(
            LogLevel::Warn,
            &format!("openidea-embedded: post to {view} failed: {error} (type={})", value["type"]),
        );
    }
}

fn post(value: &Value) {
    post_to(WORKBENCH_VIEW, value);
}

fn post_error(op: &str, message: &str) {
    post(&json!({ "type": "error", "op": op, "message": message }));
}

/// Compact serial framing label shown next to the connection status, for
/// example `8N1`, `7E1`, or `8N1 RTS/CTS`.
fn serial_framing_label(config: &ProjectConfig) -> String {
    let parity = match config.serial_parity.as_str() {
        "even" => "E",
        "odd" => "O",
        _ => "N",
    };
    let base = format!("{}{}{}", config.serial_data_bits, parity, config.serial_stop_bits);
    match config.serial_flow_control.as_str() {
        "software" => format!("{base} XON/XOFF"),
        "hardware" => format!("{base} RTS/CTS"),
        _ => base,
    }
}

/// Applies optional serial line settings from a `serial.connect` message to
/// the stored config. Missing keys keep the existing config value.
fn apply_serial_connect_overrides(config: &mut ProjectConfig, message: &Value) {
    let text_param = |keys: &[&str]| -> Option<String> {
        keys.iter().find_map(|key| {
            message.get(*key).and_then(|value| match value {
                Value::String(text) => Some(text.trim().to_string()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
        })
    };
    if let Some(bits) = message
        .get("dataBits")
        .or_else(|| message.get("data_bits"))
        .and_then(Value::as_u64)
    {
        config.serial_data_bits = bits.min(u8::MAX as u64) as u8;
    }
    if let Some(parity) = text_param(&["parity"]) {
        config.serial_parity = parity;
    }
    if let Some(stop_bits) = text_param(&["stopBits", "stop_bits"]) {
        config.serial_stop_bits = stop_bits;
    }
    if let Some(flow_control) = text_param(&["flowControl", "flow_control"]) {
        config.serial_flow_control = flow_control;
    }
    if let Some(dtr) = message.get("dtr").and_then(Value::as_bool) {
        config.serial_dtr = dtr;
    }
    if let Some(rts) = message.get("rts").and_then(Value::as_bool) {
        config.serial_rts = rts;
    }
}

fn serial_open_params(config: &ProjectConfig, port: &str) -> Value {
    json!({
        "port": port,
        "baud": config.serial_baud,
        "dataBits": config.serial_data_bits,
        "parity": config.serial_parity,
        "stopBits": config.serial_stop_bits,
        "flowControl": config.serial_flow_control,
        "dtr": config.serial_dtr,
        "rts": config.serial_rts,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ToolchainCandidate {
    family: String,
    gcc: String,
    gdb: String,
}

/// Builds the selectable toolchain candidate list from the new `toolchains`
/// array, falling back to legacy single-tool fields for compatibility.
fn toolchain_candidates_from_result(result: &Value) -> Vec<ToolchainCandidate> {
    let mut candidates = Vec::new();
    if let Some(list) = result.get("toolchains").and_then(Value::as_array) {
        for item in list {
            let family = item
                .get("family")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let gcc = item.get("gcc").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let gdb = item.get("gdb").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if !family.is_empty() && (!gcc.is_empty() || !gdb.is_empty()) {
                candidates.push(ToolchainCandidate { family, gcc, gdb });
            }
        }
    }
    if !candidates.is_empty() {
        return candidates;
    }
    let available = |value: &Value| value.get("available").and_then(Value::as_bool).unwrap_or(false);
    let program = |value: &Value| value.get("program").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let arm_gcc = &result["armGcc"];
    let arm_gdb = &result["gdb"];
    if available(arm_gcc) || available(arm_gdb) {
        candidates.push(ToolchainCandidate {
            family: "arm".into(),
            gcc: if available(arm_gcc) { program(arm_gcc) } else { String::new() },
            gdb: if available(arm_gdb) { program(arm_gdb) } else { String::new() },
        });
    }
    let riscv_gcc = &result["riscvGcc"];
    let riscv_gdb = &result["riscvGdb"];
    if available(riscv_gcc) || available(riscv_gdb) {
        candidates.push(ToolchainCandidate {
            family: "riscv".into(),
            gcc: if available(riscv_gcc) { program(riscv_gcc) } else { String::new() },
            gdb: if available(riscv_gdb) { program(riscv_gdb) } else { String::new() },
        });
    }
    candidates
}

/// True when a saved tool path is empty, the legacy default, one of the
/// detected paths, or a bare legacy tool name matching a detected basename.
fn is_auto_tool_path(current: &str, known: &[String], default_name: &str) -> bool {
    let current = current.trim();
    if current.is_empty() || (!default_name.is_empty() && current.eq_ignore_ascii_case(default_name)) {
        return true;
    }
    if known.iter().any(|path| path.eq_ignore_ascii_case(current)) {
        return true;
    }
    if current.contains(['/', '\\']) {
        return false;
    }
    known.iter().any(|path| {
        std::path::Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| tool_file_name_matches(name, current))
            .unwrap_or(false)
    })
}

fn tool_file_name_matches(name: &str, requested: &str) -> bool {
    name.eq_ignore_ascii_case(requested) || name.eq_ignore_ascii_case(&format!("{requested}.exe"))
}

fn gcc_matches(candidate: &str, requested: &str) -> bool {
    let requested = requested.trim();
    if candidate.eq_ignore_ascii_case(requested) {
        return true;
    }
    if requested.is_empty() || requested.contains(['/', '\\']) {
        return false;
    }
    std::path::Path::new(candidate)
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| tool_file_name_matches(name, requested))
        .unwrap_or(false)
}

/// Derives a sibling tool path (e.g. `*-gdb` / `*-g++`) for a typed
/// `*-gcc[.exe]` path, preserving the original slash style and extension.
fn sibling_tool_from_gcc(gcc: &str, replacement: &str) -> Option<String> {
    let gcc = gcc.trim();
    if gcc.is_empty() {
        return None;
    }
    let (directory, file_name) = match gcc.rfind(['/', '\\']) {
        Some(index) => (&gcc[..=index], &gcc[index + 1..]),
        None => ("", gcc),
    };
    let (stem, extension) = match file_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.eq_ignore_ascii_case("exe") => (stem, format!(".{ext}")),
        _ => (file_name, String::new()),
    };
    let prefix = stem.strip_suffix("-gcc")?;
    Some(format!("{directory}{prefix}{replacement}{extension}"))
}

fn sibling_gdb_from_gcc(gcc: &str) -> Option<String> {
    sibling_tool_from_gcc(gcc, "-gdb")
}

// ---------------------------------------------------------------------------
// One-shot Agent calls (ping / toolchain detection)
// ---------------------------------------------------------------------------

/// Extracts the JSON-RPC `result` from the Agent's stdout. The Agent may emit
/// notifications first, so skip lines without an `id` and use the response line.
fn parse_agent_stdout(stdout: &str) -> Result<Value, String> {
    let mut saw_line = false;
    let mut invalid: Option<String> = None;
    for line in stdout.lines().map(str::trim).filter(|line| !line.is_empty()) {
        saw_line = true;
        let response: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                if invalid.is_none() {
                    invalid = Some(format!("Agent returned invalid JSON: {error}"));
                }
                continue;
            }
        };
        if response.get("id").is_none() && response.get("method").is_some() {
            continue;
        }
        if let Some(error) = response.get("error") {
            let message = error.get("message").and_then(Value::as_str).unwrap_or("unknown error");
            return Err(format!("Agent error: {message}"));
        }
        return Ok(response.get("result").cloned().unwrap_or(Value::Null));
    }
    if !saw_line {
        return Err("Agent produced no output".to_string());
    }
    Err(invalid.unwrap_or_else(|| "Agent produced no response".to_string()))
}

/// Sends one JSON-RPC request to the Agent, closes its stdin so it exits, and
/// parses its one-line response.
fn call_agent(method: &str, ctx: &Invocation) -> Result<Value, String> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": {},
    })
    .to_string();
    let stdin = format!("{request}\n");
    let output = host::run_command(&Command::new(AGENT_PROGRAM), ctx.project().as_ref(), Some(&stdin))
        .map_err(|error| format!("Cannot run {AGENT_PROGRAM}: {error}. {AGENT_HELP}"))?;
    match output.status {
        Some(0) => parse_agent_stdout(&output.stdout),
        Some(code) => Err(format!(
            "{AGENT_PROGRAM} exited with code {code}: {}",
            output.stderr.trim()
        )),
        None => Err(format!(
            "{AGENT_PROGRAM} was terminated by a signal: {}",
            output.stderr.trim()
        )),
    }
}

// ---------------------------------------------------------------------------
// ANSI stripping for plain-text outputs (Output tab, saved log)
// ---------------------------------------------------------------------------

/// Removes ANSI/VT escape sequences. If `pending` ends inside an incomplete
/// sequence, that tail is kept for the next chunk and only the clean prefix is
/// returned. Plain text is passed through unchanged.
fn strip_ansi_stream(pending: &mut String) -> String {
    let mut out = String::new();
    let mut rest = std::mem::take(pending);
    loop {
        let Some(esc) = rest.find('\u{1b}') else {
            out.push_str(&rest);
            break;
        };
        out.push_str(&rest[..esc]);
        let after = &rest[esc + 1..];
        if after.is_empty() {
            *pending = rest[esc..].to_string();
            break;
        }
        let bytes = after.as_bytes();
        let consumed = match bytes[0] {
            b'[' => {
                let mut j = 1;
                while j < bytes.len() && !(0x40..=0x7e).contains(&bytes[j]) {
                    j += 1;
                }
                if j >= bytes.len() {
                    *pending = rest[esc..].to_string();
                    break;
                }
                j + 1
            }
            b']' => {
                let mut j = 1;
                let mut end = None;
                while j < bytes.len() {
                    if bytes[j] == 0x07 {
                        end = Some(j + 1);
                        break;
                    }
                    if bytes[j] == 0x1b && j + 1 < bytes.len() && bytes[j + 1] == b'\\' {
                        end = Some(j + 2);
                        break;
                    }
                    j += 1;
                }
                match end {
                    Some(end) => end,
                    None => {
                        *pending = rest[esc..].to_string();
                        break;
                    }
                }
            }
            _ => after.chars().next().map(char::len_utf8).unwrap_or(1),
        };
        rest = after[consumed..].to_string();
    }
    out
}

/// Strips ANSI escape sequences from a complete text (drops an unterminated tail).
fn strip_ansi(text: &str) -> String {
    let mut rest = text.to_string();
    strip_ansi_stream(&mut rest)
}

// ---------------------------------------------------------------------------
// Per-project session state (persistent Agent child, jobs, serial, debug)
// ---------------------------------------------------------------------------

/// What a pending JSON-RPC response from the persistent Agent is for.
enum Pending {
    Version,
    Inspect,
    ProbeList,
    DeviceList,
    GlobElf,
    GlobArtifacts,
    SerialList,
    SerialOpen { port: String, baud: u32, framing: String },
    SerialClose { session_id: u64 },
    SerialRead,
    SerialWrite,
    StartJob { kind: String, label: String, chain_flash: bool },
    CancelJob,
    DebugStart,
    DebugCommand,
    ToolchainDetect,
    Diagnostics,
    MemoryAnalyze,
    QuickCommandsRead,
    TemplateList,
}

/// Page-facing template list (file contents stay in the plugin/Agent state).
fn template_metadata(result: &Value) -> Vec<Value> {
    result["templates"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|template| {
                    let files: Vec<Value> = template["files"]
                        .as_array()
                        .map(|list| {
                            list.iter()
                                .filter_map(|file| file["path"].as_str().map(|path| json!(path)))
                                .collect()
                        })
                        .unwrap_or_default();
                    json!({
                        "id": template["id"],
                        "name": template["name"],
                        "description": template["description"],
                        "coreFamily": template["core_family"],
                        "cores": template["cores"],
                        "defaultCore": template["default_core"],
                        "variables": template["variables"],
                        "dir": template["dir"],
                        "files": files,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

struct AgentSession {
    child: Child,
    buf: String,
    next_id: u64,
    pending: HashMap<u64, Pending>,
}

impl Drop for AgentSession {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

struct JobState {
    kind: String,
    label: String,
    running: bool,
}

#[derive(Default)]
struct SessionState {
    project_root: String,
    has_kconfig: bool,
    agent: Option<AgentSession>,
    agent_version: Option<String>,
    /// The running Agent answered system.ping without agentVersion (usually an
    /// older Agent executable selected in Permissions).
    agent_version_missing: bool,
    config: Option<ProjectConfig>,
    config_loaded: bool,
    detected: Option<Value>,
    probe: Option<Value>,
    devices: Option<Value>,
    ports: Value,
    ports_error: Option<String>,
    elf: Option<Value>,
    artifacts: Option<Value>,
    jobs: BTreeMap<u64, JobState>,
    active_job: Option<u64>,
    chain_flash_after_build: bool,
    /// Debug requested with "Build before Debug": wait for build success, then
    /// wait for the ELF glob refresh before starting the debug session.
    debug_after_build: bool,
    debug_after_glob: bool,
    serial_session: Option<u64>,
    serial_connecting: bool,
    serial_connect_started: Option<Instant>,
    /// A connect request timed out before the Agent answered; a late success
    /// must immediately close the newly created Agent session.
    serial_connect_timed_out: bool,
    serial_send_started: Option<Instant>,
    serial_port: Option<(String, u32)>,
    /// Highest serial RX chunk sequence already consumed by the plugin.
    serial_after_seq: u64,
    /// A `serial.read` request is in flight; avoid piling up pull requests.
    serial_read_pending: bool,
    /// Last reported dropped byte count for the current serial session.
    serial_overflow_reported: u64,
    /// One-shot diagnostic for "probe found but target attach failed" output.
    target_attach_warned: bool,
    /// Cursor breakpoint toggle waiting for the first project.inspect.
    pending_breakpoint_toggle: Option<String>,
    /// Run-to-Cursor location waiting for the first project.inspect.
    pending_run_to_cursor: Option<String>,
    /// Files that currently carry our end-of-line breakpoint decorations.
    decorated_breakpoint_files: Vec<String>,
    /// Line buffer for GCC/CMake diagnostic parsing across job.output chunks.
    build_diag_pending: String,
    /// Last toolchain detection result for the diagnostics export.
    toolchain: Option<Value>,
    /// Last ELF memory-usage report (replayed after webview reload).
    memory_report: Option<Value>,
    /// Last external project-template scan result (manifest + file contents).
    templates: Option<Value>,
    /// Raw serial text as received (keeps ANSI colours for the serial terminal).
    serial_log: String,
    /// Tail of a possibly incomplete ANSI sequence for the plain-text Output tab.
    output_pending: String,
    /// A build/flash command clicked before the configuration finished loading.
    queued_job: Option<String>,
    /// Any other workbench action clicked before the configuration finished loading
    /// (debug/serial/probe); replayed once `project.inspect` completes.
    queued_message: Option<Value>,
    inspect_pending: bool,
    /// A user-requested "re-detect project" is waiting for project.inspect.
    redetect_pending: bool,
    // ----- debugger ---------------------------------------------------------
    debug_state: String,
    debug_stop: Value,
    debug_frames: Value,
    debug_variables: Value,
    debug_registers: Value,
    debug_breakpoints: Value,
    debug_watch_results: Vec<Value>,
    debug_console: String,
    /// Ignore the transient halt J-Link/probe reports when attaching before
    /// our reset/tbreak-main/continue sequence reaches main.
    debug_startup_stop: bool,
}

#[derive(Default)]
struct EmbeddedPlugin {
    /// One session per open project root: the same plugin instance serves every
    /// window, and two windows may have different projects open.
    sessions: HashMap<String, SessionState>,
    /// Project root most recently served; floating tool windows have no project
    /// of their own and fall back to it.
    last_root: Option<String>,
    last_action: String,
}

fn config_key(root: &str) -> String {
    format!("embedded.config:{root}")
}

fn push_capped(buffer: &mut String, text: &str, cap: usize) {
    buffer.push_str(text);
    if buffer.len() > cap {
        let mut cut = buffer.len() - cap;
        while cut < buffer.len() && !buffer.is_char_boundary(cut) {
            cut += 1;
        }
        buffer.drain(..cut);
    }
}

fn tail_chars(text: &str, cap: usize) -> &str {
    if text.len() <= cap {
        return text;
    }
    let mut start = text.len() - cap;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn path_hash(root: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in root.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Poll timer id for a project root (host ids are 1-128 bytes; hash the path).
fn poll_timer_id(root: &str) -> String {
    format!("{POLL_TIMER_PREFIX}{:016x}", path_hash(root))
}

impl SessionState {
    fn needs_poll(&self) -> bool {
        match &self.agent {
            None => false,
            Some(agent) => {
                !agent.pending.is_empty()
                    || self.active_job.is_some()
                    || self.serial_session.is_some()
                    || self.serial_connecting
                    || matches!(self.debug_state.as_str(), "running" | "starting" | "halted" | "stopped")
            }
        }
    }

    fn arm_poll(&self) {
        if self.needs_poll() {
            let _ = host::schedule(&poll_timer_id(&self.project_root), POLL_MS);
        }
    }

    fn post_version(&self) {
        post(&json!({
            "type": "version",
            "pluginVersion": plugin_version(),
            "agentVersion": self.agent_version,
            "agentVersionMissing": self.agent_version_missing,
        }));
    }

    fn agent_request(&mut self, method: &str, params: Value, pending: Pending) -> Result<(), String> {
        self.agent_request_with_arm(method, params, pending, true)
    }

    fn agent_request_with_arm(
        &mut self,
        method: &str,
        params: Value,
        pending: Pending,
        arm: bool,
    ) -> Result<(), String> {
        let result = {
            let Some(agent) = self.agent.as_mut() else {
                return Err("Agent is not running".to_string());
            };
            agent.next_id += 1;
            let id = agent.next_id;
            let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
            match agent.child.write(&format!("{line}\n")) {
                Ok(()) => {
                    agent.pending.insert(id, pending);
                    Ok(())
                }
                Err(error) => Err(error),
            }
        };
        match result {
            Ok(()) => {
                if arm {
                    self.arm_poll();
                }
                Ok(())
            }
            Err(error) => {
                // The host drops process handles when the owning window closes,
                // the plugin is reloaded/reclaimed, or the Agent exits. Never
                // keep reusing a stale handle: clear the session so the next
                // interaction starts a fresh Agent (and the UI gets a failure
                // state instead of a loop of "no process N" errors).
                let message = format!("Cannot write to Agent: {error}");
                self.on_agent_stopped(format!("Agent connection lost: {error}"));
                Err(message)
            }
        }
    }

    // ----- storage / config -------------------------------------------------

    fn load_stored_config(&self) -> Option<ProjectConfig> {
        let text = host::storage::get(&config_key(&self.project_root)).ok().flatten()?;
        serde_json::from_str::<ProjectConfig>(&text).ok()
    }

    fn save_config(&mut self) {
        let Some(config) = self.config.clone() else { return };
        let key = config_key(&self.project_root);
        if let Err(error) = host::storage::set(&key, &serde_json::to_string(&config).unwrap_or_default()) {
            post_error(
                "config.save",
                &format!("Cannot save the configuration ({error}). Grant 'storage' to OpenIDEA Embedded in Settings > Plugins."),
            );
        }
    }

    // ----- requests to the Agent ---------------------------------------------

    fn request_inspect(&mut self) -> Result<(), String> {
        if self.inspect_pending {
            return Ok(());
        }
        self.inspect_pending = true;
        match self.agent_request("project.inspect", json!({}), Pending::Inspect) {
            Ok(()) => {
                if !self.config_loaded {
                    post(&json!({ "type": "loading", "active": true, "message": "Loading project configuration…" }));
                }
                Ok(())
            }
            Err(error) => {
                self.inspect_pending = false;
                Err(error)
            }
        }
    }

    fn request_elf(&mut self) -> Result<(), String> {
        let Some(config) = self.config.clone() else { return Ok(()) };
        let pattern = elf_pattern_of(&config);
        self.agent_request("file.glob", json!({ "pattern": pattern }), Pending::GlobElf)
    }

    fn request_artifacts(&mut self) -> Result<(), String> {
        let Some(config) = self.config.clone() else { return Ok(()) };
        let pattern = artifact_pattern_of(&config);
        self.agent_request(
            "file.glob",
            json!({ "pattern": pattern, "extensions": ["elf", "hex", "bin"] }),
            Pending::GlobArtifacts,
        )
    }

    fn request_serial_list(&mut self) -> Result<(), String> {
        self.agent_request("serial.list", json!({}), Pending::SerialList)
    }

    fn request_probe(&mut self) -> Result<(), String> {
        let program = self
            .config
            .as_ref()
            .map(|c| c.probe_rs_program.clone())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "probe-rs".to_string());
        self.agent_request("probe.list", json!({ "program": program }), Pending::ProbeList)
    }

    fn request_templates(&mut self) -> Result<(), String> {
        self.agent_request("template.list", json!({}), Pending::TemplateList)
    }

    fn request_devices(&mut self) -> Result<(), String> {
        let (program, chip_yaml, chip) = self
            .config
            .as_ref()
            .map(|c| {
                (
                    c.probe_rs_program.clone(),
                    c.probe_rs_chip_yaml.clone(),
                    c.probe_rs_chip.clone(),
                )
            })
            .unwrap_or_else(|| ("probe-rs".to_string(), String::new(), String::new()));
        let program = if program.trim().is_empty() { "probe-rs".to_string() } else { program };
        let mut params = json!({ "probe_rs": program });
        if !chip_yaml.trim().is_empty() {
            params["chip_yaml"] = json!(chip_yaml.trim());
        }
        if !chip.trim().is_empty() {
            params["chip"] = json!(chip.trim());
        }
        self.agent_request("device.list", params, Pending::DeviceList)
    }

    // ----- polling the Agent child --------------------------------------------

    fn poll_agent(&mut self) {
        self.poll_agent_impl(true);
        self.check_serial_connect_timeout();
        // Keep pulling serial RX even when the page is hidden or its rAF loop is
        // throttled: the Agent ring buffer must not be the only consumer.
        if self.serial_session.is_some() && !self.serial_connecting {
            if let Err(error) = self.request_serial_read(true) {
                host::log(LogLevel::Warn, &format!("openidea-embedded: serial.read request failed: {error}"));
            }
        }
    }

    fn check_serial_connect_timeout(&mut self) {
        if !self.serial_connecting {
            return;
        }
        let Some(started) = self.serial_connect_started else { return };
        if started.elapsed().as_secs() < 6 {
            return;
        }
        self.serial_connecting = false;
        self.serial_connect_started = None;
        self.serial_connect_timed_out = true;
        post(&json!({
            "type": "serialStatus",
            "connected": false,
            "error": "Serial connection timed out after 6 seconds.",
        }));
        post_error("serial.connect", "Serial connection timed out after 6 seconds. Check the port and try again.");
    }

    /// Clears all per-Agent runtime state when its process/handle disappears.
    fn on_agent_stopped(&mut self, reason: String) {
        self.agent = None;
        self.agent_version = None;
        self.agent_version_missing = false;
        self.active_job = None;
        self.serial_session = None;
        self.serial_connecting = false;
        self.serial_connect_started = None;
        self.serial_connect_timed_out = false;
        self.serial_send_started = None;
        self.serial_read_pending = false;
        self.chain_flash_after_build = false;
        self.debug_after_build = false;
        self.debug_after_glob = false;
        self.debug_startup_stop = false;
        self.inspect_pending = false;
        self.target_attach_warned = false;
        self.build_diag_pending.clear();
        self.debug_state = "exited".into();
        self.update_debug_context();
        for job in self.jobs.values_mut() {
            job.running = false;
        }
        post(&json!({ "type": "agent", "running": false, "message": reason }));
        post(&json!({ "type": "debugState", "state": "exited" }));
        self.post_version();
    }

    /// `arm` is false for page-driven `serial.tick` calls: they poll directly at
    /// ~20-80 ms, so re-arming the 250 ms host timer on every tick would only add
    /// host scheduling churn that delayed button clicks.
    fn poll_agent_impl(&mut self, arm: bool) {
        let mut lines: Vec<String> = Vec::new();
        let mut ended: Option<String> = None;
        if let Some(agent) = self.agent.as_mut() {
            match agent.child.poll(64 * 1024) {
                Ok(chunk) => {
                    if !chunk.stdout.is_empty() {
                        agent.buf.push_str(&chunk.stdout);
                        while let Some(pos) = agent.buf.find('\n') {
                            let line: String = agent.buf.drain(..=pos).collect();
                            let line = line.trim().to_string();
                            if !line.is_empty() {
                                lines.push(line);
                            }
                        }
                        if agent.buf.len() > 4 * 1024 * 1024 {
                            agent.buf.clear();
                        }
                    }
                    if let Some(status) = chunk.status {
                        ended = Some(format!("Agent exited with status {status}"));
                    }
                }
                Err(error) => ended = Some(format!("Agent poll failed: {error}")),
            }
        }
        for line in lines {
            self.handle_agent_line(&line);
        }
        if let Some(reason) = ended {
            self.on_agent_stopped(reason);
        }
        if arm {
            self.arm_poll();
        }
    }

    fn handle_agent_line(&mut self, line: &str) {
        let Ok(value) = serde_json::from_str::<Value>(line) else { return };

        // Notifications carry no id.
        if let Some(method) = value.get("method").and_then(Value::as_str) {
            let params = &value["params"];
            match method {
                "job.output" => {
                    let text = params["text"].as_str().unwrap_or("");
                    self.feed_build_diagnostics(text, params["jobId"].as_u64().unwrap_or(0));
                    if !self.target_attach_warned
                        && (text.contains("Could not connect to the target device")
                            || text.contains("Failed to attach to CPU"))
                    {
                        self.target_attach_warned = true;
                        post(&json!({
                            "type": "notice",
                            "message": "Target attach failed: the probe is visible to the IDE, but the MCU did not answer. Check board power / soft-power button (VTref), SWD wiring and reset, then retry (a lower SWD speed may help).",
                        }));
                    }
                    post(&json!({
                        "type": "log",
                        "jobId": params["jobId"],
                        "stream": params["stream"],
                        "text": text,
                    }));
                }
                "job.exit" => self.on_job_exit(params),
                "output.overflow" => {
                    let dropped = params["dropped"].as_u64().unwrap_or(0);
                    let text = format!("\n[output queue overflow: {dropped} low-priority line(s) dropped]\n");
                    host::log(
                        LogLevel::Warn,
                        &format!("openidea-embedded: {text}"),
                    );
                    post(&json!({
                        "type": "log",
                        "jobId": Value::Null,
                        "stream": "stderr",
                        "text": text,
                    }));
                }
                "serial.data" => {
                    // Legacy push path; current Agents deliver RX via serial.read.
                    let text = params["text"].as_str().unwrap_or("").to_owned();
                    self.handle_serial_chunk(&text, params.get("ts").and_then(Value::as_u64));
                }
                "serial.closed" => {
                    let closed_id = params["sessionId"].as_u64();
                    if let Some(id) = closed_id {
                        // Always ask the Agent actor to release the dead session
                        // (threads/handles/2 MiB ring buffer); only update UI
                        // state if this is the session the page currently owns.
                        let is_current = self.serial_session == Some(id);
                        if is_current || self.serial_session.is_none() {
                            self.serial_session = None;
                            self.serial_read_pending = false;
                            post(&json!({
                                "type": "serialStatus",
                                "connected": false,
                                "error": params["reason"].as_str().unwrap_or("serial port closed"),
                            }));
                        }
                        if let Err(error) = self.agent_request(
                            "serial.close",
                            json!({ "sessionId": id }),
                            Pending::SerialClose { session_id: id },
                        ) {
                            host::log(
                                LogLevel::Warn,
                                &format!("openidea-embedded: serial cleanup failed: {error}"),
                            );
                        }
                    } else {
                        self.serial_session = None;
                        self.serial_read_pending = false;
                        post(&json!({
                            "type": "serialStatus",
                            "connected": false,
                            "error": params["reason"].as_str().unwrap_or("serial port closed"),
                        }));
                    }
                }
                "debug.state" => {
                    let state = params["state"].as_str().unwrap_or("idle").to_string();
                    host::log(LogLevel::Info, &format!("openidea-embedded: debug.state {state}"));
                    let was_exited = self.debug_state == "exited";
                    if matches!(state.as_str(), "running" | "halted" | "exited" | "idle") {
                        self.debug_startup_stop = false;
                    }
                    self.debug_state = state.clone();
                    self.update_debug_context();
                    post(&json!({ "type": "debugState", "state": state, "sessionId": params.get("sessionId") }));
                    if state == "exited" && !was_exited && self.agent.is_some() {
                        // Release the Agent's debug actor/session even when GDB or
                        // its server crashes without the user pressing Stop.
                        let _ = self.agent_request("debug.stop", json!({}), Pending::DebugCommand);
                    }
                    if matches!(state.as_str(), "running" | "starting" | "halted" | "stopped") {
                        self.arm_poll();
                    }
                }
                "debug.stopped" => {
                    let reason = params["reason"].as_str().unwrap_or("");
                    host::log(
                        LogLevel::Info,
                        &format!(
                            "openidea-embedded: debug.stopped reason={} func={} at {}:{}",
                            reason,
                            params["func"].as_str().unwrap_or(""),
                            params["fullname"].as_str().unwrap_or(params["file"].as_str().unwrap_or("")),
                            params["line"]
                        ),
                    );
                    if self.debug_startup_stop && reason == "stopped" {
                        // Attach-time halt at the old PC; the queued reset/tbreak
                        // main/continue commands are still running.
                        return;
                    }
                    self.debug_startup_stop = false;
                    self.debug_state = "stopped".into();
                    self.update_debug_context();
                    self.debug_stop = params.clone();
                    // Reveal the stop position in the editor, like a native debugger.
                    let fullname = params["fullname"].as_str().unwrap_or("").trim();
                    let line = params["line"].as_u64().unwrap_or(0) as u32;
                    if !fullname.is_empty() && line > 0 {
                        let pos = Position::new(line.saturating_sub(1), 0);
                        if let Err(error) = host::open_editor(fullname, Some(Range::new(pos, pos))) {
                            host::log(
                                LogLevel::Warn,
                                &format!("openidea-embedded: cannot open {fullname}:{line}: {error}"),
                            );
                        }
                    }
                    post(&json!({ "type": "debugStopped", "stop": params }));
                }
                "debug.stack" => {
                    self.debug_frames = params["frames"].clone();
                    post(&json!({ "type": "debugStack", "frames": params["frames"] }));
                }
                "debug.variables" => {
                    self.debug_variables = params["variables"].clone();
                    post(&json!({ "type": "debugVariables", "variables": params["variables"] }));
                }
                "debug.registers" => {
                    self.debug_registers = params["registers"].clone();
                    post(&json!({ "type": "debugRegisters", "registers": params["registers"] }));
                }
                "debug.breakpoints" => {
                    let enriched = self.enrich_breakpoints(params["breakpoints"].clone());
                    self.debug_breakpoints = enriched.clone();
                    post(&json!({ "type": "debugBreakpoints", "breakpoints": enriched }));
                    self.refresh_breakpoint_decorations();
                }
                "debug.watch" => {
                    let expression = params["expression"].as_str().unwrap_or("").to_string();
                    let entry = if let Some(error) = params["error"].as_str() {
                        json!({ "expression": expression, "error": error })
                    } else {
                        json!({ "expression": expression, "value": params["value"].as_str().unwrap_or("") })
                    };
                    if let Some(existing) = self
                        .debug_watch_results
                        .iter_mut()
                        .find(|item| item["expression"].as_str() == Some(expression.as_str()))
                    {
                        *existing = entry;
                    } else if !expression.is_empty() {
                        self.debug_watch_results.push(entry);
                    }
                    let results = self.debug_watch_results.clone();
                    post(&json!({ "type": "debugWatch", "results": results }));
                }
                "debug.memory" => {
                    post(&json!({ "type": "debugMemory", "memory": params }));
                }
                "debug.disassembly" => {
                    post(&json!({ "type": "debugDisassembly", "instructions": params["instructions"] }));
                }
                "debug.console" => {
                    let text = params["text"].as_str().unwrap_or("");
                    push_capped(&mut self.debug_console, text, DEBUG_CONSOLE_CAP);
                    post(&json!({ "type": "debugConsole", "text": text }));
                }
                "debug.error" => {
                    let msg = params["msg"].as_str().unwrap_or("Debugger error");
                    host::log(LogLevel::Warn, &format!("openidea-embedded: debug.error {msg}"));
                    post(&json!({ "type": "debugError", "msg": msg }));
                    let lower = msg.to_ascii_lowercase();
                    if lower.contains("bulk write timed out") || lower.contains("usb transport") {
                        post(&json!({
                            "type": "notice",
                            "message": "probe-rs USB transport timed out. Check the USB cable/port (avoid hubs), try a lower SWD speed (e.g. 1000-4000 kHz), keep target power stable, and avoid halting the MCU in deep sleep/low-power mode.",
                        }));
                    }
                }
                _ => {}
            }
            return;
        }

        let Some(id) = value.get("id").and_then(Value::as_u64) else { return };
        let Some(pending) = self.agent.as_mut().and_then(|a| a.pending.remove(&id)) else { return };
        if let Some(error) = value.get("error") {
            let message = error.get("message").and_then(Value::as_str).unwrap_or("Agent error").to_string();
            self.on_agent_failure(pending, &message);
            return;
        }
        let result = value.get("result").cloned().unwrap_or(Value::Null);
        match pending {
            Pending::Version => {
                let version = result
                    .get("agentVersion")
                    .and_then(Value::as_str)
                    .filter(|version| !version.is_empty())
                    .map(str::to_owned);
                if let Some(version) = version {
                    self.agent_version = Some(version);
                    self.agent_version_missing = false;
                } else {
                    self.agent_version = None;
                    self.agent_version_missing = true;
                }
                self.post_version();
            }
            Pending::Inspect => {
                self.inspect_pending = false;
                self.on_inspect(result);
            }
            Pending::ProbeList => {
                self.probe = Some(result.clone());
                post(&json!({ "type": "probe", "probe": result }));
            }
            Pending::DeviceList => {
                self.devices = Some(result.clone());
                post(&json!({ "type": "devices", "devices": result }));
                // Once target packs are loaded, correct a stale J-Link alias
                // saved in probe_rs_chip even before the user starts Debug/Flash.
                if let Some(config) = self.config.clone()
                    && (config.debug_backend == "probe-rs" || config.flash_backend == "probe-rs")
                {
                    let resolved = self.resolved_probe_rs_chip(&config);
                    if !resolved.is_empty() && resolved != config.probe_rs_chip.trim() {
                        let mut fixed = config;
                        self.ensure_probe_rs_chip(&mut fixed);
                    }
                }
            }
            Pending::GlobElf => {
                self.elf = Some(result.clone());
                post(&json!({ "type": "elf", "elf": result }));
                if std::mem::take(&mut self.debug_after_glob) {
                    self.start_debug_session();
                }
            }
            Pending::GlobArtifacts => {
                self.artifacts = Some(result.clone());
                post(&json!({ "type": "artifacts", "artifacts": result }));
            }
            Pending::SerialList => {
                let ports = result["ports"].clone();
                self.ports = ports.clone();
                self.ports_error = None;
                post(&json!({ "type": "ports", "ports": ports, "error": Value::Null }));
            }
            Pending::SerialOpen { port, baud, framing } => {
                if let Some(started) = self.serial_connect_started.take() {
                    host::log(
                        LogLevel::Info,
                        &format!("openidea-embedded: serial connect took {} ms", started.elapsed().as_millis()),
                    );
                }
                if self.serial_connect_timed_out {
                    self.serial_connect_timed_out = false;
                    self.serial_connecting = false;
                    if let Some(session_id) = result["sessionId"].as_u64() {
                        if let Err(error) = self.agent_request(
                            "serial.close",
                            json!({ "sessionId": session_id }),
                            Pending::SerialClose { session_id },
                        ) {
                            host::log(
                                LogLevel::Warn,
                                &format!("openidea-embedded: late serial close failed: {error}"),
                            );
                        }
                    }
                    post(&json!({
                        "type": "serialStatus",
                        "connected": false,
                        "error": "Serial connection timed out; the late connection was closed.",
                    }));
                    return;
                }
                self.serial_session = result["sessionId"].as_u64();
                self.serial_connecting = false;
                self.serial_port = Some((port.clone(), baud));
                self.serial_after_seq = 0;
                self.serial_overflow_reported = 0;
                self.serial_read_pending = false;
                let warnings = result["warnings"].clone();
                post(&json!({
                    "type": "serialStatus",
                    "connected": true,
                    "port": port,
                    "baud": baud,
                    "framing": framing,
                    "warnings": warnings,
                }));
                if let Err(error) = self.request_serial_read(true) {
                    post_error("serial.read", &error);
                }
            }
            Pending::SerialClose { session_id } => {
                if self.serial_session == Some(session_id) {
                    self.serial_session = None;
                    self.serial_read_pending = false;
                    post(&json!({ "type": "serialStatus", "connected": false }));
                }
            }
            Pending::SerialRead => {
                self.serial_read_pending = false;
                self.on_serial_read(result);
            }
            Pending::SerialWrite => {}
            Pending::MemoryAnalyze => {
                self.memory_report = Some(result.clone());
                post(&json!({ "type": "memoryReport", "report": result }));
            }
            Pending::QuickCommandsRead => {
                let text = result["text"].as_str().unwrap_or("").to_string();
                self.apply_quick_import_text(&text);
            }
            Pending::TemplateList => {
                let templates = template_metadata(&result);
                let warnings = result["warnings"].clone();
                self.templates = Some(result);
                post(&json!({ "type": "templates", "templates": templates, "warnings": warnings }));
            }
            Pending::StartJob { kind, label, chain_flash } => {
                self.target_attach_warned = false;
                self.build_diag_pending.clear();
                if let Some(job_id) = result["jobId"].as_u64() {
                    self.jobs.insert(job_id, JobState { kind: kind.clone(), label: label.clone(), running: true });
                    self.active_job = Some(job_id);
                    self.chain_flash_after_build = chain_flash;
                    post(&json!({
                        "type": "job",
                        "status": "running",
                        "jobId": job_id,
                        "kind": kind,
                        "label": label,
                    }));
                }
            }
            Pending::CancelJob => {}
            Pending::DebugStart => {
                host::log(
                    LogLevel::Info,
                    &format!(
                        "openidea-embedded: debug.start ok backend={} port={}",
                        result["backend"].as_str().unwrap_or(""),
                        result["port"]
                    ),
                );
                post(&json!({ "type": "debugSession", "active": true, "result": result }));
            }
            Pending::DebugCommand => {}
            Pending::ToolchainDetect => {
                self.toolchain = Some(result.clone());
                self.apply_toolchain_hints(&result);
                post(&json!({ "type": "toolchain", "ok": true, "result": result }));
            }

            Pending::Diagnostics => self.export_diagnostics(result),
        }
    }

    fn on_agent_failure(&mut self, pending: Pending, message: &str) {
        match pending {
            Pending::Version => {
                self.agent_version = None;
                self.agent_version_missing = true;
                host::log(
                    LogLevel::Warn,
                    &format!("openidea-embedded: Agent version ping failed: {message}"),
                );
                self.post_version();
            }
            Pending::Inspect => {
                self.inspect_pending = false;
                post(&json!({ "type": "loading", "active": false }));
                post_error("project.inspect", message);
            }
            Pending::ProbeList => post(&json!({
                "type": "probe",
                "probe": { "available": false, "raw": "", "error": message },
            })),
            Pending::DeviceList => post(&json!({
                "type": "devices",
                "devices": { "targets": [], "probeRsChips": [], "warnings": [message] },
            })),
            Pending::GlobElf => {
                post(&json!({ "type": "elf", "elf": { "matches": [], "error": message } }));
                if std::mem::take(&mut self.debug_after_glob) {
                    post_error("debug.start", &format!("Build succeeded but artifacts could not be refreshed: {message}"));
                }
            }
            Pending::GlobArtifacts => post(&json!({
                "type": "artifacts",
                "artifacts": { "matches": [], "error": message },
            })),
            Pending::SerialList => post(&json!({ "type": "ports", "ports": [], "error": message })),
            Pending::SerialOpen { .. } => {
                if let Some(started) = self.serial_connect_started.take() {
                    host::log(
                        LogLevel::Info,
                        &format!("openidea-embedded: serial connect failed after {} ms", started.elapsed().as_millis()),
                    );
                }
                if self.serial_connect_timed_out {
                    self.serial_connect_timed_out = false;
                    self.serial_connecting = false;
                    return;
                }
                self.serial_connecting = false;
                post(&json!({
                    "type": "serialStatus", "connected": false, "error": message,
                }));
            }
            Pending::SerialClose { session_id } => {
                if self.serial_session == Some(session_id) {
                    self.serial_session = None;
                    self.serial_read_pending = false;
                    post(&json!({
                        "type": "serialStatus", "connected": false, "error": message,
                    }));
                }
            }
            Pending::SerialWrite => post_error("serial", message),
            Pending::SerialRead => {
                self.serial_read_pending = false;
                self.serial_session = None;
                post(&json!({
                    "type": "serialStatus", "connected": false, "error": message,
                }));
            }
            Pending::StartJob { kind, .. } => {
                if kind == "build" && std::mem::take(&mut self.debug_after_build) {
                    post(&json!({ "type": "notice", "message": "Build could not start; Debug was cancelled." }));
                }
                post_error(&kind, message);
            }
            Pending::CancelJob => post_error("job.cancel", message),
            Pending::DebugStart => {
                self.debug_state = "idle".into();
                self.debug_startup_stop = false;
                self.update_debug_context();
                host::log(LogLevel::Warn, &format!("openidea-embedded: debug.start failed: {message}"));
                post(&json!({ "type": "debugState", "state": "idle" }));
                post_error("debug.start", message);
            }
            Pending::DebugCommand => post_error("debug", message),
            Pending::ToolchainDetect => post(&json!({ "type": "toolchain", "ok": false, "error": message })),
            Pending::Diagnostics => post_error("ui.exportDiagnostics", message),
            Pending::MemoryAnalyze => post_error("memory.analyze", message),
            Pending::QuickCommandsRead => post_error("serial.quickImport", message),
            Pending::TemplateList => post(&json!({
                "type": "templates",
                "templates": [],
                "warnings": [message],
            })),
        }
    }

    fn on_inspect(&mut self, result: Value) {
        self.detected = Some(result.clone());
        let first_load = !self.config_loaded;
        if first_load {
            let stored_raw = host::storage::get(&config_key(&self.project_root)).ok().flatten();
            let stored_value = stored_raw.as_deref().and_then(|text| serde_json::from_str::<Value>(text).ok());
            let stored = self.load_stored_config();
            let fresh = stored.is_none();
            // `apply_detected` fills only empty/untouched fields, so stored user edits
            // survive while newly added settings (debug backend/device, serial pane
            // position, menuconfig...) get their detected defaults once.
            // Project `mcu-tools.toml` metadata is applied only once: after that,
            // saved choices -- even values equal to built-in defaults such as SWD
            // or the legacy flash command -- must never be overwritten by project
            // metadata on a later open.
            let base = match stored {
                Some(config) => sanitize(config),
                None => ProjectConfig::default(),
            };
            let apply_mcu_metadata = !base.mcu_tools_prefilled;
            let mut detected_for_config = result.clone();
            if !apply_mcu_metadata {
                detected_for_config["mcuTools"] = Value::Null;
            }
            let mut config = apply_detected(base, &detected_for_config, self.has_kconfig);
            fill_empty_mcu_metadata(&mut config, &result);
            let mut config = sanitize(config);
            if apply_mcu_metadata {
                config.mcu_tools_prefilled = true;
            }
            let changed = stored_value
                .as_ref()
                .map(|old| serde_json::to_value(&config).ok().as_ref() != Some(old))
                .unwrap_or(true);
            self.config = Some(config.clone());
            self.config_loaded = true;
            if fresh || changed {
                self.save_config();
            }
            post(&json!({ "type": "config", "config": config }));
            post(&json!({ "type": "detected", "detected": result }));
            if let Err(error) = self.request_elf() {
                post_error("file.glob", &error);
            }
            if let Err(error) = self.request_artifacts() {
                post_error("file.glob", &error);
            }
            if let Err(error) = self.request_serial_list() {
                post_error("serial.refresh", &error);
            }
            if let Err(error) = self.request_devices() {
                post_error("device.list", &error);
            }
            if let Err(error) = self.request_templates() {
                post_error("template.list", &error);
            }
            post(&json!({ "type": "loading", "active": false }));
            if let Some(kind) = self.queued_job.take() {
                self.start_job(&kind);
            } else if let Some(message) = self.queued_message.take() {
                self.resume_queued_message(&message);
            }
            self.notify_redetected(&result);
            self.apply_pending_breakpoint_toggle();
            self.refresh_breakpoint_decorations();
            return;
        }

        // A refresh: detected data changes, user edits in the config stay.
        let mut changed = false;
        if let Some(config) = self.config.clone()
            && (config.preset.is_empty() || config.default_preset.is_empty())
        {
            let mut detected_for_config = result.clone();
            if config.mcu_tools_prefilled {
                detected_for_config["mcuTools"] = Value::Null;
            }
            let mut filled = apply_detected(config, &detected_for_config, self.has_kconfig);
            fill_empty_mcu_metadata(&mut filled, &result);
            let filled = sanitize(filled);
            self.config = Some(filled.clone());
            changed = true;
            post(&json!({ "type": "config", "config": filled }));
        }
        if changed {
            self.save_config();
        }
        post(&json!({ "type": "detected", "detected": result.clone() }));
        if let Err(error) = self.request_elf() {
            post_error("file.glob", &error);
        }
        if let Err(error) = self.request_artifacts() {
            post_error("file.glob", &error);
        }
        self.notify_redetected(&result);
        self.apply_pending_breakpoint_toggle();
        self.refresh_breakpoint_decorations();
    }

    fn notify_redetected(&mut self, result: &Value) {
        if !self.redetect_pending {
            return;
        }
        self.redetect_pending = false;
        let presets = result["presets"].as_array().map(|a| a.len()).unwrap_or(0);
        let sources = result["sourceFiles"].as_u64().unwrap_or(0);
        let cmake = result["cmakeLists"].as_bool().unwrap_or(false);
        host::log(
            LogLevel::Info,
            &format!("openidea-embedded: project re-detected presets={presets} sources={sources} cmakeLists={cmake}"),
        );
        post(&json!({
            "type": "notice",
            "message": if presets > 0 {
                format!("Project re-detected: {presets} CMake preset(s), {sources} source file(s).")
            } else if cmake {
                format!("Project re-detected: CMakeLists.txt found, {sources} source file(s) (no CMakePresets.json).")
            } else {
                format!("Project re-detected: no CMake build found, {sources} source file(s). Use the new-project guide or configure manually.")
            },
        }));
    }

    fn on_job_exit(&mut self, params: &Value) {
        let job_id = params["jobId"].as_u64();
        let success = params["success"].as_bool().unwrap_or(false);
        let cancelled = params["cancelled"].as_bool().unwrap_or(false);
        if let Some(id) = job_id
            && let Some(job) = self.jobs.get_mut(&id)
        {
            job.running = false;
        }
        let chain = std::mem::take(&mut self.chain_flash_after_build);
        let debug_after = std::mem::take(&mut self.debug_after_build);
        if self.active_job == job_id {
            self.active_job = None;
        }
        post(&json!({
            "type": "job",
            "status": "exit",
            "jobId": job_id,
            "code": params["code"],
            "success": success,
            "cancelled": cancelled,
            "error": params.get("error").cloned().unwrap_or(Value::Null),
        }));
        if success {
            if debug_after {
                match self.request_elf() {
                    Ok(()) => self.debug_after_glob = true,
                    Err(error) => {
                        post_error("file.glob", &error);
                        post_error("debug.start", &format!("Build succeeded but artifacts could not be refreshed: {error}"));
                    }
                }
            } else {
                if let Err(error) = self.request_elf() {
                    post_error("file.glob", &error);
                }
            }
            if let Err(error) = self.request_artifacts() {
                post_error("file.glob", &error);
            }
            if chain {
                self.start_job("flash");
            }
        } else if debug_after {
            self.debug_after_glob = false;
            post(&json!({ "type": "notice", "message": "Build failed or was cancelled; Debug was not started." }));
        }
    }

    // ----- workbench view (everything lives in this one page) -------------------

    fn handle_workbench(&mut self, text: &str, ctx: &Invocation) {
        let message: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(error) => {
                post_error("parse", &format!("Malformed message: {error}"));
                return;
            }
        };
        let op = message.get("op").and_then(Value::as_str).unwrap_or("").to_owned();
        if op != "serial.tick" {
            self.post_version();
        }
        // A web page can outlive a plugin reload and then never sends `init`
        // again; any interaction must be able to load the configuration lazily.
        let needs_config = matches!(
            op.as_str(),
            "build.configure"
                | "build.menuconfig"
                | "build.build"
                | "build.rebuild"
                | "build.clean"
                | "build.flash"
                | "build.buildFlash"
                | "debug.start"
                | "debug.continue"
                | "debug.halt"
                | "debug.step_over"
                | "debug.step_into"
                | "debug.step_out"
                | "debug.reset"
                | "debug.to_main"
                | "debug.break_add"
                | "debug.break_remove"
                | "debug.break_update"
                | "debug.watch_add"
                | "debug.watch_remove"
                | "debug.read_memory"
                | "debug.disassemble"
                | "debug.select_frame"
                | "debug.run_to"
                | "probe.refresh"
                | "device.refresh"
                | "serial.refresh"
                | "serial.connect"
                | "serial.send"
                | "serial.quickExport"
                | "serial.quickImport"
                | "memory.analyze"
                | "analyze.run"
                | "template.refresh"
                | "config.applyMetadata"
        );
        if !self.config_loaded && op != "init" {
            if let Err(error) = self.request_inspect() {
                post_error("project.inspect", &error);
                return;
            }
            if needs_config {
                if let Some(kind) = op.strip_prefix("build.") {
                    self.queued_job = Some(kind.to_owned());
                } else {
                    self.queued_message = Some(message);
                }
                return;
            }
        }
        match op.as_str() {
            "init" => self.wb_init(),
            "project.redetect" => {
                self.redetect_pending = true;
                if let Err(error) = self.request_inspect() {
                    self.redetect_pending = false;
                    post_error("project.redetect", &error);
                }
            }
            "toolchain.detect" => {
                // Reuse the persistent Agent and its async detect task so the
                // workbench stays responsive while external tools answer.
                // Project CMakePresets toolchain hints are suggestions only;
                // never forward them to automatic probing (the Agent would run
                // `gcc --version`/`gdb --version` on project-supplied binaries).
                let params = toolchain_detect_params(self.detected.as_ref());
                if let Err(error) = self.agent_request("toolchain.detect", params, Pending::ToolchainDetect) {
                    post(&json!({ "type": "toolchain", "ok": false, "error": error }));
                }
            }
            "config.save" => self.op_config_save(&message),
            "config.applyMetadata" => self.op_apply_metadata(),
            "project.scaffold" => self.op_scaffold(&message, ctx),
            "template.refresh" => {
                if let Err(error) = self.request_templates() {
                    post(&json!({ "type": "templates", "templates": [], "warnings": [error] }));
                }
            }
            "config.setDefault" => self.op_set_default(&message),
            "ui.openPermissions" => {
                if let Err(error) = host::open_permissions() {
                    post_error(
                        "ui.openPermissions",
                        &format!("Cannot open the permission page ({error}). Open Settings > Plugins > OpenIDEA Embedded > Permissions manually."),
                    );
                }
            }
            "ui.openLocation" => self.op_open_location(&message),
            "ui.exportDiagnostics" => {
                if let Err(error) = self.agent_request("diagnostics.snapshot", json!({}), Pending::Diagnostics) {
                    post_error("ui.exportDiagnostics", &error);
                } else {
                    post(&json!({ "type": "notice", "message": "Collecting diagnostics..." }));
                }
            }
            "ui.openUrl" => {
                let url = message.get("url").and_then(Value::as_str).unwrap_or("");
                if url == AGENT_DOWNLOAD_URL || url.starts_with("https://github.com/wjsxgd-wj/openidea-embedded") {
                    if let Err(error) = host::open_url(url) {
                        post_error("ui.openUrl", &error.to_string());
                    }
                } else {
                    post_error("ui.openUrl", "Blocked URL");
                }
            }
            "build.configure" => { self.start_job("configure"); }
            "build.menuconfig" => { self.start_job("menuconfig"); }
            "build.build" => { self.start_job("build"); }
            "build.rebuild" => { self.start_job("rebuild"); }
            "build.clean" => { self.start_job("clean"); }
            "build.flash" => { self.start_job("flash"); }
            "build.buildFlash" => { self.start_job("build_flash"); }
            "analyze.run" => { self.run_or_queue_job("analyze"); }
            "memory.analyze" => self.op_memory_analyze(&message),
            "job.cancel" => self.op_cancel_job(),
            "probe.refresh" => {
                if let Err(error) = self.request_probe() {
                    post_error("probe.refresh", &error);
                }
            }
            "device.refresh" => {
                if let Err(error) = self.request_devices() {
                    post_error("device.list", &error);
                }
            }
            // ----- serial -----------------------------------------------------
            "serial.refresh" => {
                if let Err(error) = self.request_serial_list() {
                    post_error("serial.refresh", &error);
                }
            }
            "serial.connect" => self.op_serial_connect(&message),
            "serial.disconnect" => self.op_serial_disconnect(),
            "serial.send" => self.op_serial_send(&message),
            "serial.clearLog" => self.serial_log.clear(),
            "serial.saveLog" => self.op_save_log(),
            "serial.quickExport" => self.op_quick_export(&message),
            "serial.quickImport" => self.op_quick_import(),
            "serial.revealOutput" => {
                if let Err(error) = host::output_reveal(OUTPUT_CHANNEL) {
                    post_error("serial.revealOutput", &error.to_string());
                }
            }
            "serial.clearOutput" => {
                let _ = host::output_clear(OUTPUT_CHANNEL);
            }
            // High-frequency drain driven by the page while the serial port is
            // open. Host timer events run only every ~250 ms, which made serial
            // replies look slow; view events run immediately, so the page ticks
            // this at ~25 ms while visible.
            "serial.tick" => {
                self.check_serial_connect_timeout();
                if self.serial_connecting || self.serial_session.is_some() {
                    self.poll_agent_impl(false);
                    if self.serial_session.is_some() && !self.serial_connecting {
                        // Page-driven high-frequency ticks already poll stdout;
                        // do not reset the host timer on every tick (scheduling
                        // churn made clicks/replies late). The 250 ms host timer
                        // remains the hidden/background fallback.
                        let _ = self.request_serial_read(false);
                    }
                }
            }
            // ----- debugger ---------------------------------------------------
            "debug.start" => self.start_debug(),
            "debug.continue" => self.debug_command("debug.continue", json!({}), "debug.continue"),
            "debug.halt" => self.debug_command("debug.halt", json!({}), "debug.halt"),
            "debug.step_over" => self.debug_command("debug.step_over", json!({}), "debug.step_over"),
            "debug.step_into" => self.debug_command("debug.step_into", json!({}), "debug.step_into"),
            "debug.step_out" => self.debug_command("debug.step_out", json!({}), "debug.step_out"),
            "debug.reset" => self.debug_command("debug.reset", json!({}), "debug.reset"),
            "debug.to_main" => self.debug_command("debug.to_main", json!({}), "debug.to_main"),
            "debug.stop" => self.debug_command("debug.stop", json!({}), "debug.stop"),
            "debug.refresh" => self.debug_command("debug.refresh", json!({}), "debug.refresh"),
            "debug.break_list" => self.debug_command("debug.break_list", json!({}), "debug.break_list"),
            "debug.break_add" => {
                let location = message.get("location").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if location.is_empty() {
                    post_error("debug.break_add", "Enter a location such as src/main.c:42 or main");
                } else {
                    self.op_debug_add_breakpoint(location);
                }
            }
            "debug.break_remove" => self.op_debug_remove_breakpoint(&message),
            "debug.break_update" => self.op_debug_update_breakpoint(&message),
            "debug.watch_add" => self.op_debug_watch_change(&message, false),
            "debug.watch_remove" => self.op_debug_watch_change(&message, true),
            "debug.read_memory" => {
                let address = message.get("address").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if address.is_empty() {
                    post_error("debug.read_memory", "Enter a memory address (e.g. 0x20000000)");
                } else {
                    let length = message.get("length").cloned().unwrap_or(json!(64));
                    self.debug_command(
                        "debug.read_memory",
                        json!({ "address": address, "length": length }),
                        "debug.read_memory",
                    );
                }
            }
            "debug.disassemble" => {
                let start = message.get("start").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if start.is_empty() {
                    post_error("debug.disassemble", "Enter a start address (e.g. 0x08000000 or PC)");
                } else {
                    let mut params = json!({ "start": start });
                    if let Some(length) = message.get("length") {
                        params["length"] = length.clone();
                    }
                    self.debug_command("debug.disassemble", params, "debug.disassemble");
                }
            }
            "debug.select_frame" => {
                if let Some(level) = message.get("level").and_then(Value::as_u64) {
                    self.debug_command("debug.select_frame", json!({ "level": level }), "debug.select_frame");
                }
            }
            "debug.run_to" => {
                let location = message.get("location").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if location.is_empty() {
                    post_error("debug.run_to", "Run to Cursor needs a location");
                } else {
                    self.debug_command("debug.run_to", json!({ "location": location }), "debug.run_to");
                }
            }
            other => post_error(other, &format!("Unsupported operation: {other}")),
        }
    }

    fn wb_init(&mut self) {
        self.update_debug_context();
        if self.config_loaded {
            self.send_wb_snapshot();
        }
        if let Err(error) = self.request_inspect() {
            post_error("project.inspect", &error);
        }
    }

    fn send_wb_snapshot(&self) {
        if let Some(config) = &self.config {
            post(&json!({ "type": "config", "config": config }));
        }
        if let Some(detected) = &self.detected {
            post(&json!({ "type": "detected", "detected": detected }));
        }
        if let Some(probe) = &self.probe {
            post(&json!({ "type": "probe", "probe": probe }));
        }
        if let Some(devices) = &self.devices {
            post(&json!({ "type": "devices", "devices": devices }));
        }
        if let Some(elf) = &self.elf {
            post(&json!({ "type": "elf", "elf": elf }));
        }
        if let Some(artifacts) = &self.artifacts {
            post(&json!({ "type": "artifacts", "artifacts": artifacts }));
        }
        let jobs: Vec<Value> = self
            .jobs
            .iter()
            .map(|(id, job)| json!({ "jobId": id, "kind": job.kind, "label": job.label, "running": job.running }))
            .collect();
        post(&json!({ "type": "jobs", "jobs": jobs, "active": self.active_job }));
        post(&json!({ "type": "ports", "ports": &self.ports, "error": &self.ports_error }));
        post(&json!({ "type": "serialLog", "text": tail_chars(&self.serial_log, SNAPSHOT_LOG_CAP) }));
        if let Some(report) = &self.memory_report {
            post(&json!({ "type": "memoryReport", "report": report }));
        }
        if let Some(result) = &self.templates {
            post(&json!({
                "type": "templates",
                "templates": template_metadata(result),
                "warnings": result["warnings"],
            }));
        }
        let (port, baud) = match &self.serial_port {
            Some((port, baud)) => (Some(port.clone()), Some(*baud)),
            None => (None, None),
        };
        let framing = self.config.as_ref().map(serial_framing_label).unwrap_or_default();
        post(&json!({
            "type": "serialStatus",
            "connected": self.serial_session.is_some(),
            "port": port,
            "baud": baud,
            "framing": framing,
        }));
        post(&json!({
            "type": "debugSnapshot",
            "state": if self.debug_state.is_empty() { "idle" } else { self.debug_state.as_str() },
            "stop": self.debug_stop,
            "frames": self.debug_frames,
            "variables": self.debug_variables,
            "registers": self.debug_registers,
            "breakpoints": self.debug_breakpoints,
            "watchResults": self.debug_watch_results,
            "console": tail_chars(&self.debug_console, DEBUG_CONSOLE_CAP),
        }));
    }

    // ----- config ops --------------------------------------------------------------

    fn op_config_save(&mut self, message: &Value) {
        let Some(payload) = message.get("config") else {
            post_error("config.save", "Missing configuration payload");
            return;
        };
        let Ok(parsed) = serde_json::from_value::<ProjectConfig>(payload.clone()) else {
            post_error("config.save", "Invalid configuration");
            return;
        };
        let mut config = sanitize(parsed);
        // Breakpoints are plugin-managed (persisted by Debug actions). The page's
        // cfg snapshot may predate the latest breakpoint add/remove, so never let
        // a Config save (e.g. switching debug backend) overwrite this list.
        if let Some(existing) = &self.config {
            config.debug_breakpoints = existing.debug_breakpoints.clone();
            config.debug_breakpoint_meta = existing.debug_breakpoint_meta.clone();
            config.debug_watch = existing.debug_watch.clone();
        }
        let preset_changed = self.config.as_ref().map(|c| c.preset != config.preset).unwrap_or(true);
        let pattern_changed = self
            .config
            .as_ref()
            .map(|c| elf_pattern_of(c) != elf_pattern_of(&config))
            .unwrap_or(true);
        self.config = Some(config.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": config }));
        if let Some(result) = self.toolchain.clone() {
            self.apply_toolchain_hints(&result);
        }
        if preset_changed || pattern_changed {
            if let Err(error) = self.request_elf() {
                post_error("file.glob", &error);
            }
            if let Err(error) = self.request_artifacts() {
                post_error("file.glob", &error);
            }
        }
    }

    fn op_apply_metadata(&mut self) {
        let Some(detected) = self.detected.clone() else {
            post_error("config.applyMetadata", "Project has not been inspected yet");
            return;
        };
        let has_metadata = detected["mcuTools"].is_object()
            && detected["mcuTools"].get("present").and_then(Value::as_bool) != Some(false);
        if !has_metadata {
            post_error("config.applyMetadata", "No mcu-tools.toml metadata found in project");
            return;
        }
        let Some(current) = self.config.clone() else {
            post_error("config.applyMetadata", "Configuration is not loaded yet");
            return;
        };
        let mut config = sanitize(apply_mcu_tools_metadata(current, &detected));
        if let Some(existing) = &self.config {
            config.debug_breakpoints = existing.debug_breakpoints.clone();
            config.debug_breakpoint_meta = existing.debug_breakpoint_meta.clone();
            config.debug_watch = existing.debug_watch.clone();
        }
        if !config.target_profile.is_empty() {
            let name = config.target_profile.clone();
            config.target_history.retain(|item| !item.eq_ignore_ascii_case(&name));
            config.target_history.insert(0, name);
            config.target_history.truncate(16);
        }
        let pattern_changed = self
            .config
            .as_ref()
            .map(|old| elf_pattern_of(old) != elf_pattern_of(&config))
            .unwrap_or(true);
        self.config = Some(config.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": config }));
        post(&json!({
            "type": "notice",
            "message": "Applied project metadata from mcu-tools.toml"
        }));
        if pattern_changed {
            if let Err(error) = self.request_elf() {
                post_error("file.glob", &error);
            }
            if let Err(error) = self.request_artifacts() {
                post_error("file.glob", &error);
            }
        }
    }

    fn op_set_default(&mut self, message: &Value) {
        let preset = message.get("preset").and_then(Value::as_str).unwrap_or("").trim().to_owned();
        if preset.is_empty() {
            post_error("config.setDefault", "No preset selected");
            return;
        }
        let Some(mut config) = self.config.clone() else {
            post_error("config.setDefault", "Configuration is not loaded yet");
            return;
        };
        config.default_preset = preset;
        self.config = Some(config.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": config }));
    }

    // ----- build / flash jobs --------------------------------------------------------

    fn run_or_queue_job(&mut self, kind: &str) {
        if !self.config_loaded {
            if let Err(error) = self.request_inspect() {
                post_error("project.inspect", &error);
                return;
            }
            self.queued_job = Some(kind.to_owned());
            post(&json!({ "type": "notice", "message": "Loading project configuration; the queued action will start automatically…" }));
            return;
        }
        self.start_job(kind);
    }

    fn start_job(&mut self, kind: &str) -> bool {
        if self.active_job.is_some() {
            post_error(kind, "A task is already running. Wait for it to finish or cancel it.");
            return false;
        }
        let Some(mut config) = self.config.clone() else {
            post_error(kind, "Configuration is not loaded yet");
            return false;
        };
        if kind == "flash"
            && let Some(tool) = native_flash_tool(&config)
        {
            return self.start_native_flash(&mut config, tool);
        }
        if kind == "analyze" && config.analyze_cmd.trim().is_empty() {
            post_error("analyze", "Analyze command is empty; set it in Config > Tools.");
            return false;
        }
        let (template, label, chain_flash, job_kind) = match kind {
            "configure" => (&config.configure_cmd, "Configure", false, "configure"),
            "menuconfig" => (&config.menuconfig_cmd, "menuconfig", false, "menuconfig"),
            "analyze" => (&config.analyze_cmd, "Analyze", false, "analyze"),
            "build" => (&config.build_cmd, "Build", false, "build"),
            "rebuild" => (&config.rebuild_cmd, "Rebuild", false, "rebuild"),
            "clean" => (&config.clean_cmd, "Clean", false, "clean"),
            "flash" => (&config.flash_cmd, "Flash", false, "flash"),
            "build_flash" => (&config.build_cmd, "Build", true, "build"),
            _ => {
                post_error(kind, "Unknown task");
                return false;
            }
        };
        let elf = elf_pattern_of(&config);
        let cxx = sibling_tool_from_gcc(&config.toolchain_gcc, "-g++").unwrap_or_default();
        let gdb = config.gdb_path.trim().to_string();
        let configure_preset = effective_configure_preset(&config).to_string();
        let vars = [
            ("preset", config.preset.as_str()),
            ("configure_preset", configure_preset.as_str()),
            ("build_dir", config.build_dir.as_str()),
            ("elf", elf.as_str()),
            ("cc", config.toolchain_gcc.as_str()),
            ("cxx", cxx.as_str()),
            ("gdb", gdb.as_str()),
        ];
        let (program, args) = match build_command(template, &vars) {
            Ok(command) => command,
            Err(error) => {
                post_error(kind, &error);
                return false;
            }
        };
        // Switch the workbench to the Output tab even when the task was started
        // from the IDE main toolbar instead of a button inside the page.
        post(&json!({ "type": "activateTab", "tab": "output" }));
        let pending = Pending::StartJob { kind: job_kind.to_owned(), label: label.to_owned(), chain_flash };
        let params = json!({ "kind": job_kind, "label": label, "program": program, "args": args });
        match self.agent_request("job.start", params, pending) {
            Ok(()) => {
                post(&json!({ "type": "starting", "kind": job_kind, "label": label }));
                true
            }
            Err(error) => {
                post_error(kind, &error);
                false
            }
        }
    }

    /// Resolves the artifact for Agent-native flash: explicit `flash_file`, else
    /// the Debug ELF selection (preferred artifact or first glob match).
    fn flash_artifact(&self, config: &ProjectConfig) -> Result<String, String> {
        let explicit = config.flash_file.trim();
        if !explicit.is_empty() {
            if !is_safe_project_path(explicit) {
                return Err("Flash artifact path must stay inside the project root".into());
            }
            return Ok(explicit.to_string());
        }
        self.debug_elf(config).map_err(|error| {
            if error.contains("ELF") {
                error.replace("ELF", "Flash artifact")
            } else {
                error
            }
        })
    }

    /// If the user typed the J-Link device name into probe-rs chip (or left
    /// probe-rs chip empty), map it through the loaded target profile to the
    /// real probe-rs variant name. Pack manifests can provide explicit
    /// `jlink_defaults` for ambiguous many-to-one names; without a default,
    /// only a unique target match is auto-mapped (never guess the first variant).
    fn probe_chip_for_jlink(&self, jlink: &str) -> Option<String> {
        let jlink = jlink.trim();
        if jlink.is_empty() {
            return None;
        }
        let devices = self.devices.as_ref()?;
        if let Some(defaults) = devices.get("jlinkDefaults").and_then(Value::as_object) {
            for (device, chip) in defaults {
                if device.eq_ignore_ascii_case(jlink) {
                    if let Some(chip) = chip
                        .as_str()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                    {
                        return Some(chip.to_string());
                    }
                }
            }
        }
        let targets = devices.get("targets")?.as_array()?;
        let mut found: Option<String> = None;
        for target in targets {
            let jlink_device = target["jlinkDevice"]
                .as_str()
                .filter(|value| !value.is_empty())
                .or_else(|| target["name"].as_str())
                .unwrap_or("");
            if !jlink_device.eq_ignore_ascii_case(jlink) {
                continue;
            }
            let probe_chip = target["probeRsChip"]
                .as_str()
                .filter(|value| !value.is_empty())
                .or_else(|| target["name"].as_str())?;
            match &found {
                None => found = Some(probe_chip.to_string()),
                Some(existing) if existing.eq_ignore_ascii_case(probe_chip) => {}
                Some(_) => return None,
            }
        }
        found
    }

    fn resolved_probe_rs_chip(&self, config: &ProjectConfig) -> String {
        let chip = config.probe_rs_chip.trim();
        if !chip.is_empty() {
            return self.probe_chip_for_jlink(chip).unwrap_or_else(|| chip.to_string());
        }
        self.probe_chip_for_jlink(config.jlink_device.trim()).unwrap_or_default()
    }

    fn ensure_probe_rs_chip(&mut self, config: &mut ProjectConfig) {
        let resolved = self.resolved_probe_rs_chip(config);
        if resolved.is_empty() || resolved == config.probe_rs_chip.trim() {
            return;
        }
        let previous = config.probe_rs_chip.trim().to_string();
        config.probe_rs_chip = resolved.clone();
        let updated = config.clone();
        self.config = Some(updated.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": updated }));
        let detail = if previous.is_empty() {
            format!("probe-rs chip set to {resolved} from the selected target profile.")
        } else {
            format!("probe-rs chip corrected from {previous} to {resolved} using the target profile.")
        };
        post(&json!({ "type": "notice", "message": detail }));
    }

    /// Applies the selected Toolchain family / GCC path to detected toolchains.
    /// Auto/ARM/RISC-V fill GCC and GDB only while they are still empty, the ARM
    /// default, or a path previously auto-selected from detection; explicit
    /// custom paths are never overwritten. Custom family leaves fields alone.
    fn apply_toolchain_hints(&mut self, result: &Value) {
        let Some(mut config) = self.config.clone() else { return };
        let family_setting = config.toolchain_family.trim().to_ascii_lowercase();
        if family_setting == "custom" {
            return;
        }
        let candidates = toolchain_candidates_from_result(result);
        if candidates.is_empty() {
            return;
        }
        let requested_gcc = config.toolchain_gcc.trim().to_string();
        let known_gccs: Vec<String> = candidates
            .iter()
            .filter(|candidate| !candidate.gcc.is_empty())
            .map(|candidate| candidate.gcc.clone())
            .collect();
        let known_gdbs: Vec<String> = candidates
            .iter()
            .filter(|candidate| !candidate.gdb.is_empty())
            .map(|candidate| candidate.gdb.clone())
            .collect();

        let mut selected: Option<ToolchainCandidate> = None;
        let pick_family_candidate = |family: &str| -> Option<ToolchainCandidate> {
            candidates
                .iter()
                .filter(|candidate| candidate.family == family)
                .find(|candidate| !candidate.gdb.is_empty())
                .or_else(|| candidates.iter().find(|candidate| candidate.family == family))
                .cloned()
        };
        match family_setting.as_str() {
            "arm" | "riscv" => {
                let family = family_setting.as_str();
                if !requested_gcc.is_empty() {
                    let detected_match = candidates
                        .iter()
                        .find(|candidate| gcc_matches(&candidate.gcc, &requested_gcc));
                    if let Some(found) = detected_match.filter(|candidate| candidate.family == family) {
                        selected = Some(found.clone());
                    } else if detected_match.is_some() {
                        // The saved GCC belongs to another detected family
                        // (usually auto-filled earlier); follow the new family.
                        selected = pick_family_candidate(family);
                    } else if let Some(gdb) = sibling_gdb_from_gcc(&requested_gcc) {
                        selected = Some(ToolchainCandidate {
                            family: family.to_string(),
                            gcc: requested_gcc.clone(),
                            gdb,
                        });
                    } else {
                        selected = pick_family_candidate(family);
                    }
                } else {
                    selected = pick_family_candidate(family);
                }
            }
            _ => {
                // Auto: honor an explicit GCC choice, or auto-select only when
                // exactly one toolchain family is present.
                if !requested_gcc.is_empty() {
                    if let Some(found) = candidates
                        .iter()
                        .find(|candidate| gcc_matches(&candidate.gcc, &requested_gcc))
                    {
                        selected = Some(found.clone());
                    } else {
                        let lower = requested_gcc.to_ascii_lowercase();
                        let inferred = if lower.contains("riscv") {
                            Some("riscv")
                        } else if lower.contains("arm-none-eabi") || lower.contains("arm-none-elf") {
                            Some("arm")
                        } else {
                            None
                        };
                        if let Some(family) = inferred {
                            if let Some(gdb) = sibling_gdb_from_gcc(&requested_gcc) {
                                selected = Some(ToolchainCandidate {
                                    family: family.to_string(),
                                    gcc: requested_gcc.clone(),
                                    gdb,
                                });
                            } else {
                                selected = pick_family_candidate(family);
                            }
                        }
                    }
                } else {
                    let families: BTreeSet<String> = candidates
                        .iter()
                        .map(|candidate| candidate.family.clone())
                        .collect();
                    if families.len() == 1 {
                        selected = candidates
                            .iter()
                            .find(|candidate| !candidate.gdb.is_empty())
                            .or_else(|| candidates.first())
                            .cloned();
                    }
                }
            }
        }
        let Some(selected) = selected else { return };
        let mut changed = false;
        let current_gdb = config.gdb_path.trim().to_string();
        if !selected.gdb.is_empty()
            && is_auto_tool_path(&current_gdb, &known_gdbs, "arm-none-eabi-gdb")
            && !current_gdb.eq_ignore_ascii_case(&selected.gdb)
        {
            config.gdb_path = selected.gdb.clone();
            changed = true;
        }
        let current_gcc = config.toolchain_gcc.trim().to_string();
        if !selected.gcc.is_empty()
            && is_auto_tool_path(&current_gcc, &known_gccs, "")
            && !current_gcc.eq_ignore_ascii_case(&selected.gcc)
        {
            config.toolchain_gcc = selected.gcc.clone();
            changed = true;
        }
        if changed {
            let updated = config.clone();
            self.config = Some(updated.clone());
            self.save_config();
            post(&json!({ "type": "config", "config": updated }));
            post(&json!({
                "type": "notice",
                "message": format!(
                    "Toolchain selection: family={} GCC={} GDB={}",
                    updated.toolchain_family, updated.toolchain_gcc, updated.gdb_path
                )
            }));
        }
    }

    fn native_flash_params(&self, config: &ProjectConfig, tool: &str, file: &str) -> Result<Value, String> {
        if tool == "probe-rs" && config.debug_protocol == "cjtag" {
            return Err("probe-rs does not support cJTAG; select the J-Link flash backend for cJTAG".into());
        }
        if file.to_ascii_lowercase().ends_with(".bin") && config.flash_address.trim().is_empty() {
            return Err("Flashing a .bin artifact needs a load address; set Flash address in Config.".into());
        }
        let mut params = json!({
            "tool": tool,
            "file": file,
            "protocol": config.debug_protocol,
            "speed": config.debug_speed,
            "erase": config.flash_erase,
            "reset": config.flash_reset,
            "run": config.flash_run,
        });
        if !config.flash_address.trim().is_empty() {
            params["address"] = json!(config.flash_address.trim());
        }
        if tool == "probe-rs" {
            let chip = self.resolved_probe_rs_chip(config);
            if chip.is_empty() && config.probe_rs_chip_yaml.trim().is_empty() {
                return Err("probe-rs flash needs a chip/target; set it in Config > Debug.".into());
            }
            params["probe_rs"] = json!(config.probe_rs_program);
            params["chip"] = json!(chip);
            params["chip_yaml"] = json!(config.probe_rs_chip_yaml.trim());
            params["device"] = json!(config.jlink_device.trim());
        } else {
            if config.jlink_device.trim().is_empty() {
                return Err("J-Link flash needs a device; set it in Config > Debug.".into());
            }
            params["device"] = json!(config.jlink_device.trim());
            params["jlink_gdbserver"] = json!(config.jlink_gdbserver);
        }
        Ok(params)
    }

    /// Returns `(expected, configured)` when project `mcu-tools.toml` metadata
    /// specifies a different debug protocol than Config. Flashing with the
    /// wrong interface makes J-Link fail/retry with huge repeated output, so
    /// native flash refuses to launch until the mismatch is resolved.
    fn flash_protocol_mismatch(&self, config: &ProjectConfig) -> Option<(String, String)> {
        let expected = self
            .detected
            .as_ref()?
            .get("mcuTools")?
            .get("debugProtocol")?
            .as_str()?
            .trim()
            .to_ascii_lowercase();
        let expected = match expected.as_str() {
            "swd" => "swd",
            "jtag" => "jtag",
            "cjtag" | "cjt" => "cjtag",
            _ => return None,
        };
        let configured = config.debug_protocol.trim().to_ascii_lowercase();
        if configured != expected {
            Some((expected.to_string(), configured))
        } else {
            None
        }
    }

    fn start_native_flash(&mut self, config: &mut ProjectConfig, tool: &str) -> bool {
        if let Some((expected, configured)) = self.flash_protocol_mismatch(config) {
            post_error(
                "flash",
                &format!(
                    "Project mcu-tools.toml specifies protocol `{expected}`, but Config -> Debug uses `{configured}`. Change Config -> Debug -> Protocol to `{expected}` (or update mcu-tools.toml) before flashing."
                ),
            );
            return false;
        }
        if tool == "probe-rs" {
            self.ensure_probe_rs_chip(config);
        }
        let file = match self.flash_artifact(config) {
            Ok(file) => file,
            Err(error) => {
                post_error("flash", &error);
                return false;
            }
        };
        let params = match self.native_flash_params(config, tool, &file) {
            Ok(params) => params,
            Err(error) => {
                post_error("flash", &error);
                return false;
            }
        };
        let label = format!("Flash ({})", if tool == "jlink" { "J-Link" } else { "probe-rs" });
        if tool == "probe-rs" && config.flash_reset != config.flash_run {
            post(&json!({
                "type": "notice",
                "message": "probe-rs download has one combined --reset option; Reset and Run are applied together for this backend.",
            }));
        }
        host::log(
            LogLevel::Info,
            &format!(
                "openidea-embedded: flash.start tool={tool} protocol={} speed={} file={file} erase={} reset={} run={}",
                config.debug_protocol, config.debug_speed, config.flash_erase, config.flash_reset, config.flash_run
            ),
        );
        post(&json!({ "type": "activateTab", "tab": "output" }));
        let pending = Pending::StartJob { kind: "flash".into(), label: label.clone(), chain_flash: false };
        match self.agent_request("flash.start", params, pending) {
            Ok(()) => {
                post(&json!({ "type": "starting", "kind": "flash", "label": label }));
                true
            }
            Err(error) => {
                post_error("flash", &error);
                false
            }
        }
    }

    fn op_cancel_job(&mut self) {
        let Some(job_id) = self.active_job else {
            post(&json!({ "type": "notice", "message": "No task is running." }));
            return;
        };
        if let Err(error) = self.agent_request("job.cancel", json!({ "jobId": job_id }), Pending::CancelJob) {
            post_error("job.cancel", &error);
        }
    }

    // ----- debugger --------------------------------------------------------------------

    fn debug_elf(&self, config: &ProjectConfig) -> Result<String, String> {
        let explicit = config.elf_file.trim();
        if !explicit.is_empty() {
            if !is_safe_project_path(explicit) {
                return Err("ELF path must stay inside the project root".into());
            }
            return Ok(explicit.to_string());
        }
        if let Some(matches) = self.elf.as_ref().and_then(|elf| elf["matches"].as_array()) {
            let paths: Vec<&str> = matches
                .iter()
                .filter_map(|item| item["path"].as_str())
                .filter(|path| !path.is_empty())
                .collect();
            // The ELF glob may match several build presets (e.g. `build/*/AiReady_*.elf`).
            // Prefer the artifact whose path contains the selected preset so that
            // selecting `dtrx` never silently flashes `DTTX` (or vice versa).
            let selected_preset = config.preset.trim().to_ascii_lowercase();
            let chosen = paths
                .iter()
                .copied()
                .find(|path| {
                    if selected_preset.is_empty() {
                        return false;
                    }
                    path.split(['/', '\\']).any(|part| {
                        let part = part.to_ascii_lowercase();
                        part == selected_preset
                            || selected_preset
                                .strip_prefix(&part)
                                .is_some_and(|rest| rest.starts_with('-'))
                    })
                })
                .or_else(|| paths.first().copied());
            if let Some(path) = chosen {
                if !is_safe_project_path(path) {
                    return Err("ELF path must stay inside the project root".into());
                }
                return Ok(path.to_owned());
            }
        }
        let pattern = elf_pattern_of(config);
        if pattern.contains('*') || pattern.contains('?') {
            Err(format!("ELF not found for `{pattern}`. Build first or fix the ELF pattern in the configuration."))
        } else if !is_safe_project_path(&pattern) {
            Err(format!("ELF path `{pattern}` must stay inside the project root."))
        } else {
            Ok(pattern)
        }
    }

    fn start_debug(&mut self) {
        let Some(config) = self.config.clone() else {
            post_error("debug.start", "Configuration is not loaded yet");
            return;
        };
        if config.debug_build_before_start {
            if self.active_job.is_some() {
                post_error("debug.start", "A task is already running. Wait for it to finish or cancel it.");
                return;
            }
            if config.build_cmd.trim().is_empty() {
                post_error("debug.start", "Build before Debug is enabled, but the Build command is empty.");
                return;
            }
            if self.agent.is_none() {
                post_error("debug.start", "Agent is not running");
                return;
            }
            if self.start_job("build") {
                self.debug_after_build = true;
                post(&json!({ "type": "notice", "message": "Building before Debug..." }));
            }
            return;
        }
        self.start_debug_session();
    }

    fn start_debug_session(&mut self) {
        let Some(mut config) = self.config.clone() else {
            post_error("debug.start", "Configuration is not loaded yet");
            return;
        };
        if config.debug_backend == "probe-rs" && config.debug_protocol == "cjtag" {
            post_error("debug.start", "probe-rs does not support cJTAG; select the J-Link debug backend for cJTAG");
            return;
        }
        if config.debug_backend == "probe-rs" {
            self.ensure_probe_rs_chip(&mut config);
        }
        let elf = match self.debug_elf(&config) {
            Ok(elf) => elf,
            Err(error) => {
                post_error("debug.start", &error);
                return;
            }
        };
        let mut params = json!({
            "backend": config.debug_backend,
            "elf": elf,
            "protocol": config.debug_protocol,
            "speed": config.debug_speed,
            "gdb_path": config.gdb_path,
            "load": config.debug_load,
            "reset_halt": config.debug_reset_halt,
            "run_to_main": config.debug_run_to_main,
            "continue": false,
            "breakpoints": breakpoint_specs(&config),
            "watch": config.debug_watch,
        });
        if config.debug_port != 0 {
            params["port"] = json!(config.debug_port);
        }
        if config.debug_backend == "probe-rs" {
            let chip = self.resolved_probe_rs_chip(&config);
            let chip = if chip.is_empty() { config.probe_rs_chip } else { chip };
            params["chip"] = json!(chip);
            params["chip_yaml"] = json!(config.probe_rs_chip_yaml);
            params["probe_rs"] = json!(config.probe_rs_program);
        } else {
            params["device"] = json!(config.jlink_device);
            params["jlink_gdbserver"] = json!(config.jlink_gdbserver);
        }
        // Keep the J-Link device available to the Agent's target-pack resolver
        // even for probe-rs: older configs may still contain HC32F460xE in
        // probe_rs_chip, and the Agent maps it to the real probe-rs variant.
        if config.debug_backend == "probe-rs" {
            params["device"] = json!(config.jlink_device);
        }
        self.debug_state = "starting".into();
        self.update_debug_context();
        self.debug_stop = Value::Null;
        // Only run-to-main queues an automatic continue after attach. With
        // run-to-main disabled, the attach/reset halt is the real initial stop
        // and must not be swallowed as a transient startup stop.
        self.debug_startup_stop = config.debug_run_to_main;
        self.debug_watch_results = config
            .debug_watch
            .iter()
            .map(|expression| json!({ "expression": expression, "value": "", "pending": true }))
            .collect();
        post(&json!({ "type": "debugWatch", "results": self.debug_watch_results }));
        host::log(
            LogLevel::Info,
            &format!(
                "openidea-embedded: debug.start backend={} protocol={} speed={} elf={} load={} reset_halt={} run_to_main={}",
                config.debug_backend, config.debug_protocol, config.debug_speed, elf, config.debug_load, config.debug_reset_halt, config.debug_run_to_main
            ),
        );
        post(&json!({ "type": "activateTab", "tab": "debug" }));
        post(&json!({ "type": "debugState", "state": "starting" }));
        self.post_saved_breakpoints();
        if let Err(error) = self.agent_request("debug.start", params, Pending::DebugStart) {
            self.debug_state = "idle".into();
            self.debug_startup_stop = false;
            self.update_debug_context();
            post(&json!({ "type": "debugState", "state": "idle" }));
            post_error("debug.start", &error);
        }
    }

    fn debug_command(&mut self, method: &str, params: Value, label: &str) {
        let state = self.debug_state.as_str();
        let needs_paused = matches!(
            method,
            "debug.step_over"
                | "debug.step_into"
                | "debug.step_out"
                | "debug.reset"
                | "debug.to_main"
                | "debug.refresh"
                | "debug.break_list"
                | "debug.run_to"
                | "debug.read_memory"
                | "debug.disassemble"
                | "debug.select_frame"
        );
        if needs_paused && !matches!(state, "halted" | "stopped") {
            host::log(LogLevel::Info, &format!("openidea-embedded: ignored {method} while debug_state={state}"));
            post(&json!({
                "type": "notice",
                "message": "Target is not paused. Pause first, then use Step / Reset / Main / Refresh.",
            }));
            return;
        }
        if method == "debug.continue" {
            if state == "running" || state == "starting" {
                return;
            }
            if !matches!(state, "halted" | "stopped") {
                post(&json!({ "type": "notice", "message": "No paused debug session. Start Debug first." }));
                return;
            }
        }
        if method == "debug.halt" {
            if !matches!(state, "running" | "starting") {
                return;
            }
            if state == "starting" {
                post(&json!({ "type": "notice", "message": "Debug session is still starting." }));
                return;
            }
        }
        if let Err(error) = self.agent_request(method, params, Pending::DebugCommand) {
            post_error(label, &error);
        }
    }

    /// Replays a workbench action that was clicked while the fresh plugin instance
    /// was still loading its project configuration after a reload.
    fn resume_queued_message(&mut self, message: &Value) {
        let op = message.get("op").and_then(Value::as_str).unwrap_or("");
        post(&json!({ "type": "notice", "message": "Project configuration loaded; resuming the previous action…" }));
        match op {
            "debug.start" => self.start_debug(),
            "debug.continue" => self.debug_command("debug.continue", json!({}), "debug.continue"),
            "debug.halt" => self.debug_command("debug.halt", json!({}), "debug.halt"),
            "debug.step_over" => self.debug_command("debug.step_over", json!({}), "debug.step_over"),
            "debug.step_into" => self.debug_command("debug.step_into", json!({}), "debug.step_into"),
            "debug.step_out" => self.debug_command("debug.step_out", json!({}), "debug.step_out"),
            "debug.reset" => self.debug_command("debug.reset", json!({}), "debug.reset"),
            "debug.to_main" => self.debug_command("debug.to_main", json!({}), "debug.to_main"),
            "debug.break_add" => {
                let location =
                    message.get("location").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if !location.is_empty() {
                    self.op_debug_add_breakpoint(location);
                }
            }
            "debug.break_remove" => self.op_debug_remove_breakpoint(message),
            "debug.break_update" => self.op_debug_update_breakpoint(message),
            "debug.watch_add" => self.op_debug_watch_change(message, false),
            "debug.watch_remove" => self.op_debug_watch_change(message, true),
            "debug.run_to" => {
                let location = message.get("location").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if !location.is_empty() {
                    self.debug_command("debug.run_to", json!({ "location": location }), "debug.run_to");
                }
            }
            "debug.read_memory" => {
                let address = message.get("address").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if !address.is_empty() {
                    let length = message.get("length").cloned().unwrap_or(json!(64));
                    self.debug_command(
                        "debug.read_memory",
                        json!({ "address": address, "length": length }),
                        "debug.read_memory",
                    );
                }
            }
            "debug.disassemble" => {
                let start = message.get("start").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if !start.is_empty() {
                    let mut params = json!({ "start": start });
                    if let Some(length) = message.get("length") {
                        params["length"] = length.clone();
                    }
                    self.debug_command("debug.disassemble", params, "debug.disassemble");
                }
            }
            "debug.select_frame" => {
                if let Some(level) = message.get("level").and_then(Value::as_u64) {
                    self.debug_command("debug.select_frame", json!({ "level": level }), "debug.select_frame");
                }
            }
            "probe.refresh" => {
                if let Err(error) = self.request_probe() {
                    post_error("probe.refresh", &error);
                }
            }
            "device.refresh" => {
                if let Err(error) = self.request_devices() {
                    post_error("device.list", &error);
                }
            }
            "serial.refresh" => {
                if let Err(error) = self.request_serial_list() {
                    post_error("serial.refresh", &error);
                }
            }
            "serial.connect" => self.op_serial_connect(message),
            "serial.send" => self.op_serial_send(message),
            _ => {}
        }
    }

    /// Toolbar command: always start a fresh debug session (the Agent stops any
    /// previous one). Continue is the separate debug.continue button.
    fn debug_continue_or_start(&mut self) {
        if self.config.is_none() || !self.config_loaded {
            if let Err(error) = self.request_inspect() {
                post_error("project.inspect", &error);
            }
            post(&json!({ "type": "notice", "message": "Project configuration is still loading; try Debug again in a moment." }));
            return;
        }
        match self.debug_state.as_str() {
            "halted" | "stopped" => {
                self.debug_command("debug.continue", json!({}), "debug.continue");
            }
            "running" => {
                self.debug_command("debug.halt", json!({}), "debug.halt");
            }
            "starting" => {}
            _ => self.start_debug(),
        }
    }

    // ----- serial operations -----------------------------------------------------------

    fn op_serial_connect(&mut self, message: &Value) {
        if self.serial_connecting {
            return;
        }
        if self.serial_session.is_some() {
            post(&json!({
                "type": "serialStatus", "connected": true, "error": "Already connected; disconnect first.",
            }));
            return;
        }
        let Some(mut config) = self.config.clone() else {
            post_error("serial.connect", "Configuration is not loaded yet");
            return;
        };
        let port = message
            .get("port")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| config.serial_port.clone());
        let baud = message
            .get("baud")
            .and_then(Value::as_u64)
            .map(|b| b as u32)
            .unwrap_or(config.serial_baud);
        if port.is_empty() {
            post(&json!({
                "type": "serialStatus", "connected": false, "error": "Select a serial port first.",
            }));
            return;
        }
        config.serial_port = port.clone();
        config.serial_baud = baud;
        apply_serial_connect_overrides(&mut config, message);
        let config = sanitize(config);
        self.config = Some(config.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": config }));
        let framing = serial_framing_label(&config);
        let pending = Pending::SerialOpen {
            port: port.clone(),
            baud: config.serial_baud,
            framing,
        };
        self.serial_connecting = true;
        self.serial_connect_timed_out = false;
        self.serial_connect_started = Some(Instant::now());
        self.serial_after_seq = 0;
        self.serial_read_pending = false;
        self.serial_overflow_reported = 0;
        let open_params = serial_open_params(&config, &port);
        if let Err(error) = self.agent_request("serial.open", open_params, pending) {
            self.serial_connecting = false;
            self.serial_connect_started = None;
            post_error("serial.connect", &error);
        }
    }

    fn op_serial_disconnect(&mut self) {
        let Some(session_id) = self.serial_session else {
            post(&json!({ "type": "serialStatus", "connected": false }));
            return;
        };
        self.serial_read_pending = false;
        if let Err(error) = self.agent_request(
            "serial.close",
            json!({ "sessionId": session_id }),
            Pending::SerialClose { session_id },
        ) {
            post_error("serial.disconnect", &error);
        }
    }

    fn op_serial_send(&mut self, message: &Value) {
        self.serial_send_started = Some(Instant::now());
        let Some(session_id) = self.serial_session else {
            post(&json!({
                "type": "serialStatus", "connected": false, "error": "Not connected to a serial port.",
            }));
            return;
        };
        let text = message.get("text").and_then(Value::as_str).unwrap_or("");
        // Quick commands carry their own terminator; the send box uses the configured one.
        let ending: String = match message.get("ending").and_then(Value::as_str) {
            Some("CRLF") => "\r\n".into(),
            Some("LF") => "\n".into(),
            Some("NONE") => String::new(),
            _ => self.config.as_ref().map(|c| c.serial_line_ending.clone()).unwrap_or_else(|| "\r\n".into()),
        };
        let payload = format!("{text}{ending}");
        let (gap_ms, idle_ms) = self
            .config
            .as_ref()
            .map(|c| (c.serial_command_gap_ms, c.serial_idle_ms))
            .unwrap_or((60, 50));
        if let Err(error) = self.agent_request(
            "serial.write",
            json!({ "sessionId": session_id, "text": payload, "gapMs": gap_ms, "idleMs": idle_ms }),
            Pending::SerialWrite,
        ) {
            post_error("serial.send", &error);
        }
    }

    fn update_debug_context(&self) {
        let running = matches!(self.debug_state.as_str(), "starting" | "running");
        let stopped = matches!(self.debug_state.as_str(), "halted" | "stopped");
        let _ = host::set_context("debug_running", running);
        let _ = host::set_context("debug_stopped", stopped);
        let _ = host::set_context("debug_active", running || stopped);
    }

    fn debug_session_active(&self) -> bool {
        matches!(self.debug_state.as_str(), "starting" | "running" | "halted" | "stopped")
    }

    fn pending_breakpoints_value(&self) -> Value {
        let (locations, meta_map) = self
            .config
            .as_ref()
            .map(|c| (c.debug_breakpoints.clone(), c.debug_breakpoint_meta.clone()))
            .unwrap_or_default();
        Value::Array(
            locations
                .into_iter()
                .map(|location| {
                    let (file, line, func) = if let Some((f, l)) = location.rsplit_once(':') {
                        if let Ok(n) = l.parse::<u32>() {
                            (f.to_string(), Some(n), String::new())
                        } else {
                            (String::new(), None, location.clone())
                        }
                    } else {
                        (String::new(), None, location.clone())
                    };
                    let meta = meta_map.get(&location).cloned().unwrap_or_default();
                    json!({
                        "number": "",
                        "func": func,
                        "file": file,
                        "line": line,
                        "addr": location,
                        "location": location,
                        "metaKey": location,
                        "condition": meta.condition,
                        "logMessage": meta.log_message,
                        "enabled": meta.enabled,
                        "pending": true,
                    })
                })
                .collect(),
        )
    }

    /// Merges saved condition/log/enabled metadata into GDB's resolved
    /// breakpoint list so the Debug list and editor markers show the same info.
    fn enrich_breakpoints(&self, list: Value) -> Value {
        let (locations, meta_map) = self
            .config
            .as_ref()
            .map(|c| (c.debug_breakpoints.clone(), c.debug_breakpoint_meta.clone()))
            .unwrap_or_default();
        let Some(items) = list.as_array() else {
            return list;
        };
        Value::Array(
            items
                .iter()
                .map(|bp| {
                    let mut bp = bp.clone();
                    let location = bp["location"].as_str().unwrap_or("").to_string();
                    let func = bp["func"].as_str().unwrap_or("").to_string();
                    let file_line = match (bp["file"].as_str(), bp["line"].as_u64()) {
                        (Some(file), Some(line)) => format!("{file}:{line}"),
                        _ => String::new(),
                    };
                    let key = locations.iter().find(|candidate| {
                        **candidate == location
                            || **candidate == func
                            || **candidate == file_line
                            || candidate.ends_with(&location)
                            || func.ends_with(candidate.as_str())
                    });
                    if let Some(key) = key {
                        let meta = meta_map.get(key).cloned().unwrap_or_default();
                        if bp["condition"].as_str().unwrap_or("").is_empty() {
                            bp["condition"] = json!(meta.condition);
                        }
                        bp["logMessage"] = json!(meta.log_message);
                        let gdb_enabled = bp["enabled"].as_bool().unwrap_or(true);
                        bp["enabled"] = json!(gdb_enabled && meta.enabled);
                        bp["metaKey"] = json!(key);
                    } else {
                        bp["metaKey"] = json!(location);
                    }
                    bp
                })
                .collect(),
        )
    }

    fn op_debug_update_breakpoint(&mut self, message: &Value) {
        let location = message.get("location").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let Some(mut config) = self.config.clone() else {
            post_error("debug.break_update", "Configuration is not loaded yet");
            return;
        };
        if !config.debug_breakpoints.iter().any(|item| item == &location) {
            post_error("debug.break_update", "Breakpoint is no longer in the saved list");
            return;
        }
        let current = config.debug_breakpoint_meta.get(&location).cloned().unwrap_or_default();
        let condition = message
            .get("condition")
            .and_then(Value::as_str)
            .map(|value| value.trim().to_string())
            .unwrap_or(current.condition);
        let log_message = message
            .get("log_message")
            .or_else(|| message.get("logMessage"))
            .and_then(Value::as_str)
            .map(|value| value.trim().to_string())
            .unwrap_or(current.log_message);
        let enabled = message.get("enabled").and_then(Value::as_bool).unwrap_or(current.enabled);
        config.debug_breakpoint_meta.insert(
            location,
            BreakpointMeta { condition, log_message, enabled },
        );
        let config = sanitize(config);
        self.config = Some(config.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": config }));
        self.post_saved_breakpoints();
        self.sync_debug_breakpoints_to_agent();
        self.refresh_breakpoint_decorations();
    }

    fn op_debug_watch_change(&mut self, message: &Value, remove: bool) {
        let expression = message.get("expression").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if expression.is_empty() {
            return;
        }
        let Some(mut config) = self.config.clone() else {
            post_error("debug.watch", "Configuration is not loaded yet");
            return;
        };
        if remove {
            config.debug_watch.retain(|item| item != &expression);
        } else if !config.debug_watch.iter().any(|item| item == &expression) {
            config.debug_watch.push(expression);
        }
        let config = sanitize(config);
        self.config = Some(config.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": config }));
        self.debug_watch_results = config
            .debug_watch
            .iter()
            .map(|expr| {
                self.debug_watch_results
                    .iter()
                    .find(|item| item["expression"].as_str() == Some(expr.as_str()))
                    .cloned()
                    .unwrap_or_else(|| json!({ "expression": expr, "value": "", "pending": true }))
            })
            .collect();
        let results = self.debug_watch_results.clone();
        post(&json!({ "type": "debugWatch", "results": results }));
        self.sync_watch_to_agent();
    }

    fn sync_watch_to_agent(&mut self) {
        if !self.debug_session_active() {
            return;
        }
        let expressions = self.config.as_ref().map(|c| c.debug_watch.clone()).unwrap_or_default();
        if let Err(error) = self.agent_request(
            "debug.watch",
            json!({ "expressions": expressions }),
            Pending::DebugCommand,
        ) {
            post_error("debug.watch", &error);
        }
    }

    fn post_saved_breakpoints(&mut self) {
        let list = self.pending_breakpoints_value();
        self.debug_breakpoints = list.clone();
        post(&json!({ "type": "debugBreakpoints", "breakpoints": list }));
    }

    fn apply_pending_breakpoint_toggle(&mut self) {
        if let Some(location) = self.pending_breakpoint_toggle.take() {
            self.toggle_breakpoint_location(location);
        }
        if let Some(location) = self.pending_run_to_cursor.take() {
            self.debug_command("debug.run_to", json!({ "location": location }), "debug.run_to");
        }
    }

    fn toggle_breakpoint_location(&mut self, location: String) {
        let location = location.trim().to_string();
        if location.is_empty() || !self.config_loaded {
            return;
        }
        let mut config = self.config.clone().unwrap_or_default();
        let existing = config.debug_breakpoints.iter().position(|item| item == &location);
        if let Some(pos) = existing {
            config.debug_breakpoints.remove(pos);
            config.debug_breakpoint_meta.remove(&location);
        } else {
            config.debug_breakpoint_meta.entry(location.clone()).or_default();
            config.debug_breakpoints.push(location);
            config.debug_breakpoints.truncate(64);
        }
        let config = sanitize(config);
        self.config = Some(config);
        self.save_config();
        self.post_saved_breakpoints();
        self.sync_debug_breakpoints_to_agent();
        self.refresh_breakpoint_decorations();
    }

    /// Draws a small red "● BP" label at the end of each file:line plugin
    /// breakpoint. OpenIDEA decorations cannot paint a gutter dot, so this is
    /// an end-of-line marker managed separately from the native DAP breakpoint dot.
    fn refresh_breakpoint_decorations(&mut self) {
        let mut desired: BTreeMap<String, Vec<StyledDecoration>> = BTreeMap::new();
        let mut seen: BTreeSet<(String, u32)> = BTreeSet::new();
        let root = self.project_root.replace('\\', "/");
        let root = root.trim_end_matches('/');
        let mut add_marker = |absolute: String, line: u32, column: u32, hover: String| {
            if line == 0 || !seen.insert((absolute.clone(), line)) {
                return;
            }
            let at = Position::new(line - 1, column);
            desired.entry(absolute).or_default().push(StyledDecoration {
                range: Range::new(at, at),
                style: "muted".into(),
                hover: Some(hover),
                after: Some("  ● BP".into()),
                markdown_hover: None,
                colors: Some(DecorationColors { foreground: Some("#e51400".into()), background: None }),
            });
        };
        // Resolved GDB breakpoints (including function-name input like `emb_wait`)
        // carry fullname/line; mark those positions too.
        if let Some(list) = self.debug_breakpoints.as_array() {
            for bp in list {
                if bp["pending"].as_bool() == Some(true) {
                    continue;
                }
                let (Some(source), Some(line)) = (
                    bp["fullname"].as_str().or_else(|| bp["file"].as_str()).filter(|v| !v.is_empty()),
                    bp["line"].as_u64(),
                ) else {
                    continue;
                };
                if line == 0 || line > u32::MAX as u64 {
                    continue;
                }
                let file_norm = source.replace('\\', "/");
                let absolute = if file_norm.starts_with('/') || file_norm.as_bytes().get(1) == Some(&b':') {
                    file_norm.clone()
                } else {
                    format!("{root}/{}", file_norm.trim_start_matches('/'))
                };
                let relative = file_norm.strip_prefix(&format!("{root}/")).unwrap_or(file_norm.as_str()).to_string();
                let column = host::project_of(&absolute)
                    .and_then(|project| project.read_file(&relative).ok())
                    .and_then(|text| text.lines().nth((line - 1) as usize).map(|l| l.chars().count() as u32))
                    .unwrap_or(0);
                let func = bp["func"].as_str().unwrap_or("");
                add_marker(
                    absolute,
                    line as u32,
                    column,
                    format!("OpenIDEA Embedded breakpoint{} (plugin debugger)", if func.is_empty() { String::new() } else { format!(": {func}") }),
                );
            }
        }
        let locations = self.config.as_ref().map(|c| c.debug_breakpoints.clone()).unwrap_or_default();
        for location in locations {
            let Some((file, line_text)) = location.rsplit_once(':') else { continue };
            let Ok(line) = line_text.parse::<u32>() else { continue };
            if line == 0 || file.is_empty() {
                continue;
            }
            let file_norm = file.replace('\\', "/");
            let absolute = if file_norm.starts_with('/') || file_norm.as_bytes().get(1) == Some(&b':') {
                file_norm.clone()
            } else {
                format!("{root}/{}", file_norm.trim_start_matches('/'))
            };
            let relative = if file_norm.starts_with('/') || file_norm.as_bytes().get(1) == Some(&b':') {
                file_norm.strip_prefix(&format!("{root}/")).unwrap_or(file_norm.as_str()).to_string()
            } else {
                file_norm.trim_start_matches('/').to_string()
            };
            let column = host::project_of(&absolute)
                .and_then(|project| project.read_file(&relative).ok())
                .and_then(|text| text.lines().nth((line - 1) as usize).map(|l| l.chars().count() as u32))
                .unwrap_or(0);
            add_marker(
                absolute,
                line,
                column,
                "OpenIDEA Embedded breakpoint (plugin debugger)".into(),
            );
        }
        let previous = std::mem::take(&mut self.decorated_breakpoint_files);
        for path in &previous {
            if !desired.contains_key(path) {
                let _ = host::set_styled_decorations(path, "embedded-breakpoints", &[]);
            }
        }
        for (path, items) in &desired {
            if let Err(error) = host::set_styled_decorations(path, "embedded-breakpoints", items) {
                host::log(LogLevel::Warn, &format!("openidea-embedded: breakpoint decoration failed for {path}: {error}"));
            }
        }
        self.decorated_breakpoint_files = desired.into_keys().collect();
    }

    fn sync_debug_breakpoints_to_agent(&mut self) {
        if !self.debug_session_active() {
            return;
        }
        let breakpoints = self.config.as_ref().map(breakpoint_specs).unwrap_or_else(|| json!([]));
        if let Err(error) = self.agent_request(
            "debug.break_sync",
            json!({ "breakpoints": breakpoints }),
            Pending::DebugCommand,
        ) {
            post_error("debug.breakpoints", &error);
        }
    }

    fn op_debug_add_breakpoint(&mut self, location: String) {
        let mut config = self.config.clone().unwrap_or_default();
        if !config.debug_breakpoints.iter().any(|existing| existing == &location) {
            config.debug_breakpoint_meta.entry(location.clone()).or_default();
            config.debug_breakpoints.push(location);
            config.debug_breakpoints.truncate(64);
            let config = sanitize(config);
            self.config = Some(config);
            self.save_config();
        }
        self.post_saved_breakpoints();
        self.sync_debug_breakpoints_to_agent();
        self.refresh_breakpoint_decorations();
    }

    fn op_debug_remove_breakpoint(&mut self, message: &Value) {
        let number = message.get("number").and_then(Value::as_u64).filter(|n| *n > 0);
        let explicit_location = message.get("location").and_then(Value::as_str).unwrap_or("");
        let mut candidates: Vec<String> = Vec::new();
        if !explicit_location.is_empty() {
            candidates.push(explicit_location.to_string());
        }
        if let Some(n) = number {
            if let Some(list) = self.debug_breakpoints.as_array() {
                if let Some(bp) = list.iter().find(|bp| bp["number"].as_str() == Some(n.to_string().as_str())) {
                    for key in ["location", "func", "addr"] {
                        if let Some(value) = bp[key].as_str().filter(|v| !v.is_empty()) {
                            candidates.push(value.to_string());
                        }
                    }
                    if let (Some(file), Some(line)) = (bp["file"].as_str(), bp["line"].as_u64()) {
                        candidates.push(format!("{file}:{line}"));
                    }
                }
            }
        }
        let mut config = self.config.clone().unwrap_or_default();
        let before = config.debug_breakpoints.len();
        if let Some(pos) = config.debug_breakpoints.iter().position(|loc| {
            candidates.iter().any(|candidate| {
                loc == candidate
                    || loc.ends_with(candidate)
                    || candidate.ends_with(loc.as_str())
            })
        }) {
            let removed = config.debug_breakpoints.remove(pos);
            config.debug_breakpoint_meta.remove(&removed);
        } else if let Some(n) = number {
            // Last-resort fallback: remove the matching ordinal, never all breakpoints.
            let index = n.saturating_sub(1) as usize;
            if index < config.debug_breakpoints.len() {
                let removed = config.debug_breakpoints.remove(index);
                config.debug_breakpoint_meta.remove(&removed);
            }
        }
        if config.debug_breakpoints.len() != before {
            let config = sanitize(config);
            self.config = Some(config);
            self.save_config();
        }
        self.post_saved_breakpoints();
        self.sync_debug_breakpoints_to_agent();
        self.refresh_breakpoint_decorations();
    }

    fn request_serial_read(&mut self, arm: bool) -> Result<(), String> {
        let Some(session_id) = self.serial_session else { return Ok(()) };
        if self.serial_read_pending {
            return Ok(());
        }
        self.serial_read_pending = true;
        if let Err(error) = self.agent_request_with_arm(
            "serial.read",
            json!({
                "sessionId": session_id,
                "afterSeq": self.serial_after_seq,
                "maxChunks": 64,
                "maxBytes": 65536,
            }),
            Pending::SerialRead,
            arm,
        ) {
            self.serial_read_pending = false;
            return Err(error);
        }
        Ok(())
    }

    fn handle_serial_chunk(&mut self, text: &str, ts: Option<u64>) {
        if text.is_empty() {
            return;
        }
        if let Some(agent_ms) = ts {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(agent_ms);
            let lag = now_ms.saturating_sub(agent_ms);
            if lag > 300 {
                host::log(
                    LogLevel::Warn,
                    &format!("openidea-embedded: serial RX drain lag {lag} ms (agent ts {agent_ms})"),
                );
            }
        }
        if let Some(started) = self.serial_send_started.take() {
            host::log(
                LogLevel::Info,
                &format!(
                    "openidea-embedded: serial first reply {} ms",
                    started.elapsed().as_millis()
                ),
            );
        }
        push_capped(&mut self.serial_log, text, SERIAL_LOG_CAP);
        // The native Output tab is plain text: strip colour codes, keeping
        // a split escape sequence for the next chunk.
        self.output_pending.push_str(text);
        let clean = strip_ansi_stream(&mut self.output_pending);
        if !clean.is_empty() {
            let _ = host::output_append(OUTPUT_CHANNEL, &clean);
        }
        // The page receives raw text (and optionally the Agent RX timestamp).
        post(&json!({ "type": "serial", "text": text, "ts": ts }));
    }

    fn on_serial_read(&mut self, result: Value) {
        if let Some(next_seq) = result["nextSeq"].as_u64() {
            if next_seq > self.serial_after_seq {
                self.serial_after_seq = next_seq;
            }
        }
        let dropped = result["droppedBytes"].as_u64().unwrap_or(0);
        if dropped > self.serial_overflow_reported {
            let lost = dropped - self.serial_overflow_reported;
            self.serial_overflow_reported = dropped;
            post(&json!({
                "type": "notice",
                "message": format!("Serial receive buffer overflow: {lost} bytes were dropped before they could be displayed."),
            }));
        }
        if let Some(chunks) = result["chunks"].as_array() {
            for chunk in chunks {
                let text = chunk["text"].as_str().unwrap_or("");
                let ts = chunk["ts"].as_u64();
                self.handle_serial_chunk(text, ts);
            }
        }
        if result["closed"].as_bool() == Some(true) && self.serial_session.is_some() {
            let reason = result["closedReason"].as_str().unwrap_or("serial port closed");
            self.serial_session = None;
            self.serial_read_pending = false;
            post(&json!({
                "type": "serialStatus",
                "connected": false,
                "error": reason,
            }));
        }
    }

    /// Generates a minimal Cortex-M CMake project after the user confirmed the
    /// file list. Existing files are never overwritten; debug settings stay in
    /// the plugin configuration rather than in project scripts.
    fn op_scaffold(&mut self, message: &Value, ctx: &Invocation) {
        if !self.config_loaded {
            post_error("project.scaffold", "Configuration is still loading; try again.");
            return;
        }
        let Some(project) = ctx.project() else {
            post_error("project.scaffold", "Open a project folder first.");
            return;
        };
        let root_name = self
            .project_root
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("firmware");
        let templates = match self.templates.as_ref() {
            Some(result) => result["templates"].as_array().cloned().unwrap_or_default(),
            None => Vec::new(),
        };
        if templates.is_empty() {
            post_error(
                "project.scaffold",
                "No project templates are loaded. Install a templates/ folder next to the Agent (or set OPENIDEA_EMBEDDED_TEMPLATE_DIRS), then click Refresh templates.",
            );
            return;
        }
        let requested_id = message
            .get("templateId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let template = requested_id
            .and_then(|id| {
                templates.iter().find(|template| {
                    template["id"]
                        .as_str()
                        .map(|candidate| candidate.eq_ignore_ascii_case(id))
                        .unwrap_or(false)
                })
            })
            .or_else(|| templates.first())
            .cloned()
            .unwrap_or(Value::Null);
        let plan = match scaffold::plan_from_template(&template, message, root_name) {
            Ok(plan) => plan,
            Err(error) => {
                post_error("project.scaffold", &error);
                return;
            }
        };
        let template_id = template["id"].as_str().unwrap_or("").to_string();
        let mut conflicts = Vec::new();
        for (path, _) in &plan.files {
            match project.exists(path) {
                Ok(true) => conflicts.push(path.clone()),
                Ok(false) => {}
                Err(error) => {
                    post_error("project.scaffold", &format!("Cannot inspect `{path}`: {error}"));
                    return;
                }
            }
        }
        if !conflicts.is_empty() {
            post_error(
                "project.scaffold",
                &format!(
                    "Refusing to overwrite existing files: {}. Move them away or use manual setup.",
                    conflicts.join(", ")
                ),
            );
            return;
        }
        let mut written = Vec::new();
        for (path, text) in &plan.files {
            if let Err(error) = project.write_file(path, text) {
                post_error(
                    "project.scaffold",
                    &format!(
                        "Cannot write `{path}` ({error}). Written so far: {}. Grant 'project.write' in Settings > Plugins if it was denied.",
                        written.join(", ")
                    ),
                );
                return;
            }
            written.push(path.clone());
        }
        let backend = message.get("debugBackend").and_then(Value::as_str).unwrap_or("jlink");
        let backend = if backend.eq_ignore_ascii_case("probe-rs") { "probe-rs" } else { "jlink" };
        let mut config = self.config.clone().unwrap_or_default();
        config.preset = "Debug".into();
        config.default_preset = "Debug".into();
        config.build_dir = "build".into();
        config.elf_pattern = "{build_dir}/Debug/*.elf".into();
        config.configure_cmd = "cmake --preset Debug".into();
        config.build_cmd = "cmake --build --preset Debug".into();
        config.rebuild_cmd = "cmake --build --preset Debug --clean-first".into();
        config.clean_cmd = "cmake --build --preset Debug --target clean".into();
        config.menuconfig_cmd = String::new();
        config.debug_backend = backend.into();
        config.toolchain_family = plan.core_family.clone();
        config.toolchain_gcc = String::new();
        config.elf_file = plan.elf_file.clone();
        config.flash_backend = backend.into();
        config.flash_file = plan.elf_file.clone();
        config.flash_address = plan.flash_address.clone();
        config.flash_erase = false;
        config.flash_reset = true;
        config.flash_run = true;
        config.probe_rs_chip_yaml = String::new();
        config.probe_rs_chip = plan.probe_rs_chip.clone();
        config.jlink_device = plan.jlink_device.clone();
        // New projects always flash through the Agent (J-Link Commander /
        // probe-rs download with target-pack YAML resolution). Do not generate
        // a CMake flash target, which cannot carry external chip description
        // paths portably; the empty legacy flash command is intentional.
        config.flash_cmd = String::new();
        let config = sanitize(config);
        self.config = Some(config.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": config }));
        if let Some(result) = self.toolchain.clone() {
            self.apply_toolchain_hints(&result);
        }
        post(&json!({
            "type": "scaffold",
            "ok": true,
            "project": plan.project_name,
            "templateId": template_id,
            "files": written,
        }));
        post(&json!({ "type": "notice", "message": format!("Created minimal project ({} files).", written.len()) }));
        if let Err(error) = self.request_inspect() {
            post_error("project.scaffold", &error);
        }
        let auto_configure = message.get("autoConfigure").and_then(Value::as_bool).unwrap_or(true);
        if auto_configure && !config.configure_cmd.trim().is_empty() {
            self.start_job("configure");
        }
    }

    fn feed_build_diagnostics(&mut self, text: &str, job_id: u64) {
        self.build_diag_pending.push_str(text);
        if self.build_diag_pending.len() > 32 * 1024 {
            let cut = self.build_diag_pending.len() - 16 * 1024;
            let cut = (cut..self.build_diag_pending.len())
                .find(|i| self.build_diag_pending.is_char_boundary(*i))
                .unwrap_or(self.build_diag_pending.len());
            self.build_diag_pending.drain(..cut);
        }
        while let Some(pos) = self.build_diag_pending.find('\n') {
            let line: String = self.build_diag_pending.drain(..=pos).collect();
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(item) = parse_compiler_diagnostic(line, &self.project_root) {
                post(&json!({ "type": "diagnostic", "jobId": job_id, "item": item }));
            }
        }
    }

    fn op_open_location(&mut self, message: &Value) {
        let file = message.get("file").and_then(Value::as_str).unwrap_or("").trim();
        let line = message.get("line").and_then(|v| v.as_u64()).unwrap_or(1).max(1);
        let column = message.get("column").and_then(|v| v.as_u64()).unwrap_or(1).max(1);
        if file.is_empty() {
            post_error("ui.openLocation", "Missing diagnostic file path");
            return;
        }
        let root = self.project_root.replace('\\', "/");
        let root = root.trim_end_matches('/');
        let file_norm = file.replace('\\', "/");
        let absolute = if file_norm.starts_with('/') || file_norm.as_bytes().get(1) == Some(&b':') {
            file_norm.clone()
        } else {
            format!("{root}/{}", file_norm.trim_start_matches('/'))
        };
        let root_lower = root.to_ascii_lowercase();
        let abs_lower = absolute.to_ascii_lowercase();
        if !(abs_lower == root_lower || abs_lower.starts_with(&format!("{root_lower}/"))) {
            post_error("ui.openLocation", "Diagnostic path is outside the project");
            return;
        }
        let pos = Position::new((line - 1) as u32, (column - 1) as u32);
        if let Err(error) = host::open_editor(&absolute, Some(Range::new(pos, pos))) {
            post_error("ui.openLocation", &format!("Cannot open {absolute}:{line}: {error}"));
        }
    }

    fn export_diagnostics(&mut self, agent: Value) {
        let Ok(dir) = host::fs::plugin_dir() else {
            post_error("ui.exportDiagnostics", "The plugin data directory is unavailable");
            return;
        };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = format!("{}/embedded-diagnostics-{stamp}.txt", dir.trim_end_matches(['/', '\\']));
        let report = json!({
            "projectRoot": self.project_root,
            "pluginVersion": plugin_version(),
            "agent": agent,
            "config": self.config,
            "detected": self.detected,
            "toolchain": self.toolchain,
            "debugState": self.debug_state,
            "debugStop": self.debug_stop,
            "debugBreakpoints": self.debug_breakpoints,
            "debugConsoleTail": tail_chars(&self.debug_console, 64 * 1024),
            "serialLogTail": tail_chars(&self.serial_log, 64 * 1024),
            "jobs": self.jobs.iter().map(|(id, job)| json!({
                "id": id, "kind": job.kind, "label": job.label, "running": job.running
            })).collect::<Vec<_>>(),
        });
        let text = format!(
            "OpenIDEA Embedded diagnostics\nproject: {}\n\n{}\n",
            self.project_root,
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into())
        );
        match host::fs::write_file(&path, &text) {
            Ok(()) => {
                let _ = host::open_editor(&path, None);
                post(&json!({ "type": "notice", "message": format!("Diagnostics saved: {path}") }));
            }
            Err(error) => post_error("ui.exportDiagnostics", &format!("Cannot save diagnostics: {error}")),
        }
    }

    fn op_memory_analyze(&mut self, message: &Value) {
        let Some(config) = self.config.clone() else {
            post_error("memory.analyze", "Configuration is not loaded yet");
            return;
        };
        let explicit = message
            .get("elf")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let elf = match explicit.map(Ok).unwrap_or_else(|| self.debug_elf(&config)) {
            Ok(elf) => elf,
            Err(error) => {
                post_error("memory.analyze", &error);
                return;
            }
        };
        if let Err(error) = self.agent_request("memory.analyze", json!({ "elf": elf }), Pending::MemoryAnalyze) {
            post_error("memory.analyze", &error);
        }
    }

    /// Export quick commands to a JSON file in the plugin data directory and
    /// open it in an editor tab (same no-extra-permission pattern as serial log).
    fn op_quick_export(&mut self, message: &Value) {
        let commands = message
            .get("commands")
            .and_then(Value::as_array)
            .map(|_| {
                message
                    .get("commands")
                    .cloned()
                    .and_then(|value| serde_json::from_value::<Vec<config::QuickCommand>>(value).ok())
                    .unwrap_or_else(|| self.config.as_ref().map(|c| c.serial_quick_commands.clone()).unwrap_or_default())
            })
            .unwrap_or_else(|| self.config.as_ref().map(|c| c.serial_quick_commands.clone()).unwrap_or_default());
        let Ok(dir) = host::fs::plugin_dir() else {
            post_error("serial.quickExport", "The plugin data directory is unavailable");
            return;
        };
        let path = format!(
            "{}/embedded-serial-quick-commands.json",
            dir.trim_end_matches(['/', '\\'])
        );
        let text = export_quick_commands_json(&commands);
        match host::fs::write_file(&path, &text) {
            Ok(()) => {
                let _ = host::open_editor(&path, None);
                post(&json!({
                    "type": "notice",
                    "message": format!("Exported {} quick command(s): {path}", commands.len()),
                }));
            }
            Err(error) => post_error("serial.quickExport", &format!("Cannot export quick commands: {error}")),
        }
    }

    /// Import quick commands from a user-picked JSON file. If the host file
    /// picker is unavailable, fall back to pasting the JSON into an input dialog.
    fn op_quick_import(&mut self) {
        let dialog = FileDialog {
            save: false,
            name: None,
            filters: vec![FileFilter {
                name: "JSON".into(),
                extensions: vec!["json".into()],
            }],
        };
        match host::pick_file("Import serial quick commands", &dialog) {
            Ok(Some(path)) => {
                if let Err(error) = self.agent_request(
                    "file.read",
                    json!({ "path": path }),
                    Pending::QuickCommandsRead,
                ) {
                    post_error("serial.quickImport", &format!("Cannot read {path}: {error}"));
                }
            }
            Ok(None) => {}
            Err(pick_error) => {
                let text = match host::input_multiline("Import serial quick commands (JSON)", None) {
                    Ok(Some(text)) if !text.trim().is_empty() => text,
                    Ok(_) => return,
                    Err(error) => {
                        post_error(
                            "serial.quickImport",
                            &format!("Cannot open import dialog: {error} (file picker: {pick_error})"),
                        );
                        return;
                    }
                };
                self.apply_quick_import_text(&text);
            }
        }
    }

    fn apply_quick_import_text(&mut self, text: &str) {
        let Some(mut config) = self.config.clone() else {
            post_error("serial.quickImport", "Configuration is not loaded yet");
            return;
        };
        match merge_quick_commands(&config.serial_quick_commands, text) {
            Ok((merged, added, skipped)) => {
                config.serial_quick_commands = merged;
                let config = sanitize(config);
                let total = config.serial_quick_commands.len();
                self.config = Some(config.clone());
                self.save_config();
                post(&json!({ "type": "config", "config": config }));
                post(&json!({
                    "type": "notice",
                    "message": format!("Imported quick commands: added {added}, skipped {skipped} (total {total})."),
                }));
            }
            Err(error) => post_error("serial.quickImport", &error),
        }
    }

    fn op_save_log(&mut self) {
        let Ok(dir) = host::fs::plugin_dir() else {
            post_error("serial.saveLog", "The plugin data directory is unavailable");
            return;
        };
        let path = format!("{}/embedded-serial.log", dir.trim_end_matches(['/', '\\']));
        match host::fs::write_file(&path, &strip_ansi(&self.serial_log)) {
            Ok(()) => {
                let _ = host::open_editor(&path, None);
                post(&json!({ "type": "notice", "message": format!("Serial log saved: {path}") }));
            }
            Err(error) => post_error("serial.saveLog", &format!("Cannot save serial log: {error}")),
        }
    }
}

impl EmbeddedPlugin {
    /// Editor context/keyboard command: toggles a plugin-debugger breakpoint at
    /// the cursor line and places an end-of-line red marker via decorations.
    fn toggle_breakpoint_at_cursor(&mut self, ctx: &Invocation) -> Result<(), String> {
        let root = match self.ensure_session(ctx) {
            Ok(root) => root,
            Err(error) => {
                post(&json!({ "type": "fatal", "message": error.clone() }));
                return Err(error);
            }
        };
        let editor = ctx.editor().ok_or_else(|| "No editor is open".to_string())?;
        let path = editor.path().replace('\\', "/");
        let selections = editor.selections().map_err(|error| {
            format!("Cannot read the cursor line ({error}). Grant 'editor.read' in Settings > Plugins.")
        })?;
        let line = selections.first().map(|range| range.start.line + 1).unwrap_or(1);
        let root_norm = root.replace('\\', "/");
        let root_prefix = format!("{}/", root_norm.trim_end_matches('/'));
        let location = if let Some(relative) = path.strip_prefix(&root_prefix) {
            format!("{relative}:{line}")
        } else {
            format!("{path}:{line}")
        };
        let Some(session) = self.sessions.get_mut(&root) else {
            return Err("Project session is not available".to_string());
        };
        let _ = host::reveal_view(WORKBENCH_VIEW);
        if !session.config_loaded {
            session.pending_breakpoint_toggle = Some(location.clone());
            session.request_inspect()?;
            post(&json!({ "type": "notice", "message": format!("Will toggle plugin breakpoint at {location} after project detection completes.") }));
            return Ok(());
        }
        session.toggle_breakpoint_location(location.clone());
        post(&json!({ "type": "notice", "message": format!("Toggled plugin breakpoint at {location}") }));
        Ok(())
    }

    /// Editor context/keyboard command: runs the target until the cursor line
    /// using a temporary breakpoint (requires a paused debug session).
    fn run_to_cursor(&mut self, ctx: &Invocation) -> Result<(), String> {
        let root = match self.ensure_session(ctx) {
            Ok(root) => root,
            Err(error) => {
                post(&json!({ "type": "fatal", "message": error.clone() }));
                return Err(error);
            }
        };
        let editor = ctx.editor().ok_or_else(|| "No editor is open".to_string())?;
        let path = editor.path().replace('\\', "/");
        let selections = editor.selections().map_err(|error| {
            format!("Cannot read the cursor line ({error}). Grant 'editor.read' in Settings > Plugins.")
        })?;
        let line = selections.first().map(|range| range.start.line + 1).unwrap_or(1);
        let root_norm = root.replace('\\', "/");
        let root_prefix = format!("{}/", root_norm.trim_end_matches('/'));
        let location = if let Some(relative) = path.strip_prefix(&root_prefix) {
            format!("{relative}:{line}")
        } else {
            format!("{path}:{line}")
        };
        let Some(session) = self.sessions.get_mut(&root) else {
            return Err("Project session is not available".to_string());
        };
        let _ = host::reveal_view(WORKBENCH_VIEW);
        if !session.config_loaded {
            session.pending_run_to_cursor = Some(location.clone());
            session.request_inspect()?;
            post(&json!({ "type": "notice", "message": format!("Will run to {location} after project detection completes.") }));
            return Ok(());
        }
        session.debug_command("debug.run_to", json!({ "location": location }), "debug.run_to");
        Ok(())
    }

    /// Resolves the invoking window's project and makes sure its session (and
    /// persistent Agent child, running in that project root) exists.
    fn ensure_session(&mut self, ctx: &Invocation) -> Result<String, String> {
        let grant_hint = "Grant 'project.read' to OpenIDEA Embedded in Settings > Plugins.";
        let (project, root) = match ctx.project() {
            Some(project) => {
                let root = project.root().map_err(|error| format!("{error}. {grant_hint}"))?;
                (project, root)
            }
            None => {
                // A floating tool window has no workspace of its own: use the last
                // project this plugin served (or the only/first open project).
                let mut projects =
                    host::projects().map_err(|error| format!("{error}. {grant_hint}"))?;
                if projects.is_empty() {
                    return Err("Open a project folder to use the Embedded tools.".to_string());
                }
                let index = self
                    .last_root
                    .as_ref()
                    .and_then(|last| {
                        projects.iter().position(|p| p.root().ok().as_deref() == Some(last.as_str()))
                    })
                    .unwrap_or(0);
                let project = projects.swap_remove(index);
                let root = project.root().map_err(|error| format!("{error}. {grant_hint}"))?;
                (project, root)
            }
        };
        self.last_root = Some(root.clone());
        if !self.sessions.contains_key(&root) {
            // A Kconfig file at the project root suggests a menuconfig target.
            let has_kconfig = project.read_file("Kconfig").is_ok();
            self.sessions
                .insert(root.clone(), SessionState { project_root: root.clone(), has_kconfig, ..Default::default() });
        }
        // Drain/detect a dead or host-invalidated Agent before reusing the
        // session. The host can close process handles when its window closes or
        // the plugin is reclaimed/reloaded; without this poll the stale handle
        // would keep failing every write until the user manually reloads.
        if let Some(session) = self.sessions.get_mut(&root) {
            if session.agent.is_some() {
                session.poll_agent_impl(false);
            }
        }
        let needs_agent = self.sessions.get(&root).map(|s| s.agent.is_none()).unwrap_or(true);
        if needs_agent {
            let command = Command::new(AGENT_PROGRAM);
            let child = host::start(&command, Some(&project)).map_err(|error| {
                format!("Cannot start {AGENT_PROGRAM}: {error}. {AGENT_HELP}")
            })?;
            if let Some(session) = self.sessions.get_mut(&root) {
                session.agent =
                    Some(AgentSession { child, buf: String::new(), next_id: 0, pending: HashMap::new() });
                session.agent_version = None;
                session.agent_version_missing = false;
            }
            post(&json!({ "type": "agent", "running": true, "pluginVersion": plugin_version() }));
            if let Some(session) = self.sessions.get_mut(&root) {
                if let Err(error) = session.agent_request("system.ping", json!({}), Pending::Version) {
                    host::log(LogLevel::Warn, &format!("openidea-embedded: Agent version ping failed: {error}"));
                }
            }
            post(&json!({
                "type": "version",
                "pluginVersion": plugin_version(),
                "agentVersion": Value::Null,
                "agentVersionMissing": false,
            }));
        }
        Ok(root)
    }

    fn command_action(&mut self, ctx: &Invocation, action: impl FnOnce(&mut SessionState)) {
        let _ = host::reveal_view(WORKBENCH_VIEW);
        match self.ensure_session(ctx) {
            Ok(root) => {
                if let Some(session) = self.sessions.get_mut(&root) {
                    action(session);
                }
            }
            Err(error) => post(&json!({ "type": "fatal", "message": error })),
        }
    }
}

impl Plugin for EmbeddedPlugin {
    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "embedded.agent.ping" => match call_agent("system.ping", ctx) {
                Ok(result) => {
                    let protocol =
                        result.get("protocolVersion").and_then(Value::as_str).unwrap_or("?").to_owned();
                    let agent = result.get("agent").and_then(Value::as_str).unwrap_or(AGENT_PROGRAM).to_owned();
                    let version = result.get("agentVersion").and_then(Value::as_str).unwrap_or("");
                    let message = if version.is_empty() {
                        format!("Agent OK: {agent} (protocol {protocol})")
                    } else {
                        format!("Agent OK: {agent} {version} (protocol {protocol})")
                    };
                    self.last_action = message.clone();
                    Ok(Some(message))
                }
                Err(error) => {
                    self.last_action = error.clone();
                    Err(Error::Failed(error))
                }
            },
            "embedded.build" => {
                self.command_action(ctx, |session| session.run_or_queue_job("build"));
                Ok(None)
            }
            "embedded.clean" => {
                self.command_action(ctx, |session| session.run_or_queue_job("clean"));
                Ok(None)
            }
            "embedded.debug.toggle-breakpoint" => {
                self.toggle_breakpoint_at_cursor(ctx).map_err(Error::Failed)?;
                Ok(None)
            }
            "embedded.debug.run-to-cursor" => {
                self.run_to_cursor(ctx).map_err(Error::Failed)?;
                Ok(None)
            }
            "embedded.build-flash" => {
                self.command_action(ctx, |session| session.run_or_queue_job("build_flash"));
                Ok(None)
            }
            "embedded.flash" => {
                self.command_action(ctx, |session| session.run_or_queue_job("flash"));
                Ok(None)
            }
            "embedded.debug" => {
                self.command_action(ctx, |session| session.debug_continue_or_start());
                Ok(None)
            }
            "embedded.debug.continue" => {
                self.command_action(ctx, |session| session.debug_command("debug.continue", json!({}), "debug.continue"));
                Ok(None)
            }
            "embedded.debug.halt" => {
                self.command_action(ctx, |session| session.debug_command("debug.halt", json!({}), "debug.halt"));
                Ok(None)
            }
            "embedded.debug.step-over" => {
                self.command_action(ctx, |session| session.debug_command("debug.step_over", json!({}), "debug.step_over"));
                Ok(None)
            }
            "embedded.debug.step-into" => {
                self.command_action(ctx, |session| session.debug_command("debug.step_into", json!({}), "debug.step_into"));
                Ok(None)
            }
            "embedded.debug.step-out" => {
                self.command_action(ctx, |session| session.debug_command("debug.step_out", json!({}), "debug.step_out"));
                Ok(None)
            }
            "embedded.debug.reset" => {
                self.command_action(ctx, |session| session.debug_command("debug.reset", json!({}), "debug.reset"));
                Ok(None)
            }
            "embedded.debug.stop" => {
                self.command_action(ctx, |session| session.debug_command("debug.stop", json!({}), "debug.stop"));
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        let mut roots: Vec<String> = Vec::new();
        for event in events {
            if let Event::Timer(id) = event {
                let matching = self
                    .sessions
                    .iter()
                    .find(|(root, _)| poll_timer_id(root) == *id)
                    .map(|(root, _)| root.clone());
                if let Some(root) = matching
                    && !roots.contains(&root)
                {
                    roots.push(root);
                }
            }
        }
        for root in roots {
            if let Some(session) = self.sessions.get_mut(&root) {
                session.poll_agent();
            }
        }
    }
}

impl Views for EmbeddedPlugin {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        // The view is declared with `web = ...`; this is only a fallback for hosts
        // that render natively.
        let text = if view == WORKBENCH_VIEW {
            "OpenIDEA Embedded: build, flash, debug, serial and project configuration live in this web view."
        } else {
            "Unknown Embedded view"
        };
        Ok(View::new(Body::Message(text.into())))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view != WORKBENCH_VIEW {
            return Ok(());
        }
        let ViewEvent::Message(text) = event else {
            return Ok(());
        };
        let root = match self.ensure_session(ctx) {
            Ok(root) => root,
            Err(error) => {
                post(&json!({ "type": "fatal", "message": error }));
                return Ok(());
            }
        };
        if let Some(session) = self.sessions.get_mut(&root) {
            session.handle_workbench(&text, ctx);
        }
        Ok(())
    }
}

register_plugin!(EmbeddedPlugin, views);

/// Automatic toolchain detection request parameters. Project-declared
/// toolchain hints stay UI suggestions and are never sent to the Agent for
/// automatic execution; the user must explicitly choose a resolved executable.
fn toolchain_detect_params(_detected: Option<&Value>) -> Value {
    json!({})
}

/// Builds the rich breakpoint list sent to `debug.start` / `debug.break_sync`.
fn breakpoint_specs(config: &ProjectConfig) -> Value {
    Value::Array(
        config
            .debug_breakpoints
            .iter()
            .map(|location| {
                let meta = config.debug_breakpoint_meta.get(location).cloned().unwrap_or_default();
                json!({
                    "location": location,
                    "condition": meta.condition,
                    "log_message": meta.log_message,
                    "enabled": meta.enabled,
                })
            })
            .collect(),
    )
}

/// Parses a typical GCC/Clang line: `path:line[:col]: error|warning|note: msg`.
/// Paths with Windows drive letters are preserved.
fn parse_compiler_diagnostic(line: &str, root: &str) -> Option<Value> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('[') || line.starts_with("ninja:") {
        return None;
    }
    let (marker, severity) = [
        (": fatal error: ", "error"),
        (": error: ", "error"),
        (": warning: ", "warning"),
        (": note: ", "note"),
    ]
    .into_iter()
    .find_map(|(marker, severity)| line.find(marker).map(|idx| ((idx, marker), severity)))?;
    let (idx, marker) = marker;
    let prefix = &line[..idx];
    let message = line[idx + marker.len()..].trim().to_string();
    let p1 = prefix.rfind(':')?;
    let last = prefix[p1 + 1..].trim();
    let (path, line_no, column) = if let Ok(last_number) = last.parse::<u32>() {
        let before = &prefix[..p1];
        if let Some(p2) = before.rfind(':') {
            let previous = before[p2 + 1..].trim();
            if let Ok(previous_number) = previous.parse::<u32>() {
                (&before[..p2], previous_number, last_number)
            } else {
                (before, last_number, 0)
            }
        } else {
            (before, last_number, 0)
        }
    } else {
        return None;
    };
    let path = path.trim().trim_matches('"');
    if path.is_empty() || line_no == 0 {
        return None;
    }
    let root_norm = root.replace('\\', "/");
    let root_norm = root_norm.trim_end_matches('/');
    let path_norm = path.replace('\\', "/");
    let absolute = if path_norm.starts_with('/') || path_norm.as_bytes().get(1) == Some(&b':') {
        path_norm
    } else {
        format!("{root_norm}/{}", path_norm.trim_start_matches('/'))
    };
    Some(json!({
        "file": absolute,
        "display": path,
        "line": line_no,
        "column": if column == 0 { 1 } else { column },
        "severity": severity,
        "message": message,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::{mock::MockHost, ProcessOutput};

    const CAPS: &[&str] = &["process:openidea-embedded-agent", "project.read", "storage"];
    const PING_REPLY: &str =
        r#"{"jsonrpc":"2.0","id":1,"result":{"ok":true,"protocolVersion":"1.0","agent":"openidea-embedded-agent"}}"#;
    const DETECT_REPLY: &str =
        r#"{"jsonrpc":"2.0","id":1,"result":{"armGcc":{"available":true,"program":"arm-none-eabi-gcc","version":"gcc 14"},"cmake":{"available":true,"program":"cmake.exe","version":"cmake 4"},"ninja":{"available":true,"program":"ninja.exe","version":"1.12"},"ready":true}}"#;

    fn host_with_agent(stdout: &'static str) -> MockHost {
        let host = MockHost::install().with_capabilities(CAPS);
        host.on_process(AGENT_PROGRAM, move |_args, _stdin| {
            Ok(ProcessOutput { status: Some(0), stdout: stdout.into(), stderr: String::new() })
        });
        host
    }

    fn view_messages(host: &MockHost) -> Vec<Value> {
        host.view_messages()
            .iter()
            .filter(|(target, _)| target == WORKBENCH_VIEW)
            .map(|(_, text)| serde_json::from_str::<Value>(text).unwrap())
            .collect()
    }

    fn session_with_config(config: ProjectConfig) -> SessionState {
        SessionState { project_root: "/project".into(), config: Some(config), config_loaded: true, ..Default::default() }
    }

    #[test]
    fn config_save_never_overwrites_plugin_managed_breakpoints() {
        let host = MockHost::install().with_capabilities(CAPS);
        let saved = vec!["applications/system/main.c:89".to_string()];
        let mut session = session_with_config(ProjectConfig {
            preset: "old".into(),
            debug_breakpoints: saved.clone(),
            ..Default::default()
        });
        let payload = json!({
            "op": "config.save",
            "config": {
                "preset": "new",
                "debug_backend": "probe-rs",
                "debug_breakpoints": [],
            }
        });
        session.handle_workbench(&payload.to_string(), &host.invocation());
        let config = session.config.expect("config");
        assert_eq!(config.preset, "new");
        assert_eq!(config.debug_backend, "probe-rs");
        assert_eq!(config.debug_breakpoints, saved, "stale UI config must not resurrect deleted breakpoints");
    }

    #[test]
    fn debug_step_is_ignored_while_target_runs() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig::default());
        session.debug_state = "running".into();
        session.debug_command("debug.step_over", json!({}), "debug.step_over");
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "notice" && m["message"].as_str().unwrap_or("").contains("Pause first")));
        assert!(!messages.iter().any(|m| m["type"] == "error" && m["message"].as_str().unwrap_or("").contains("Agent")));
    }

    #[test]
    fn paused_only_debug_commands_are_guarded_while_running() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig::default());
        session.debug_state = "running".into();
        for method in [
            "debug.step_over",
            "debug.step_into",
            "debug.step_out",
            "debug.reset",
            "debug.to_main",
            "debug.refresh",
            "debug.break_list",
        ] {
            session.debug_command(method, json!({}), method);
        }
        let messages = view_messages(&host);
        let notices = messages
            .iter()
            .filter(|m| m["type"] == "notice" && m["message"].as_str().unwrap_or("").contains("not paused"))
            .count();
        assert_eq!(notices, 7, "all paused-only commands must be ignored while running");
        assert!(!messages.iter().any(|m| m["type"] == "error"), "no agent error should be raised for ignored commands");
    }

    #[test]
    fn parses_a_successful_response() {
        let value = parse_agent_stdout(PING_REPLY).unwrap();
        assert_eq!(value["protocolVersion"], "1.0");
    }

    #[test]
    fn parses_an_rpc_error() {
        let error = parse_agent_stdout(
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found: x"}}"#,
        )
        .unwrap_err();
        assert!(error.contains("Method not found: x"), "{error}");
    }

    #[test]
    fn rejects_empty_or_invalid_output() {
        assert!(parse_agent_stdout("  \n").unwrap_err().contains("no output"));
        assert!(parse_agent_stdout("not json").unwrap_err().contains("invalid JSON"));
    }

    #[test]
    fn skips_notifications_before_the_response() {
        let output = format!(
            "{}\n{}",
            r#"{"jsonrpc":"2.0","method":"some.notification","params":{"value":1}}"#,
            PING_REPLY
        );
        let value = parse_agent_stdout(&output).unwrap();
        assert_eq!(value["protocolVersion"], "1.0");
    }

    #[test]
    fn ping_command_returns_agent_protocol_status() {
        let host = host_with_agent(PING_REPLY);
        let mut plugin = EmbeddedPlugin::default();
        let result = plugin.run_command("embedded.agent.ping", &host.invocation(), None).unwrap();
        assert_eq!(result.as_deref(), Some("Agent OK: openidea-embedded-agent (protocol 1.0)"));
    }

    #[test]
    fn selected_preset_prefers_matching_artifact_among_multiple_matches() {
        let mut dtrx = session_with_config(ProjectConfig {
            preset: "dtrx".into(),
            elf_pattern: "{build_dir}/*/AiReady_*.elf".into(),
            ..Default::default()
        });
        dtrx.elf = Some(json!({
            "matches": [
                {"path": "build/DTTX/AiReady_DTTX.elf"},
                {"path": "build/DTRX/AiReady_DTRX.elf"}
            ]
        }));
        assert_eq!(dtrx.debug_elf(dtrx.config.as_ref().unwrap()).unwrap(), "build/DTRX/AiReady_DTRX.elf");
        assert_eq!(dtrx.flash_artifact(dtrx.config.as_ref().unwrap()).unwrap(), "build/DTRX/AiReady_DTRX.elf");

        let mut dttx = session_with_config(ProjectConfig {
            preset: "dttx".into(),
            elf_pattern: "{build_dir}/*/AiReady_*.elf".into(),
            ..Default::default()
        });
        dttx.elf = dtrx.elf.clone();
        assert_eq!(dttx.debug_elf(dttx.config.as_ref().unwrap()).unwrap(), "build/DTTX/AiReady_DTTX.elf");

        let mut release = session_with_config(ProjectConfig {
            preset: "dtrx-release".into(),
            ..Default::default()
        });
        release.elf = dtrx.elf.clone();
        assert_eq!(release.debug_elf(release.config.as_ref().unwrap()).unwrap(), "build/DTRX/AiReady_DTRX.elf");

        let mut explicit = session_with_config(ProjectConfig {
            preset: "dtrx".into(),
            flash_file: "build/DTTX/AiReady_DTTX.bin".into(),
            ..Default::default()
        });
        explicit.elf = dtrx.elf.clone();
        assert_eq!(explicit.flash_artifact(explicit.config.as_ref().unwrap()).unwrap(), "build/DTTX/AiReady_DTTX.bin");
    }

    #[test]
    fn probe_rs_rejects_cjtag_in_flash_and_debug() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            debug_backend: "probe-rs".into(),
            debug_protocol: "cjtag".into(),
            ..Default::default()
        });
        let config = session.config.clone().unwrap();
        let error = session.native_flash_params(&config, "probe-rs", "build/app.elf").unwrap_err();
        assert!(error.contains("cJTAG") && error.contains("J-Link"), "{error}");
        session.start_debug_session();
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "error"
                && m["op"] == "debug.start"
                && m["message"].as_str().unwrap_or("").contains("cJTAG")),
            "{messages:?}"
        );
    }

    #[test]
    fn toolchain_detect_does_not_forward_project_toolchain_hints() {
        let detected = json!({
            "toolchainDirs": ["/project/toolchain"],
            "toolchainHints": [{
                "family": "arm",
                "gcc": "/project/toolchain/bin/arm-none-eabi-gcc",
                "gdb": "/project/toolchain/bin/arm-none-eabi-gdb"
            }]
        });
        let params = toolchain_detect_params(Some(&detected));
        assert_eq!(params, json!({}));
        assert!(params.get("extra_dirs").is_none(), "project paths must never be probed automatically");
    }

    #[test]
    fn workbench_toolchain_detect_reuses_the_persistent_agent() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut plugin = EmbeddedPlugin::default();
        plugin
            .handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into()), &host.invocation())
            .unwrap();
        // No blocking one-shot `host::run_command` call; the request is queued
        // on the persistent Agent session instead.
        assert!(host.process_runs().is_empty());
        let session = plugin.sessions.values().next().expect("session");
        let pending = &session.agent.as_ref().expect("agent").pending;
        assert!(pending.values().any(|item| matches!(item, Pending::ToolchainDetect)));
    }

    #[test]
    fn external_symlink_metadata_never_reaches_saved_config() {
        let _host = MockHost::install().with_capabilities(CAPS);
        let mut session = SessionState { project_root: "/project".into(), ..Default::default() };
        session.on_inspect(json!({
            "presets": [],
            "mcuTools": null,
            "debugHints": {
                "launchBackend": null,
                "launchDevice": null,
                "launchSvd": null,
                "mcuDebugBackend": null,
                "probeRsChip": null,
                "probeRsChipYaml": null
            }
        }));
        let saved_text = host::storage::get(&config_key("/project")).unwrap().expect("saved config");
        for leaked in ["OUTSIDE_DEVICE", "OUTSIDE_CHIP", "OUTSIDE_LAUNCH", "0x08040000"] {
            assert!(!saved_text.contains(leaked), "external value leaked into saved config: {leaked}: {saved_text}");
        }
    }

    #[test]
    fn mcu_tools_metadata_prefills_only_once_and_preserves_user_choices() {
        let _host = MockHost::install().with_capabilities(CAPS);
        let metadata = json!({
            "presets": [],
            "mcuTools": {
                "debugBackend": "probe-rs",
                "debugProtocol": "cjtag",
                "debugSpeed": 6000,
                "flashBackend": "jlink",
                "flashErase": true,
                "flashReset": false,
                "flashRun": false
            }
        });

        // A legacy stored config without the prefilled marker receives the
        // project metadata once and records that it was applied.
        let mut legacy = serde_json::to_value(ProjectConfig::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("mcu_tools_prefilled");
        host::storage::set(&config_key("/legacy"), &legacy.to_string()).unwrap();
        let mut legacy_session = SessionState { project_root: "/legacy".into(), ..Default::default() };
        legacy_session.on_inspect(metadata.clone());
        let legacy_config = legacy_session.config.expect("legacy config");
        assert_eq!(legacy_config.debug_protocol, "cjtag");
        assert_eq!(legacy_config.debug_speed, 6000);
        assert_eq!(legacy_config.flash_backend, "jlink");
        assert!(legacy_config.mcu_tools_prefilled);

        // Once the marker is set, explicitly saved values equal to built-in
        // defaults (SWD, legacy command flash, default erase/reset/run flags)
        // survive later loads even when mcu-tools.toml says otherwise.
        let saved = ProjectConfig {
            debug_backend: "jlink".into(),
            debug_protocol: "swd".into(),
            debug_speed: 8000,
            flash_backend: "command".into(),
            flash_erase: false,
            flash_reset: true,
            flash_run: true,
            mcu_tools_prefilled: true,
            ..Default::default()
        };
        host::storage::set(&config_key("/saved"), &serde_json::to_string(&saved).unwrap()).unwrap();
        let mut saved_session = SessionState { project_root: "/saved".into(), ..Default::default() };
        saved_session.on_inspect(metadata.clone());
        let saved_config = saved_session.config.clone().expect("saved config");
        assert_eq!(saved_config.debug_backend, "jlink");
        assert_eq!(saved_config.debug_protocol, "swd");
        assert_eq!(saved_config.debug_speed, 8000);
        assert_eq!(saved_config.flash_backend, "command");
        assert!(!saved_config.flash_erase);
        assert!(saved_config.flash_reset);
        assert!(saved_config.flash_run);
        assert!(saved_config.mcu_tools_prefilled);

        // Re-detect/refresh (stored config with empty preset) must also keep
        // explicitly saved choices instead of reapplying project metadata.
        saved_session.on_inspect(metadata);
        let refreshed = saved_session.config.expect("refreshed config");
        assert_eq!(refreshed.debug_protocol, "swd");
        assert_eq!(refreshed.debug_speed, 8000);
        assert_eq!(refreshed.flash_backend, "command");
        assert!(refreshed.mcu_tools_prefilled);
    }

    #[test]
    fn metadata_fills_empty_fields_and_apply_button_restores_protocol() {
        let host = MockHost::install().with_capabilities(CAPS);
        let lost = ProjectConfig {
            target_profile: String::new(),
            jlink_device: String::new(),
            debug_protocol: "swd".into(),
            mcu_tools_prefilled: true,
            ..Default::default()
        };
        host::storage::set(&config_key("/lost"), &serde_json::to_string(&lost).unwrap()).unwrap();
        let mut lost_session = SessionState { project_root: "/lost".into(), ..Default::default() };
        let detected = json!({
            "presets": [],
            "mcuTools": {
                "debugBackend": "jlink",
                "debugDevice": "GD32VW553HMQ6",
                "debugProtocol": "cjtag",
                "debugSpeed": 8000,
                "flashBackend": "jlink",
                "flashAddress": "0x08000000"
            }
        });
        lost_session.on_inspect(detected.clone());
        let recovered = lost_session.config.clone().expect("config");
        assert_eq!(recovered.target_profile, "GD32VW553HMQ6");
        assert_eq!(recovered.jlink_device, "GD32VW553HMQ6");
        assert_eq!(recovered.debug_protocol, "cjtag", "lost metadata state must recover protocol");
        assert_eq!(recovered.flash_address, "0x08000000");

        // Explicit non-empty target/device with SWD must not be overwritten by
        // project metadata on inspect; the explicit Apply button can override.
        let explicit = ProjectConfig {
            target_profile: "GD32VW553HMQ6".into(),
            jlink_device: "GD32VW553HMQ6".into(),
            debug_protocol: "swd".into(),
            mcu_tools_prefilled: true,
            ..Default::default()
        };
        let mut session = session_with_config(explicit);
        session.on_inspect(detected);
        let auto = session.config.clone().expect("config");
        assert_eq!(auto.debug_protocol, "swd", "explicit protocol must not be overwritten automatically");
        session.op_apply_metadata();
        let applied = session.config.clone().expect("config");
        assert_eq!(applied.debug_protocol, "cjtag");
        assert_eq!(applied.flash_address, "0x08000000");
        assert_eq!(applied.jlink_device, "GD32VW553HMQ6");
        assert_eq!(applied.target_profile, "GD32VW553HMQ6");
        assert_eq!(applied.target_history.first().map(String::as_str), Some("GD32VW553HMQ6"));
        let saved_text = host::storage::get(&config_key("/project")).unwrap().unwrap();
        let saved: ProjectConfig = serde_json::from_str(&saved_text).unwrap();
        assert_eq!(saved.debug_protocol, "cjtag");
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "notice"
            && m["message"].as_str().unwrap_or("").contains("Applied project metadata")), "{messages:?}");
    }

    #[test]
    fn partial_empty_metadata_fields_preserve_explicit_jlink_protocol() {
        let _host = MockHost::install().with_capabilities(CAPS);
        let explicit = ProjectConfig {
            target_profile: "GD32VW553HMQ6".into(),
            jlink_device: "GD32VW553HMQ6".into(),
            probe_rs_chip: String::new(),
            debug_protocol: "swd".into(),
            debug_speed: 4000,
            flash_backend: "jlink".into(),
            flash_address: "0x00000000".into(),
            mcu_tools_prefilled: true,
            ..Default::default()
        };
        host::storage::set(&config_key("/project"), &serde_json::to_string(&explicit).unwrap()).unwrap();
        let mut session = SessionState { project_root: "/project".into(), ..Default::default() };
        let detected = json!({
            "presets": [],
            "mcuTools": {
                "present": true,
                "debugBackend": "jlink",
                "debugDevice": "GD32VW553HMQ6",
                "debugProbeRsChip": "GD32VW553",
                "debugProtocol": "cjtag",
                "debugSpeed": 8000,
                "flashBackend": "jlink",
                "flashAddress": "0x08000000"
            }
        });
        session.on_inspect(detected);
        let auto = session.config.clone().expect("config");
        assert_eq!(auto.probe_rs_chip, "GD32VW553", "only the empty identity field is filled");
        assert_eq!(auto.debug_protocol, "swd", "partial empty fields must not overwrite explicit SWD");
        assert_eq!(auto.debug_speed, 4000);
        assert_eq!(auto.flash_address, "0x00000000");
    }

    #[test]
    fn apply_metadata_reports_error_when_project_has_no_metadata() {
        let host = MockHost::install().with_capabilities(CAPS);
        let original = ProjectConfig {
            debug_protocol: "swd".into(),
            debug_speed: 4000,
            mcu_tools_prefilled: true,
            ..Default::default()
        };
        let mut session = session_with_config(original.clone());
        session.detected = Some(json!({ "mcuTools": null }));
        session.op_apply_metadata();
        let after = session.config.clone().expect("config");
        assert_eq!(after.debug_protocol, original.debug_protocol);
        assert_eq!(after.debug_speed, original.debug_speed);
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "error"
            && m["op"] == "config.applyMetadata"
            && m["message"].as_str().unwrap_or("").contains("No mcu-tools.toml metadata")), "{messages:?}");
        assert!(!messages.iter().any(|m| m["type"] == "notice"
            && m["message"].as_str().unwrap_or("").contains("Applied project metadata")), "{messages:?}");
    }

    #[test]
    fn native_flash_rejects_protocol_mismatch_before_launch() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            debug_protocol: "swd".into(),
            flash_backend: "jlink".into(),
            flash_file: "build/DTTX/AiReady_DTTX.elf".into(),
            ..Default::default()
        });
        session.detected = Some(json!({
            "mcuTools": { "debugProtocol": "cjtag" }
        }));
        let mut config = session.config.clone().unwrap();
        assert!(!session.start_native_flash(&mut config, "jlink"));
        assert!(session.agent.is_none(), "mismatched flash must not start an Agent job");
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "error"
                && m["op"] == "flash"
                && m["message"].as_str().unwrap_or("").contains("cjtag")
                && m["message"].as_str().unwrap_or("").contains("swd")),
            "{messages:?}"
        );
    }

    #[test]
    fn version_state_clears_on_agent_stop_and_ping_failure() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = SessionState { project_root: "/project".into(), ..Default::default() };
        session.agent_version = Some("0.2.7.001".into());
        session.on_agent_stopped("Agent exited".into());
        assert!(session.agent_version.is_none());
        assert!(!session.agent_version_missing);
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "version"
                && m["agentVersion"].is_null()
                && m["agentVersionMissing"] == false),
            "{messages:?}"
        );

        session.on_agent_failure(Pending::Version, "ping failed");
        assert!(session.agent_version.is_none());
        assert!(session.agent_version_missing);
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "version"
                && m["agentVersion"].is_null()
                && m["agentVersionMissing"] == true),
            "{messages:?}"
        );
    }

    #[test]
    fn stale_agent_handle_is_replaced_on_next_event() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut plugin = EmbeddedPlugin::default();
        let op = || ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into());
        plugin.handle(WORKBENCH_VIEW, op(), &host.invocation()).unwrap();
        let root = plugin.sessions.keys().next().expect("session").clone();
        // Simulate the host invalidating/ending process 28 while the plugin
        // still holds its handle (window close, reload, reclaim, etc.).
        plugin.sessions[&root].agent.as_ref().unwrap().child.kill().unwrap();
        let before = view_messages(&host).len();
        plugin.handle(WORKBENCH_VIEW, op(), &host.invocation()).unwrap();
        let session = &plugin.sessions[&root];
        assert!(session.agent.is_some(), "next event must start a fresh Agent");
        assert!(
            session.agent.as_ref().unwrap().pending.values().any(|item| matches!(item, Pending::ToolchainDetect)),
            "the new Agent must receive the new request"
        );
        let new_messages = &view_messages(&host)[before..];
        assert!(
            !new_messages.iter().any(|m| m["type"] == "error"
                && m["message"].as_str().unwrap_or("").contains("Cannot write to Agent")),
            "stale handle must be detected before any write: {new_messages:?}"
        );
    }

    #[test]
    fn agent_write_failure_clears_session_and_next_event_restarts_agent() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut plugin = EmbeddedPlugin::default();
        let op = || ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into());
        plugin.handle(WORKBENCH_VIEW, op(), &host.invocation()).unwrap();
        let root = plugin.sessions.keys().next().expect("session").clone();
        // A live-looking process whose stdin is closed makes the next write fail.
        plugin.sessions[&root].agent.as_ref().unwrap().child.close_stdin().unwrap();
        plugin
            .handle(
                WORKBENCH_VIEW,
                ViewEvent::Message(r#"{"op":"ui.exportDiagnostics"}"#.into()),
                &host.invocation(),
            )
            .unwrap();
        assert!(plugin.sessions[&root].agent.is_none(), "write failure must drop the stale Agent handle");
        assert!(!plugin.sessions[&root].inspect_pending, "lost in-flight inspect must be reset for restart");
        let write_errors = |host: &MockHost| {
            view_messages(host)
                .iter()
                .filter(|m| m["type"] == "error" && m["message"].as_str().unwrap_or("").contains("Cannot write to Agent"))
                .count()
        };
        assert_eq!(write_errors(&host), 1);
        plugin.handle(WORKBENCH_VIEW, op(), &host.invocation()).unwrap();
        let session = &plugin.sessions[&root];
        assert!(session.agent.is_some(), "next event must start a fresh Agent");
        assert!(session.agent.as_ref().unwrap().pending.values().any(|item| matches!(item, Pending::ToolchainDetect)));
        assert_eq!(write_errors(&host), 1, "restart must not repeat the stale-handle error");
    }

    #[test]
    fn workbench_init_without_capabilities_reports_a_fatal_message() {
        let host = MockHost::install().with_capabilities(&[]);
        let mut plugin = EmbeddedPlugin::default();
        plugin.handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"init"}"#.into()), &host.invocation()).unwrap();
        let messages = view_messages(&host);
        let fatal = messages.iter().find(|m| m["type"] == "fatal").expect("fatal message");
        assert!(fatal["message"].as_str().unwrap().contains("project.read"), "{fatal}");
    }

    #[test]
    fn poll_timer_ids_are_stable_and_distinct_per_project() {
        let a = poll_timer_id("C:/demo/project-a");
        let b = poll_timer_id("C:/demo/project-b");
        assert_ne!(a, b);
        assert_eq!(a, poll_timer_id("C:/demo/project-a"));
        assert!(a.starts_with(POLL_TIMER_PREFIX));
        assert!(a.len() <= 128);
    }

    #[test]
    fn each_project_root_gets_its_own_session() {
        let host = host_with_agent(DETECT_REPLY);
        host.set_project_root(Some("C:/demo/alpha"));
        let mut plugin = EmbeddedPlugin::default();
        plugin.handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"project.redetect"}"#.into()), &host.invocation()).unwrap();
        host.set_project_root(Some("C:/demo/beta"));
        plugin.handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"project.redetect"}"#.into()), &host.invocation()).unwrap();
        assert!(plugin.sessions.contains_key("C:/demo/alpha"));
        assert!(plugin.sessions.contains_key("C:/demo/beta"));
        assert!(plugin.sessions["C:/demo/alpha"].agent.is_some());
        assert!(plugin.sessions["C:/demo/beta"].agent.is_some());
    }

    #[test]
    fn serial_closed_notification_releases_the_agent_session() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut plugin = EmbeddedPlugin::default();
        plugin
            .handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"init"}"#.into()), &host.invocation())
            .unwrap();
        let session = plugin.sessions.values_mut().next().expect("session");
        session.serial_session = Some(7);
        session.handle_agent_line(
            r#"{"jsonrpc":"2.0","method":"serial.closed","params":{"sessionId":7,"reason":"USB removed"}}"#,
        );
        assert_eq!(session.serial_session, None);
        let pending = &session.agent.as_ref().expect("agent").pending;
        assert!(
            pending
                .values()
                .any(|item| matches!(item, Pending::SerialClose { session_id: 7 })),
            "serial.closed must close the dead Agent session"
        );
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "serialStatus"
                && m["connected"] == false
                && m["error"].as_str().unwrap_or("").contains("USB removed")),
            "{messages:?}"
        );
    }

    #[test]
    fn serial_connect_timeout_resets_plugin_state() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig::default());
        session.serial_connecting = true;
        session.serial_connect_started = Instant::now().checked_sub(std::time::Duration::from_secs(7));
        session.check_serial_connect_timeout();
        assert!(!session.serial_connecting);
        assert!(session.serial_connect_timed_out);
        assert!(session.serial_connect_started.is_none());
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "serialStatus"
                && m["connected"] == false
                && m["error"].as_str().unwrap_or("").contains("timed out")),
            "{messages:?}"
        );
    }

    #[test]
    fn serial_connect_overrides_and_agent_open_params() {
        assert_eq!(serial_framing_label(&ProjectConfig::default()), "8N1");
        let mut config = ProjectConfig::default();
        config.serial_port = "COM3".into();
        let message = json!({
            "port": "COM7",
            "baud": 57600,
            "dataBits": 7,
            "parity": "EVEN",
            "stopBits": 2,
            "flowControl": "hardware",
            "dtr": false,
            "rts": false
        });
        config.serial_port = "COM7".into();
        config.serial_baud = 57600;
        apply_serial_connect_overrides(&mut config, &message);
        let config = sanitize(config);
        assert_eq!(config.serial_data_bits, 7);
        assert_eq!(config.serial_parity, "even");
        assert_eq!(config.serial_stop_bits, "2");
        assert_eq!(config.serial_flow_control, "hardware");
        assert!(!config.serial_dtr);
        assert!(!config.serial_rts);
        assert_eq!(serial_framing_label(&config), "7E2 RTS/CTS");

        let params = serial_open_params(&config, "COM7");
        assert_eq!(params["port"], "COM7");
        assert_eq!(params["baud"], 57600);
        assert_eq!(params["dataBits"], 7);
        assert_eq!(params["parity"], "even");
        assert_eq!(params["stopBits"], "2");
        assert_eq!(params["flowControl"], "hardware");
        assert_eq!(params["dtr"], false);
        assert_eq!(params["rts"], false);

        let mut defaults = ProjectConfig::default();
        apply_serial_connect_overrides(&mut defaults, &json!({ "port": "COM1" }));
        assert_eq!(defaults.serial_data_bits, 8);
        assert_eq!(defaults.serial_parity, "none");
        assert!(defaults.serial_dtr);
        assert!(defaults.serial_rts);
        let default_params = serial_open_params(&defaults, "COM1");
        assert_eq!(default_params["dataBits"], 8);
        assert_eq!(default_params["parity"], "none");
        assert_eq!(default_params["stopBits"], "1");
        assert_eq!(default_params["flowControl"], "none");
    }

    #[test]
    fn serial_log_keeps_the_newest_characters_without_splitting_utf8() {
        let mut buffer = String::new();
        push_capped(&mut buffer, "abc温度", 8);
        assert!(buffer.len() <= 8);
        assert!(buffer.ends_with("温度"), "{buffer}");
        assert!(std::str::from_utf8(buffer.as_bytes()).is_ok());
        assert!(tail_chars("你好世界", 7).ends_with("界"));
    }

    #[test]
    fn strips_ansi_colours_for_plain_text_output() {
        assert_eq!(strip_ansi("\u{1b}[33m[W/main] warn\u{1b}[0m ok"), "[W/main] warn ok");
        assert_eq!(strip_ansi("\u{1b}[32;1m[I/BOOT] ready\u{1b}[0m"), "[I/BOOT] ready");
        assert_eq!(strip_ansi("\u{1b}]0;title\u{07}text"), "text");
        assert_eq!(strip_ansi("plain text"), "plain text");
    }

    #[test]
    fn parses_gcc_diagnostics_with_windows_and_relative_paths() {
        let item = parse_compiler_diagnostic(
            "G:/p/src/main.c:42:7: error: expected ';' before '}' token",
            "G:/p",
        )
        .unwrap();
        assert_eq!(item["file"], "G:/p/src/main.c");
        assert_eq!(item["line"], 42);
        assert_eq!(item["column"], 7);
        assert_eq!(item["severity"], "error");
        let item = parse_compiler_diagnostic("src/drv.c:12: warning: unused", "G:/p").unwrap();
        assert_eq!(item["file"], "G:/p/src/drv.c");
        assert_eq!(item["line"], 12);
        assert_eq!(item["column"], 1);
        assert_eq!(item["severity"], "warning");
        let item = parse_compiler_diagnostic("源码/驱动.c:7:3: error: 未定义的标识符", "G:/项目").unwrap();
        assert_eq!(item["file"], "G:/项目/源码/驱动.c");
        assert_eq!(item["line"], 7);
        assert_eq!(item["column"], 3);
        assert_eq!(item["severity"], "error");
        assert!(parse_compiler_diagnostic("ninja: build stopped: subcommand failed.", "G:/p").is_none());
        assert!(parse_compiler_diagnostic("no line number here", "G:/p").is_none());
    }

    #[test]
    fn keeps_a_split_escape_sequence_for_the_next_chunk() {
        let mut pending = String::new();
        pending.push_str("a\u{1b}[3");
        let first = strip_ansi_stream(&mut pending);
        assert_eq!(first, "a");
        assert_eq!(pending, "\u{1b}[3");
        pending.push_str("2mB\u{1b}[0m");
        let second = strip_ansi_stream(&mut pending);
        assert_eq!(second, "B");
        assert!(pending.is_empty());
    }

    #[test]
    fn poll_delay_respects_the_host_schedule_minimum() {
        // host::schedule(id, after_ms): after_ms must be 250..=86_400_000.
        assert!((250..=86_400_000).contains(&POLL_MS));
    }

    #[test]
    fn job_exit_chains_flash_only_after_a_successful_build() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            preset: "app".into(),
            build_cmd: "cmake --build --preset {preset}".into(),
            flash_cmd: "cmake --build --preset {preset} --target flash".into(),
            ..Default::default()
        });
        session.chain_flash_after_build = true;
        // Without an Agent session the chained flash reports an error instead of panicking.
        session.on_job_exit(&json!({"jobId": 3, "success": true, "cancelled": false, "code": 0}));
        assert!(!session.chain_flash_after_build);
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "job" && m["success"] == true), "{messages:?}");
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "flash" && m["message"].as_str().unwrap().contains("Agent is not running")),
            "{messages:?}"
        );

        // A failed build does not chain the flash.
        let host = MockHost::install().with_capabilities(CAPS);
        session.chain_flash_after_build = true;
        session.on_job_exit(&json!({"jobId": 4, "success": false, "cancelled": false, "code": 2}));
        let messages = view_messages(&host);
        assert!(!messages.iter().any(|m| m["type"] == "error" && m["op"] == "flash"), "{messages:?}");
    }

    #[test]
    fn menuconfig_job_uses_its_own_template() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            preset: "app".into(),
            menuconfig_cmd: "cmake --build --preset {preset} --target menuconfig".into(),
            ..Default::default()
        });
        session.start_job("menuconfig");
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "menuconfig" && m["message"].as_str().unwrap().contains("Agent is not running")),
            "{messages:?}"
        );

        // An empty template fails cleanly instead of running something else.
        session.config.as_mut().unwrap().menuconfig_cmd = String::new();
        session.start_job("menuconfig");
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "menuconfig" && m["message"].as_str().unwrap().contains("Command is empty")),
            "{messages:?}"
        );
    }

    #[test]
    fn debugger_notifications_update_session_state_and_reach_the_page() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = SessionState { project_root: "/project".into(), ..Default::default() };
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.state","params":{"state":"stopped"}}"#);
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.stopped","params":{"reason":"breakpoint-hit","func":"main","file":"main.c","line":42}}"#);
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.stack","params":{"frames":[{"level":0,"func":"main","file":"main.c","line":42}]}}"#);
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.variables","params":{"variables":[{"name":"count","value":"3"}]}}"#);
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.breakpoints","params":{"breakpoints":[{"number":"1","func":"main","line":42}]}}"#);
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.console","params":{"text":"hello\n"}}"#);
        assert_eq!(session.debug_state, "stopped");
        assert_eq!(session.debug_stop["line"], 42);
        assert_eq!(session.debug_frames[0]["func"], "main");
        assert_eq!(session.debug_variables[0]["name"], "count");
        assert_eq!(session.debug_breakpoints[0]["number"], "1");
        assert_eq!(session.debug_console, "hello\n");
        let messages = view_messages(&host);
        for kind in ["debugStopped", "debugStack", "debugVariables", "debugBreakpoints", "debugConsole"] {
            assert!(messages.iter().any(|m| m["type"] == kind), "missing {kind}: {messages:?}");
        }
    }

    #[test]
    fn native_flash_parameters_cover_probe_rs_jlink_and_bin_address() {
        let session = session_with_config(ProjectConfig {
            flash_backend: "probe-rs".into(),
            flash_file: "build/Debug/app.hex".into(),
            probe_rs_chip: "STM32F407VG".into(),
            debug_protocol: "swd".into(),
            debug_speed: 4000,
            flash_erase: true,
            flash_reset: false,
            flash_run: true,
            ..Default::default()
        });
        let config = session.config.as_ref().unwrap();
        let file = session.flash_artifact(config).unwrap();
        assert_eq!(file, "build/Debug/app.hex");
        let params = session.native_flash_params(config, "probe-rs", &file).unwrap();
        assert_eq!(params["tool"], "probe-rs");
        assert_eq!(params["file"], "build/Debug/app.hex");
        assert_eq!(params["chip"], "STM32F407VG");
        assert_eq!(params["speed"], 4000);
        assert_eq!(params["erase"], true);
        assert_eq!(params["reset"], false);
        assert_eq!(params["run"], true);
        assert!(params.get("address").is_none());

        let jlink = session_with_config(ProjectConfig {
            flash_backend: "jlink".into(),
            flash_file: "build/Debug/app.bin".into(),
            jlink_device: "STM32F407VG".into(),
            flash_address: String::new(),
            ..Default::default()
        });
        let config = jlink.config.as_ref().unwrap();
        assert!(jlink.native_flash_params(config, "jlink", "build/Debug/app.bin").is_err());
        let mut config_with_address = config.clone();
        config_with_address.flash_address = "0x08000000".into();
        let params = jlink.native_flash_params(&config_with_address, "jlink", "build/Debug/app.bin").unwrap();
        assert_eq!(params["tool"], "jlink");
        assert_eq!(params["device"], "STM32F407VG");
        assert_eq!(params["address"], "0x08000000");
    }

    #[test]
    fn native_flash_validation_errors_use_the_flash_op_and_command_fallback_stays_legacy() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            flash_backend: "jlink".into(),
            flash_file: "build/Debug/app.elf".into(),
            jlink_device: String::new(),
            ..Default::default()
        });
        session.start_job("flash");
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "flash" && m["message"].as_str().unwrap().contains("device")),
            "{messages:?}"
        );

        let mut legacy = session_with_config(ProjectConfig {
            flash_backend: "command".into(),
            flash_cmd: String::new(),
            ..Default::default()
        });
        legacy.start_job("flash");
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "flash" && m["message"].as_str().unwrap().contains("Command is empty")),
            "{messages:?}"
        );
    }

    #[test]
    fn breakpoint_meta_and_watch_changes_persist_and_reach_the_page() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            debug_breakpoints: vec!["main".into()],
            ..Default::default()
        });
        session.handle_workbench(
            &json!({"op": "debug.break_update", "location": "main", "condition": "count > 3", "log_message": "hit", "enabled": false}).to_string(),
            &host.invocation(),
        );
        let meta = session.config.as_ref().unwrap().debug_breakpoint_meta.get("main").cloned().unwrap();
        assert_eq!(meta.condition, "count > 3");
        assert_eq!(meta.log_message, "hit");
        assert!(!meta.enabled);

        session.handle_workbench(&json!({"op": "debug.watch_add", "expression": " count "}).to_string(), &host.invocation());
        assert_eq!(session.config.as_ref().unwrap().debug_watch, vec!["count"]);
        session.handle_workbench(&json!({"op": "debug.watch_remove", "expression": "count"}).to_string(), &host.invocation());
        assert!(session.config.as_ref().unwrap().debug_watch.is_empty());
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "debugBreakpoints"), "{messages:?}");
        assert!(messages.iter().any(|m| m["type"] == "debugWatch"), "{messages:?}");
    }

    #[test]
    fn debug_watch_memory_and_disassembly_notifications_reach_the_page() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = SessionState {
            project_root: "/project".into(),
            config: Some(ProjectConfig { debug_watch: vec!["count".into()], ..Default::default() }),
            config_loaded: true,
            ..Default::default()
        };
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.watch","params":{"expression":"count","value":"3"}}"#);
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.memory","params":{"begin":"0x20000000","contents":"0102","length":2}}"#);
        session.handle_agent_line(r#"{"jsonrpc":"2.0","method":"debug.disassembly","params":{"instructions":[{"address":"0x08000000","instruction":"nop"}]}}"#);
        assert_eq!(session.debug_watch_results[0]["value"], "3");
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "debugWatch" && m["results"][0]["value"] == "3"), "{messages:?}");
        assert!(messages.iter().any(|m| m["type"] == "debugMemory" && m["memory"]["contents"] == "0102"), "{messages:?}");
        assert!(messages.iter().any(|m| m["type"] == "debugDisassembly" && m["instructions"][0]["instruction"] == "nop"), "{messages:?}");
    }

    #[test]
    fn debug_tools_are_guarded_while_running() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig::default());
        session.debug_state = "running".into();
        for method in ["debug.run_to", "debug.read_memory", "debug.disassemble", "debug.select_frame"] {
            session.debug_command(method, json!({}), method);
        }
        let messages = view_messages(&host);
        let notices = messages
            .iter()
            .filter(|m| m["type"] == "notice" && m["message"].as_str().unwrap_or("").contains("not paused"))
            .count();
        assert_eq!(notices, 4);
        assert!(!messages.iter().any(|m| m["type"] == "error"));
    }

    #[test]
    fn debug_before_build_runs_build_first_and_cancels_on_failure() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            debug_build_before_start: true,
            build_cmd: "cmake --build --preset Debug".into(),
            ..Default::default()
        });
        // No Agent: the build request fails before arming the debug chain.
        session.start_debug();
        assert!(!session.debug_after_build);
        assert_eq!(session.debug_state, "");
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "debug.start" && m["message"].as_str().unwrap().contains("Agent")),
            "{messages:?}"
        );

        // A failed/cancelled build clears the armed flag and explains why Debug did not start.
        let host = MockHost::install().with_capabilities(CAPS);
        session.debug_after_build = true;
        session.on_job_exit(&json!({"jobId": 5, "success": false, "cancelled": false, "code": 2}));
        assert!(!session.debug_after_build);
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "notice" && m["message"].as_str().unwrap().contains("Debug was not started")), "{messages:?}");
    }

    #[test]
    fn probe_rs_chip_auto_maps_from_jlink_device_through_target_profile() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            debug_backend: "probe-rs".into(),
            flash_backend: "probe-rs".into(),
            jlink_device: "HC32F460xE".into(),
            probe_rs_chip: "HC32F460xE".into(),
            flash_file: "build/Debug/app.elf".into(),
            ..Default::default()
        });
        session.devices = Some(json!({
            "targets": [
                {"name": "HC32F460JETA", "jlinkDevice": "HC32F460xE", "probeRsChip": "HC32F460JETA"},
                {"name": "HC32F460KETA", "jlinkDevice": "HC32F460xE", "probeRsChip": "HC32F460KETA"}
            ],
            "jlinkDefaults": {"HC32F460xE": "HC32F460KETA"}
        }));
        let config = session.config.clone().unwrap();
        assert_eq!(session.resolved_probe_rs_chip(&config), "HC32F460KETA");
        let params = session.native_flash_params(&config, "probe-rs", "build/Debug/app.elf").unwrap();
        assert_eq!(params["chip"], "HC32F460KETA");

        let mut fixed = config.clone();
        session.ensure_probe_rs_chip(&mut fixed);
        assert_eq!(fixed.probe_rs_chip, "HC32F460KETA");
        assert_eq!(session.config.as_ref().unwrap().probe_rs_chip, "HC32F460KETA");
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "notice" && m["message"].as_str().unwrap_or("").contains("HC32F460KETA")));
    }

    #[test]
    fn ambiguous_jlink_device_without_default_is_not_silently_guessed() {
        let mut session = session_with_config(ProjectConfig {
            debug_backend: "probe-rs".into(),
            jlink_device: "HC32F460xE".into(),
            probe_rs_chip: "HC32F460xE".into(),
            ..Default::default()
        });
        session.devices = Some(json!({
            "targets": [
                {"name": "HC32F460JETA", "jlinkDevice": "HC32F460xE", "probeRsChip": "HC32F460JETA"},
                {"name": "HC32F460KETA", "jlinkDevice": "HC32F460xE", "probeRsChip": "HC32F460KETA"}
            ]
        }));
        assert_eq!(session.probe_chip_for_jlink("HC32F460xE"), None);
        let config = session.config.clone().unwrap();
        assert_eq!(session.resolved_probe_rs_chip(&config), "HC32F460xE");
    }

    #[test]
    fn ambiguous_jlink_device_uses_pack_provided_default() {
        let session = session_with_config(ProjectConfig::default());
        let mut session = session;
        session.devices = Some(json!({
            "targets": [
                {"name": "HC32F460JETA", "jlinkDevice": "HC32F460xE", "probeRsChip": "HC32F460JETA"},
                {"name": "HC32F460KETA", "jlinkDevice": "HC32F460xE", "probeRsChip": "HC32F460KETA"}
            ],
            "jlinkDefaults": {"HC32F460xE": "HC32F460KETA"}
        }));
        assert_eq!(session.probe_chip_for_jlink("HC32F460xE").as_deref(), Some("HC32F460KETA"));
    }

    #[test]
    fn probe_rs_empty_chip_falls_back_to_jlink_device_mapping() {
        let session = session_with_config(ProjectConfig {
            debug_backend: "probe-rs".into(),
            jlink_device: "CIU32L051R8Tx".into(),
            probe_rs_chip: String::new(),
            ..Default::default()
        });
        let mut with_devices = session;
        with_devices.devices = Some(json!({
            "targets": [{
                "name": "CIU32L051R8Tx",
                "jlinkDevice": "CIU32L051R8Tx",
                "probeRsChip": "CIU32L051R8Tx"
            }]
        }));
        let config = with_devices.config.clone().unwrap();
        assert_eq!(with_devices.resolved_probe_rs_chip(&config), "CIU32L051R8Tx");
    }

    #[test]
    fn disabling_run_to_main_does_not_suppress_the_initial_stop() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            elf_file: "build/Debug/app.elf".into(),
            debug_run_to_main: false,
            ..Default::default()
        });
        session.start_debug_session();
        assert!(!session.debug_startup_stop);
        // A genuine attach stop must update the UI stop location.
        session.handle_agent_line(
            r#"{"jsonrpc":"2.0","method":"debug.stopped","params":{"reason":"stopped","func":"Reset_Handler","fullname":"startup.s","line":10}}"#,
        );
        assert_eq!(session.debug_state, "stopped");
        assert_eq!(session.debug_stop["func"], "Reset_Handler");
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "debugStopped"), "{messages:?}");
    }

    #[test]
    fn external_elf_pattern_fails_closed_for_debug_and_flash() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            elf_pattern: "../other/fixture.elf".into(),
            flash_backend: "probe-rs".into(),
            probe_rs_chip: "CHIP-X".into(),
            ..Default::default()
        });
        session.elf = Some(json!({"matches": []}));
        session.start_debug();
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| {
                m["type"] == "error"
                    && m["op"] == "debug.start"
                    && m["message"].as_str().unwrap_or("").contains("inside the project root")
            }),
            "{messages:?}"
        );
        let config = session.config.clone().unwrap();
        let error = session.flash_artifact(&config).unwrap_err();
        assert!(error.contains("inside the project root"), "{error}");
        assert!(session.debug_elf(&config).is_err());

        // A normal project-relative literal still resolves.
        let safe = session_with_config(ProjectConfig {
            elf_pattern: "build/Debug/app.elf".into(),
            ..Default::default()
        });
        assert_eq!(safe.debug_elf(safe.config.as_ref().unwrap()).unwrap(), "build/Debug/app.elf");

        // Explicit fields cannot bypass the containment check either.
        let explicit = session_with_config(ProjectConfig {
            elf_file: "../other/fixture.elf".into(),
            flash_file: "C:/outside/fixture.elf".into(),
            ..Default::default()
        });
        let config = explicit.config.as_ref().unwrap();
        assert!(explicit.debug_elf(config).unwrap_err().contains("inside the project root"));
        assert!(explicit.flash_artifact(config).unwrap_err().contains("inside the project root"));
    }

    #[test]
    fn debug_start_without_elf_reports_a_clear_error() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig {
            elf_pattern: "{build_dir}/*.elf".into(),
            jlink_device: "CHIP-X".into(),
            ..Default::default()
        });
        session.elf = Some(json!({"matches": []}));
        session.start_debug();
        let messages = view_messages(&host);
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "debug.start" && m["message"].as_str().unwrap().contains("ELF not found")),
            "{messages:?}"
        );
    }

    #[test]
    fn toolchain_detect_selects_riscv_gdb_when_arm_gdb_is_missing() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = session_with_config(ProjectConfig::default());
        session.apply_toolchain_hints(&json!({
            "gdb": {"available": false, "program": "arm-none-eabi-gdb", "error": "not found"},
            "riscvGdb": {"available": true, "program": "riscv-none-elf-gdb", "version": "gdb 14"}
        }));
        assert_eq!(session.config.as_ref().unwrap().gdb_path, "riscv-none-elf-gdb");
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "config" && m["config"]["gdb_path"] == "riscv-none-elf-gdb"), "{messages:?}");
        assert!(messages.iter().any(|m| m["type"] == "notice" && m["message"].as_str().unwrap_or("").contains("riscv-none-elf-gdb")), "{messages:?}");
    }

    #[test]
    fn toolchain_detect_keeps_explicit_or_arm_gdb_path() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut custom = session_with_config(ProjectConfig {
            gdb_path: "C:/Tools/my-riscv-gdb".into(),
            ..Default::default()
        });
        custom.apply_toolchain_hints(&json!({
            "gdb": {"available": false, "program": "arm-none-eabi-gdb"},
            "riscvGdb": {"available": true, "program": "riscv-none-elf-gdb"}
        }));
        assert_eq!(custom.config.as_ref().unwrap().gdb_path, "C:/Tools/my-riscv-gdb");
        assert!(view_messages(&host).iter().all(|m| m["type"] != "config"));

        let host = MockHost::install().with_capabilities(CAPS);
        let mut arm = session_with_config(ProjectConfig::default());
        arm.apply_toolchain_hints(&json!({
            "gdb": {"available": true, "program": "arm-none-eabi-gdb", "version": "gdb 14"},
            "riscvGdb": {"available": true, "program": "riscv-none-elf-gdb", "version": "gdb 14"}
        }));
        assert_eq!(arm.config.as_ref().unwrap().gdb_path, "arm-none-eabi-gdb");
        assert!(view_messages(&host).iter().all(|m| m["type"] != "config"));
    }

    #[test]
    fn toolchain_family_selects_matching_candidate_and_preserves_custom_gdb() {
        let host = MockHost::install().with_capabilities(CAPS);
        let result = json!({
            "toolchains": [
                {"family": "arm", "gcc": "C:/Arm/bin/arm-none-eabi-gcc.exe", "gdb": "C:/Arm/bin/arm-none-eabi-gdb.exe"},
                {"family": "riscv", "gcc": "C:/Rv/bin/riscv-none-elf-gcc.exe", "gdb": "C:/Rv/bin/riscv-none-elf-gdb.exe"}
            ],
            "gdb": {"available": true, "program": "arm-none-eabi-gdb"},
            "armGcc": {"available": true, "program": "arm-none-eabi-gcc"}
        });
        let mut session = session_with_config(ProjectConfig {
            toolchain_family: "riscv".into(),
            ..Default::default()
        });
        session.apply_toolchain_hints(&result);
        {
            let config = session.config.as_ref().unwrap();
            assert_eq!(config.toolchain_gcc, "C:/Rv/bin/riscv-none-elf-gcc.exe");
            assert_eq!(config.gdb_path, "C:/Rv/bin/riscv-none-elf-gdb.exe");
        }
        assert!(view_messages(&host).iter().any(|m| m["type"] == "config" && m["config"]["toolchain_gcc"] == "C:/Rv/bin/riscv-none-elf-gcc.exe"));

        // Switching family replaces previously auto-filled paths.
        session.config.as_mut().unwrap().toolchain_family = "arm".into();
        session.apply_toolchain_hints(&result);
        {
            let config = session.config.as_ref().unwrap();
            assert_eq!(config.toolchain_gcc, "C:/Arm/bin/arm-none-eabi-gcc.exe");
            assert_eq!(config.gdb_path, "C:/Arm/bin/arm-none-eabi-gdb.exe");
        }

        // An explicit custom GDB path is preserved while GCC follows family.
        session.config.as_mut().unwrap().gdb_path = "C:/MyTools/custom-gdb.exe".into();
        session.config.as_mut().unwrap().toolchain_family = "riscv".into();
        session.apply_toolchain_hints(&result);
        {
            let config = session.config.as_ref().unwrap();
            assert_eq!(config.gdb_path, "C:/MyTools/custom-gdb.exe");
            assert_eq!(config.toolchain_gcc, "C:/Rv/bin/riscv-none-elf-gcc.exe");
        }
    }

    #[test]
    fn toolchain_family_arm_with_multiple_installs_honors_chosen_gcc() {
        let host = MockHost::install().with_capabilities(CAPS);
        let result = json!({
            "toolchains": [
                {"family": "arm", "gcc": "C:/Arm1/bin/arm-none-eabi-gcc.exe", "gdb": "C:/Arm1/bin/arm-none-eabi-gdb.exe"},
                {"family": "arm", "gcc": "D:/Arm2/bin/arm-none-eabi-gcc.exe", "gdb": "D:/Arm2/bin/arm-none-eabi-gdb.exe"}
            ]
        });
        let mut session = session_with_config(ProjectConfig {
            toolchain_family: "arm".into(),
            toolchain_gcc: "D:/Arm2/bin/arm-none-eabi-gcc.exe".into(),
            ..Default::default()
        });
        session.apply_toolchain_hints(&result);
        let config = session.config.as_ref().unwrap();
        assert_eq!(config.toolchain_gcc, "D:/Arm2/bin/arm-none-eabi-gcc.exe");
        assert_eq!(config.gdb_path, "D:/Arm2/bin/arm-none-eabi-gdb.exe");

        // Selecting by bare filename resolves to the detected full path.
        let mut by_name = session_with_config(ProjectConfig {
            toolchain_family: "arm".into(),
            toolchain_gcc: "arm-none-eabi-gcc.exe".into(),
            ..Default::default()
        });
        by_name.apply_toolchain_hints(&result);
        assert_eq!(by_name.config.as_ref().unwrap().toolchain_gcc, "C:/Arm1/bin/arm-none-eabi-gcc.exe");
        assert_eq!(by_name.config.as_ref().unwrap().gdb_path, "C:/Arm1/bin/arm-none-eabi-gdb.exe");
        assert!(view_messages(&host).iter().any(|m| m["type"] == "config"));
    }

    #[test]
    fn toolchain_custom_family_preserves_fields_and_typed_gcc_derives_sibling_gdb() {
        let host = MockHost::install().with_capabilities(CAPS);
        let result = json!({
            "toolchains": [
                {"family": "riscv", "gcc": "C:/Rv/bin/riscv-none-elf-gcc.exe", "gdb": "C:/Rv/bin/riscv-none-elf-gdb.exe"}
            ]
        });
        let mut custom = session_with_config(ProjectConfig {
            toolchain_family: "custom".into(),
            gdb_path: "C:/custom/gdb".into(),
            toolchain_gcc: "C:/custom/gcc".into(),
            ..Default::default()
        });
        custom.apply_toolchain_hints(&result);
        let config = custom.config.as_ref().unwrap();
        assert_eq!(config.gdb_path, "C:/custom/gdb");
        assert_eq!(config.toolchain_gcc, "C:/custom/gcc");
        assert!(view_messages(&host).iter().all(|m| m["type"] != "config"));

        let host = MockHost::install().with_capabilities(CAPS);
        let mut typed = session_with_config(ProjectConfig {
            toolchain_family: "riscv".into(),
            toolchain_gcc: "C:/MyRv/bin/my-riscv-gcc.exe".into(),
            ..Default::default()
        });
        typed.apply_toolchain_hints(&result);
        let config = typed.config.as_ref().unwrap();
        assert_eq!(config.toolchain_gcc, "C:/MyRv/bin/my-riscv-gcc.exe");
        assert_eq!(config.gdb_path, "C:/MyRv/bin/my-riscv-gdb.exe");
        assert!(view_messages(&host).iter().any(|m| m["type"] == "config"));

        assert_eq!(sibling_gdb_from_gcc("C:/Tools/riscv-none-elf-gcc.exe").as_deref(), Some("C:/Tools/riscv-none-elf-gdb.exe"));
        assert_eq!(sibling_gdb_from_gcc("riscv-none-elf-gcc").as_deref(), Some("riscv-none-elf-gdb"));
        assert_eq!(sibling_tool_from_gcc("C:/Tools/arm-none-eabi-gcc.exe", "-g++").as_deref(), Some("C:/Tools/arm-none-eabi-g++.exe"));
        assert_eq!(sibling_gdb_from_gcc("not-a-compiler"), None);
        assert!(gcc_matches("C:/Tools/arm-none-eabi-gcc.exe", "arm-none-eabi-gcc"));
        assert!(!gcc_matches("C:/Tools/arm-none-eabi-gcc.exe", "riscv-none-elf-gcc"));
    }
}
