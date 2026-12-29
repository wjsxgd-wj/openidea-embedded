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
    preset: "", default_preset: "", saved_presets: [], target_profile: "",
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
    check("Re-detect button lives in Preset pane", document.querySelector('[data-cfg-pane="preset"]').contains($("btn-redetect")), "btn-redetect not in Preset pane");
    check("Toolchain controls stay in Build pane", document.querySelector('[data-cfg-pane="build"]').contains($("btn-toolchain")) && document.querySelector('[data-cfg-pane="build"]').contains($("toolchain-out")), "toolchain control not in Build pane");
    check("Maintenance controls moved to Tools pane", document.querySelector('[data-cfg-pane="tools"]').contains($("btn-perms")) && document.querySelector('[data-cfg-pane="tools"]').contains($("btn-diag")), "maintenance control not in Tools pane");
    check("Target refresh moved to Debug pane", document.querySelector('[data-cfg-pane="debug"]').contains($("btn-devices")), "btn-devices not in Debug pane");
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
    check("manual target fills both device and chip",
      saved && saved.config.target_profile === "my-rv-chip" && saved.config.jlink_device === "my-rv-chip" && saved.config.probe_rs_chip === "my-rv-chip",
      JSON.stringify(saved));
    check("device warnings show all entries", $("device-warnings").textContent.includes("warn-one") && $("device-warnings").textContent.includes("warn-two"), $("device-warnings").textContent);
    const targetOptions = [...$("onb-target").options].map((option) => option.textContent);
    check("multi-region summary visible", targetOptions.some((text) => text.includes("(+1 region)")), targetOptions.join(" | "));
    $("btn-target-clear").click();
    saved = lastSave();
    check("clear target empties device/chip/profile", saved && saved.config.target_profile === "" && saved.config.jlink_device === "" && saved.config.probe_rs_chip === "", JSON.stringify(saved));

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
    check("Build presets populate profile options",
      [...$("preset-quick").options].some((option) => option.value === "dtrx") &&
      [...$("preset-quick").options].some((option) => option.value === "dttx") &&
      ![...$("preset-quick").options].some((option) => option.value === "default"),
      [...$("preset-quick").options].map((option) => option.value).join(","));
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
  const html = source
    .replace('<script src="shared.js"></script>', mockBridge)
    .replace("</body></html>", `<script>${testScript}</script></body></html>`);
  const page = join(temp, "workbench-smoke.html");
  const profile = join(temp, "profile");
  writeFileSync(page, html, "utf8");
  const url = "file:///" + page.replace(/\\/g, "/");
  const args = [
    "--headless=new",
    "--disable-gpu",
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
