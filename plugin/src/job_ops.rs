//! SessionState build/flash job, target and toolchain operations (split from lib.rs).

use super::*;

impl SessionState {
    pub(crate) fn run_or_queue_job(&mut self, kind: &str) {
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

    pub(crate) fn start_job(&mut self, kind: &str) -> bool {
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
    pub(crate) fn flash_artifact(&self, config: &ProjectConfig) -> Result<String, String> {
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
    pub(crate) fn probe_chip_for_jlink(&self, jlink: &str) -> Option<String> {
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

    pub(crate) fn resolved_probe_rs_chip(&self, config: &ProjectConfig) -> String {
        let chip = config.probe_rs_chip.trim();
        if !chip.is_empty() {
            return self.probe_chip_for_jlink(chip).unwrap_or_else(|| chip.to_string());
        }
        self.probe_chip_for_jlink(config.jlink_device.trim()).unwrap_or_default()
    }

    pub(crate) fn ensure_probe_rs_chip(&mut self, config: &mut ProjectConfig) {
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
    pub(crate) fn apply_toolchain_hints(&mut self, result: &Value) {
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

    pub(crate) fn native_flash_params(&self, config: &ProjectConfig, tool: &str, file: &str) -> Result<Value, String> {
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
    pub(crate) fn flash_protocol_mismatch(&self, config: &ProjectConfig) -> Option<(String, String)> {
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

    pub(crate) fn start_native_flash(&mut self, config: &mut ProjectConfig, tool: &str) -> bool {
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

    pub(crate) fn op_cancel_job(&mut self) {
        let Some(job_id) = self.active_job else {
            post(&json!({ "type": "notice", "message": "No task is running." }));
            return;
        };
        if let Err(error) = self.agent_request("job.cancel", json!({ "jobId": job_id }), Pending::CancelJob) {
            post_error("job.cancel", &error);
        }
    }

    // ----- debugger --------------------------------------------------------------------
}
