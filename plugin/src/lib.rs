mod config;

use config::{apply_detected, build_command, elf_pattern_of, sanitize, ProjectConfig};
use openidea_plugin::{
    host::{self, Child, Command},
    register_plugin, Error, Event, Invocation, LogLevel, Plugin,
    views::{Body, View, ViewEvent, Viewport, Views},
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

/// Must match the `process:<program>` capability in plugin.toml. The user pins
/// the real executable (openidea-embedded-agent.exe) in Settings -> Plugins.
const AGENT_PROGRAM: &str = "openidea-embedded-agent";
/// Main tool window: preset/actions toolbar, status strip and the build/flash log.
const WORKBENCH_VIEW: &str = "embedded.workbench";
/// Independent tool window for the serial terminal, so it can be docked and
/// resized on its own while debugging.
const SERIAL_VIEW: &str = "embedded.serial";
/// `host::schedule` rejects delays below 250 ms, so the Agent poll timer uses
/// exactly that; an invalid delay would silently leave us without timers.
const POLL_MS: u32 = 250;
const POLL_TIMER_PREFIX: &str = "embedded.poll.";
const OUTPUT_CHANNEL: &str = "embedded-serial";
const SERIAL_LOG_CAP: usize = 2 * 1024 * 1024;
const SNAPSHOT_LOG_CAP: usize = 128 * 1024;

// ---------------------------------------------------------------------------
// Posting to the web views
// ---------------------------------------------------------------------------

fn post_to(view: &str, value: &Value) {
    if let Err(error) = host::post_view_message(view, &value.to_string()) {
        host::log(
            LogLevel::Warn,
            &format!("openidea-embedded: post to {view} failed: {error} (type={})", value["type"]),
        );
    }
}

fn post_wb(value: &Value) {
    post_to(WORKBENCH_VIEW, value);
}

fn post_serial(value: &Value) {
    post_to(SERIAL_VIEW, value);
}

fn post_both(value: &Value) {
    post_wb(value);
    post_serial(value);
}

fn post_error(view: &str, op: &str, message: &str) {
    post_to(view, &json!({ "type": "error", "op": op, "message": message }));
}

fn post_error_both(op: &str, message: &str) {
    post_error(WORKBENCH_VIEW, op, message);
    post_error(SERIAL_VIEW, op, message);
}

// ---------------------------------------------------------------------------
// One-shot Agent calls (ping / toolchain detection)
// ---------------------------------------------------------------------------

/// Extracts the JSON-RPC `result` from the Agent's stdout (one response per line).
fn parse_agent_stdout(stdout: &str) -> Result<Value, String> {
    let line = stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .ok_or_else(|| "Agent produced no output".to_string())?;
    let response: Value =
        serde_json::from_str(line).map_err(|error| format!("Agent returned invalid JSON: {error}"))?;
    if let Some(error) = response.get("error") {
        let message = error.get("message").and_then(Value::as_str).unwrap_or("unknown error");
        return Err(format!("Agent error: {message}"));
    }
    Ok(response.get("result").cloned().unwrap_or(Value::Null))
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
        .map_err(|error| format!("Cannot run {AGENT_PROGRAM}: {error}"))?;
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
// Per-project session state (persistent Agent child, jobs, serial, config)
// ---------------------------------------------------------------------------

/// What a pending JSON-RPC response from the persistent Agent is for.
enum Pending {
    Inspect,
    ProbeList,
    GlobElf,
    SerialList,
    SerialOpen { port: String, baud: u32 },
    SerialClose,
    SerialWrite,
    StartJob { kind: String, label: String, chain_flash: bool },
    CancelJob,
}

struct AgentSession {
    child: Child,
    buf: String,
    next_id: u64,
    pending: HashMap<u64, Pending>,
}

struct JobState {
    kind: String,
    label: String,
    running: bool,
}

/// Tool windows get their own Agent session so that each one is polled in the
/// window context that last used it (a floating Serial window must keep
/// receiving serial data even while the workbench window runs a build).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Channel {
    #[default]
    Workbench,
    Serial,
}

fn session_key(root: &str, channel: Channel) -> String {
    format!("{root}|{}", match channel {
        Channel::Workbench => "wb",
        Channel::Serial => "serial",
    })
}

#[derive(Default)]
struct SessionState {
    project_root: String,
    channel: Channel,
    has_kconfig: bool,
    agent: Option<AgentSession>,
    config: Option<ProjectConfig>,
    config_loaded: bool,
    detected: Option<Value>,
    probe: Option<Value>,
    ports: Value,
    ports_error: Option<String>,
    elf: Option<Value>,
    jobs: BTreeMap<u64, JobState>,
    active_job: Option<u64>,
    chain_flash_after_build: bool,
    serial_session: Option<u64>,
    serial_port: Option<(String, u32)>,
    /// Raw serial text as received (keeps ANSI colours for the serial terminal).
    serial_log: String,
    /// Tail of a possibly incomplete ANSI sequence for the plain-text Output tab.
    output_pending: String,
    /// A build/flash command clicked before the configuration finished loading.
    queued_job: Option<String>,
}

#[derive(Default)]
struct EmbeddedPlugin {
    /// One session per open project root: the same plugin instance serves every
    /// window, and two windows may have different projects open.
    sessions: HashMap<String, SessionState>,
    /// Project root most recently served; floating tool windows have no project
    /// of their own and fall back to it.
    last_root: Option<String>,
    toolchain: Option<Value>,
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

/// Poll timer id for a project root (host ids are 1-128 bytes; hash the path).
fn poll_timer_id(root: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in root.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{POLL_TIMER_PREFIX}{hash:016x}")
}

impl SessionState {
    fn needs_poll(&self) -> bool {
        match &self.agent {
            None => false,
            Some(agent) => {
                !agent.pending.is_empty() || self.active_job.is_some() || self.serial_session.is_some()
            }
        }
    }

    fn timer_id(&self) -> String {
        poll_timer_id(&session_key(&self.project_root, self.channel))
    }

    fn arm_poll(&self) {
        if self.needs_poll() {
            let _ = host::schedule(&self.timer_id(), POLL_MS);
        }
    }

    fn agent_request(&mut self, method: &str, params: Value, pending: Pending) -> Result<(), String> {
        let Some(agent) = self.agent.as_mut() else {
            return Err("Agent is not running".to_string());
        };
        agent.next_id += 1;
        let id = agent.next_id;
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
        agent
            .child
            .write(&format!("{line}\n"))
            .map_err(|error| format!("Cannot write to Agent: {error}"))?;
        agent.pending.insert(id, pending);
        self.arm_poll();
        Ok(())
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
            post_error_both(
                "config.save",
                &format!("Cannot save the configuration ({error}). Grant 'storage' to OpenIDEA Embedded in Settings > Plugins."),
            );
        }
    }

    // ----- requests to the Agent ---------------------------------------------

    fn request_inspect(&mut self) -> Result<(), String> {
        self.agent_request("project.inspect", json!({}), Pending::Inspect)
    }

    fn request_elf(&mut self) -> Result<(), String> {
        let Some(config) = self.config.clone() else { return Ok(()) };
        let pattern = elf_pattern_of(&config);
        self.agent_request("file.glob", json!({ "pattern": pattern }), Pending::GlobElf)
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

    // ----- polling the Agent child --------------------------------------------

    fn poll_agent(&mut self) {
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
            self.agent = None;
            self.active_job = None;
            self.serial_session = None;
            self.chain_flash_after_build = false;
            for job in self.jobs.values_mut() {
                job.running = false;
            }
            post_both(&json!({ "type": "agent", "running": false, "message": reason }));
        }
        self.arm_poll();
    }

    fn handle_agent_line(&mut self, line: &str) {
        let Ok(value) = serde_json::from_str::<Value>(line) else { return };

        // Notifications carry no id.
        if let Some(method) = value.get("method").and_then(Value::as_str) {
            let params = &value["params"];
            match method {
                "job.output" => post_wb(&json!({
                    "type": "log",
                    "jobId": params["jobId"],
                    "stream": params["stream"],
                    "text": params["text"],
                })),
                "job.exit" => self.on_job_exit(params),
                "serial.data" => {
                    let text = params["text"].as_str().unwrap_or("");
                    push_capped(&mut self.serial_log, text, SERIAL_LOG_CAP);
                    // The native Output tab is plain text: strip colour codes, keeping
                    // a split escape sequence for the next chunk.
                    self.output_pending.push_str(text);
                    let clean = strip_ansi_stream(&mut self.output_pending);
                    if !clean.is_empty() {
                        let _ = host::output_append(OUTPUT_CHANNEL, &clean);
                    }
                    // The serial window receives the raw text so it can colour it.
                    post_serial(&json!({ "type": "serial", "text": text }));
                }
                "serial.closed" => {
                    self.serial_session = None;
                    post_serial(&json!({
                        "type": "serialStatus",
                        "connected": false,
                        "error": params["reason"].as_str().unwrap_or("serial port closed"),
                    }));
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
            Pending::Inspect => self.on_inspect(result),
            Pending::ProbeList => {
                self.probe = Some(result.clone());
                post_wb(&json!({ "type": "probe", "probe": result }));
            }
            Pending::GlobElf => {
                self.elf = Some(result.clone());
                post_wb(&json!({ "type": "elf", "elf": result }));
            }
            Pending::SerialList => {
                let ports = result["ports"].clone();
                self.ports = ports.clone();
                self.ports_error = None;
                post_serial(&json!({ "type": "ports", "ports": ports, "error": Value::Null }));
            }
            Pending::SerialOpen { port, baud } => {
                self.serial_session = result["sessionId"].as_u64();
                self.serial_port = Some((port.clone(), baud));
                post_serial(&json!({ "type": "serialStatus", "connected": true, "port": port, "baud": baud }));
            }
            Pending::SerialClose => {
                self.serial_session = None;
                post_serial(&json!({ "type": "serialStatus", "connected": false }));
            }
            Pending::SerialWrite => {}
            Pending::StartJob { kind, label, chain_flash } => {
                if let Some(job_id) = result["jobId"].as_u64() {
                    self.jobs.insert(job_id, JobState { kind: kind.clone(), label: label.clone(), running: true });
                    self.active_job = Some(job_id);
                    self.chain_flash_after_build = chain_flash;
                    post_wb(&json!({
                        "type": "job",
                        "status": "running",
                        "jobId": job_id,
                        "kind": kind,
                        "label": label,
                    }));
                }
            }
            Pending::CancelJob => {}
        }
    }

    fn on_agent_failure(&mut self, pending: Pending, message: &str) {
        match pending {
            Pending::Inspect => post_error(WORKBENCH_VIEW, "project.inspect", message),
            Pending::ProbeList => post_wb(&json!({
                "type": "probe",
                "probe": { "available": false, "raw": "", "error": message },
            })),
            Pending::GlobElf => post_wb(&json!({ "type": "elf", "elf": { "matches": [], "error": message } })),
            Pending::SerialList => post_serial(&json!({ "type": "ports", "ports": [], "error": message })),
            Pending::SerialOpen { .. } => post_serial(&json!({
                "type": "serialStatus", "connected": false, "error": message,
            })),
            Pending::SerialClose | Pending::SerialWrite => post_error(SERIAL_VIEW, "serial", message),
            Pending::StartJob { .. } => post_error(WORKBENCH_VIEW, "job.start", message),
            Pending::CancelJob => post_error(WORKBENCH_VIEW, "job.cancel", message),
        }
    }

    fn on_inspect(&mut self, result: Value) {
        self.detected = Some(result.clone());
        let first_load = !self.config_loaded;
        if first_load {
            let stored_raw = host::storage::get(&config_key(&self.project_root)).ok().flatten();
            let raw_has_menuconfig = stored_raw
                .as_deref()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .map(|value| value.get("menuconfig_cmd").is_some())
                .unwrap_or(false);
            let stored = self.load_stored_config();
            let fresh = stored.is_none();
            let mut config = match stored {
                Some(config) => sanitize(config),
                None => sanitize(apply_detected(ProjectConfig::default(), &result, self.has_kconfig)),
            };
            // Configurations saved before `menuconfig_cmd` existed get the detected
            // default once, without touching anything else the user edited.
            let migrated = !fresh && !raw_has_menuconfig && config.menuconfig_cmd.is_empty() && self.has_kconfig;
            if migrated {
                config = sanitize(apply_detected(config, &result, true));
            }
            self.config = Some(config.clone());
            self.config_loaded = true;
            if fresh || migrated {
                self.save_config();
            }
            post_both(&json!({ "type": "config", "config": config }));
            post_wb(&json!({ "type": "detected", "detected": result }));
            if let Err(error) = self.request_elf() {
                post_error(WORKBENCH_VIEW, "file.glob", &error);
            }
            if let Err(error) = self.request_serial_list() {
                post_error(SERIAL_VIEW, "serial.refresh", &error);
            }
            if let Some(kind) = self.queued_job.take() {
                self.start_job(&kind);
            }
            return;
        }

        // A refresh: detected data changes, user edits in the config stay.
        let mut changed = false;
        if let Some(config) = self.config.clone()
            && (config.preset.is_empty() || config.default_preset.is_empty())
        {
            let filled = sanitize(apply_detected(config, &result, self.has_kconfig));
            self.config = Some(filled.clone());
            changed = true;
            post_both(&json!({ "type": "config", "config": filled }));
        }
        if changed {
            self.save_config();
        }
        post_wb(&json!({ "type": "detected", "detected": result }));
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
        if self.active_job == job_id {
            self.active_job = None;
        }
        post_wb(&json!({
            "type": "job",
            "status": "exit",
            "jobId": job_id,
            "code": params["code"],
            "success": success,
            "cancelled": cancelled,
            "error": params.get("error").cloned().unwrap_or(Value::Null),
        }));
        if success {
            if let Err(error) = self.request_elf() {
                post_error(WORKBENCH_VIEW, "file.glob", &error);
            }
            if chain {
                self.start_job("flash");
            }
        }
    }

    // ----- workbench view ------------------------------------------------------

    fn handle_workbench(&mut self, text: &str, ctx: &Invocation) {
        let message: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(error) => {
                post_error(WORKBENCH_VIEW, "parse", &format!("Malformed message: {error}"));
                return;
            }
        };
        let op = message.get("op").and_then(Value::as_str).unwrap_or("").to_owned();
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
        );
        if !self.config_loaded && op != "init" {
            if let Err(error) = self.request_inspect() {
                post_error(WORKBENCH_VIEW, "project.inspect", &error);
                return;
            }
            if needs_config {
                if let Some(kind) = op.strip_prefix("build.") {
                    self.queued_job = Some(kind.to_owned());
                    post_wb(&json!({ "type": "notice", "message": "正在加载工程配置，稍后自动开始…" }));
                }
                return;
            }
        }
        match op.as_str() {
            "init" => self.wb_init(),
            "project.redetect" => {
                if let Err(error) = self.request_inspect() {
                    post_error(WORKBENCH_VIEW, "project.redetect", &error);
                }
            }
            "toolchain.detect" => match call_agent("toolchain.detect", ctx) {
                Ok(result) => {
                    post_wb(&json!({ "type": "toolchain", "ok": true, "result": result }));
                }
                Err(error) => post_wb(&json!({ "type": "toolchain", "ok": false, "error": error })),
            },
            "config.save" => self.op_config_save(&message),
            "config.setDefault" => self.op_set_default(&message),
            "build.configure" => self.start_job("configure"),
            "build.menuconfig" => self.start_job("menuconfig"),
            "build.build" => self.start_job("build"),
            "build.rebuild" => self.start_job("rebuild"),
            "build.clean" => self.start_job("clean"),
            "build.flash" => self.start_job("flash"),
            "build.buildFlash" => self.start_job("build_flash"),
            "job.cancel" => self.op_cancel_job(),
            "open.serial" => {
                if let Err(error) = host::reveal_view(SERIAL_VIEW) {
                    post_error(WORKBENCH_VIEW, "open.serial", &error.to_string());
                }
            }
            "probe.refresh" => {
                if let Err(error) = self.request_probe() {
                    post_error(WORKBENCH_VIEW, "probe.refresh", &error);
                }
            }
            other => post_error(WORKBENCH_VIEW, other, &format!("Unsupported operation: {other}")),
        }
    }

    fn wb_init(&mut self) {
        if self.config_loaded {
            self.send_wb_snapshot();
        }
        if let Err(error) = self.request_inspect() {
            post_error(WORKBENCH_VIEW, "project.inspect", &error);
        }
    }

    fn send_wb_snapshot(&self) {
        if let Some(config) = &self.config {
            post_wb(&json!({ "type": "config", "config": config }));
        }
        if let Some(detected) = &self.detected {
            post_wb(&json!({ "type": "detected", "detected": detected }));
        }
        if let Some(probe) = &self.probe {
            post_wb(&json!({ "type": "probe", "probe": probe }));
        }
        if let Some(elf) = &self.elf {
            post_wb(&json!({ "type": "elf", "elf": elf }));
        }
        let jobs: Vec<Value> = self
            .jobs
            .iter()
            .map(|(id, job)| json!({ "jobId": id, "kind": job.kind, "label": job.label, "running": job.running }))
            .collect();
        post_wb(&json!({ "type": "jobs", "jobs": jobs, "active": self.active_job }));
    }

    // ----- serial view -----------------------------------------------------------

    fn handle_serial(&mut self, text: &str, ctx: &Invocation) {
        let message: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(error) => {
                post_error(SERIAL_VIEW, "parse", &format!("Malformed message: {error}"));
                return;
            }
        };
        let op = message.get("op").and_then(Value::as_str).unwrap_or("").to_owned();
        // Same lazy loading as the workbench: do not depend on a fresh `init`.
        if !self.config_loaded && op != "init" {
            if let Err(error) = self.request_inspect() {
                post_error(SERIAL_VIEW, "project.inspect", &error);
                return;
            }
        }
        match op.as_str() {
            "init" => self.serial_init(),
            "config.save" => self.op_config_save(&message),
            "serial.refresh" => {
                if let Err(error) = self.request_serial_list() {
                    post_error(SERIAL_VIEW, "serial.refresh", &error);
                }
            }
            "serial.connect" => self.op_serial_connect(&message),
            "serial.disconnect" => self.op_serial_disconnect(),
            "serial.send" => self.op_serial_send(&message),
            "serial.clearLog" => self.serial_log.clear(),
            "serial.saveLog" => self.op_save_log(),
            "serial.revealOutput" => {
                if let Err(error) = host::output_reveal(OUTPUT_CHANNEL) {
                    post_error(SERIAL_VIEW, "serial.revealOutput", &error.to_string());
                }
            }
            "serial.clearOutput" => {
                let _ = host::output_clear(OUTPUT_CHANNEL);
            }
            other => post_error(SERIAL_VIEW, other, &format!("Unsupported operation: {other}")),
        }
    }

    fn serial_init(&mut self) {
        if self.config_loaded {
            self.send_serial_snapshot();
            if let Err(error) = self.request_serial_list() {
                post_error(SERIAL_VIEW, "serial.refresh", &error);
            }
        } else if let Err(error) = self.request_inspect() {
            post_error(SERIAL_VIEW, "project.inspect", &error);
        }
    }

    fn send_serial_snapshot(&self) {
        if let Some(config) = &self.config {
            post_serial(&json!({ "type": "config", "config": config }));
        }
        post_serial(&json!({ "type": "ports", "ports": &self.ports, "error": &self.ports_error }));
        post_serial(&json!({ "type": "serialLog", "text": tail_chars(&self.serial_log, SNAPSHOT_LOG_CAP) }));
        let (port, baud) = match &self.serial_port {
            Some((port, baud)) => (Some(port.clone()), Some(*baud)),
            None => (None, None),
        };
        post_serial(&json!({
            "type": "serialStatus",
            "connected": self.serial_session.is_some(),
            "port": port,
            "baud": baud,
        }));
    }

    // ----- shared config operations -----------------------------------------------

    fn op_config_save(&mut self, message: &Value) {
        let Some(payload) = message.get("config") else {
            post_error_both("config.save", "Missing configuration payload");
            return;
        };
        let Ok(parsed) = serde_json::from_value::<ProjectConfig>(payload.clone()) else {
            post_error_both("config.save", "Invalid configuration");
            return;
        };
        let config = sanitize(parsed);
        let preset_changed = self.config.as_ref().map(|c| c.preset != config.preset).unwrap_or(true);
        let pattern_changed = self
            .config
            .as_ref()
            .map(|c| elf_pattern_of(c) != elf_pattern_of(&config))
            .unwrap_or(true);
        self.config = Some(config.clone());
        self.save_config();
        post_both(&json!({ "type": "config", "config": config }));
        if (preset_changed || pattern_changed)
            && let Err(error) = self.request_elf()
        {
            post_error(WORKBENCH_VIEW, "file.glob", &error);
        }
    }

    fn op_set_default(&mut self, message: &Value) {
        let preset = message.get("preset").and_then(Value::as_str).unwrap_or("").trim().to_owned();
        if preset.is_empty() {
            post_error(WORKBENCH_VIEW, "config.setDefault", "No preset selected");
            return;
        }
        let Some(mut config) = self.config.clone() else {
            post_error(WORKBENCH_VIEW, "config.setDefault", "Configuration is not loaded yet");
            return;
        };
        config.default_preset = preset;
        self.config = Some(config.clone());
        self.save_config();
        post_both(&json!({ "type": "config", "config": config }));
    }

    // ----- build / flash jobs --------------------------------------------------------

    fn start_job(&mut self, kind: &str) {
        if self.active_job.is_some() {
            post_error(WORKBENCH_VIEW, kind, "A task is already running. Wait for it to finish or cancel it.");
            return;
        }
        let Some(config) = self.config.clone() else {
            post_error(WORKBENCH_VIEW, kind, "Configuration is not loaded yet");
            return;
        };
        let (template, label, chain_flash, job_kind) = match kind {
            "configure" => (&config.configure_cmd, "Configure", false, "configure"),
            "menuconfig" => (&config.menuconfig_cmd, "menuconfig", false, "menuconfig"),
            "build" => (&config.build_cmd, "Build", false, "build"),
            "rebuild" => (&config.rebuild_cmd, "Rebuild", false, "rebuild"),
            "clean" => (&config.clean_cmd, "Clean", false, "clean"),
            "flash" => (&config.flash_cmd, "Flash", false, "flash"),
            "build_flash" => (&config.build_cmd, "Build", true, "build"),
            _ => {
                post_error(WORKBENCH_VIEW, kind, "Unknown task");
                return;
            }
        };
        let elf = elf_pattern_of(&config);
        let vars = [("preset", config.preset.as_str()), ("build_dir", config.build_dir.as_str()), ("elf", elf.as_str())];
        let (program, args) = match build_command(template, &vars) {
            Ok(command) => command,
            Err(error) => {
                post_error(WORKBENCH_VIEW, kind, &error);
                return;
            }
        };
        let pending = Pending::StartJob { kind: job_kind.to_owned(), label: label.to_owned(), chain_flash };
        let params = json!({ "kind": job_kind, "label": label, "program": program, "args": args });
        match self.agent_request("job.start", params, pending) {
            Ok(()) => post_wb(&json!({ "type": "starting", "kind": job_kind, "label": label })),
            Err(error) => post_error(WORKBENCH_VIEW, kind, &error),
        }
    }

    fn op_cancel_job(&mut self) {
        let Some(job_id) = self.active_job else {
            post_wb(&json!({ "type": "notice", "message": "No task is running." }));
            return;
        };
        if let Err(error) = self.agent_request("job.cancel", json!({ "jobId": job_id }), Pending::CancelJob) {
            post_error(WORKBENCH_VIEW, "job.cancel", &error);
        }
    }

    // ----- serial operations -----------------------------------------------------------

    fn op_serial_connect(&mut self, message: &Value) {
        if self.serial_session.is_some() {
            post_serial(&json!({
                "type": "serialStatus", "connected": true, "error": "Already connected; disconnect first.",
            }));
            return;
        }
        let Some(mut config) = self.config.clone() else {
            post_error(SERIAL_VIEW, "serial.connect", "Configuration is not loaded yet");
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
            post_serial(&json!({
                "type": "serialStatus", "connected": false, "error": "Select a serial port first.",
            }));
            return;
        }
        config.serial_port = port.clone();
        config.serial_baud = baud;
        let config = sanitize(config);
        self.config = Some(config.clone());
        self.save_config();
        post_both(&json!({ "type": "config", "config": config }));
        let pending = Pending::SerialOpen { port: port.clone(), baud: config.serial_baud };
        if let Err(error) =
            self.agent_request("serial.open", json!({ "port": port, "baud": config.serial_baud }), pending)
        {
            post_error(SERIAL_VIEW, "serial.connect", &error);
        }
    }

    fn op_serial_disconnect(&mut self) {
        let Some(session_id) = self.serial_session else {
            post_serial(&json!({ "type": "serialStatus", "connected": false }));
            return;
        };
        if let Err(error) =
            self.agent_request("serial.close", json!({ "sessionId": session_id }), Pending::SerialClose)
        {
            post_error(SERIAL_VIEW, "serial.disconnect", &error);
        }
    }

    fn op_serial_send(&mut self, message: &Value) {
        let Some(session_id) = self.serial_session else {
            post_serial(&json!({
                "type": "serialStatus", "connected": false, "error": "Not connected to a serial port.",
            }));
            return;
        };
        let text = message.get("text").and_then(Value::as_str).unwrap_or("");
        let ending = self.config.as_ref().map(|c| c.serial_line_ending.as_str()).unwrap_or("\r\n");
        let payload = format!("{text}{ending}");
        if let Err(error) = self.agent_request(
            "serial.write",
            json!({ "sessionId": session_id, "text": payload }),
            Pending::SerialWrite,
        ) {
            post_error(SERIAL_VIEW, "serial.send", &error);
        }
    }

    fn op_save_log(&mut self) {
        let Ok(dir) = host::fs::plugin_dir() else {
            post_error(SERIAL_VIEW, "serial.saveLog", "The plugin data directory is unavailable");
            return;
        };
        let path = format!("{}/embedded-serial.log", dir.trim_end_matches(['/', '\\']));
        match host::fs::write_file(&path, &strip_ansi(&self.serial_log)) {
            Ok(()) => {
                let _ = host::open_editor(&path, None);
                post_serial(&json!({ "type": "notice", "message": format!("Serial log saved: {path}") }));
            }
            Err(error) => post_error(SERIAL_VIEW, "serial.saveLog", &format!("Cannot save serial log: {error}")),
        }
    }
}

