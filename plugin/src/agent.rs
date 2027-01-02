//! Persistent Agent bridge, polling and notification handlers (split from lib.rs).

use super::*;

/// Extracts the JSON-RPC `result` from the Agent's stdout. The Agent may emit
/// notifications first, so skip lines without an `id` and use the response line.
pub(crate) fn parse_agent_stdout(stdout: &str) -> Result<Value, String> {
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
pub(crate) fn call_agent(method: &str, ctx: &Invocation) -> Result<Value, String> {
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

/// Whether the active configuration actually uses probe-rs for debug or flash.
pub(crate) fn uses_probe_rs(config: &ProjectConfig) -> bool {
    config.debug_backend.trim().eq_ignore_ascii_case("probe-rs")
        || config.flash_backend.trim().eq_ignore_ascii_case("probe-rs")
}

/// Detection parameters follow the selected backend: J-Link users must not see
/// probe-rs "not found" errors from the Detect probe button.
pub(crate) fn probe_request_params(config: Option<&ProjectConfig>) -> Value {
    if config.map(uses_probe_rs).unwrap_or(false) {
        let program = config
            .map(|c| c.probe_rs_program.trim())
            .filter(|p| !p.is_empty())
            .unwrap_or("probe-rs");
        json!({ "backend": "probe-rs", "program": program })
    } else {
        let mut params = json!({ "backend": "jlink" });
        if let Some(server) = config
            .map(|c| c.jlink_gdbserver.trim())
            .filter(|server| !server.is_empty())
        {
            params["jlink_gdbserver"] = json!(server);
        }
        params
    }
}

/// Target-pack listing always runs; `probe-rs chip list` is only requested
/// when probe-rs is actually selected as a backend.
pub(crate) fn device_list_params(config: Option<&ProjectConfig>) -> Value {
    let Some(config) = config else {
        return json!({ "include_probe_rs_chips": false });
    };
    let mut params = json!({});
    if uses_probe_rs(config) {
        let program = config.probe_rs_program.trim();
        params["probe_rs"] = json!(if program.is_empty() { "probe-rs" } else { program });
    } else {
        params["include_probe_rs_chips"] = json!(false);
    }
    if !config.probe_rs_chip_yaml.trim().is_empty() {
        params["chip_yaml"] = json!(config.probe_rs_chip_yaml.trim());
    }
    if !config.probe_rs_chip.trim().is_empty() {
        params["chip"] = json!(config.probe_rs_chip.trim());
    }
    params
}

impl SessionState {
    pub(crate) fn needs_poll(&self) -> bool {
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

    pub(crate) fn arm_poll(&self) {
        if self.needs_poll() {
            let _ = host::schedule(&poll_timer_id(&self.project_root), POLL_MS);
        }
    }

    pub(crate) fn post_version(&self) {
        post(&json!({
            "type": "version",
            "pluginVersion": plugin_version(),
            "agentVersion": self.agent_version,
            "agentVersionMissing": self.agent_version_missing,
        }));
    }

    pub(crate) fn agent_request(&mut self, method: &str, params: Value, pending: Pending) -> Result<(), String> {
        self.agent_request_with_arm(method, params, pending, true)
    }

    pub(crate) fn agent_request_with_arm(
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

    pub(crate) fn load_stored_config(&self) -> Option<ProjectConfig> {
        let text = host::storage::get(&config_key(&self.project_root)).ok().flatten()?;
        serde_json::from_str::<ProjectConfig>(&text).ok()
    }

    pub(crate) fn save_config(&mut self) {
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

    pub(crate) fn request_inspect(&mut self) -> Result<(), String> {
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

    pub(crate) fn request_elf(&mut self) -> Result<(), String> {
        let Some(config) = self.config.clone() else { return Ok(()) };
        let pattern = elf_pattern_of(&config);
        self.agent_request("file.glob", json!({ "pattern": pattern }), Pending::GlobElf)
    }

    pub(crate) fn request_artifacts(&mut self) -> Result<(), String> {
        let Some(config) = self.config.clone() else { return Ok(()) };
        let pattern = artifact_pattern_of(&config);
        self.agent_request(
            "file.glob",
            json!({ "pattern": pattern, "extensions": ["elf", "hex", "bin"] }),
            Pending::GlobArtifacts,
        )
    }

    pub(crate) fn request_probe(&mut self) -> Result<(), String> {
        let params = probe_request_params(self.config.as_ref());
        self.agent_request("probe.list", params, Pending::ProbeList)
    }

    pub(crate) fn request_templates(&mut self) -> Result<(), String> {
        self.agent_request("template.list", json!({}), Pending::TemplateList)
    }

    pub(crate) fn request_devices(&mut self) -> Result<(), String> {
        let params = device_list_params(self.config.as_ref());
        self.agent_request("device.list", params, Pending::DeviceList)
    }

    // ----- polling the Agent child --------------------------------------------

    pub(crate) fn poll_agent(&mut self) {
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

    /// Clears all per-Agent runtime state when its process/handle disappears.
    pub(crate) fn on_agent_stopped(&mut self, reason: String) {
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
    pub(crate) fn poll_agent_impl(&mut self, arm: bool) {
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

    pub(crate) fn handle_agent_line(&mut self, line: &str) {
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

    pub(crate) fn on_agent_failure(&mut self, pending: Pending, message: &str) {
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

    pub(crate) fn on_inspect(&mut self, result: Value) {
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

    pub(crate) fn notify_redetected(&mut self, result: &Value) {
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

    pub(crate) fn on_job_exit(&mut self, params: &Value) {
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
}
