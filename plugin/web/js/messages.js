"use strict";
  // ---------- messages from the plugin --------------------------------------------
  function handleMessage(msg) {
    switch (msg.type) {
      case "version":
        if (msg.pluginVersion) pluginVersion = String(msg.pluginVersion);
        if (Object.prototype.hasOwnProperty.call(msg, "agentVersion")) agentVersion = msg.agentVersion ? String(msg.agentVersion) : "";
        agentVersionMissing = !agentVersion && msg.agentVersionMissing === true;
        renderVersionInfo();
        break;
      case "config":
        cfg = msg.config;
        quickCommands = Array.isArray(cfg.serial_quick_commands)
          ? cfg.serial_quick_commands.map((q) => ({
              name: q.name || "",
              text: q.text || "",
              ending: ["CRLF", "LF", "NONE"].includes(q.ending) ? q.ending : "CRLF",
            }))
          : [];
        quickVisible = cfg.serial_quick_visible !== false;
        renderQuick();
        renderConfig();
        break;
      case "detected": {
        const d = msg.detected || {};
        detected = d;
        const configureNames = (d.presets || []).map((p) => p.name).filter(Boolean);
        const detectedBuildPresets = (d.buildPresets || [])
          .filter((p) => p && p.name)
          .map((p) => ({ ...p, name: String(p.name) }));
        const buildNames = detectedBuildPresets.map((p) => p.name);
        const useBuildProfiles = buildNames.length > 0
          && (buildNames.some((name) => !configureNames.includes(name)) || (configureNames.length === 1 && buildNames.length > 1));
        presets = configureNames;
        buildPresets = useBuildProfiles ? detectedBuildPresets : [];
        profiles = useBuildProfiles ? buildNames : configureNames;
        detectedActive = d.activeProfile || "";
        projectToolchainHints = Array.isArray(d.toolchainHints)
          ? d.toolchainHints.filter((hint) => hint && hint.gcc)
          : [];
        refreshGccOptions();
        if (d.root) rootText = d.root;
        renderConfig();
        updateOnboard();
        $("btn-redetect").disabled = false;
        break;
      }
      case "elf":
        updateElf(msg.elf);
        break;
      case "artifacts":
        updateArtifacts(msg.artifacts || {});
        break;
      case "devices":
        deviceTargets = Array.isArray(msg.devices && msg.devices.targets) ? msg.devices.targets : [];
        probeRsChips = Array.isArray(msg.devices && msg.devices.probeRsChips) ? msg.devices.probeRsChips : [];
        devicePacks = Array.isArray(msg.devices && msg.devices.packs) ? msg.devices.packs : [];
        deviceJlinkDefaults = (msg.devices && msg.devices.jlinkDefaults && typeof msg.devices.jlinkDefaults === "object") ? msg.devices.jlinkDefaults : {};
        deviceWarnings = Array.isArray(msg.devices && msg.devices.warnings) ? msg.devices.warnings : [];
        renderDeviceOptions();
        break;
      case "templates":
        templates = Array.isArray(msg.templates) ? msg.templates : [];
        templateWarnings = Array.isArray(msg.warnings) ? msg.warnings : (msg.error ? [msg.error] : []);
        $("btn-template-refresh").disabled = false;
        fillOnbTemplateOptions();
        break;
      case "scaffold":
        if (msg.ok) {
          $("onboard").classList.add("hidden");
          toast(`Created minimal project: ${(msg.files || []).join(", ")}`);
        }
        break;
      case "probe":
        updateProbe(msg.probe);
        break;
      case "jobs":
        running = msg.active ? (msg.jobs || []).find((j) => j.jobId === msg.active) || null : null;
        busy = !!running;
        updateJobButtons();
        break;
      case "starting":
        busy = true;
        buildDiagnostics = [];
        renderBuildProblems();
        setJobStatus(`${msg.label || msg.kind} starting…`, "muted");
        appendBuildLog(`\n── ${msg.label || msg.kind} ──\n`);
        updateJobButtons();
        break;
      case "diagnostic":
        if (msg.item) {
          buildDiagnostics.push(msg.item);
          if (buildDiagnostics.length > 200) buildDiagnostics.splice(0, buildDiagnostics.length - 200);
          renderBuildProblems();
        }
        break;
      case "job":
        if (msg.status === "running") {
          running = { jobId: msg.jobId, kind: msg.kind, label: msg.label };
          busy = true;
          setJobStatus(`${msg.label} running…`, "muted");
          updateJobButtons();
        } else if (msg.status === "exit") {
          const label = (running && running.label) || msg.kind || "Task";
          running = null;
          busy = false;
          if (msg.cancelled) {
            setJobStatus(`${label}: cancelled`, "muted");
            appendBuildLog(`\n── ${label} cancelled ──\n`);
          } else if (msg.success) {
            setJobStatus(`${label}: finished`, "ok");
            appendBuildLog(`\n── ${label} finished OK ──\n`);
          } else {
            const why = msg.error || (msg.code != null ? `exit code ${msg.code}` : "failed");
            setJobStatus(`${label}: failed (${why})`, "error");
            appendBuildLog(`\n── ${label} failed (${why}) ──\n`);
          }
          updateJobButtons();
        }
        break;
      case "log":
        appendBuildLog(msg.text || "");
        break;
      case "toolchain":
        if (msg.ok) {
          const r = msg.result || {};
          const line = (name, t) => name + ": " + (t && t.available ? (t.version || "available") : "not found (" + ((t && t.error) || "unavailable") + ")");
          const cmakeOk = !!(r.cmake && r.cmake.available);
          const ninjaOk = !!(r.ninja && r.ninja.available);
          const armReady = r.armReady != null ? !!r.armReady : !!(r.armGcc && r.armGcc.available && cmakeOk && ninjaOk);
          const riscvReady = r.riscvReady != null ? !!r.riscvReady : !!(r.riscvGcc && r.riscvGcc.available && cmakeOk && ninjaOk);
          const armGdbOk = !!(r.gdb && r.gdb.available);
          const riscvGdbOk = !!(r.riscvGdb && r.riscvGdb.available);
          const toolchains = Array.isArray(r.toolchains) ? r.toolchains : [];
          detectedToolchains = toolchains;
          refreshGccOptions();
          const families = [...new Set(toolchains.map((t) => t.family).filter(Boolean))];
          const familyHint = families.length > 1 && (!cfg || (cfg.toolchain_family || "auto") === "auto")
            ? "Multiple toolchains detected (ARM/RISC-V): select one in Config → Build → Toolchain family, or pick a specific GCC from the candidates."
            : "";
          const candidateLines = toolchains.length
            ? ["", "Detected toolchain candidates:", ...toolchains.map((t) => `  [${t.family || "?"}] ${t.gcc || "(no gcc)"}${t.gdb ? "  +  " + t.gdb : ""}`)]
            : [];
          toolchainOut = [
            line("arm-none-eabi-gcc", r.armGcc), line("RISC-V GCC", r.riscvGcc),
            line("cmake", r.cmake), line("ninja", r.ninja),
            line("arm-none-eabi-gdb", r.gdb), line("RISC-V GDB", r.riscvGdb),
            line("probe-rs", r.probeRs), line("JLinkGDBServer", r.jlinkGdbserver),
            line("cppcheck", r.cppcheck), line("clang-tidy", r.clangTidy),
            armReady ? "ARM (Cortex-M) toolchain ready." : "",
            riscvReady ? "RISC-V toolchain ready." : "",
            !armReady && !riscvReady ? "Core build toolchain incomplete (need ARM or RISC-V GCC + cmake + ninja)." : "",
            armGdbOk || riscvGdbOk ? "" : "ARM/RISC-V GDB not found on PATH (configure GDB program in Config).",
            r.probeRs && r.probeRs.available ? "" : "probe-rs not found on PATH (configure probe-rs program in Config for probe-rs debugging/flashing).",
            r.jlinkGdbserver && r.jlinkGdbserver.available ? "" : "JLinkGDBServer not found (configure J-Link GDB Server path in Config for J-Link debugging).",
            familyHint,
            ...candidateLines
          ].filter((v, i, a) => v !== "" || (i > 0 && a[i - 1] !== "")).join("\n");
        } else {
          toolchainOut = "Error: " + (msg.error || "toolchain detection failed");
        }
        $("toolchain-out").textContent = toolchainOut;
        break;
      case "ports":
        lastPorts = msg.ports || [];
        renderPortOptions(lastPorts, cfg ? cfg.serial_port : "");
        if (msg.error) {
          $("serial-status").textContent = "Port enumeration failed: " + msg.error;
          $("serial-status").className = "status error";
        }
        break;
      case "serial":
        markSerialFast(500);
        feedSerialText(msg.text || "", msg.ts);
        break;
      case "serialLog":
        loadSerialSnapshot(msg.text || "");
        break;
      case "serialStatus":
        if (msg.connected) {
          const framing = msg.framing || serialFramingLabel();
          setSerialConnected(true, `Connected ${msg.port || ""} @ ${msg.baud || ""} ${framing}`.replace(/\s+/g, " ").trim());
          if (Array.isArray(msg.warnings) && msg.warnings.length) {
            toast("Serial port opened, but some control lines could not be applied: " + msg.warnings.join("; "), true);
          }
        } else {
          const err = msg.error;
          const wasConnected = serialConnected;
          setSerialConnected(false, err ? `Error: ${err}` : "Not connected");
          if (err) {
            $("serial-status").className = "status error";
            toast(err, true);
            if (wasConnected || cfg && cfg.serial_auto_reconnect) scheduleSerialReconnect(err);
          } else {
            clearReconnectTimer();
            serialReconnectAttempts = 0;
          }
        }
        break;
      case "memoryReport": {
        const button = $("btn-memory-analyze");
        if (button) button.disabled = false;
        if (msg.report) {
          memoryReport = msg.report;
          renderMemoryReport(memoryReport);
        }
        break;
      }
      case "debugState":
        debugState = msg.state || "idle";
        if (debugState === "running" || debugState === "exited" || debugState === "idle") debugStop = null;
        if (debugState === "starting") {
          debugStop = null;
          debugFrames = [];
          debugVariables = [];
          debugRegisters = [];
          debugBreakpoints = [];
          debugWatchResults = [];
          bpEditing = null;
          debugConsoleText = "";
          $("mem-output").textContent = "";
          $("disasm-output").textContent = "";
        }
        renderDebug();
        break;
      case "debugStopped":
        debugStop = msg.stop || null;
        debugState = "stopped";
        if (debugStop && debugStop.addr) $("disasm-start").value = debugStop.addr;
        renderDebug();
        activateTab("debug");
        break;
      case "debugStack":
        debugFrames = msg.frames || [];
        renderStack();
        break;
      case "debugVariables":
        debugVariables = msg.variables || [];
        renderVariables();
        break;
      case "debugRegisters":
        debugRegisters = msg.registers || [];
        renderRegisters();
        break;
      case "debugBreakpoints":
        debugBreakpoints = msg.breakpoints || [];
        renderBreakpoints();
        break;
      case "debugWatch":
        debugWatchResults = Array.isArray(msg.results) ? msg.results : [];
        renderWatch();
        break;
      case "debugMemory":
        $("mem-output").textContent = formatMemory(msg.memory || {});
        break;
      case "debugDisassembly":
        $("disasm-output").textContent = formatDisassembly(msg.instructions || []);
        break;
      case "debugConsole":
        appendDebugConsole(msg.text || "");
        break;
      case "debugError":
        appendDebugConsole(`\n[error] ${msg.msg || "debugger error"}\n`);
        toast(msg.msg || "debugger error", true);
        break;
      case "debugSnapshot":
        debugState = msg.state || "idle";
        debugStop = msg.stop || null;
        debugFrames = msg.frames || [];
        debugVariables = msg.variables || [];
        debugRegisters = msg.registers || [];
        debugBreakpoints = msg.breakpoints || [];
        debugWatchResults = Array.isArray(msg.watchResults) ? msg.watchResults : [];
        debugFrames = Array.isArray(debugFrames) ? debugFrames : [];
        debugVariables = Array.isArray(debugVariables) ? debugVariables : [];
        debugRegisters = Array.isArray(debugRegisters) ? debugRegisters : [];
        debugBreakpoints = Array.isArray(debugBreakpoints) ? debugBreakpoints : [];
        debugConsoleText = msg.console || "";
        renderDebug();
        break;
      case "notice":
        toast(msg.message || "");
        break;
      case "activateTab":
        if (typeof msg.tab === "string") activateTab(msg.tab);
        break;
      case "loading":
        if (msg.active) {
          setJobStatus(msg.message || "Loading project configuration…", "muted");
        } else if (String(($("job-status") || {}).textContent || "").includes("Loading")) {
          setJobStatus("ready", "muted");
        }
        break;
      case "agent":
        if (msg.pluginVersion) pluginVersion = String(msg.pluginVersion);
        if (msg.running === false) {
          $("agent-status").textContent = msg.message || "Agent stopped";
          $("agent-status").className = "status error";
          busy = false; running = null; updateJobButtons();
          setSerialConnected(false, "Agent stopped");
        } else {
          $("agent-status").textContent = "Agent running";
          $("agent-status").className = "status muted";
          $("agent-banner").hidden = true;
        }
        renderVersionInfo();
        break;
      case "fatal":
        $("agent-status").textContent = "Agent unavailable";
        $("agent-status").className = "status error";
        $("agent-banner-text").textContent = msg.message || "Agent unavailable";
        $("agent-banner").hidden = false;
        toast(msg.message || "Agent unavailable", true, 30000);
        break;
      case "error":
        toast(msg.message || "Error", true);
        if (JOB_OPS.has(msg.op) || ["flash", "configure", "build", "rebuild", "clean", "menuconfig", "build_flash", "job.start"].includes(msg.op)) {
          appendBuildLog(`\n[error] ${msg.message || "error"}\n`);
          if (busy && !running) { busy = false; updateJobButtons(); setJobStatus("failed to start", "error"); }
        }
        if (String(msg.op || "").startsWith("serial")) {
          $("serial-status").textContent = msg.message || "serial error";
          $("serial-status").className = "status error";
        }
        if (msg.op === "probe.refresh") {
          updateProbe({ available: false, error: msg.message || "probe detection failed" });
        }
        if (msg.op === "memory.analyze") {
          const button = $("btn-memory-analyze");
          if (button) button.disabled = false;
          const box = $("memory-report");
          if (box) {
            box.textContent = "";
            const line = document.createElement("p");
            line.className = "hint";
            line.style.color = "#e5534b";
            line.textContent = msg.message || "memory analysis failed";
            box.appendChild(line);
          }
        }
        break;
      default:
        break;
    }
  }
