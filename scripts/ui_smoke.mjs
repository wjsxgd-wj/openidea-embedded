#!/usr/bin/env node
// Headless browser smoke test for the workbench page.
// Builds a temporary copy of plugin/web/workbench.html with a mocked
// window.embeddedUi bridge, drives real DOM events, and checks key UI flows
// (Config tabs, multi-preset, target input, toolchain hints, register SP).
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const repo = resolve(import.meta.dirname, "..");
const workbenchPath = join(repo, "plugin", "web", "workbench.html");
const source = readFileSync(workbenchPath, "utf8");

const browserCandidates = [
  process.env.CHROME_PATH,
  process.env.EDGE_PATH,
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
  "/usr/bin/microsoft-edge",
].filter(Boolean);
const browser = browserCandidates.find((candidate) => existsSync(candidate));
if (!browser) {
  if (process.env.UI_SMOKE_REQUIRE_BROWSER === "1") {
    console.error(JSON.stringify({ mode: "ui-smoke", skipped: false, error: "no Chrome/Edge executable found" }));
    process.exit(1);
  }
  console.log(JSON.stringify({ mode: "ui-smoke", skipped: true, reason: "no Chrome/Edge executable found" }));
  process.exit(0);
}

const testScript = String.raw`
(() => {
  const results = [];
  const check = (name, ok, detail) => results.push({ name, ok: !!ok, detail: ok ? "" : String(detail || "") });
  const $ = (id) => document.getElementById(id);
  const push = (msg) => window.__onMessage(JSON.stringify(msg));
  const sent = () => window.__sent || [];
  const lastSave = () => [...sent()].reverse().find((item) => item.op === "config.save");

  const baseConfig = {
    preset: "", default_preset: "", saved_presets: [], preset_history: [], target_profile: "", target_history: [],
    toolchain_family: "auto", toolchain_gcc: "",
    build_dir: "build", elf_pattern: "{build_dir}/*.elf", elf_file: "",
    configure_cmd: "cmake -S . -B {build_dir}", menuconfig_cmd: "", analyze_cmd: "",
    build_cmd: "cmake --build {build_dir}", rebuild_cmd: "cmake --build {build_dir} --clean-first",
    clean_cmd: "cmake --build {build_dir} --target clean", flash_cmd: "cmake --build {build_dir} --target flash",
    flash_backend: "command", flash_file: "", flash_address: "", flash_erase: false, flash_reset: true, flash_run: true,
    probe_rs_program: "probe-rs", serial_port: "", serial_baud: 115200,
    serial_data_bits: 8, serial_parity: "none", serial_stop_bits: "1", serial_flow_control: "none",
    serial_dtr: true, serial_rts: true,
    serial_line_ending: "\r\n",
    serial_command_gap_ms: 60, serial_idle_ms: 50, serial_position: "right",
    serial_auto_reconnect: false, serial_quick_visible: true, serial_quick_commands: [],
    debug_backend: "jlink", jlink_device: "", jlink_gdbserver: "", probe_rs_chip: "", probe_rs_chip_yaml: "",
    debug_protocol: "swd", debug_speed: 8000, debug_port: 0, gdb_path: "arm-none-eabi-gdb",
    debug_build_before_start: false, debug_load: true, debug_reset_halt: true, debug_run_to_main: true,
    debug_breakpoints: [], debug_breakpoint_meta: {}, debug_watch: []
  };

  try {
    push({ type: "detected", detected: { presets: [{ name: "Debug" }, { name: "Release" }], activeProfile: "Debug", compileCommands: [] } });
    push({ type: "config", config: baseConfig });
    push({
      type: "devices",
      devices: {
        targets: [{
          name: "DEMO_MCU", core: "cortex-m4", flashStart: "0x00000000", flashSize: 524288,
          ramStart: "0x1FFF8000", ramSize: 192512, jlinkDevice: "DEMO_MCU", probeRsChip: "DEMO_MCU",
          flashRegions: [{}, {}], ramRegions: [{}, {}]
        }],
        probeRsChips: ["demo-chip"],
        packs: [{ id: "demo", name: "Demo", variantCount: 1, dir: "targets/demo" }],
        warnings: ["warn-one", "warn-two"],
        jlinkDefaults: {}
      }
    });
    push({
      type: "templates",
      templates: [
        {
          id: "generic-cortex-m", name: "Generic Cortex-M minimal project", description: "arm template",
          coreFamily: "arm", cores: [
            { id: "cortex-m0", label: "Cortex-M0" }, { id: "cortex-m0plus", label: "Cortex-M0+" },
            { id: "cortex-m3", label: "Cortex-M3" }, { id: "cortex-m4", label: "Cortex-M4" },
            { id: "cortex-m7", label: "Cortex-M7" }
          ],
          defaultCore: "cortex-m4", dir: "templates/generic-cortex-m", files: ["CMakeLists.txt"]
        },
        {
          id: "generic-riscv32", name: "Generic RISC-V (RV32IMAC) minimal project", description: "rv template",
          coreFamily: "riscv", cores: [{ id: "riscv", label: "RISC-V (RV32IMAC)" }],
          defaultCore: "riscv", dir: "templates/generic-riscv32", files: ["CMakeLists.txt"]
        }
      ],
      warnings: []
    });

    const tabs = [...document.querySelectorAll(".tabs .tab")].map((el) => el.dataset.tab);
    check("top tab order Config/Debug/Output", tabs[0] === "config" && tabs.includes("debug") && tabs.includes("output"), tabs.join(","));
    check("Config is active initially", $("tab-config").classList.contains("active"), "tab-config not active");
    check("Config has 5 left tabs", document.querySelectorAll(".cfg-tab").length === 5, document.querySelectorAll(".cfg-tab").length);
    document.querySelector('.cfg-tab[data-cfg-tab="build"]').click();
    check("Build left tab switches pane", document.querySelector('.cfg-pane.active')?.dataset.cfgPane === "build", document.querySelector('.cfg-pane.active')?.dataset.cfgPane);
    const numericIds = ["cfg-debug_speed", "cfg-debug_port", "serial-tx-gap", "serial-idle", "serial-baud"];
    check("Numeric inputs are directly editable text fields with explicit bounds",
      numericIds.every((id) => $(id).tagName === "INPUT" && $(id).type === "text" && !$(id).disabled && !$(id).readOnly &&
        !$(id).hasAttribute("pattern") && !$(id).hasAttribute("maxlength")) &&
      $("cfg-debug_speed").dataset.min === "100" && $("cfg-debug_speed").dataset.max === "50000" &&
      $("cfg-debug_port").dataset.min === "0" && $("cfg-debug_port").dataset.max === "65535" &&
      $("serial-tx-gap").dataset.min === "0" && $("serial-tx-gap").dataset.max === "5000" &&
      $("serial-idle").dataset.min === "0" && $("serial-idle").dataset.max === "5000" &&
      $("serial-baud").dataset.min === "300" && $("serial-baud").dataset.max === "4000000" &&
      !$("serial-baud").hasAttribute("list") && !document.getElementById("baud-options"),
      JSON.stringify(numericIds.map((id) => [id, $(id)?.type, $(id)?.disabled, $(id)?.readOnly, $(id)?.getAttribute("pattern"), $(id)?.dataset.min, $(id)?.dataset.max])));
    const typeNumeric = (id, raw) => {
      const el = $(id);
      el.focus();
      el.value = raw;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
      return el.value;
    };
    const directSpeed = typeNumeric("cfg-debug_speed", "12345");
    const clampSpeedHigh = typeNumeric("cfg-debug_speed", "999999");
    const clampSpeedLow = typeNumeric("cfg-debug_speed", "5");
    const portAuto = typeNumeric("cfg-debug_port", "0");
    const portLow = typeNumeric("cfg-debug_port", "80");
    const portHigh = typeNumeric("cfg-debug_port", "99999");
    const gapDirect = typeNumeric("serial-tx-gap", "4321");
    const gapHigh = typeNumeric("serial-tx-gap", "9999");
    const idleLow = typeNumeric("serial-idle", "0");
    const idleHigh = typeNumeric("serial-idle", "9999");
    const baudCustom = typeNumeric("serial-baud", "250000");
    const baudLow = typeNumeric("serial-baud", "100");
    const baudHigh = typeNumeric("serial-baud", "9999999");
    const fullWidthSpeed = typeNumeric("cfg-debug_speed", "１２３４５");
    const baudSaved = lastSave();
    const savedBaudHistory = Array.isArray(baudSaved?.config?.serial_baud_history) ? baudSaved.config.serial_baud_history : [];
    check("Numeric inputs accept direct typing and clamp to min/max bounds",
      directSpeed === "12345" && clampSpeedHigh === "50000" && clampSpeedLow === "100" &&
      portAuto === "0" && portLow === "1024" && portHigh === "65535" &&
      gapDirect === "4321" && gapHigh === "5000" && idleLow === "0" && idleHigh === "5000" &&
      baudCustom === "250000" && baudLow === "300" && baudHigh === "4000000" &&
      fullWidthSpeed === "12345" &&
      savedBaudHistory.includes(250000) && savedBaudHistory.includes(300) && savedBaudHistory.includes(4000000),
      JSON.stringify({ directSpeed, clampSpeedHigh, clampSpeedLow, portAuto, portLow, portHigh, gapDirect, gapHigh, idleLow, idleHigh, baudCustom, baudLow, baudHigh, fullWidthSpeed, savedBaudHistory }));
    typeNumeric("cfg-debug_speed", "8000");
    typeNumeric("cfg-debug_port", "0");
    typeNumeric("serial-tx-gap", "60");
    typeNumeric("serial-idle", "50");
    typeNumeric("serial-baud", "115200");
    push({ type: "config", config: { ...baseConfig, serial_baud: 115200, serial_baud_history: [115200, 1900, 250000, 4000000] } });
    $("btn-baud-presets").click();
    const baudMenuItems = [...document.querySelectorAll("#baud-menu button")].map((item) => item.textContent);
    const baudMenuLabel = document.querySelector("#baud-menu .menu-label")?.textContent || "";
    const baudMenuOpen = !$("baud-menu").classList.contains("hidden");
    [...document.querySelectorAll("#baud-menu button")].find((item) => item.textContent === "230400").click();
    check("Common baud rate menu offers standard and saved custom values and applies selection",
      baudMenuOpen && baudMenuLabel === "Saved custom" &&
      baudMenuItems.includes("9600") && baudMenuItems.includes("115200") && baudMenuItems.includes("2000000") &&
      baudMenuItems.includes("1900") && baudMenuItems.includes("250000") && baudMenuItems.includes("4000000") &&
      $("serial-baud").value === "230400" && $("baud-menu").classList.contains("hidden"),
      JSON.stringify({ baudMenuOpen, baudMenuLabel, baudMenuItems, value: $("serial-baud").value }));
    typeNumeric("serial-baud", "115200");
    push({ type: "version", pluginVersion: "0.2.7.001", agentVersion: "0.2.7.001" });
    check("Plugin and Agent build versions are visible",
      $("version-info").textContent === "Plugin 0.2.7.001 · Agent 0.2.7.001" &&
      $("version-detail").textContent === "Plugin 0.2.7.001 · Agent 0.2.7.001",
      JSON.stringify({ status: $("version-info").textContent, detail: $("version-detail").textContent }));
    push({ type: "version", pluginVersion: "0.2.7.001", agentVersion: null, agentVersionMissing: true });
    check("Old Agent without version is called out in the version line",
      $("version-detail").textContent === "Plugin 0.2.7.001 · Agent — (update Agent)",
      $("version-detail").textContent);
    push({ type: "version", pluginVersion: "0.2.7.001", agentVersion: "0.2.7.001", agentVersionMissing: false });
    check("Embedded title is inline with the action toolbar", $("view-title").textContent === "Embedded" && $("topbar").contains($("view-title")), $("topbar").textContent);
    const stylesOf = (id) => getComputedStyle($(id));
    const iconColor = (id) => getComputedStyle($(id).querySelector(".ico")).color;
    check("Build/Flash/Debug buttons are color-coded by icon only without wrapper groups",
      !document.querySelector(".tool-group") &&
      $("btn-configure").classList.contains("action-build") && $("btn-build").classList.contains("action-build") &&
      $("btn-clean").classList.contains("action-build") &&
      $("btn-flash").classList.contains("action-flash") && $("btn-build-flash").classList.contains("action-flash") &&
      $("btn-debug").classList.contains("action-debug") && $("btn-debug-stop").classList.contains("action-debug") &&
      !$("btn-cancel").classList.contains("action-build") && $("btn-cancel").classList.contains("action-cancel") &&
      stylesOf("btn-build").backgroundColor === stylesOf("btn-flash").backgroundColor &&
      stylesOf("btn-build").backgroundColor === stylesOf("btn-debug").backgroundColor &&
      iconColor("btn-build") !== iconColor("btn-flash") &&
      iconColor("btn-build") !== iconColor("btn-debug") &&
      iconColor("btn-flash") !== iconColor("btn-debug") &&
      !$("btn-build").classList.contains("primary") && !$("btn-debug").classList.contains("primary"),
      JSON.stringify({ buildBg: stylesOf("btn-build").backgroundColor, flashBg: stylesOf("btn-flash").backgroundColor, debugBg: stylesOf("btn-debug").backgroundColor, buildIcon: iconColor("btn-build"), flashIcon: iconColor("btn-flash"), debugIcon: iconColor("btn-debug"), cancel: $("btn-cancel").className }));
    push({ type: "log", text: "hello-output" });
    push({ type: "log", text: "\nsrc/main.c:10:5: error: <b>x</b> undeclared\nninja: build stopped: subcommand failed.\nwarning: unused variable <w>\n[ 20%] Building C object CMakeFiles/app.dir/src/failed.c.obj\n[ 30%] Building C object CMakeFiles/app.dir/src/done.c.obj\n[ 40%] Building C object CMakeFiles/app.dir/src/exception.c.obj\n[ 50%] Building C object CMakeFiles/app.dir/src/error-handler.c.obj\n[ 60%] Building C object CMakeFiles/app.dir/src/done-task.c.obj\n[100%] Built target app\nScript processing completed.\n── Flash failed (exit code 1) ──\n── Build finished OK ──\n" });
    const errorLines = [...document.querySelectorAll("#build-log .log-line.log-error")];
    const okLines = [...document.querySelectorAll("#build-log .log-line.log-ok")];
    const warnLines = [...document.querySelectorAll("#build-log .log-line.log-warn")];
    const filenameLines = [...document.querySelectorAll("#build-log .log-line")].filter((el) => ["failed.c.obj", "done.c.obj", "exception.c.obj", "error-handler.c.obj", "done-task.c.obj"].some((name) => el.textContent.includes(name)));
    const errorColor = errorLines.length ? getComputedStyle(errorLines[0]).color : "";
    const okColor = okLines.length ? getComputedStyle(okLines[0]).color : "";
    const errorMark = errorLines.length ? getComputedStyle(errorLines[0], "::before").content : "";
    const okMark = okLines.length ? getComputedStyle(okLines[0], "::before").content : "";
    check("Output log highlights error/warn/ok lines with colored icons and ignores filenames",
      errorLines.length === 3 && okLines.length === 3 && warnLines.length === 1 &&
      filenameLines.length === 5 && filenameLines.every((el) => el.className === "log-line") &&
      errorColor !== okColor && /✖/.test(errorMark) && /✔/.test(okMark) &&
      $("build-log").textContent.includes("<b>x</b>") &&
      !$("build-log").querySelector("b,img,script"),
      JSON.stringify({ errors: errorLines.length, ok: okLines.length, warns: warnLines.length, filenames: filenameLines.map((el) => el.className), errorColor, okColor, errorMark, okMark }));
    const firstLogLineEl = $("build-log").querySelector(".log-line");
    push({ type: "log", text: "second-chunk-line\n" });
    check("Output log appends incrementally and reuses existing line nodes",
      !!firstLogLineEl && firstLogLineEl.isConnected &&
      firstLogLineEl === $("build-log").querySelector(".log-line") &&
      $("build-log").textContent.includes("second-chunk-line"),
      JSON.stringify({ connected: !!firstLogLineEl && firstLogLineEl.isConnected, same: firstLogLineEl === $("build-log").querySelector(".log-line"), text: $("build-log").textContent.slice(-80) }));
    push({ type: "log", text: "partial erro" });
    const lastLineOf = () => [...$("build-log").querySelectorAll(".log-line")].slice(-1)[0];
    const trailingLogLineEl = lastLineOf();
    push({ type: "log", text: "r: split line\n" });
    check("Output log reclassifies a partial line across chunks in place",
      !!trailingLogLineEl && trailingLogLineEl.isConnected &&
      trailingLogLineEl === lastLineOf() &&
      trailingLogLineEl.classList.contains("log-error") &&
      trailingLogLineEl.textContent === "partial error: split line",
      JSON.stringify({ connected: !!trailingLogLineEl && trailingLogLineEl.isConnected, same: trailingLogLineEl === lastLineOf(), cls: trailingLogLineEl && trailingLogLineEl.className, text: trailingLogLineEl && trailingLogLineEl.textContent }));
    $("tab-output").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 80 }));
    check("Output context menu offers Clear output",
      !$("output-context-menu").classList.contains("hidden") && $("ctx-clear-output").textContent.includes("Clear output"),
      $("output-context-menu").className);
    $("ctx-clear-output").click();
    check("Clear output clears the log and closes the menu",
      $("build-log").textContent === "" && $("output-context-menu").classList.contains("hidden"),
      $("build-log").textContent + " / " + $("output-context-menu").className);
    push({ type: "log", text: "x".repeat(300000) + "\n" + "y".repeat(150000) + "\n" });
    const cappedLog = $("build-log").textContent;
    check("Output log cap trims old lines and keeps the newest tail",
      cappedLog.length <= 400000 && cappedLog.trimEnd().endsWith("y".repeat(32)) && !cappedLog.startsWith("hello-output"),
      JSON.stringify({ length: cappedLog.length, head: cappedLog.slice(0, 24), tail: cappedLog.slice(-24) }));
    $("tab-output").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 80 }));
    $("ctx-clear-output").click();
    check("Re-detect button lives in Preset pane", document.querySelector('[data-cfg-pane="preset"]').contains($("btn-redetect")), "btn-redetect not in Preset pane");
    check("Toolchain controls stay in Build pane", document.querySelector('[data-cfg-pane="build"]').contains($("btn-toolchain")) && document.querySelector('[data-cfg-pane="build"]').contains($("toolchain-out")), "toolchain control not in Build pane");
    check("Maintenance controls moved to Tools pane", document.querySelector('[data-cfg-pane="tools"]').contains($("btn-perms")) && document.querySelector('[data-cfg-pane="tools"]').contains($("btn-diag")), "maintenance control not in Tools pane");
    check("Target refresh moved to Debug pane", document.querySelector('[data-cfg-pane="debug"]').contains($("btn-devices")), "btn-devices not in Debug pane");
    const actionStyle = getComputedStyle($("btn-devices"));
    const resetStyle = getComputedStyle($("btn-gdb-reset"));
    check("Action buttons have visible button chrome",
      actionStyle.borderTopWidth === "1px" && actionStyle.backgroundColor !== "rgba(0, 0, 0, 0)" &&
      resetStyle.borderTopWidth === "1px" && resetStyle.backgroundColor !== "rgba(0, 0, 0, 0)" &&
      resetStyle.fontWeight !== "400",
      "refresh=" + actionStyle.borderTopWidth + "/" + actionStyle.backgroundColor + "/" + actionStyle.fontWeight +
      " default=" + resetStyle.borderTopWidth + "/" + resetStyle.backgroundColor + "/" + resetStyle.fontWeight);
    check("Templates populate onboarding options", [...$("onb-template").options].length === 2 && $("onb-core").options.length === 5, [...$("onb-template").options].map((o) => o.value).join(","));
    $("onb-template").value = "generic-riscv32";
    $("onb-template").dispatchEvent(new Event("change", { bubbles: true }));
    check("Selecting RISC-V template populates RISC-V core", [...$("onb-core").options].some((option) => option.value === "riscv"), "missing riscv core option");
    $("btn-onboard-create").click();
    check("New project sends external template id and core",
      [...sent()].reverse().find((item) => item.op === "project.scaffold")?.templateId === "generic-riscv32" &&
      [...sent()].reverse().find((item) => item.op === "project.scaffold")?.core === "riscv",
      JSON.stringify([...sent()].reverse().find((item) => item.op === "project.scaffold")));
    $("onb-template").value = "generic-cortex-m";
    $("onb-template").dispatchEvent(new Event("change", { bubbles: true }));
    document.querySelector('.cfg-tab[data-cfg-tab="tools"]').click();
    check("Tools left tab switches pane", document.querySelector('.cfg-pane.active')?.dataset.cfgPane === "tools", document.querySelector('.cfg-pane.active')?.dataset.cfgPane);
    $("cfg-analyze_cmd").value = "cppcheck --template=gcc .";
    $("cfg-analyze_cmd").dispatchEvent(new Event("input", { bubbles: true }));
    check("analyze command reveals run button", !$("btn-analyze-run").hidden, "run button still hidden");
    $("cfg-analyze_cmd").dispatchEvent(new Event("change", { bubbles: true }));
    const toolSaved = lastSave();
    check("analyze command persisted", toolSaved && toolSaved.config.analyze_cmd === "cppcheck --template=gcc .", JSON.stringify(toolSaved));
    $("btn-analyze-run").click();
    check("analyze run sends job op", sent().some((item) => item.op === "analyze.run"), JSON.stringify(sent().slice(-3)));
    push({
      type: "memoryReport",
      report: {
        path: "build/Debug/app.elf", class: "ELF32", endian: "little", entry: "0x08000000",
        summary: { flash: 4096, ram: 1024, text: 3000, data: 128, bss: 896, sectionCount: 4 },
        sections: [{ name: ".text", kind: "flash", size: 3000, address: "0x08000000", flags: "AX" }],
        symbols: [{ name: "main", section: ".text", size: 512, address: "0x08000100", kind: "flash" }]
      }
    });
    check("memory report renders summary, section and symbol",
      $("memory-report").textContent.includes("Flash / ROM image") &&
      $("memory-report").textContent.includes(".text") &&
      $("memory-report").textContent.includes("main"),
      $("memory-report").textContent.slice(0, 200));
    document.querySelector('.cfg-tab[data-cfg-tab="preset"]').click();

    // Multiple manual presets: save two names, select via chips, never overwrite.
    $("cfg-preset").value = "custom-a";
    $("cfg-preset").dispatchEvent(new Event("change", { bubbles: true }));
    let saved = lastSave();
    check("manual preset saved to saved_presets", saved && saved.config.preset === "custom-a" && saved.config.saved_presets.includes("custom-a"), JSON.stringify({ saved, ops: sent().map((item) => item.op), errors: window.__errors }));
    push({ type: "config", config: { ...baseConfig, preset: "custom-a", saved_presets: ["custom-a"] } });

    $("cfg-preset").value = "custom-b";
    $("btn-preset-save").click();
    saved = lastSave();
    check("second preset accumulates without overwrite", saved && saved.config.saved_presets.includes("custom-a") && saved.config.saved_presets.includes("custom-b"), JSON.stringify(saved));
    push({ type: "config", config: { ...baseConfig, preset: "custom-b", saved_presets: ["custom-a", "custom-b"] } });
    const chips = [...document.querySelectorAll("#preset-saved-list .preset-chip > button:first-child")].map((el) => el.textContent);
    check("saved preset chips render", chips.includes("custom-a") && chips.includes("custom-b"), chips.join(","));
    const quickOptions = [...$("preset-quick").options].map((option) => option.value);
    check("top preset menu includes saved presets", quickOptions.includes("custom-a") && quickOptions.includes("custom-b"), quickOptions.join(","));
    [...document.querySelectorAll("#preset-saved-list .preset-chip > button:first-child")].find((el) => el.textContent === "custom-a").click();
    saved = lastSave();
    check("clicking saved chip selects current preset", saved && saved.config.preset === "custom-a", JSON.stringify(saved));

    // Target manual entry, multi-region summary and warnings.
    push({ type: "config", config: { ...baseConfig, preset: "custom-a", saved_presets: ["custom-a"] } });
    $("cfg-target-select").value = "my-rv-chip";
    $("cfg-target-select").dispatchEvent(new Event("change", { bubbles: true }));
    saved = lastSave();
    // Target manual entry using synthetic pack data (no fixed chip names required).
    check("manual target fills both device and chip and records recent history",
      saved && saved.config.target_profile === "my-rv-chip" && saved.config.jlink_device === "my-rv-chip" &&
      saved.config.probe_rs_chip === "my-rv-chip" && Array.isArray(saved.config.target_history) &&
      saved.config.target_history[0] === "my-rv-chip",
      JSON.stringify(saved));
    check("device warnings show all entries", $("device-warnings").textContent.includes("warn-one") && $("device-warnings").textContent.includes("warn-two"), $("device-warnings").textContent);
    const targetOptions = [...$("onb-target").options].map((option) => option.textContent);
    check("multi-region summary visible", targetOptions.some((text) => text.includes("(+1 region)")), targetOptions.join(" | "));
    $("btn-target-clear").click();
    saved = lastSave();
    check("clear target empties device/chip/profile and keeps recent history",
      saved && saved.config.target_profile === "" && saved.config.jlink_device === "" && saved.config.probe_rs_chip === "" &&
      Array.isArray(saved.config.target_history) && saved.config.target_history[0] === "my-rv-chip",
      JSON.stringify(saved));
    push({ type: "config", config: { ...baseConfig, target_history: ["SECOND_MCU", "DEMO_MCU"] } });
    push({
      type: "devices",
      devices: {
        targets: [
          { name: "DEMO_MCU", core: "cortex-m4", flashStart: "0x00000000", flashSize: 524288,
            ramStart: "0x1FFF8000", ramSize: 192512, jlinkDevice: "DEMO_MCU", probeRsChip: "DEMO_MCU" },
          { name: "SECOND_MCU", core: "cortex-m0", flashStart: "0x0", flashSize: 65536,
            ramStart: "0x20000000", ramSize: 8192, jlinkDevice: "SECOND_MCU", probeRsChip: "SECOND_MCU" }
        ],
        probeRsChips: ["demo-chip"],
        packs: [],
        warnings: [],
        jlinkDefaults: {}
      }
    });
    const recentTargetOptions = [...$("target-profiles").options].map((option) => option.value);
    check("Recently selected target profiles appear first",
      recentTargetOptions[0] === "SECOND_MCU" && recentTargetOptions[1] === "DEMO_MCU",
      recentTargetOptions.slice(0, 5).join(","));

    // Toolchain multi-family hint, datalist and effective summary.
    push({
      type: "toolchain",
      ok: true,
      result: {
        armGcc: { available: true, program: "arm-none-eabi-gcc", version: "arm gcc 14" },
        riscvGcc: { available: true, program: "riscv-none-elf-gcc", version: "riscv gcc 15" },
        cmake: { available: true, version: "cmake 4" }, ninja: { available: true, version: "ninja 1.12" },
        gdb: { available: true, program: "arm-none-eabi-gdb" }, riscvGdb: { available: true, program: "riscv-none-elf-gdb" },
        probeRs: { available: true, version: "probe-rs 0.32" }, jlinkGdbserver: { available: true, version: "JLinkGDBServer" },
        armReady: true, riscvReady: true,
        toolchains: [
          { family: "arm", gcc: "C:/Arm/bin/arm-none-eabi-gcc.exe", gdb: "C:/Arm/bin/arm-none-eabi-gdb.exe" },
          { family: "riscv", gcc: "C:/Rv/bin/riscv-none-elf-gcc.exe", gdb: "C:/Rv/bin/riscv-none-elf-gdb.exe" }
        ]
      }
    });
    check("toolchain multi-family hint shown", $("toolchain-out").textContent.includes("Multiple toolchains detected"), $("toolchain-out").textContent);
    check("cJTAG protocol option is available", [...$("cfg-debug_protocol").options].some((option) => option.value === "cjtag" && option.textContent.includes("cJTAG")), [...$("cfg-debug_protocol").options].map((option) => option.value).join(","));
    const gccOptions = [...$("gcc-options").options].map((option) => option.value);
    check("gcc candidates populate datalist", gccOptions.includes("C:/Arm/bin/arm-none-eabi-gcc.exe") && gccOptions.includes("C:/Rv/bin/riscv-none-elf-gcc.exe"), gccOptions.join(","));
    const tcConfig = { ...baseConfig, toolchain_family: "riscv", toolchain_gcc: "C:/Rv/bin/riscv-none-elf-gcc.exe", gdb_path: "C:/Rv/bin/riscv-none-elf-gdb.exe", flash_backend: "probe-rs" };
    push({ type: "config", config: tcConfig });
    check("toolchain summary reflects active selection",
      $("toolchain-summary").textContent.includes("riscv") && $("toolchain-summary").textContent.includes("riscv-none-elf-gcc.exe") &&
      $("toolchain-summary").textContent.includes("riscv-none-elf-gdb.exe") && $("toolchain-summary").textContent.includes("probe-rs"),
      $("toolchain-summary").textContent);
    $("btn-toolchain-reset").click();
    saved = lastSave();
    check("toolchain reset restores auto/default", saved && saved.config.toolchain_family === "auto" && saved.config.toolchain_gcc === "" && saved.config.gdb_path === "arm-none-eabi-gdb", JSON.stringify(saved));

    // Register names and architecture-neutral SP button.
    push({ type: "debugRegisters", registers: [{ number: "2", name: "sp", value: "0x20001000" }, { number: "3", name: "gp", value: "0x20000000" }] });
    check("register names rendered", $("reg-list").textContent.includes("sp = 0x20001000"), $("reg-list").textContent);
    document.querySelector('[data-mem="sp"]').click();
    check("SP button uses named sp register", $("mem-address").value === "0x20001000", $("mem-address").value);
    push({ type: "debugRegisters", registers: [{ number: "13", name: "", value: "0xdeadbeef" }] });
    document.querySelector('[data-mem="sp"]').click();
    check("SP button never hardcodes ARM r13", $("mem-address").value === "$sp", $("mem-address").value);

    // Serial line settings live in the serial pane, not in Config.
    check("Config no longer hosts serial pacing fields",
      !$("cfg-serial_command_gap_ms") && !$("cfg-serial_idle_ms"), "legacy serial fields still present");
    check("Serial position selector lives in the serial bar",
      $("serial-bar").contains($("serial-position")) && !document.querySelector(".tabs").contains($("serial-position")),
      "serial-position not in serial bar");
    push({ type: "config", config: { ...baseConfig, serial_position: "bottom" } });
    check("Saved serial position is restored from config",
      $("serial-position").value === "bottom" && $("serial-bottom-host").contains($("serial-pane")) &&
      !$("split-h-serial").classList.contains("hidden"),
      JSON.stringify({ value: $("serial-position").value, parent: $("serial-pane").parentElement?.id }));
    push({ type: "config", config: baseConfig });
    check("Serial settings are inside the serial pane and start hidden",
      $("serial-pane").contains($("serial-settings")) && $("serial-settings").classList.contains("hidden"),
      "serial settings not in pane or not collapsed");
    check("Serial line controls exist",
      ["serial-data-bits", "serial-parity", "serial-stop-bits", "serial-flow", "serial-dtr", "serial-rts", "serial-auto-reconnect", "serial-tx-gap", "serial-idle", "serial-port-info"]
        .every((id) => !!$(id)), "missing serial control");
    $("btn-serial-settings").click();
    check("Serial settings toggle opens panel", !$("serial-settings").classList.contains("hidden"), "still hidden");

    $("serial-data-bits").value = "7";
    $("serial-data-bits").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-parity").value = "even";
    $("serial-parity").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-stop-bits").value = "2";
    $("serial-stop-bits").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-flow").value = "software";
    $("serial-flow").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-dtr").checked = false;
    $("serial-dtr").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-tx-gap").value = "80";
    $("serial-tx-gap").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-idle").value = "0";
    $("serial-idle").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-auto-reconnect").checked = true;
    $("serial-auto-reconnect").dispatchEvent(new Event("change", { bubbles: true }));
    saved = lastSave();
    check("serial settings saved to config",
      saved && saved.config.serial_data_bits === 7 && saved.config.serial_parity === "even" &&
      saved.config.serial_stop_bits === "2" && saved.config.serial_flow_control === "software" &&
      saved.config.serial_dtr === false && saved.config.serial_command_gap_ms === 80 &&
      saved.config.serial_idle_ms === 0 && saved.config.serial_auto_reconnect === true,
      JSON.stringify(saved));
    check("serial format hint updates",
      $("serial-settings-hint").textContent.includes("7E2 XON/XOFF"), $("serial-settings-hint").textContent);

    $("serial-flow").value = "hardware";
    $("serial-flow").dispatchEvent(new Event("change", { bubbles: true }));
    check("hardware flow control disables RTS toggle", $("serial-rts").disabled, "RTS still enabled");
    $("serial-flow").value = "none";
    $("serial-flow").dispatchEvent(new Event("change", { bubbles: true }));

    push({
      type: "ports",
      ports: [{
        port: "COM9", kind: "usb", vid: 0x1A86, pid: 0x7523,
        manufacturer: "QinHeng", product: "USB Serial", serialNumber: "SN123"
      }]
    });
    $("serial-port").value = "COM9";
    $("serial-port").dispatchEvent(new Event("change", { bubbles: true }));
    check("serial port metadata shown",
      $("serial-port-info").textContent.includes("COM9") &&
      $("serial-port-info").textContent.includes("1A86:7523") &&
      $("serial-port-info").textContent.includes("QinHeng"),
      $("serial-port-info").textContent);
    $("serial-baud").value = "57600";
    $("serial-baud").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-data-bits").value = "8";
    $("serial-data-bits").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-parity").value = "odd";
    $("serial-parity").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-stop-bits").value = "1";
    $("serial-stop-bits").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-flow").value = "hardware";
    $("serial-flow").dispatchEvent(new Event("change", { bubbles: true }));
    $("serial-dtr").checked = false;
    $("serial-dtr").dispatchEvent(new Event("change", { bubbles: true }));
    $("btn-serial-connect").click();
    const connect = [...sent()].reverse().find((item) => item.op === "serial.connect");
    check("serial connect sends full line settings",
      connect && connect.port === "COM9" && connect.baud === 57600 &&
      connect.dataBits === 8 && connect.parity === "odd" && connect.stopBits === "1" &&
      connect.flowControl === "hardware" && connect.dtr === false && connect.rts === true,
      JSON.stringify(connect));
    push({
      type: "serialStatus", connected: true, port: "COM9", baud: 57600,
      framing: "8O1 RTS/CTS", warnings: ["RTS on not applied: unsupported"]
    });
    check("connected status shows framing",
      $("serial-status").textContent.includes("8O1 RTS/CTS"), $("serial-status").textContent);

    // Send history (Up/Down) and auto-reconnect after unexpected disconnect.
    $("serial-send-input").value = "help";
    $("serial-send-input").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    $("serial-send-input").value = "status";
    $("serial-send-input").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    $("serial-send-input").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true, cancelable: true }));
    check("send history recalls last command", $("serial-send-input").value === "status", $("serial-send-input").value);
    $("serial-send-input").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true, cancelable: true }));
    check("send history goes further back", $("serial-send-input").value === "help", $("serial-send-input").value);
    $("serial-send-input").value = "";
    push({ type: "serialStatus", connected: false, error: "USB removed" });
    check("unexpected disconnect schedules auto reconnect",
      $("serial-status").textContent.includes("reconnecting"), $("serial-status").textContent);
    $("serial-auto-reconnect").checked = false;
    $("serial-auto-reconnect").dispatchEvent(new Event("change", { bubbles: true }));
    push({ type: "serialStatus", connected: false });

    // Quick-command add/export/import.
    $("btn-quick-add").click();
    $("quick-name").value = "help";
    $("quick-text").value = "help";
    $("quick-ending").value = "LF";
    $("quick-save").click();
    saved = lastSave();
    check("quick command added and saved",
      saved && saved.config.serial_quick_commands.length === 1 && saved.config.serial_quick_commands[0].text === "help",
      JSON.stringify(saved));
    $("btn-quick-export").click();
    const exportOp = [...sent()].reverse().find((item) => item.op === "serial.quickExport");
    check("quick export sends command payload",
      exportOp && exportOp.commands && exportOp.commands.length === 1 && exportOp.commands[0].ending === "LF",
      JSON.stringify(exportOp));
    $("btn-quick-import").click();
    check("quick import requests plugin dialog", sent().some((item) => item.op === "serial.quickImport"), "missing serial.quickImport");

    // Subtab persistence.
    document.querySelector('.cfg-tab[data-cfg-tab="debug"]').click();
    check("Debug config left tab switches pane", document.querySelector('.cfg-pane.active')?.dataset.cfgPane === "debug", document.querySelector('.cfg-pane.active')?.dataset.cfgPane);

    // CMake configure preset + buildPresets profiles.
    check("Configure preset field exists", !!$("cfg-configure_preset"), "missing cfg-configure_preset");
    push({
      type: "config",
      config: { ...baseConfig, debug_protocol: "swd" }
    });
    push({
      type: "detected",
      detected: {
        root: "G:/project",
        presets: [{ name: "Debug" }, { name: "Release" }],
        activeProfile: "Debug",
        compileCommands: [],
        mcuTools: { debugProtocol: "cjtag" }
      }
    });
    const mismatchHint = $("protocol-hint").textContent;
    check("Apply project metadata button enabled with detected metadata",
      !$("btn-apply-metadata").disabled,
      "button should be enabled when mcuTools is present");
    push({
      type: "config",
      config: { ...baseConfig, debug_protocol: "cjtag" }
    });
    const matchedHint = $("protocol-hint").textContent;
    check("Flash protocol hint warns on mcu-tools mismatch and clears when aligned",
      mismatchHint.includes("cJTAG") && mismatchHint.includes("SWD") &&
      mismatchHint.includes("before flashing") && matchedHint.includes("matches Config") &&
      $("flash-protocol-hint").textContent === matchedHint,
      JSON.stringify({ mismatchHint, matchedHint, flashHint: $("flash-protocol-hint").textContent }));
    $("btn-apply-metadata").click();
    check("Apply project metadata button requests metadata application",
      sent().some((item) => item.op === "config.applyMetadata"),
      sent().map((item) => item.op).filter((op) => op === "config.applyMetadata").length);
    push({
      type: "detected",
      detected: {
        root: "G:/project",
        presets: [{ name: "default" }],
        buildPresets: [
          { name: "all", configurePreset: "default" },
          { name: "dtrx", configurePreset: "default", targets: ["AiReady_DTRX"] },
          { name: "dttx", configurePreset: "default", targets: ["AiReady_DTTX"] }
        ],
        toolchainDirs: ["G:/project/toolchain"],
        toolchainHints: [{
          family: "arm",
          gcc: "G:/project/toolchain/bin/arm-none-eabi-gcc.exe",
          gdb: "G:/project/toolchain/bin/arm-none-eabi-gdb.exe"
        }]
      }
    });
    check("Apply project metadata button disabled without mcu-tools metadata",
      $("btn-apply-metadata").disabled &&
      $("btn-apply-metadata").title.includes("No mcu-tools.toml metadata"),
      JSON.stringify({ disabled: $("btn-apply-metadata").disabled, title: $("btn-apply-metadata").title }));
    check("Build presets populate profile options",
      [...$("preset-quick").options].some((option) => option.value === "dtrx") &&
      [...$("preset-quick").options].some((option) => option.value === "dttx") &&
      ![...$("preset-quick").options].some((option) => option.value === "default"),
      [...$("preset-quick").options].map((option) => option.value).join(","));
    push({ type: "config", config: { ...baseConfig, preset: "all", preset_history: ["dttx", "all"] } });
    const quickPresetValues = [...$("preset-quick").options].map((option) => option.value);
    const configPresetValues = [...$("preset-options").options].map((option) => option.value);
    check("Toolbar and Config preset lists match with recent selections first",
      quickPresetValues[0] === "dttx" && configPresetValues[0] === "dttx" &&
      JSON.stringify(quickPresetValues) === JSON.stringify(configPresetValues),
      JSON.stringify({ quickPresetValues, configPresetValues }));
    check("Project toolchain hints are shown as unexecuted suggestions",
      $("project-toolchain-hints").textContent.includes("not executed automatically") &&
      $("project-toolchain-hints").textContent.includes("G:/project/toolchain/bin/arm-none-eabi-gcc.exe") &&
      [...$("gcc-options").options].some((option) => option.value === "G:/project/toolchain/bin/arm-none-eabi-gcc.exe"),
      $("project-toolchain-hints").textContent);
    const toolchainDetectBeforeHint = sent().filter((item) => item.op === "toolchain.detect").length;
    document.querySelector(".project-toolchain-hint").click();
    const hintSaved = lastSave();
    check("Project toolchain hint requires an explicit click and applies resolved paths",
      sent().filter((item) => item.op === "toolchain.detect").length === toolchainDetectBeforeHint &&
      hintSaved && hintSaved.config.toolchain_family === "arm" &&
      hintSaved.config.toolchain_gcc === "G:/project/toolchain/bin/arm-none-eabi-gcc.exe" &&
      hintSaved.config.gdb_path === "G:/project/toolchain/bin/arm-none-eabi-gdb.exe",
      JSON.stringify(hintSaved));
    push({ type: "config", config: { ...baseConfig, configure_preset: "default", preset: "dtrx", default_preset: "dtrx" } });
    check("Configure preset round-trips to config", $("cfg-configure_preset").value === "default", $("cfg-configure_preset").value);

    // Ctrl+A / Ctrl+C for the Output log and serial receive log (focused by pointer click).
    push({ type: "log", text: "copy-output-one\ncopy-output-two\n" });
    push({ type: "serialLog", text: "copy-serial-one\ncopy-serial-two\n" });
    const originalExecCommand = document.execCommand.bind(document);
    let copyAttempts = 0;
    document.execCommand = (command) => {
      if (command === "copy") {
        copyAttempts += 1;
        return true;
      }
      return originalExecCommand(command);
    };
    const selectLog = (target) => {
      target.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true }));
      target.dispatchEvent(new KeyboardEvent("keydown", { key: "a", code: "KeyA", ctrlKey: true, bubbles: true, cancelable: true }));
      return window.getSelection()?.toString() || "";
    };
    const outputSelection = selectLog($("build-log"));
    const outputCopyBefore = copyAttempts;
    $("build-log").dispatchEvent(new KeyboardEvent("keydown", { key: "c", code: "KeyC", ctrlKey: true, bubbles: true, cancelable: true }));
    const outputCopyCalls = copyAttempts - outputCopyBefore;
    const serialSelection = selectLog($("serial-log"));
    const serialCopyBefore = copyAttempts;
    $("serial-log").dispatchEvent(new KeyboardEvent("keydown", { key: "c", code: "KeyC", ctrlKey: true, bubbles: true, cancelable: true }));
    const serialCopyCalls = copyAttempts - serialCopyBefore;
    document.execCommand = originalExecCommand;
    window.getSelection()?.removeAllRanges();
    check("Output and serial receive logs support click + Ctrl+A select-all and Ctrl+C copy",
      outputSelection.includes("copy-output-one") && outputSelection.includes("copy-output-two") &&
      !outputSelection.includes("copy-serial-one") && outputCopyCalls === 1 &&
      serialSelection.includes("copy-serial-one") && serialSelection.includes("copy-serial-two") &&
      !serialSelection.includes("copy-output-one") && serialCopyCalls === 1,
      JSON.stringify({ outputSelection: outputSelection.slice(0, 100), serialSelection: serialSelection.slice(0, 100), outputCopyCalls, serialCopyCalls }));
  } catch (error) {
    results.push({ name: "ui-smoke exception", ok: false, detail: String(error && error.stack || error) });
  }
  const pre = document.createElement("pre");
  pre.id = "ui-smoke-result";
  pre.textContent = encodeURIComponent(JSON.stringify(results));
  document.body.appendChild(pre);
})();
`;

