//! SessionState debug session, breakpoint and watch operations (split from lib.rs).

use super::*;

impl SessionState {
    pub(crate) fn debug_elf(&self, config: &ProjectConfig) -> Result<String, String> {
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

    pub(crate) fn start_debug(&mut self) {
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

    pub(crate) fn start_debug_session(&mut self) {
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

    pub(crate) fn debug_command(&mut self, method: &str, params: Value, label: &str) {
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
    pub(crate) fn resume_queued_message(&mut self, message: &Value) {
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
            "serial.quickExport" => self.op_quick_export(message),
            "serial.quickImport" => self.op_quick_import(),
            "template.refresh" => {
                if let Err(error) = self.request_templates() {
                    post(&json!({ "type": "templates", "templates": [], "warnings": [error] }));
                }
            }
            "memory.analyze" => self.op_memory_analyze(message),
            "analyze.run" => self.run_or_queue_job("analyze"),
            "config.applyMetadata" => self.op_apply_metadata(),
            _ => {}
        }
    }

    /// Toolbar command: always start a fresh debug session (the Agent stops any
    /// previous one). Continue is the separate debug.continue button.
    pub(crate) fn debug_continue_or_start(&mut self) {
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

    pub(crate) fn update_debug_context(&self) {
        let running = matches!(self.debug_state.as_str(), "starting" | "running");
        let stopped = matches!(self.debug_state.as_str(), "halted" | "stopped");
        let _ = host::set_context("debug_running", running);
        let _ = host::set_context("debug_stopped", stopped);
        let _ = host::set_context("debug_active", running || stopped);
    }

    pub(crate) fn debug_session_active(&self) -> bool {
        matches!(self.debug_state.as_str(), "starting" | "running" | "halted" | "stopped")
    }

    pub(crate) fn pending_breakpoints_value(&self) -> Value {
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
    pub(crate) fn enrich_breakpoints(&self, list: Value) -> Value {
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

    pub(crate) fn op_debug_update_breakpoint(&mut self, message: &Value) {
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

    pub(crate) fn op_debug_watch_change(&mut self, message: &Value, remove: bool) {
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

    pub(crate) fn sync_watch_to_agent(&mut self) {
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

    pub(crate) fn post_saved_breakpoints(&mut self) {
        let list = self.pending_breakpoints_value();
        self.debug_breakpoints = list.clone();
        post(&json!({ "type": "debugBreakpoints", "breakpoints": list }));
    }

    pub(crate) fn apply_pending_breakpoint_toggle(&mut self) {
        if let Some(location) = self.pending_breakpoint_toggle.take() {
            self.toggle_breakpoint_location(location);
        }
        if let Some(location) = self.pending_run_to_cursor.take() {
            self.debug_command("debug.run_to", json!({ "location": location }), "debug.run_to");
        }
    }

    pub(crate) fn toggle_breakpoint_location(&mut self, location: String) {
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
    pub(crate) fn refresh_breakpoint_decorations(&mut self) {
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

    pub(crate) fn sync_debug_breakpoints_to_agent(&mut self) {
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

    pub(crate) fn op_debug_add_breakpoint(&mut self, location: String) {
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

    pub(crate) fn op_debug_remove_breakpoint(&mut self, message: &Value) {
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
}
