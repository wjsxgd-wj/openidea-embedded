"use strict";
  // ---------- configuration pane ------------------------------------------------
  function syncToolbar() {
    fillPresetSelect($("preset-quick"), cfg ? cfg.preset : "");
    const hasMenuconfig = !!(cfg && cfg.menuconfig_cmd && cfg.menuconfig_cmd.trim());
    $("btn-menuconfig").hidden = !hasMenuconfig;
    syncToolsUi();
  }

  function currentElfLabel() {
    if (cfg && cfg.elf_file) return cfg.elf_file;
    if (lastElf && Array.isArray(lastElf.matches) && lastElf.matches.length) {
      const preferred = lastElf.matches.find((item) => item.path === (cfg && cfg.elf_file)) || lastElf.matches[0];
      return preferred.path || "";
    }
    return "";
  }

  function syncToolsUi() {
    const elf = currentElfLabel();
    const hint = $("memory-elf-hint");
    if (hint) {
      const pattern = cfg && cfg.elf_pattern ? ` (pattern ${cfg.elf_pattern})` : "";
      hint.textContent = elf ? `Current ELF: ${elf}` : `No ELF found${pattern}; build first or set the ELF pattern on the Build tab`;
      hint.title = elf || pattern;
    }
    const input = $("cfg-analyze_cmd");
    const button = $("btn-analyze-run");
    const analyzeHint = $("analyze-hint");
    if (!input || !button || !analyzeHint) return;
    const hasCommand = !!input.value.trim();
    button.hidden = !hasCommand;
    button.disabled = busy || !hasCommand;
    analyzeHint.textContent = hasCommand ? "" : "Fill in an Analyze command to show the Run button";
  }

  function memKindLabel(kind) {
    if (kind === "flash+ram") return "Flash+RAM";
    if (kind === "ram") return "RAM";
    if (kind === "flash") return "Flash";
    return kind || "";
  }

  function renderMemoryReport(report) {
    const box = $("memory-report");
    if (!box) return;
    box.textContent = "";
    if (!report) {
      const placeholder = document.createElement("p");
      placeholder.className = "hint";
      placeholder.textContent = "Click Analyze current ELF to inspect Flash/RAM usage, section sizes and largest symbols; the ELF is parsed directly with no project script or external size/nm tool.";
      box.appendChild(placeholder);
      return;
    }
    const summary = report.summary || {};
    const cards = document.createElement("div");
    cards.className = "mem-summary";
    const addCard = (label, value, title) => {
      const card = document.createElement("div");
      card.className = "mem-card";
      if (title) card.title = title;
      const key = document.createElement("div");
      key.className = "k";
      key.textContent = label;
      const val = document.createElement("div");
      val.className = "v";
      val.textContent = value;
      card.append(key, val);
      cards.appendChild(card);
    };
    addCard("Flash / ROM image", fmtSize(summary.flash ?? 0), "Allocated non-NOBITS sections; includes .data initializer");
    addCard("RAM", fmtSize(summary.ram ?? 0), "Writable sections + NOBITS (.data + .bss)");
    addCard(".text + .rodata", fmtSize(summary.text ?? 0));
    addCard(".data", fmtSize(summary.data ?? 0));
    addCard(".bss", fmtSize(summary.bss ?? 0));
    addCard("Sections", String(summary.sectionCount ?? 0));
    box.appendChild(cards);
    const meta = document.createElement("div");
    meta.className = "mem-note";
    meta.textContent = `${report.path || ""} · ${report.class || ""} ${report.endian || ""}-endian · entry ${report.entry || ""}`;
    box.appendChild(meta);
    const sections = Array.isArray(report.sections) ? report.sections : [];
    if (sections.length) {
      const title = document.createElement("div");
      title.className = "mem-section-title";
      title.textContent = "Sections";
      box.appendChild(title);
      const table = document.createElement("div");
      table.className = "mem-table";
      const head = document.createElement("div");
      head.className = "mem-row head";
      ["Section", "Kind", "Size", "Address", "Share"].forEach((text, index) => {
        const cell = document.createElement("span");
        cell.textContent = text;
        if (index === 2) cell.className = "num";
        head.appendChild(cell);
      });
      table.appendChild(head);
      const maxSize = Math.max(1, ...sections.map((item) => Number(item.size) || 0));
      for (const section of sections) {
        const row = document.createElement("div");
        row.className = "mem-row";
        const name = document.createElement("span");
        name.className = "mem-name";
        name.textContent = section.name || "";
        name.title = `${section.name || ""} ${section.flags || ""}`;
        const kind = document.createElement("span");
        kind.textContent = memKindLabel(section.kind);
        const size = document.createElement("span");
        size.className = "num";
        size.textContent = fmtSize(section.size || 0);
        size.title = `${section.size || 0} bytes`;
        const addr = document.createElement("span");
        addr.textContent = section.address || "";
        addr.title = `${section.flags || ""}`;
        const barWrap = document.createElement("span");
        barWrap.className = "mem-bar-track";
        const bar = document.createElement("span");
        bar.className = "mem-bar-fill " + (section.kind === "ram" ? "ram" : "flash");
        bar.style.display = "block";
        bar.style.width = Math.max(2, Math.round(100 * (Number(section.size) || 0) / maxSize)) + "%";
        barWrap.appendChild(bar);
        row.append(name, kind, size, addr, barWrap);
        table.appendChild(row);
      }
      box.appendChild(table);
    }
    const symbols = Array.isArray(report.symbols) ? report.symbols : [];
    if (symbols.length) {
      const title = document.createElement("div");
      title.className = "mem-section-title";
      title.textContent = `Largest symbols (top ${Math.min(symbols.length, 25)})`;
      box.appendChild(title);
      const table = document.createElement("div");
      table.className = "mem-table";
      const head = document.createElement("div");
      head.className = "mem-row sym head";
      ["Symbol", "Section", "Size", "Address", "Share"].forEach((text, index) => {
        const cell = document.createElement("span");
        cell.textContent = text;
        if (index === 2) cell.className = "num";
        head.appendChild(cell);
      });
      table.appendChild(head);
      const visible = symbols.slice(0, 25);
      const maxSize = Math.max(1, ...visible.map((item) => Number(item.size) || 0));
      for (const symbol of visible) {
        const row = document.createElement("div");
        row.className = "mem-row sym";
        const name = document.createElement("span");
        name.className = "mem-name";
        name.textContent = symbol.name || "";
        name.title = symbol.name || "";
        const section = document.createElement("span");
        section.textContent = symbol.section || "";
        const size = document.createElement("span");
        size.className = "num";
        size.textContent = fmtSize(symbol.size || 0);
        size.title = `${symbol.size || 0} bytes`;
        const addr = document.createElement("span");
        addr.textContent = symbol.address || "";
        const barWrap = document.createElement("span");
        barWrap.className = "mem-bar-track";
        const bar = document.createElement("span");
        bar.className = "mem-bar-fill " + (symbol.kind === "ram" ? "ram" : "flash");
        bar.style.display = "block";
        bar.style.width = Math.max(2, Math.round(100 * (Number(symbol.size) || 0) / maxSize)) + "%";
        barWrap.appendChild(bar);
        row.append(name, section, size, addr, barWrap);
        table.appendChild(row);
      }
      box.appendChild(table);
    }
  }

  function defaultUi() {
    if (!cfg) return;
    const sel = ($("cfg-preset").value || "").trim() || cfg.preset;
    const isDefault = !!(sel && sel === cfg.default_preset);
    $("default-info").textContent = "Default preset: " + (cfg.default_preset || "(not set)") + (isDefault ? "  ★ current" : "");
    $("btn-default").disabled = !sel || isDefault;
    $("btn-default").textContent = isDefault ? "★ Is default" : "☆ Set default";
  }

  function syncDebugFields() {
    const backend = $("cfg-debug_backend").value;
    for (const el of document.querySelectorAll("#tab-config [data-backend]")) {
      el.style.display = el.dataset.backend === backend ? "" : "none";
    }
  }

  function hasProjectMetadata() {
    const mcu = detected && detected.mcuTools;
    return !!(mcu && typeof mcu === "object" && mcu.present !== false);
  }

  function syncMetadataButton() {
    const btn = $("btn-apply-metadata");
    if (!btn) return;
    const available = hasProjectMetadata();
    btn.disabled = !available;
    btn.title = available
      ? "Apply debug/flash/target defaults from project mcu-tools.toml (overwrites matching Config fields)"
      : "No mcu-tools.toml metadata found in this project";
  }

  function metadataProtocol() {
    if (!hasProjectMetadata()) return "";
    const raw = detected.mcuTools.debugProtocol;
    const value = String(raw || "").trim().toLowerCase();
    if (value === "cjtag" || value === "cjt") return "cjtag";
    if (value === "jtag") return "jtag";
    if (value === "swd") return "swd";
    return "";
  }

  function protocolLabel(value) {
    const text = String(value || "").trim().toLowerCase();
    return text === "cjtag" ? "cJTAG" : text.toUpperCase();
  }

  function renderProtocolHint() {
    const meta = metadataProtocol();
    const current = String(cfg && cfg.debug_protocol || "").trim().toLowerCase();
    const mismatch = !!(meta && current && meta !== current);
    const metaLabel = protocolLabel(meta);
    const currentLabel = protocolLabel(current);
    const text = !meta ? "" : mismatch
      ? `Project mcu-tools.toml specifies ${metaLabel}, but Config uses ${currentLabel}. Change Config → Debug → Protocol to ${metaLabel} before flashing.`
      : `Project mcu-tools.toml protocol: ${metaLabel} (matches Config).`;
    for (const id of ["protocol-hint", "flash-protocol-hint"]) {
      const el = $(id);
      if (!el) continue;
      el.textContent = text;
      el.style.color = mismatch ? "#d29922" : "";
      el.style.display = text ? "" : "none";
    }
  }

  function syncFlashFields() {
    const method = $("cfg-flash_backend").value;
    $("flash-cmd-field").style.display = method === "command" ? "" : "none";
  }

  function syncToolchainSummary() {
    const el = $("toolchain-summary");
    if (!el || !cfg) return;
    const family = cfg.toolchain_family || "auto";
    const gcc = String(cfg.toolchain_gcc || "").trim() || "(auto / not detected)";
    const gdb = String(cfg.gdb_path || "").trim() || "(default)";
    const flash = cfg.flash_backend || "command";
    el.textContent = `Effective: Toolchain=${family} · GCC=${gcc} · GDB=${gdb} · Flash≈${flash}`;
    el.title = el.textContent;
  }

  function refreshGccOptions() {
    fillDatalist("gcc-options", [
      ...detectedToolchains.map((t) => t && t.gcc ? t.gcc : ""),
      ...projectToolchainHints.map((h) => h && h.gcc ? h.gcc : ""),
    ]);
  }

  function applyToolchainHint(hint) {
    if (!cfg || !hint || !hint.gcc) return;
    const next = collectConfig();
    next.toolchain_family = hint.family === "arm" || hint.family === "riscv" ? hint.family : "custom";
    next.toolchain_gcc = hint.gcc;
    if (hint.gdb) next.gdb_path = hint.gdb;
    cfg = next;
    send("config.save", { config: next });
    renderConfig();
    toast(`Applied project toolchain hint: ${hint.gcc}`);
  }

  function renderToolchainHints() {
    const box = $("project-toolchain-hints");
    if (!box) return;
    box.textContent = "";
    if (!projectToolchainHints.length) return;
    const intro = document.createElement("span");
    intro.textContent = "Project toolchain hints (suggestions only; not executed automatically): ";
    box.appendChild(intro);
    projectToolchainHints.forEach((hint) => {
      if (!hint || !hint.gcc) return;
      const button = document.createElement("button");
      button.type = "button";
      button.className = "small project-toolchain-hint";
      button.textContent = `Use ${hint.family || "?"}: ${hint.gcc}${hint.gdb ? " (+ " + hint.gdb + ")" : ""}`;
      button.title = "Explicitly apply this resolved GCC/GDB path to Config; it is not run until you build or debug.";
      button.addEventListener("click", () => applyToolchainHint(hint));
      box.appendChild(button);
    });
  }

  function targetSummary(t) {
    const flashCount = Array.isArray(t.flashRegions) ? t.flashRegions.length : 0;
    const ramCount = Array.isArray(t.ramRegions) ? t.ramRegions.length : 0;
    const flash = t.flashStart && t.flashSize != null
      ? `Flash ${t.flashStart} ${fmtSize(t.flashSize)}${flashCount > 1 ? ` (+${flashCount - 1} region${flashCount > 2 ? "s" : ""})` : ""}`
      : "";
    const ram = t.ramStart && t.ramSize != null
      ? `RAM ${t.ramStart} ${fmtSize(t.ramSize)}${ramCount > 1 ? ` (+${ramCount - 1} region${ramCount > 2 ? "s" : ""})` : ""}`
      : "";
    const tool = t.jlinkDevice && t.jlinkDevice !== t.name ? `J-Link ${t.jlinkDevice}` : "";
    return [t.name || "(unnamed)", t.core || "", flash, ram, tool].filter(Boolean).join(" · ");
  }

  function fillTargetSelect(sel, placeholder) {
    const previous = sel.value;
    sel.textContent = "";
    const custom = document.createElement("option");
    custom.value = "";
    custom.textContent = placeholder;
    sel.appendChild(custom);
    deviceTargets.forEach((target, index) => {
      const option = document.createElement("option");
      option.value = String(index);
      option.textContent = targetSummary(target);
      sel.appendChild(option);
    });
    if ([...sel.options].some((option) => option.value === previous)) sel.value = previous;
    else sel.value = "";
  }

  function fillDatalist(id, names) {
    const list = $(id);
    if (!list) return;
    list.textContent = "";
    const seen = new Set();
    for (const name of names) {
      const clean = String(name || "").trim();
      const key = clean.toLowerCase();
      if (!clean || seen.has(key)) continue;
      seen.add(key);
      const option = document.createElement("option");
      option.value = clean;
      list.appendChild(option);
    }
  }

  function syncConfigTargetInput() {
    const input = $("cfg-target-select");
    if (!input || !cfg) return;
    const stored = String(cfg.target_profile || "").trim();
    const jlink = String(cfg.jlink_device || "").trim();
    const chip = String(cfg.probe_rs_chip || "").trim();
    const matchesTarget = (target) =>
      String(target.jlinkDevice || target.name || "").trim() === jlink &&
      String(target.probeRsChip || target.name || "").trim() === chip;
    if (stored) {
      const byName = deviceTargets.find((target) =>
        String(target.name || "").trim().toLowerCase() === stored.toLowerCase()
      );
      if (byName && matchesTarget(byName)) {
        input.value = byName.name || stored;
        return;
      }
      if (!byName && (stored === jlink || stored === chip || (!jlink && !chip))) {
        input.value = stored;
        return;
      }
    }
    const matched = deviceTargets.find(matchesTarget);
    input.value = matched ? (matched.name || "") : (jlink || chip);
  }

  function renderDeviceOptions() {
    fillTargetSelect($("onb-target"), "Custom / manual layout");
    const targetNames = deviceTargets.map((target) => target.name || "").filter(Boolean);
    const targetAliases = deviceTargets.flatMap((target) => [target.jlinkDevice, target.probeRsChip]).filter(Boolean);
    const recentTargets = recentValues([cfg && cfg.target_profile, ...((cfg && cfg.target_history) || [])]);
    fillDatalist("target-profiles", [...recentTargets, ...targetNames, ...targetAliases, ...probeRsChips]);
    fillDatalist("jlink-devices", [...recentTargets, ...targetNames]);
    fillDatalist("probe-chips", [...recentTargets, ...targetNames, ...probeRsChips]);
    syncConfigTargetInput();
    const warnings = deviceWarnings.filter(Boolean);
    const packNames = devicePacks.map((pack) => pack.name || pack.id || "").filter(Boolean);
    $("device-info").textContent = `${deviceTargets.length} target profile(s)` +
      (probeRsChips.length ? `, ${probeRsChips.length} probe-rs chip(s)` : "") +
      (packNames.length ? ` · target packs: ${packNames.join(", ")}` : " · target packs: none loaded") +
      (warnings.length ? ` · ${warnings.length} warning(s)` : "");
    $("device-info").title = devicePacks
      .map((pack) => `${pack.name || pack.id} (${pack.variantCount || 0} variants): ${pack.dir}`)
      .join("\n");
    $("device-warnings").textContent = warnings.join("\n");
  }

  function findConfigTarget(value) {
    const needle = String(value || "").trim().toLowerCase();
    if (!needle) return null;
    return deviceTargets.find((target) =>
      [target.name, target.jlinkDevice, target.probeRsChip].some(
        (candidate) => String(candidate || "").trim().toLowerCase() === needle
      )
    ) || null;
  }

  function applyTargetToConfig() {
    if (!cfg) return;
    const value = $("cfg-target-select").value.trim();
    const next = collectConfig();
    if (!value) {
      next.target_profile = "";
      cfg = next;
      send("config.save", { config: next });
      renderConfig();
      return;
    }
    const target = findConfigTarget(value);
    if (target) {
      next.target_profile = target.name || value;
      next.jlink_device = target.jlinkDevice || target.name || "";
      next.probe_rs_chip = target.probeRsChip || target.name || "";
      if (target.yamlPath) next.probe_rs_chip_yaml = target.yamlPath;
      else if (target.source === "builtin" || target.source === "pack") next.probe_rs_chip_yaml = "";
    } else {
      next.target_profile = value;
      next.jlink_device = value;
      next.probe_rs_chip = value;
    }
    next.target_history = rememberRecent(next.target_history, next.target_profile);
    cfg = next;
    send("config.save", { config: next });
    renderDeviceOptions();
    renderConfig();
  }

  function probeChipForJlink(jlink) {
    const value = String(jlink || "").trim();
    if (!value) return "";
    const defaults = deviceJlinkDefaults || {};
    const key = Object.keys(defaults).find((name) => name.toLowerCase() === value.toLowerCase());
    if (key && defaults[key]) return defaults[key];
    const chips = [];
    for (const target of deviceTargets) {
      const jt = target.jlinkDevice || target.name || "";
      if (jt.toLowerCase() !== value.toLowerCase()) continue;
      const chip = target.probeRsChip || target.name || "";
      if (chip && !chips.some((existing) => existing.toLowerCase() === chip.toLowerCase())) {
        chips.push(chip);
      }
    }
    return chips.length === 1 ? chips[0] : "";
  }

  function templateCoreId(core) {
    return typeof core === "string" ? core : (core && core.id) || "";
  }

  function templateCoreLabel(core) {
    return typeof core === "string" ? core : (core && (core.label || core.id)) || "";
  }

  function selectedTemplate() {
    const id = ($("onb-template") && $("onb-template").value) || "";
    return templates.find((template) => template.id === id) || null;
  }

  function selectOnbCore(coreId) {
    const needle = String(coreId || "").trim().toLowerCase();
    if (!needle) return false;
    const match = [...$("onb-core").options].find((option) => option.value.toLowerCase() === needle);
    if (!match) return false;
    $("onb-core").value = match.value;
    return true;
  }

  function fillOnbCoreOptions(preferredCore) {
    const sel = $("onb-core");
    const previous = String(preferredCore || sel.value || "").toLowerCase();
    sel.textContent = "";
    const template = selectedTemplate();
    if (!template) {
      const option = document.createElement("option");
      option.value = "";
      option.textContent = "(no template)";
      sel.appendChild(option);
      return;
    }
    for (const core of template.cores || []) {
      const id = templateCoreId(core);
      if (!id) continue;
      const option = document.createElement("option");
      option.value = id;
      option.textContent = templateCoreLabel(core) || id;
      sel.appendChild(option);
    }
    const ids = [...sel.options].map((option) => option.value);
    const chosen = ids.find((id) => id.toLowerCase() === previous) ||
      ids.find((id) => id.toLowerCase() === String(template.defaultCore || "").toLowerCase()) ||
      ids[0] || "";
    if (chosen) sel.value = chosen;
  }

  function updateOnbTemplateInfo() {
    const info = $("onb-template-info");
    if (!info) return;
    const template = selectedTemplate();
    const create = $("btn-onboard-create");
    const warnings = templateWarnings.filter(Boolean);
    if (!template) {
      info.textContent = warnings.length
        ? warnings.join(" · ")
        : "No template packs loaded: put template directories in templates/ (next to the Agent executable, in the user directory, or OPENIDEA_EMBEDDED_TEMPLATE_DIRS), then click Refresh.";
      info.style.color = "#d29922";
      if (create) create.disabled = true;
      return;
    }
    const parts = [template.description || "", `Template dir: ${template.dir || "(unknown)"}`];
    if (warnings.length) parts.push(...warnings);
    info.textContent = parts.filter(Boolean).join(" · ");
    info.title = info.textContent;
    info.style.color = warnings.length ? "#d29922" : "";
    if (create) create.disabled = false;
  }

  function fillOnbTemplateOptions(preferredId) {
    const sel = $("onb-template");
    if (!sel) return;
    const previous = preferredId || sel.value;
    sel.textContent = "";
    if (!templates.length) {
      const option = document.createElement("option");
      option.value = "";
      option.textContent = "(no template packs loaded)";
      sel.appendChild(option);
      fillOnbCoreOptions();
      updateOnbTemplateInfo();
      return;
    }
    for (const template of templates) {
      const option = document.createElement("option");
      option.value = template.id || "";
      option.textContent = template.name || template.id || "";
      if (template.description) option.title = template.description;
      sel.appendChild(option);
    }
    if (preferredId && templates.some((template) => template.id === preferredId)) sel.value = preferredId;
    else if (previous && templates.some((template) => template.id === previous)) sel.value = previous;
    else sel.value = templates[0].id || "";
    fillOnbCoreOptions();
    updateOnbTemplateInfo();
  }

  function findTemplateForCore(core) {
    const needle = String(core || "").trim().toLowerCase();
    if (!needle) return null;
    const exact = templates.find((template) =>
      (template.cores || []).some((item) => templateCoreId(item).toLowerCase() === needle));
    if (exact) return exact;
    if (needle.startsWith("riscv") || needle.startsWith("rv")) {
      return templates.find((template) => template.coreFamily === "riscv") || null;
    }
    if (needle.startsWith("cortex") || needle.startsWith("arm")) {
      return templates.find((template) => template.coreFamily === "arm") || null;
    }
    return templates.find((template) => template.coreFamily === needle) || null;
  }

  function applyTargetToOnboard() {
    const index = parseInt($("onb-target").value, 10);
    const target = Number.isFinite(index) ? deviceTargets[index] : null;
    if (!target) return;
    const template = findTemplateForCore(target.core);
    if (template) {
      $("onb-template").value = template.id;
      fillOnbCoreOptions();
      selectOnbCore(target.core);
      updateOnbTemplateInfo();
    } else if (target.core) {
      selectOnbCore(target.core);
    }
    if (target.name) {
      $("onb-device").value = target.jlinkDevice || target.name;
      $("onb-chip").value = target.probeRsChip || target.name;
    }
    const hex = (value) => "0x" + Number(value).toString(16).toUpperCase().padStart(8, "0");
    if (target.flashStart) $("onb-flash-start").value = target.flashStart;
    if (target.flashSize != null) $("onb-flash-size").value = hex(target.flashSize);
    if (target.ramStart) $("onb-ram-start").value = target.ramStart;
    if (target.ramSize != null) $("onb-ram-size").value = hex(target.ramSize);
  }

  function updateArtifacts(artifacts) {
    lastArtifacts = Array.isArray(artifacts && artifacts.matches) ? artifacts.matches : [];
    const select = $("cfg-flash_file_select");
    const current = cfg ? (cfg.flash_file || "") : "";
    select.textContent = "";
    const auto = document.createElement("option");
    auto.value = "";
    auto.textContent = lastArtifacts.length ? "Auto / custom path below" : "Auto (no artifacts found yet)";
    select.appendChild(auto);
    const list = $("flash-artifacts");
    list.textContent = "";
    for (const item of lastArtifacts) {
      const path = item.path || "";
      if (!path) continue;
      const option = document.createElement("option");
      option.value = path;
      option.textContent = path;
      select.appendChild(option);
      const entry = document.createElement("option");
      entry.value = path;
      list.appendChild(entry);
    }
    select.value = lastArtifacts.some((item) => item.path === current) ? current : "";
  }

  function renderConfig() {
    if (!cfg) return;
    fillPresetOptions(cfg.preset);
    renderSavedPresets();
    if (document.activeElement !== $("cfg-preset")) $("cfg-preset").value = cfg.preset || "";
    for (const key of TEXT_FIELDS) {
      const el = $("cfg-" + key);
      if (el && document.activeElement !== el) el.value = cfg[key] || "";
    }
    syncConfigTargetInput();
    for (const key of NUM_FIELDS) {
      const el = $("cfg-" + key);
      if (el && document.activeElement !== el) el.value = cfg[key] != null ? cfg[key] : "";
    }
    for (const key of SELECT_FIELDS) {
      const el = $("cfg-" + key);
      if (el) el.value = cfg[key] || el.options[0].value;
    }
    for (const key of CHECK_FIELDS) {
      const el = $("cfg-" + key);
      if (el) el.checked = !!cfg[key];
    }
    syncDebugFields();
    renderProtocolHint();
    syncMetadataButton();
    syncFlashFields();
    syncToolchainSummary();
    renderToolchainHints();
    syncToolsUi();
    defaultUi();
    const compileCommands = detected && Array.isArray(detected.compileCommands) ? detected.compileCommands : [];
    const infoParts = [];
    if (detected && detected.root) infoParts.push(`Root: ${detected.root}`);
    const configureNames = presets.length ? presets.join(", ") : "none";
    if (buildPresets.length) {
      const activeNote = detectedActive ? `, active configure preset ${detectedActive}` : "";
      const buildNames = buildPresets.map((preset) => preset.name).filter(Boolean);
      infoParts.push(`Configure presets: ${configureNames}${activeNote} · Build presets (${buildNames.length}): ${buildNames.join(", ")}`);
    } else {
      infoParts.push(presets.length
        ? `Detected ${presets.length} preset${presets.length === 1 ? "" : "s"}${detectedActive ? ", active " + detectedActive : ""}`
        : "No CMake presets detected (using the generic CMake command template; editable)");
    }
    if (compileCommands.length) infoParts.push(`compile_commands: ${compileCommands.slice(0, 2).join(", ")}`);
    $("detected-info").textContent = infoParts.join(" · ");
    const serialPosition = ["right", "bottom", "tab"].includes(cfg.serial_position) ? cfg.serial_position : "right";
    $("serial-position").value = serialPosition;
    if ($("serial-position").dataset.applied !== serialPosition) applySerialPlacement(serialPosition);
    renderElfChoices(lastElfMatches);
    updateArtifacts({ matches: lastArtifacts });
    syncSerialControls();
    syncToolbar();
    renderWatch();
  }

  function collectConfig() {
    const next = { ...(cfg || {}) };
    next.preset = $("cfg-preset").value.trim();
    next.target_profile = $("cfg-target-select").value.trim();
    for (const key of TEXT_FIELDS) next[key] = $("cfg-" + key).value.trim();
    next.elf_file = $("cfg-elf_file").value || "";
    for (const key of NUM_FIELDS) {
      const el = $("cfg-" + key);
      const n = el ? clampBoundedNumeric(el) : 0;
      next[key] = Number.isFinite(n) ? n : 0;
    }
    for (const key of SELECT_FIELDS) next[key] = $("cfg-" + key).value;
    for (const key of CHECK_FIELDS) next[key] = $("cfg-" + key).checked;
    next.serial_port = $("serial-port").value || (cfg ? cfg.serial_port : "") || "";
    next.serial_baud = clampBoundedNumeric($("serial-baud"));
    const baudHistory = (Array.isArray(cfg && cfg.serial_baud_history) ? cfg.serial_baud_history : [])
      .map((value) => Number(value))
      .filter((value) => Number.isInteger(value) && value >= 300 && value <= 4_000_000 && value !== next.serial_baud);
    next.serial_baud_history = [next.serial_baud, ...baudHistory].slice(0, 32);
    const endings = { CRLF: "\r\n", LF: "\n", NONE: "" };
    next.serial_line_ending = Object.prototype.hasOwnProperty.call(endings, $("serial-ending").value)
      ? endings[$("serial-ending").value] : "\r\n";
    Object.assign(next, serialSettingsFromControls());
    next.serial_position = $("serial-position").value;
    next.serial_quick_visible = quickVisible;
    next.serial_quick_commands = quickCommands.map((q) => ({ name: q.name || "", text: q.text || "", ending: q.ending || "CRLF" }));
    return next;
  }

  function saveConfig() {
    if (!cfg) return;
    cfg = collectConfig();
    renderProtocolHint();
    send("config.save", { config: cfg });
    syncToolbar();
  }