const temp = mkdtempSync(join(tmpdir(), "openidea-ui-smoke-"));
try {
  const mockBridge = `
<script>
window.__sent = [];
window.__errors = [];
window.__onMessage = null;
window.addEventListener("error", (event) => window.__errors.push(String(event.message) + " @" + String(event.filename || "") + ":" + String(event.lineno || "")));
window.embeddedUi = {
  send(op, payload = {}) { window.__sent.push({ op, ...payload }); return true; },
  onMessage(handler) {
    window.__onMessage = (raw) => handler(typeof raw === "string" ? JSON.parse(raw) : raw);
  }
};
</script>`;
  const webDir = join(repo, "plugin", "web");
  const html = source
    .replace('<script src="shared.js"></script>', mockBridge)
    .replace(/<script\s+src="([^"]+)"><\/script>/g, (full, src) => {
      if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(src)) return full;
      const file = join(webDir, src);
      if (!existsSync(file)) return full;
      return `<script>\n${readFileSync(file, "utf8")}\n</script>`;
    })
    .replace("</body></html>", `<script>${testScript}</script></body></html>`);
  const page = join(temp, "workbench-smoke.html");
  const profile = join(temp, "profile");
  writeFileSync(page, html, "utf8");
  const url = "file:///" + page.replace(/\\/g, "/");
  const args = [
    "--headless=new",
    "--disable-gpu",
    ...(process.env.CI ? ["--no-sandbox", "--disable-dev-shm-usage"] : []),
    "--no-first-run",
    "--no-default-browser-check",
    "--allow-file-access-from-files",
    `--user-data-dir=${profile}`,
    "--virtual-time-budget=3000",
    "--dump-dom",
    url,
  ];
  const result = spawnSync(browser, args, { encoding: "utf8", timeout: 45000, maxBuffer: 64 * 1024 * 1024 });
  if (result.error) throw result.error;
  const match = /<pre id="ui-smoke-result">([^<]+)<\/pre>/.exec(result.stdout || "");
  if (!match) {
    console.error(result.stderr || "");
    console.error("ui-smoke: result element not found in headless DOM dump");
    process.exit(1);
  }
  const checks = JSON.parse(decodeURIComponent(match[1]));
  const failures = checks.filter((item) => !item.ok);
  console.log(JSON.stringify({
    mode: "ui-smoke",
    browser,
    checks: checks.length,
    failures,
  }, null, 2));
  process.exit(failures.length ? 1 : 0);
} finally {
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