impl EmbeddedPlugin {
    /// Resolves the invoking window's project and makes sure its session (and
    /// persistent Agent child, running in that project root) exists.
    fn ensure_session(&mut self, ctx: &Invocation, channel: Channel) -> Result<String, String> {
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
        let key = session_key(&root, channel);
        if !self.sessions.contains_key(&key) {
            // A Kconfig file at the project root suggests a menuconfig target.
            let has_kconfig = project.read_file("Kconfig").is_ok();
            self.sessions.insert(
                key.clone(),
                SessionState { project_root: root.clone(), channel, has_kconfig, ..Default::default() },
            );
        }
        let needs_agent = self.sessions.get(&key).map(|s| s.agent.is_none()).unwrap_or(true);
        if needs_agent {
            let command = Command::new(AGENT_PROGRAM);
            let child = host::start(&command, Some(&project)).map_err(|error| {
                format!(
                    "Cannot start {AGENT_PROGRAM}: {error}. Grant process:openidea-embedded-agent and pin the executable in Settings > Plugins."
                )
            })?;
            if let Some(session) = self.sessions.get_mut(&key) {
                session.agent =
                    Some(AgentSession { child, buf: String::new(), next_id: 0, pending: HashMap::new() });
            }
            if channel == Channel::Workbench {
                post_wb(&json!({ "type": "agent", "running": true }));
            }
        }
        Ok(key)
    }

