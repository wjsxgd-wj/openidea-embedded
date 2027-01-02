//! Workbench message handling, config ops, scaffold and tool exports (split from lib.rs).

use super::*;

impl SessionState {
    pub(crate) fn handle_workbench(&mut self, text: &str, ctx: &Invocation) {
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

    pub(crate) fn wb_init(&mut self) {
        self.update_debug_context();
        if self.config_loaded {
            self.send_wb_snapshot();
        }
        if let Err(error) = self.request_inspect() {
            post_error("project.inspect", &error);
        }
    }

    pub(crate) fn send_wb_snapshot(&self) {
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

    pub(crate) fn op_config_save(&mut self, message: &Value) {
        let Some(payload) = message.get("config") else {
            post_error("config.save", "Missing configuration payload");
            return;
        };
        let Ok(parsed) = serde_json::from_value::<ProjectConfig>(payload.clone()) else {
            post_error("config.save", "Invalid configuration");
            return;
        };
        let mut config = sanitize(parsed);
        let was_probe_rs = self.config.as_ref().map(uses_probe_rs).unwrap_or(false);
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
        if was_probe_rs != uses_probe_rs(&config) && self.agent.is_some() {
            let _ = self.request_probe();
            let _ = self.request_devices();
        }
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

    pub(crate) fn op_apply_metadata(&mut self) {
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

    pub(crate) fn op_set_default(&mut self, message: &Value) {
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

    /// Generates a minimal Cortex-M CMake project after the user confirmed the
    /// file list. Existing files are never overwritten; debug settings stay in
    /// the plugin configuration rather than in project scripts.
    pub(crate) fn op_scaffold(&mut self, message: &Value, ctx: &Invocation) {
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

    pub(crate) fn feed_build_diagnostics(&mut self, text: &str, job_id: u64) {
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

    pub(crate) fn op_open_location(&mut self, message: &Value) {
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

    pub(crate) fn export_diagnostics(&mut self, agent: Value) {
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

    pub(crate) fn op_memory_analyze(&mut self, message: &Value) {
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
    pub(crate) fn op_quick_export(&mut self, message: &Value) {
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
    pub(crate) fn op_quick_import(&mut self) {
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

    pub(crate) fn apply_quick_import_text(&mut self, text: &str) {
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

    pub(crate) fn op_save_log(&mut self) {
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
