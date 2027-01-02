"use strict";
  // ---------- wiring ----------------------------------------------------------------
  window.embeddedUi.onMessage(handleMessage);

  for (const tab of document.querySelectorAll(".tab")) {
    tab.addEventListener("click", () => { if (tab.dataset.tab) activateTab(tab.dataset.tab); });
  }
  for (const button of document.querySelectorAll(".cfg-tab")) {
    button.addEventListener("click", () => activateConfigTab(button.dataset.cfgTab || ""));
  }

  makeSplitter($("split-v-serial"), {
    axis: "x", target: $("serial-right-host"), min: 220, max: () => Math.max(300, $("workspace").clientWidth - 360),
  });
  makeSplitter($("split-h-serial"), {
    axis: "y", target: $("serial-bottom-host"), min: 100, max: () => Math.max(160, $("work-col").clientHeight - 160),
  });

  $("btn-config").addEventListener("click", () => {
    activateTab(activeTab === "config" ? "output" : "config");
  });

  $("btn-agent-perms").addEventListener("click", () => send("ui.openPermissions"));
  $("btn-agent-help").addEventListener("click", () => send("ui.openUrl", { url: AGENT_DOWNLOAD_URL }));

  $("preset-quick").addEventListener("change", () => {
    if (!cfg) return;
    const preset = $("preset-quick").value;
    if (preset === cfg.preset) return;
    cfg = rememberPreset({ ...cfg, preset }, preset);
    cfg.preset_history = rememberRecent(cfg.preset_history, preset);
    $("cfg-preset").value = preset;
    fillPresetOptions(preset);
    renderSavedPresets();
    defaultUi();
    send("config.save", { config: cfg });
    syncToolbar();
  });
  $("cfg-preset").addEventListener("change", () => {
    if (!cfg) return;
    const value = $("cfg-preset").value.trim();
    if (value === String(cfg.preset || "").trim()) {
      fillPresetOptions(value);
      renderSavedPresets();
      defaultUi();
      return;
    }
    cfg = rememberPreset(collectConfig(), value);
    cfg.preset_history = rememberRecent(cfg.preset_history, value);
    fillPresetOptions(cfg.preset);
    renderSavedPresets();
    defaultUi();
    saveConfig();
  });
  $("cfg-preset").addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      saveTypedPreset();
      $("cfg-preset").blur();
    }
  });
  $("btn-preset-save").addEventListener("click", saveTypedPreset);
  $("btn-preset-clear").addEventListener("click", () => {
    if (!cfg) return;
    const next = collectConfig();
    next.saved_presets = [];
    cfg = next;
    send("config.save", { config: next });
    renderSavedPresets();
    fillPresetOptions(next.preset);
    defaultUi();
  });
  $("btn-default").addEventListener("click", () => {
    const preset = $("cfg-preset").value.trim();
    if (preset) send("config.setDefault", { preset });
  });

  // Numeric inputs are plain text inputs with no input-time rewriting: typing
  // and IME/composition stay untouched, and explicit integer bounds are applied
  // on commit (Enter/blur/change) and again when collecting/saving config.
  function clampBoundedNumeric(el) {
    if (!el) return 0;
    const min = Number.parseInt(el.dataset.min || "0", 10);
    const max = Number.parseInt(el.dataset.max || "", 10);
    const fallback = Number.parseInt(el.dataset.default || "", 10);
    const raw = String(el.value || "")
      .replace(/[０-９]/g, (ch) => String.fromCharCode(ch.charCodeAt(0) - 0xFEE0))
      .replace(/[^\d]/g, "");
    let n = raw === "" ? NaN : Number.parseInt(raw, 10);
    if (!Number.isFinite(n)) n = Number.isFinite(fallback) ? fallback : (Number.isFinite(min) ? min : 0);
    if (Number.isFinite(min)) n = Math.max(min, n);
    if (Number.isFinite(max)) n = Math.min(max, n);
    if (el.dataset.port === "1" && n > 0 && n < 1024) n = 1024;
    el.value = String(n);
    return n;
  }
  for (const id of ["cfg-debug_speed", "cfg-debug_port", "serial-tx-gap", "serial-idle", "serial-baud"]) {
    const el = $(id);
    if (!el) continue;
    el.addEventListener("change", () => { clampBoundedNumeric(el); });
    el.addEventListener("blur", () => {
      clampBoundedNumeric(el);
      const key = id.startsWith("cfg-")
        ? id.slice(4)
        : ({ "serial-baud": "serial_baud", "serial-tx-gap": "serial_command_gap_ms", "serial-idle": "serial_idle_ms" })[id];
      if (cfg && key && Number(cfg[key]) !== Number(el.value)) saveConfig();
    });
    el.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        clampBoundedNumeric(el);
        el.blur();
      }
    });
  }

  const configInputs = [...TEXT_FIELDS.map((k) => "cfg-" + k), ...NUM_FIELDS.map((k) => "cfg-" + k),
    ...SELECT_FIELDS.map((k) => "cfg-" + k), ...CHECK_FIELDS.map((k) => "cfg-" + k)];
  for (const id of configInputs) {
    const el = $(id);
    if (el) el.addEventListener("change", saveConfig);
  }
  $("cfg-analyze_cmd").addEventListener("input", syncToolsUi);
  $("btn-analyze-run").addEventListener("click", () => {
    if (!cfg) return;
    saveConfig();
    startJob("analyze.run");
  });
  $("btn-memory-analyze").addEventListener("click", () => {
    const button = $("btn-memory-analyze");
    if (button.disabled) return;
    button.disabled = true;
    const box = $("memory-report");
    box.textContent = "";
    const line = document.createElement("p");
    line.className = "hint";
    line.textContent = "Analyzing…";
    box.appendChild(line);
    send("memory.analyze");
  });
  $("cfg-debug_backend").addEventListener("change", () => {
    syncDebugFields();
    if (!cfg) return;
    const backend = $("cfg-debug_backend").value;
    const jlink = $("cfg-jlink_device").value.trim();
    const chip = $("cfg-probe_rs_chip").value.trim();
    let changed = false;
    if (backend === "probe-rs" && (!chip || chip === jlink)) {
      const mapped = probeChipForJlink(chip || jlink);
      if (mapped && mapped !== chip) { $("cfg-probe_rs_chip").value = mapped; changed = true; }
    } else if (backend === "jlink" && (!jlink || jlink === chip)) {
      const target = deviceTargets.find((t) => {
        const jt = t.jlinkDevice || t.name;
        const pt = t.probeRsChip || t.name;
        return pt === chip || pt === jlink || jt === chip || t.name === chip;
      });
      const mapped = target && (target.jlinkDevice || target.name);
      if (mapped && mapped !== jlink) { $("cfg-jlink_device").value = mapped; changed = true; }
    }
    if (changed) saveConfig();
  });
  $("cfg-flash_backend").addEventListener("change", () => {
    syncFlashFields();
    syncToolchainSummary();
  });
  $("cfg-flash_file_select").addEventListener("change", () => {
    if (!cfg) return;
    $("cfg-flash_file").value = $("cfg-flash_file_select").value || "";
    saveConfig();
  });
  $("cfg-target-select").addEventListener("change", applyTargetToConfig);
  $("btn-target-clear").addEventListener("click", () => {
    if (!cfg) return;
    const next = collectConfig();
    next.target_profile = "";
    next.jlink_device = "";
    next.probe_rs_chip = "";
    next.probe_rs_chip_yaml = "";
    cfg = next;
    send("config.save", { config: next });
    renderConfig();
  });
  $("onb-template").addEventListener("change", () => {
    fillOnbCoreOptions();
    updateOnbTemplateInfo();
  });
  $("btn-template-refresh").addEventListener("click", () => {
    $("btn-template-refresh").disabled = true;
    send("template.refresh");
  });
  $("onb-target").addEventListener("change", applyTargetToOnboard);
  $("cfg-elf_file").addEventListener("change", () => {
    saveConfig();
    if (lastElf) updateElf(lastElf);
  });

  $("btn-toolchain").addEventListener("click", () => {
    toolchainOut = "Detecting…";
    $("toolchain-out").textContent = toolchainOut;
    send("toolchain.detect");
  });
  $("btn-toolchain-reset").addEventListener("click", () => {
    if (!cfg) return;
    const next = collectConfig();
    next.toolchain_family = "auto";
    next.toolchain_gcc = "";
    next.gdb_path = "arm-none-eabi-gdb";
    cfg = next;
    send("config.save", { config: next });
    renderConfig();
  });
  $("btn-redetect").addEventListener("click", () => {
    $("btn-redetect").disabled = true;
    send("project.redetect");
    setTimeout(() => { $("btn-redetect").disabled = false; }, 4000);
  });
  $("tab-output").addEventListener("contextmenu", (event) => {
    event.preventDefault();
    showOutputMenu(event.clientX, event.clientY);
  });
  $("ctx-clear-output").addEventListener("click", () => {
    clearBuildOutput();
    hideOutputMenu();
    toast("Output cleared");
  });
  document.addEventListener("click", (event) => {
    if (!event.target.closest || !event.target.closest("#output-context-menu")) hideOutputMenu();
    if (!event.target.closest || (!event.target.closest("#baud-menu") && !event.target.closest("#btn-baud-presets"))) hideBaudMenu();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      hideOutputMenu();
      hideBaudMenu();
    }
  });
  window.addEventListener("resize", hideBaudMenu);
  $("tab-output").addEventListener("scroll", hideOutputMenu);
  $("btn-perms").addEventListener("click", () => send("ui.openPermissions"));
  $("btn-reload").addEventListener("click", () => window.location.reload());
  $("btn-diag").addEventListener("click", () => send("ui.exportDiagnostics"));
  $("btn-devices").addEventListener("click", () => {
    $("btn-devices").disabled = true;
    send("device.refresh");
    setTimeout(() => { $("btn-devices").disabled = false; }, 3000);
  });
  $("btn-apply-metadata").addEventListener("click", () => {
    if (hasProjectMetadata()) send("config.applyMetadata");
  });

  $("btn-configure").addEventListener("click", () => startJob("build.configure"));
  $("btn-menuconfig").addEventListener("click", () => startJob("build.menuconfig"));
  $("btn-build").addEventListener("click", () => startJob("build.build"));
  $("btn-rebuild").addEventListener("click", () => startJob("build.rebuild"));
  $("btn-clean").addEventListener("click", () => startJob("build.clean"));
  $("btn-flash").addEventListener("click", () => startJob("build.flash"));
  $("btn-build-flash").addEventListener("click", () => startJob("build.buildFlash"));
  $("btn-cancel").addEventListener("click", () => send("job.cancel"));
  function refreshProbe() {
    $("probe-summary").textContent = "Detecting…";
    $("probe-summary").className = "mono muted";
    $("btn-probe").textContent = "Detecting…";
    $("btn-probe").disabled = true;
    $("btn-flash-probe").disabled = true;
    $("flash-probe-info").textContent = "Detecting…";
    send("probe.refresh");
  }
  $("btn-probe").addEventListener("click", refreshProbe);
  $("btn-flash-probe").addEventListener("click", refreshProbe);
  $("btn-gdb-reset").addEventListener("click", () => {
    if (!cfg) return;
    const next = collectConfig();
    next.gdb_path = "arm-none-eabi-gdb";
    cfg = next;
    send("config.save", { config: next });
    renderConfig();
  });

  // debugger buttons
  $("btn-debug").addEventListener("click", () => {
    const state = debugState || "idle";
    if (state === "running") {
      $("btn-debug-halt").click();
      return;
    }
    if (DEBUG_STOPPED.has(state)) {
      send("debug.continue");
      return;
    }
    if (state === "starting") return;
    activateTab("debug");
    send("debug.start");
  });
  $("btn-debug-continue").addEventListener("click", () => send("debug.continue"));
  $("btn-debug-halt").addEventListener("click", () => {
    let tries = 0;
    const retry = () => {
      if (debugState !== "running" || tries >= 4) return;
      tries += 1;
      send("debug.halt");
      setTimeout(retry, 700);
    };
    send("debug.halt");
    setTimeout(retry, 700);
  });
  $("btn-debug-over").addEventListener("click", () => send("debug.step_over"));
  $("btn-debug-into").addEventListener("click", () => send("debug.step_into"));
  $("btn-debug-out").addEventListener("click", () => send("debug.step_out"));
  $("btn-debug-reset").addEventListener("click", () => send("debug.reset"));
  $("btn-debug-main").addEventListener("click", () => send("debug.to_main"));
  $("btn-debug-stop").addEventListener("click", () => send("debug.stop"));
  $("btn-dbg-refresh").addEventListener("click", () => send("debug.refresh"));
  function addBreakpointFromInput() {
    const input = $("bp-input");
    const location = input.value.trim();
    if (!location) return;
    send("debug.break_add", { location });
    input.value = "";
  }
  $("btn-bp-add").addEventListener("click", addBreakpointFromInput);
  $("bp-input").addEventListener("keydown", (event) => { if (event.key === "Enter") { event.preventDefault(); addBreakpointFromInput(); } });

  function addWatchFromInput() {
    const input = $("watch-input");
    const expression = input.value.trim();
    if (!expression) return;
    send("debug.watch_add", { expression });
    input.value = "";
  }
  $("btn-watch-add").addEventListener("click", addWatchFromInput);
  $("watch-input").addEventListener("keydown", (event) => { if (event.key === "Enter") { event.preventDefault(); addWatchFromInput(); } });
  $("btn-mem-read").addEventListener("click", () => {
    const address = $("mem-address").value.trim();
    if (!address) { toast("Enter a memory address", true); return; }
    send("debug.read_memory", { address, length: $("mem-length").value.trim() || "64" });
  });
  for (const button of document.querySelectorAll("[data-mem]")) {
    button.addEventListener("click", () => {
      const kind = button.dataset.mem;
      if (kind === "pc") {
        if (debugStop && debugStop.addr) $("mem-address").value = debugStop.addr;
        else toast("Stop the target first to use PC", true);
      } else if (kind === "sp") {
        // Prefer the GDB-reported SP register name (works for ARM and RISC-V);
        // never hardcode an ARM register number.
        const reg = debugRegisters.find((item) => String(item.name || "").toLowerCase() === "sp");
        if (reg && reg.value) $("mem-address").value = reg.value;
        else $("mem-address").value = "$sp";
      } else {
        $("mem-address").value = kind;
      }
    });
  }
  $("btn-disasm").addEventListener("click", () => {
    const start = $("disasm-start").value.trim();
    if (!start) { toast("Enter a start address", true); return; }
    send("debug.disassemble", { start, length: $("disasm-length").value.trim() || "0x80" });
  });

  // onboarding controls
  $("btn-onboard-generate").addEventListener("click", () => {
    $("onboard-form").classList.toggle("hidden");
    syncOnboardFields();
  });
  $("btn-onboard-manual").addEventListener("click", () => {
    onboardDismissed = true;
    $("onboard").classList.add("hidden");
    activateTab("config");
  });
  $("btn-onboard-cancel").addEventListener("click", () => $("onboard-form").classList.add("hidden"));
  $("onb-backend").addEventListener("change", syncOnboardFields);
  $("btn-onboard-create").addEventListener("click", () => {
    if (!selectedTemplate()) {
      toast("No template packs loaded; cannot create project. Put template directories in templates/ and click Refresh", true);
      return;
    }
    send("project.scaffold", {
      templateId: $("onb-template").value,
      core: $("onb-core").value,
      debugBackend: $("onb-backend").value,
      device: $("onb-device").value.trim(),
      chip: $("onb-chip").value.trim(),
      flashStart: $("onb-flash-start").value.trim(),
      flashSize: $("onb-flash-size").value.trim(),
      ramStart: $("onb-ram-start").value.trim(),
      ramSize: $("onb-ram-size").value.trim(),
      autoConfigure: $("onb-autoconfigure").checked,
    });
  });
  $("btn-onboard-use-elf").addEventListener("click", () => {
    const elf = $("onb-elf").value.trim();
    if (!elf) { toast("Enter the ELF path relative to the project root", true); return; }
    if (!cfg) { toast("Configuration is still loading", true); return; }
    cfg = collectConfig();
    cfg.elf_pattern = elf;
    cfg.debug_backend = $("onb-backend").value;
    if (cfg.debug_backend === "probe-rs") cfg.probe_rs_chip = $("onb-chip").value.trim();
    else cfg.jlink_device = $("onb-device").value.trim();
    saveConfig();
    onboardDismissed = true;
    $("onboard").classList.add("hidden");
    send("project.redetect");
    activateTab("debug");
  });

  // serial pane controls
  $("serial-position").addEventListener("change", () => {
    applySerialPlacement($("serial-position").value);
    saveConfig();
  });
  $("btn-ports").addEventListener("click", () => send("serial.refresh"));
  $("btn-serial-settings").addEventListener("click", () => {
    const hidden = $("serial-settings").classList.toggle("hidden");
    $("btn-serial-settings").classList.toggle("active", !hidden);
    $("btn-serial-settings").title = hidden
      ? "Show serial settings: data bits / parity / stop bits / flow control / DTR / RTS / TX gap / RX idle"
      : "Hide serial settings";
  });
  function onSerialLinkChange() {
    syncSerialSettingsState();
    syncSerialPortInfo();
    saveConfig();
    if (serialConnected || serialConnecting) toast("Serial connection parameters saved; reconnect to apply");
  }
  function onSerialPacingChange() {
    saveConfig();
  }
  $("serial-port").addEventListener("change", onSerialLinkChange);
  $("serial-baud").addEventListener("change", onSerialLinkChange);
  $("btn-baud-presets").addEventListener("click", () => {
    const menu = $("baud-menu");
    if (!menu.classList.contains("hidden")) {
      hideBaudMenu();
      return;
    }
    showBaudMenu();
  });
  for (const id of ["serial-data-bits", "serial-parity", "serial-stop-bits", "serial-flow", "serial-dtr", "serial-rts"]) {
    $(id).addEventListener("change", onSerialLinkChange);
  }
  $("serial-auto-reconnect").addEventListener("change", () => {
    saveConfig();
    if (!cfg || !cfg.serial_auto_reconnect) {
      clearReconnectTimer();
      serialReconnectAttempts = 0;
    }
  });
  $("serial-tx-gap").addEventListener("change", onSerialPacingChange);
  $("serial-idle").addEventListener("change", onSerialPacingChange);
  $("serial-ending").addEventListener("change", saveConfig);
  function connectSerial(auto = false) {
    if (serialConnected || serialConnecting) return;
    const port = $("serial-port").value;
    if (!port) {
      if (!auto) toast("No serial port available; click ⟳ to refresh first", true);
      return;
    }
    const baud = clampBoundedNumeric($("serial-baud"));
    const line = serialSettingsFromControls();
    serialConnecting = true;
    $("btn-serial-connect").disabled = true;
    $("serial-status").textContent = auto ? "Reconnecting…" : "Connecting…";
    $("serial-status").className = "status muted";
    markSerialFast(1500);
    startSerialTick();
    send("serial.connect", {
      port,
      baud,
      dataBits: line.serial_data_bits,
      parity: line.serial_parity,
      stopBits: line.serial_stop_bits,
      flowControl: line.serial_flow_control,
      dtr: line.serial_dtr,
      rts: line.serial_rts,
    });
    if (serialConnectTimer != null) clearTimeout(serialConnectTimer);
    serialConnectTimer = setTimeout(() => {
      serialConnectTimer = null;
      if (!serialConnecting) return;
      serialConnecting = false;
      $("btn-serial-connect").disabled = false;
      $("serial-status").textContent = "Connection timed out";
      $("serial-status").className = "status error";
      stopSerialTick();
    }, 6000);
  }
  $("btn-serial-connect").addEventListener("click", () => {
    if (serialConnected) {
      serialUserDisconnect = true;
      clearReconnectTimer();
      serialReconnectAttempts = 0;
      send("serial.disconnect");
      return;
    }
    if (serialConnecting) return;
    serialUserDisconnect = false;
    serialReconnectAttempts = 0;
    clearReconnectTimer();
    connectSerial(false);
  });
  $("serial-pause").addEventListener("change", () => {
    serialPausedRender = $("serial-pause").checked;
    if (!serialPausedRender) renderSerial(true);
  });
  $("serial-filter").addEventListener("input", () => { if (!serialPausedRender) renderSerial(true); });
  $("serial-ts").addEventListener("change", () => { if (!serialPausedRender) renderSerial(true); });
  $("serial-follow").addEventListener("change", () => { if (!serialPausedRender) renderSerial(); });
  $("btn-clear").addEventListener("click", () => {
    serialLines = [];
    serialPending = "";
    send("serial.clearLog");
    renderSerial(true);
  });
  $("btn-save-log").addEventListener("click", () => send("serial.saveLog"));
  $("btn-output").addEventListener("click", () => send("serial.revealOutput"));
  $("btn-send").addEventListener("click", sendSerialInput);
  $("btn-tx-expand").addEventListener("click", () => {
    const expanded = $("serial-send-input").classList.toggle("expanded");
    $("btn-tx-expand").classList.toggle("active", expanded);
    $("btn-tx-expand").title = expanded ? "Collapse send input" : "Expand send input";
  });
  $("serial-send-input").addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); sendSerialInput(); return; }
    if ((event.key === "ArrowUp" || event.key === "ArrowDown") && !event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey) {
      const input = event.currentTarget;
      const value = input.value;
      const atStart = input.selectionStart === 0 && input.selectionEnd === 0;
      const atEnd = input.selectionStart === value.length && input.selectionEnd === value.length;
      if (serialHistoryIndex === -1) {
        if (event.key !== "ArrowUp" || !atStart || (value.includes("\n") && value !== "")) return;
      } else if (event.key === "ArrowDown" && !atEnd) {
        return;
      }
      if (recallSerialHistory(event.key === "ArrowUp" ? -1 : 1)) event.preventDefault();
    }
  });
  $("btn-quick-export").addEventListener("click", () => {
    send("serial.quickExport", {
      commands: quickCommands.map((q) => ({ name: q.name || "", text: q.text || "", ending: q.ending || "CRLF" })),
    });
  });
  $("btn-quick-import").addEventListener("click", () => send("serial.quickImport"));
  $("btn-quick-toggle").addEventListener("click", () => {
    quickVisible = !quickVisible;
    if (!quickVisible) closeQuickEditor();
    persistQuick();
  });
  $("btn-quick-close").addEventListener("click", () => {
    quickVisible = false;
    closeQuickEditor();
    persistQuick();
  });
  $("btn-quick-add").addEventListener("click", () => {
    if (!cfg) { toast("Configuration is still loading", true); return; }
    openQuickEditor(-1);
  });
  $("quick-save").addEventListener("click", saveQuickEditor);
  $("quick-cancel").addEventListener("click", closeQuickEditor);
  $("quick-text").addEventListener("keydown", (event) => { if (event.key === "Enter") { event.preventDefault(); saveQuickEditor(); } });
  $("quick-name").addEventListener("keydown", (event) => { if (event.key === "Enter") { event.preventDefault(); saveQuickEditor(); } });

  // initial paint
  renderVersionInfo();
  renderBaudValue(115200);
  renderPortOptions([], "");
  renderQuick();
  setSerialConnected(false, "Not connected");
  applySerialPlacement("right");
  updateJobButtons();
  fillOnbTemplateOptions();
  renderDebug();
  activateTab(activeTab);
  activateConfigTab(readConfigTab());
  send("init");
  // The page can outlive a plugin reload: ask again if no configuration arrived.
  setTimeout(() => { if (!cfg) send("init"); }, 1200);