    /// Copies a configuration saved by one tool window to the sibling session of
    /// the same project, so the two never overwrite each other's settings.
    fn sync_sibling_config(&mut self, key: &str) {
        let Some(source) = self.sessions.get(key) else { return };
        let Some(config) = source.config.clone() else { return };
        let other_key = match source.channel {
            Channel::Workbench => session_key(&source.project_root, Channel::Serial),
            Channel::Serial => session_key(&source.project_root, Channel::Workbench),
        };
        if let Some(other) = self.sessions.get_mut(&other_key) {
            other.config = Some(config);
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
                    let message = format!("Agent OK: {agent} (protocol {protocol})");
                    self.last_action = message.clone();
                    Ok(Some(message))
                }
                Err(error) => {
                    self.last_action = error.clone();
                    Err(Error::Failed(error))
                }
            },
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        let mut keys: Vec<String> = Vec::new();
        for event in events {
            if let Event::Timer(id) = event {
                let matching = self
                    .sessions
                    .iter()
                    .find(|(_, session)| session.timer_id() == *id)
                    .map(|(key, _)| key.clone());
                if let Some(key) = matching
                    && !keys.contains(&key)
                {
                    keys.push(key);
                }
            }
        }
        for key in keys {
            if let Some(session) = self.sessions.get_mut(&key) {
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
        // Both views are declared with `web = ...`; this is only a fallback for hosts
        // that render natively.
        let text = match view {
            WORKBENCH_VIEW => "OpenIDEA Embedded: build, flash and project configuration live in this web view.",
            SERIAL_VIEW => "OpenIDEA Embedded: serial terminal lives in this web view.",
            _ => "Unknown Embedded view",
        };
        Ok(View::new(Body::Message(text.into())))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view != WORKBENCH_VIEW && view != SERIAL_VIEW {
            return Ok(());
        }
        let ViewEvent::Message(text) = event else {
            return Ok(());
        };
        let channel = if view == WORKBENCH_VIEW { Channel::Workbench } else { Channel::Serial };
        let key = match self.ensure_session(ctx, channel) {
            Ok(key) => key,
            Err(error) => {
                post_to(view, &json!({ "type": "fatal", "message": error }));
                return Ok(());
            }
        };
        if let Some(session) = self.sessions.get_mut(&key) {
            if channel == Channel::Workbench {
                session.handle_workbench(&text, ctx);
            } else {
                session.handle_serial(&text, ctx);
            }
        }
        self.sync_sibling_config(&key);
        Ok(())
    }
}

register_plugin!(EmbeddedPlugin, views);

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

