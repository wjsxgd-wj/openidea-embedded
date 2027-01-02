mod agent;
mod config;
mod debug_ops;
mod job_ops;
mod scaffold;
mod serial;
mod workbench_ops;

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
use agent::*;
use serial::*;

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
    #[test]
    fn probe_detection_follows_selected_backend_instead_of_always_probe_rs() {
        let jlink = ProjectConfig {
            debug_backend: "jlink".into(),
            flash_backend: "jlink".into(),
            probe_rs_program: "custom-probe-rs".into(),
            jlink_gdbserver: "C:/SEGGER/JLinkGDBServerCL.exe".into(),
            ..Default::default()
        };
        let params = probe_request_params(Some(&jlink));
        assert_eq!(params["backend"], "jlink");
        assert!(params.get("program").is_none(), "J-Link detection must not invoke probe-rs: {params}");
        assert_eq!(params["jlink_gdbserver"], "C:/SEGGER/JLinkGDBServerCL.exe");
        let devices = device_list_params(Some(&jlink));
        assert_eq!(devices["include_probe_rs_chips"], false);
        assert!(devices.get("probe_rs").is_none(), "J-Link listing must skip probe-rs chip list: {devices}");

        let probe = ProjectConfig {
            debug_backend: "probe-rs".into(),
            probe_rs_program: "my-probe-rs".into(),
            ..Default::default()
        };
        let params = probe_request_params(Some(&probe));
        assert_eq!(params["backend"], "probe-rs");
        assert_eq!(params["program"], "my-probe-rs");
        let devices = device_list_params(Some(&probe));
        assert_eq!(devices["probe_rs"], "my-probe-rs");
        assert!(devices.get("include_probe_rs_chips").is_none());

        let probe_flash = ProjectConfig {
            debug_backend: "jlink".into(),
            flash_backend: "probe-rs".into(),
            ..Default::default()
        };
        assert_eq!(probe_request_params(Some(&probe_flash))["backend"], "probe-rs");
        let jlink_default = probe_request_params(None);
        assert_eq!(jlink_default["backend"], "jlink");
    }

    #[test]
    fn queued_actions_replay_template_refresh_after_config_loads() {
        let host = MockHost::install().with_capabilities(CAPS);
        let mut session = SessionState {
            project_root: "/project".into(),
            config_loaded: true,
            ..Default::default()
        };
        session.resume_queued_message(&json!({ "op": "template.refresh" }));
        let messages = view_messages(&host);
        assert!(messages.iter().any(|m| m["type"] == "templates"), "{messages:?}");
    }

}
