"use strict";
  // ---------- status strip --------------------------------------------------------
  function selectCopyAreaContents(area) {
    const selection = window.getSelection();
    if (!selection || !area) return false;
    const range = document.createRange();
    range.selectNodeContents(area);
    selection.removeAllRanges();
    selection.addRange(range);
    return true;
  }

  function currentCopyArea() {
    const active = document.activeElement instanceof Element ? document.activeElement : null;
    if (active && active.closest("#serial-log-wrap")) return $("serial-log");
    if (active && active.closest("#tab-output")) return $("build-log");
    if (active && active.closest("input, textarea, select, button, [contenteditable='true']")) return null;
    if (copyArea === "output") return $("build-log");
    if (copyArea === "serial") return $("serial-log");
    const selection = window.getSelection();
    if (selection && selection.rangeCount > 0) {
      const node = selection.anchorNode;
      if (node && $("build-log").contains(node)) return $("build-log");
      if (node && $("serial-log").contains(node)) return $("serial-log");
    }
    return null;
  }

  function copyPlainText(text) {
    if (!text) return;
    let copied = false;
    const onCopy = (event) => {
      if (!event.clipboardData) return;
      event.clipboardData.setData("text/plain", text);
      event.preventDefault();
      copied = true;
    };
    document.addEventListener("copy", onCopy);
    try {
      document.execCommand("copy");
    } catch (_) { /* ignore */ }
    document.removeEventListener("copy", onCopy);
    if (!copied && navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(text).catch(() => {});
    }
  }

  document.addEventListener("pointerdown", (event) => {
    const target = event.target instanceof Element ? event.target : null;
    const interactive = target && target.closest("input, textarea, select, button, a, [contenteditable='true']");
    const serialWrap = target && target.closest("#serial-log-wrap");
    const outputWrap = target && target.closest("#tab-output");
    if (!interactive && serialWrap) {
      copyArea = "serial";
      if (document.activeElement !== serialWrap) serialWrap.focus({ preventScroll: true });
    } else if (!interactive && outputWrap) {
      copyArea = "output";
      if (document.activeElement !== outputWrap) outputWrap.focus({ preventScroll: true });
    } else {
      copyArea = "";
    }
  }, true);

  document.addEventListener("keydown", (event) => {
    if (!(event.ctrlKey || event.metaKey) || event.altKey || event.isComposing) return;
    const key = String(event.key || "").toLowerCase();
    if (key !== "a" && key !== "c") return;
    const target = event.target instanceof Element ? event.target : null;
    if (target && target.closest("input, textarea, select, [contenteditable='true']")) return;
    const area = currentCopyArea();
    if (!area) return;
    if (key === "a") {
      event.preventDefault();
      selectCopyAreaContents(area);
      return;
    }
    const selection = window.getSelection();
    const selected = selection && !selection.isCollapsed ? selection.toString() : "";
    const inArea = selection && selection.rangeCount > 0 &&
      (area.contains(selection.anchorNode) || area.contains(selection.focusNode));
    const text = inArea && selected ? selected : (area.innerText || area.textContent || "");
    if (!text) return;
    event.preventDefault();
    copyPlainText(text);
  });

  function renderVersionInfo() {
    const plugin = pluginVersion || "—";
    const agent = agentVersion || (agentVersionMissing ? "— (update Agent)" : "—");
    const text = `Plugin ${plugin} · Agent ${agent}`;
    if ($("version-info")) {
      $("version-info").textContent = text;
      $("version-info").title = text;
    }
    if ($("version-detail")) $("version-detail").textContent = text;
  }

  function renderBuildProblems() {
    const box = $("build-problems");
    if (!box) return;
    box.textContent = "";
    box.classList.toggle("hidden", !buildDiagnostics.length);
    for (const item of buildDiagnostics) {
      const row = document.createElement("div");
      row.className = "build-problem " + (item.severity || "error");
      const where = `${item.display || item.file || ""}:${item.line || 1}${item.column ? ":" + item.column : ""}`;
      row.textContent = `${where}  ${item.severity || "error"}: ${item.message || ""}`;
      row.title = "Open " + where;
      row.addEventListener("click", () => send("ui.openLocation", {
        file: item.file, line: item.line || 1, column: item.column || 1,
      }));
      box.appendChild(row);
    }
  }

  function renderElfChoices(matches) {
    const sel = $("cfg-elf_file");
    if (!sel) return;
    lastElfMatches = Array.isArray(matches) ? matches : [];
    const current = (cfg && cfg.elf_file) || "";
    sel.textContent = "";
    const auto = document.createElement("option");
    auto.value = "";
    auto.textContent = "Auto (first match)";
    sel.appendChild(auto);
    for (const m of lastElfMatches) {
      const opt = document.createElement("option");
      opt.value = m.path || "";
      opt.textContent = m.path || "";
      sel.appendChild(opt);
    }
    sel.value = lastElfMatches.some((m) => m.path === current) ? current : "";
  }

  function updateElf(elf) {
    const el = $("elf-info");
    const matches = (elf && elf.matches) || [];
    lastElf = elf;
    lastElfMatches = matches;
    renderElfChoices(matches);
    syncToolsUi();
    el.title = "";
    if (elf && elf.error) {
      el.textContent = "error: " + elf.error;
      el.className = "mono status error";
      return;
    }
    if (!matches.length) {
      el.textContent = `not found (${(elf && elf.pattern) || (cfg ? cfg.elf_pattern : "")})`;
      el.className = "mono muted";
      return;
    }
    const m = (cfg && cfg.elf_file && matches.find((item) => item.path === cfg.elf_file)) || matches[0];
    const when = m.modifiedMs ? new Date(m.modifiedMs).toLocaleString() : "";
    el.textContent = `${m.path} · ${fmtSize(m.size)}${when ? " · " + when : ""}${matches.length > 1 ? ` (+${matches.length - 1} more)` : ""}`;
    el.title = el.textContent;
    el.className = "mono status ok";
  }

  function updateProbe(probe) {
    const el = $("probe-summary");
    const p = probe || {};
    let text;
    if (p.available === false) text = "unavailable: " + (p.error || "error");
    else text = ((p.raw || "").trim() || "(no output)") + (p.error ? `  [${p.error}]` : "");
    el.textContent = text.replace(/\s*\n\s*/g, " · ");
    el.title = text;
    el.className = "mono" + (p.available === false ? " status error" : "");
    $("btn-probe").textContent = "Detect probe";
    $("btn-probe").disabled = false;
    $("btn-flash-probe").disabled = false;
    $("flash-probe-info").textContent = text.replace(/\s*\n\s*/g, " · ");
    $("flash-probe-info").title = text;
  }

  // ---------- new-project onboarding ----------------------------------------------
  function syncOnboardFields() {
    const backend = $("onb-backend").value;
    for (const el of document.querySelectorAll(".onb-jlink")) el.classList.toggle("hidden", backend !== "jlink");
    for (const el of document.querySelectorAll(".onb-probers")) el.classList.toggle("hidden", backend !== "probe-rs");
  }

  function updateOnboard() {
    const blank = !!detected && detected.cmakeLists === false && !detected.cmakePresetsFile;
    const show = blank && !onboardDismissed;
    $("onboard").classList.toggle("hidden", !show);
    if (show) syncOnboardFields();
  }