    fn view_messages(host: &MockHost, view: &str) -> Vec<Value> {
        host.view_messages()
            .iter()
            .filter(|(target, _)| target == view)
            .map(|(_, text)| serde_json::from_str::<Value>(text).unwrap())
            .collect()
    }

    fn session_with_config(config: ProjectConfig) -> SessionState {
        SessionState { project_root: "/project".into(), config: Some(config), ..Default::default() }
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
    fn ping_command_returns_agent_protocol_status() {
        let host = host_with_agent(PING_REPLY);
        let mut plugin = EmbeddedPlugin::default();
        let result = plugin.run_command("embedded.agent.ping", &host.invocation(), None).unwrap();
        assert_eq!(result.as_deref(), Some("Agent OK: openidea-embedded-agent (protocol 1.0)"));
    }

    #[test]
    fn workbench_toolchain_detect_uses_the_one_shot_agent() {
        let host = host_with_agent(DETECT_REPLY);
        let mut plugin = EmbeddedPlugin::default();
        plugin
            .handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into()), &host.invocation())
            .unwrap();
        let messages = view_messages(&host, WORKBENCH_VIEW);
        let reply = messages.iter().find(|m| m["type"] == "toolchain").expect("toolchain reply");
        assert_eq!(reply["ok"], true);
        assert_eq!(reply["result"]["ready"], true);
        assert_eq!(host.process_runs().len(), 1);
        assert_eq!(host.process_runs()[0].program, AGENT_PROGRAM);
        assert_eq!(plugin.sessions.len(), 1);
    }

    #[test]
    fn workbench_init_without_capabilities_reports_a_fatal_message() {
        let host = MockHost::install().with_capabilities(&[]);
        let mut plugin = EmbeddedPlugin::default();
        plugin.handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"init"}"#.into()), &host.invocation()).unwrap();
        let messages = view_messages(&host, WORKBENCH_VIEW);
        let fatal = messages.iter().find(|m| m["type"] == "fatal").expect("fatal message");
        assert!(fatal["message"].as_str().unwrap().contains("project.read"), "{fatal}");
    }

    #[test]
    fn poll_timer_ids_are_stable_and_distinct_per_project() {
        let a = poll_timer_id("G:/work/project-a");
        let b = poll_timer_id("G:/work/project-b");
        assert_ne!(a, b);
        assert_eq!(a, poll_timer_id("G:/work/project-a"));
        assert!(a.starts_with(POLL_TIMER_PREFIX));
        assert!(a.len() <= 128);
    }

    #[test]
    fn each_project_root_gets_its_own_session() {
        let host = host_with_agent(DETECT_REPLY);
        host.set_project_root(Some("G:/work/alpha"));
        let mut plugin = EmbeddedPlugin::default();
        plugin.handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into()), &host.invocation()).unwrap();
        host.set_project_root(Some("G:/work/beta"));
        plugin.handle(WORKBENCH_VIEW, ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into()), &host.invocation()).unwrap();
        let alpha = session_key("G:/work/alpha", Channel::Workbench);
        let beta = session_key("G:/work/beta", Channel::Workbench);
        assert!(plugin.sessions.contains_key(&alpha));
        assert!(plugin.sessions.contains_key(&beta));
        assert!(plugin.sessions[&alpha].agent.is_some());
        assert!(plugin.sessions[&beta].agent.is_some());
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
        let messages = view_messages(&host, WORKBENCH_VIEW);
        assert!(messages.iter().any(|m| m["type"] == "job" && m["success"] == true), "{messages:?}");
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "flash" && m["message"].as_str().unwrap().contains("Agent is not running")),
            "{messages:?}"
        );

        // A failed build does not chain the flash.
        let host = MockHost::install().with_capabilities(CAPS);
        session.chain_flash_after_build = true;
        session.on_job_exit(&json!({"jobId": 4, "success": false, "cancelled": false, "code": 2}));
        let messages = view_messages(&host, WORKBENCH_VIEW);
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
        let messages = view_messages(&host, WORKBENCH_VIEW);
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "menuconfig" && m["message"].as_str().unwrap().contains("Agent is not running")),
            "{messages:?}"
        );

        // An empty template fails cleanly instead of running something else.
        session.config.as_mut().unwrap().menuconfig_cmd = String::new();
        session.start_job("menuconfig");
        let messages = view_messages(&host, WORKBENCH_VIEW);
        assert!(
            messages.iter().any(|m| m["type"] == "error" && m["op"] == "menuconfig" && m["message"].as_str().unwrap().contains("Command is empty")),
            "{messages:?}"
        );
    }
}
