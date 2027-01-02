"use strict";
  const $ = (id) => document.getElementById(id);
  const send = (op, extra = {}) => window.embeddedUi.send(op, { ...extra });

  const TEXT_FIELDS = ["configure_preset", "build_dir", "elf_pattern", "configure_cmd", "menuconfig_cmd", "analyze_cmd", "build_cmd", "rebuild_cmd",
    "clean_cmd", "flash_cmd", "flash_file", "flash_address", "probe_rs_program", "jlink_device", "jlink_gdbserver",
    "probe_rs_chip", "probe_rs_chip_yaml", "gdb_path", "toolchain_gcc"];
  const NUM_FIELDS = ["debug_speed", "debug_port"];
  const SELECT_FIELDS = ["debug_backend", "debug_protocol", "flash_backend", "toolchain_family"];
  const CHECK_FIELDS = ["debug_build_before_start", "debug_load", "debug_reset_halt", "debug_run_to_main", "flash_erase", "flash_reset", "flash_run"];
  const JOB_OPS = new Set(["build.configure", "build.menuconfig", "build.build", "build.rebuild", "build.clean", "build.flash", "build.buildFlash", "analyze.run"]);
  const BAUD_CHOICES = [9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 1000000, 2000000];
  const BUILD_LOG_CAP = 400000;
  const SERIAL_LINES_CAP = 4000;
  const DEBUG_CONSOLE_CAP = 60000;
  const AGENT_DOWNLOAD_URL = "https://github.com/wjsxgd-wj/openidea-embedded/releases";

  let cfg = null;
  let presets = [];
  let profiles = [];
  let buildPresets = [];
  let projectToolchainHints = [];
  let detectedToolchains = [];
  let detectedActive = "";
  let detected = null;
  let onboardDismissed = false;
  let rootText = "";
  let busy = false;
  let running = null;
  let buildLog = "";
  let buildLogPendingEl = null;
  let buildLogPendingText = "";
  let buildLogSkipLF = false;
  let toolchainOut = "";
  let toastTimer = null;
  let pluginVersion = "";
  let agentVersion = "";
  let agentVersionMissing = false;
  let copyArea = "";

  // serial state
  let lastPorts = [];
  let activeTab = "config";
  let activeConfigTab = "preset";
  let quickCommands = [];
  let quickVisible = true;
  let lastElf = null;
  let lastElfMatches = [];
  let lastArtifacts = [];
  let deviceTargets = [];
  let probeRsChips = [];
  let devicePacks = [];
  let deviceJlinkDefaults = {};
  let deviceWarnings = [];
  let templates = [];
  let templateWarnings = [];
  let buildDiagnostics = [];
  let quickEditing = -1;
  let serialLines = [];
  let serialSeq = 0;
  let serialPending = "";
  let lastRenderedSeq = 0;
  let renderKey = "";
  let pendingEl = null;
  let serialConnected = false;
  let serialConnecting = false;
  let serialPausedRender = false;
  let serialTickTimer = null;
  let serialTickLast = 0;
  let serialFastUntil = 0;
  let serialConnectTimer = null;
  let serialRenderQueued = false;
  let serialHistory = [];
  let serialHistoryIndex = -1;
  let serialHistoryDraft = "";
  let serialAutoReconnectTimer = null;
  let serialReconnectAttempts = 0;
  let serialUserDisconnect = false;
  let lastPortMeta = {};
  let memoryReport = null;
  let lastThemeCheck = 0;

  // debug state
  let debugState = "idle";
  let debugStop = null;
  let debugFrames = [];
  let debugVariables = [];
  let debugRegisters = [];
  let debugBreakpoints = [];
  let debugWatchResults = [];
  let bpEditing = null;
  let debugConsoleText = "";

  // ---------- helpers --------------------------------------------------------
  function toast(message, isError = false, ms = 4000) {
    const el = $("toast");
    el.textContent = message;
    el.className = "toast show" + (isError ? " error" : "");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { el.className = "toast"; }, isError ? Math.max(ms, 8000) : ms);
  }

  function fmtSize(bytes) {
    if (bytes == null) return "";
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(2)} MB`;
  }

  function fmtTime(d) {
    if (!d) return "";
    const p = (n, w = 2) => String(n).padStart(w, "0");
    return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}.${p(d.getMilliseconds(), 3)}`;
  }

  function recentValues(values) {
    return (Array.isArray(values) ? values : [])
      .map((value) => String(value || "").trim())
      .filter(Boolean);
  }

  function rememberRecent(values, selected, max = 16) {
    const name = String(selected || "").trim();
    const out = [];
    const add = (value) => {
      const text = String(value || "").trim();
      if (text && !out.some((existing) => existing.toLowerCase() === text.toLowerCase())) out.push(text);
    };
    add(name);
    for (const value of recentValues(values)) add(value);
    return out.slice(0, max);
  }

  function savedPresets() {
    return (cfg && Array.isArray(cfg.saved_presets) ? cfg.saved_presets : [])
      .map((name) => String(name || "").trim())
      .filter(Boolean);
  }

  function presetNames(extra) {
    const names = [];
    const add = (value) => {
      const name = String(value || "").trim();
      if (name && !names.some((existing) => existing.toLowerCase() === name.toLowerCase())) {
        names.push(name);
      }
    };
    for (const name of recentValues(cfg && cfg.preset_history)) add(name);
    for (const name of savedPresets()) add(name);
    add(extra);
    for (const name of profiles) add(name);
    return names;
  }

  function rememberPreset(target, name) {
    const clean = String(name || "").trim();
    if (!clean) return target;
    if (profiles.some((preset) => String(preset || "").trim().toLowerCase() === clean.toLowerCase())) {
      return target;
    }
    const list = Array.isArray(target.saved_presets) ? target.saved_presets.slice() : [];
    if (!list.some((item) => String(item || "").trim().toLowerCase() === clean.toLowerCase())) {
      if (list.length >= 32) {
        toast("At most 32 saved presets; remove unused presets first", true);
        return target;
      }
      list.push(clean);
      target.saved_presets = list;
    }
    return target;
  }

  function renderSavedPresets() {
    const row = $("preset-saved-row");
    const list = $("preset-saved-list");
    const names = savedPresets();
    list.textContent = "";
    row.classList.toggle("hidden", names.length === 0);
    for (const name of names) {
      const chip = document.createElement("span");
      chip.className = "preset-chip";
      const pick = document.createElement("button");
      pick.type = "button";
      pick.textContent = name;
      pick.title = "Select this preset as the current preset";
      pick.addEventListener("click", () => {
        if (!cfg) return;
        $("cfg-preset").value = name;
        cfg = collectConfig();
        cfg.preset_history = rememberRecent(cfg.preset_history, name);
        fillPresetOptions(name);
        renderSavedPresets();
        defaultUi();
        saveConfig();
      });
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "preset-chip-remove";
      remove.textContent = "×";
      remove.title = "Remove from saved presets";
      remove.addEventListener("click", () => {
        if (!cfg) return;
        const next = collectConfig();
        const wasCurrent = String(next.preset || "").trim().toLowerCase() === name.toLowerCase();
        next.saved_presets = savedPresets().filter((item) => item !== name);
        cfg = next;
        send("config.save", { config: next });
        renderSavedPresets();
        fillPresetOptions(next.preset);
        if (wasCurrent) toast("Removed from saved presets; the current preset value is kept", false);
      });
      chip.append(pick, remove);
      list.appendChild(chip);
    }
  }

  function saveTypedPreset() {
    if (!cfg) return;
    const name = $("cfg-preset").value.trim();
    if (!name) {
      toast("Enter a preset name", true);
      return;
    }
    const current = String(cfg.preset || "").trim();
    const isDetected = profiles.some((preset) => String(preset || "").trim().toLowerCase() === name.toLowerCase());
    const wasSaved = savedPresets().some((item) => item.toLowerCase() === name.toLowerCase());
    const next = collectConfig();
    if (current === name && (isDetected || wasSaved)) {
      next.preset_history = rememberRecent(next.preset_history, name);
      cfg = next;
      fillPresetOptions(name);
      renderSavedPresets();
      defaultUi();
      saveConfig();
      return;
    }
    const updated = rememberPreset(next, name);
    updated.preset = name;
    updated.preset_history = rememberRecent(updated.preset_history, name);
    cfg = updated;
    send("config.save", { config: updated });
    fillPresetOptions(name);
    renderSavedPresets();
    defaultUi();
    syncToolbar();
  }

  function fillPresetSelect(sel, current) {
    const names = presetNames(current);
    sel.innerHTML = "";
    if (names.length === 0) {
      const o = document.createElement("option");
      o.value = "";
      o.textContent = "(no presets detected)";
      sel.appendChild(o);
      sel.value = "";
      return;
    }
    for (const name of names) {
      const o = document.createElement("option");
      o.value = name;
      o.textContent = name;
      sel.appendChild(o);
    }
    sel.value = current || names[0];
  }

  function fillPresetOptions(current) {
    const list = $("preset-options");
    if (!list) return;
    list.textContent = "";
    for (const name of presetNames(current)) {
      const o = document.createElement("option");
      o.value = name;
      list.appendChild(o);
    }
  }

  // ---------- layout: tabs, splitters, serial placement ------------------------
  function activateTab(name) {
    activeTab = name;
    for (const tab of document.querySelectorAll(".tab")) {
      tab.classList.toggle("active", tab.dataset.tab === name);
    }
    for (const id of ["tab-output", "tab-debug", "tab-config", "tab-serialpane"]) {
      $(id).classList.toggle("active", id === "tab-" + name);
    }
    $("btn-config").classList.toggle("active", name === "config");
    if (name === "serialpane" && !serialPausedRender) renderSerial(true);
  }

  const CONFIG_TABS = ["preset", "build", "flash", "debug", "tools"];

  function readConfigTab() {
    try {
      const value = window.localStorage.getItem("openidea.embedded.configTab");
      return CONFIG_TABS.includes(value) ? value : "preset";
    } catch {
      return "preset";
    }
  }

  function activateConfigTab(name) {
    const valid = CONFIG_TABS.includes(name) ? name : "preset";
    activeConfigTab = valid;
    try { window.localStorage.setItem("openidea.embedded.configTab", valid); } catch {}
    for (const button of document.querySelectorAll(".cfg-tab")) {
      button.classList.toggle("active", button.dataset.cfgTab === valid);
    }
    for (const pane of document.querySelectorAll(".cfg-pane")) {
      pane.classList.toggle("active", pane.dataset.cfgPane === valid);
    }
  }

  function applySerialPlacement(pos) {
    pos = ["right", "bottom", "tab"].includes(pos) ? pos : "right";
    const pane = $("serial-pane");
    const vSplit = $("split-v-serial");
    const hSplit = $("split-h-serial");
    const tabBtn = $("tab-btn-serial");
    $("serial-position").dataset.applied = pos;
    if (pos === "right") {
      $("serial-right-host").appendChild(pane);
      pane.className = "";
      vSplit.classList.remove("hidden");
      hSplit.classList.add("hidden");
      tabBtn.hidden = true;
      if (document.querySelector('.tab[data-tab="serialpane"]').classList.contains("active")) activateTab("debug");
    } else if (pos === "bottom") {
      $("serial-bottom-host").appendChild(pane);
      pane.className = "bottom";
      vSplit.classList.add("hidden");
      hSplit.classList.remove("hidden");
      tabBtn.hidden = true;
      if (document.querySelector('.tab[data-tab="serialpane"]').classList.contains("active")) activateTab("debug");
    } else {
      $("tab-serialpane").appendChild(pane);
      pane.className = "tab";
      vSplit.classList.add("hidden");
      hSplit.classList.add("hidden");
      tabBtn.hidden = false;
    }
  }

  function makeSplitter(handle, { axis, target, min, max, onEnd }) {
    handle.addEventListener("pointerdown", (event) => {
      event.preventDefault();
      handle.setPointerCapture(event.pointerId);
      handle.classList.add("dragging");
      const start = axis === "x" ? event.clientX : event.clientY;
      const rect = target.getBoundingClientRect();
      const startSize = axis === "x" ? rect.width : rect.height;
      const move = (ev) => {
        const delta = (axis === "x" ? ev.clientX : ev.clientY) - start;
        // The config pane sits left of its splitter, so dragging right widens it.
        // The right serial pane and the bottom serial pane sit after/below their
        // splitter, so dragging towards them makes them smaller.
        const grow = (target.id === "serial-bottom-host" || target.id === "serial-right-host") ? -delta : delta;
        const size = Math.min(max(), Math.max(min, startSize + grow));
        target.style[axis === "x" ? "width" : "height"] = `${Math.round(size)}px`;
      };
      const up = () => {
        handle.classList.remove("dragging");
        handle.removeEventListener("pointermove", move);
        handle.removeEventListener("pointerup", up);
        if (onEnd) onEnd();
      };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", up);
    });
  }
