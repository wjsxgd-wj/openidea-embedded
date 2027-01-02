# OpenIDEA Embedded

**English** | [简体中文](README.zh-CN.md)

An OpenIDEA plugin plus a local native helper process (Agent) for Cortex-M / RISC-V embedded
development: **project configuration, CMake build, flashing, in-IDE GDB/MI debugging, ELF
memory/static-analysis tools and an ANSI serial terminal** live in one `Embedded` tool window.
Project settings are auto-detected and nothing is tied to a specific firmware project.

- Target baseline: OpenIDEA **v0.1.61 / plugin API 1.24** (verified on OpenIDEA 0.1.62, 0.1.63 and 0.1.64)
- Current version: **0.2.8** (cJTAG support + `mcu-tools.toml` debug/flash metadata + workbench/Output UI improvements + canonical project-path containment; latest public GitHub Release: `v0.2.8`; marketplace version: `v0.2.6`, registry PR #1219 merged, 0.2.8 registry PR #1285 pending)
- Build version: semver plus a 3-digit build segment (`0.2.8.001`, bumped by `scripts/release.ps1` from repo-root `BUILD_NUMBER`); Plugin and Agent versions are shown in the status bar and Config → Tools
- Languages: Rust (Agent + WASM plugin) / vanilla JavaScript, HTML, CSS (workbench page, no frontend build step)
- Source and releases: <https://github.com/wjsxgd-wj/openidea-embedded>

---

## 1. Features

### 1.1 One `Embedded` workbench (single web view)

```
+ Top toolbar ----------------------------------------------------------------------+
| gear | preset | Configure menuconfig Build Rebuild Clean Cancel | Flash Build+Flash |
|      | Debug Continue Halt Step Over Step Into Step Out Reset Stop | job status      |
+ Status strip ---------------------------------------------------------------------+
| ELF path/size/time | Probe summary [Detect probe] | debug status | Agent status     |
+ Tabs: Output | Debug | Config | (Serial, only when the serial pane is a tab) ------+
|  - Output : build / flash log, auto-scroll                                        |
|  - Debug  : Breakpoints / Call Stack / Variables / Registers / Debug Console      |
|  - Config : all project configuration in a balanced multi-column layout           |
|  - Serial : serial terminal (dock right / bottom / tab; right is 50% by default)  |
+-----------------------------------------------------------------------------------+
```

- Toolbar icons are inline SVG; Build/Flash/Debug actions are distinguished by icon colour only (neutral button border/background/text, no wrapper groups; `Cancel` sits independently after Flash/`Build + Flash`); the gear opens the Config tab.
- Always-available buttons: `Flash`, `Build + Flash` (flashes only after a successful build), `menuconfig` (shown only when a template is configured); `Cancel` is enabled while a build/flash task is running.
- Debug buttons enable/disable with state: `Debug` (start session) -> `Continue` -> `Halt` -> `Step Over / Step Into / Step Out` -> `Reset` (reset and halt) -> `Stop` (end the session).
- The IDE **main toolbar** also gets command buttons with coloured in-package SVG icons:
  `Build`, `Clean`, `Flash`, `Debug`, `Halt`, `Step Over`, `Step Into`, `Step Out`, `Reset`, `Stop` (execution
  controls appear only in the matching debug state); command palette entries are under `Embedded: ...`.
  The main-toolbar menu API has no separator widget, so function groups are distinguished by icon
  colour (build/step=blue, clean=gray, flash=orange, debug=green, halt=yellow, reset=purple, stop=red).

### 1.2 Project configuration (Config tab)

All configuration is stored per project root in plugin-private storage (`embedded.config:<root>`);
existing project files are never modified. The new-project generator additionally writes `.openidea/settings.toml`
to enable the generated `Debug` CMake preset for OpenIDEA's native build panel.

| Group | Fields | Notes |
|---|---|---|
| Preset | preset dropdown, `Set as default` | Presets come from `CMakePresets.json`; the default is `.openidea/settings.toml`'s `activeProfile` or the first preset; switching in the toolbar dropdown applies immediately |
| Build | `build_dir`, `elf_pattern` | Defaults `build`, `{build_dir}/*.elf` (`{build_dir}/{preset}/*.elf` when presets exist); `*`/`?` wildcards |
| Build | `configure_cmd` `menuconfig_cmd` `analyze_cmd` `build_cmd` `rebuild_cmd` `clean_cmd` `flash_cmd` | Command templates with `{preset}` `{build_dir}` `{elf}` `{cc}` `{cxx}` `{gdb}` placeholders; split on whitespace/quotes without a shell; an empty `menuconfig_cmd` / `analyze_cmd` hides its button |
| Tools | `analyze_cmd` + current ELF | Optional Cppcheck/clang-tidy command (Config → Tools **Run analysis**, diagnostics in Output) and ELF memory usage report parsed directly from the current ELF |
| Debug | `debug_backend` | `jlink` (J-Link GDBServer) or `probe-rs` (`probe-rs gdb`) |
| Debug | `jlink_device`, `jlink_gdbserver` | J-Link device name (e.g. `HC32F460xE`) and `JLinkGDBServerCL` path (auto-detected when empty) |
| Debug | `probe_rs_chip`, `probe_rs_chip_yaml`, `probe_rs_program` | probe-rs target chip, optional custom chip-description YAML, probe-rs executable path |
| Debug | `debug_protocol`, `debug_speed`, `debug_port`, `gdb_path` | SWD/JTAG/cJTAG (cJTAG requires J-Link; probe-rs supports SWD/JTAG only), probe speed in kHz (shared by Flash and Debug: J-Link `-Speed` / probe-rs `--speed`), port (0 = auto-pick a free loopback port, preferring 2331/1337), GDB program (default `arm-none-eabi-gdb`) |
| Debug | `debug_load`, `debug_reset_halt`, `debug_run_to_main`, `debug_build_before_start` | Whether to `load` the ELF after connecting, whether to reset and halt, whether to stop at `main` like a native run configuration, and optional Build-before-Debug (default off) |
| Flash | `flash_backend`, `flash_file`, `flash_address`, `flash_erase`, `flash_reset`, `flash_run` | `command` (legacy project command), `auto`, `jlink`, or `probe-rs`; preferred artifact and .bin load address. New projects use Agent-native flash; probe-rs has one combined `--reset` option |
| Target | Target profile selector / **Refresh targets** | All targets come from external target packs (`targets/<id>/target.json` + optional probe-rs YAML; schema 1/2, schema 2 supports multiple Flash/RAM regions); Agent has no built-in MCU table. `targets/base` is an ordinary editable starter pack; selecting a profile fills core, device/chip and primary memory layout; values remain editable; recently selected profiles/chips (`target_history`) and presets (`preset_history`) are remembered per project (up to 16, newest first) and listed first in the toolbar/Config suggestions |
| New project | External template packs / **Refresh templates** | Files and Core options come from `templates/<id>/template.json` + files (`templates/README.md`); repo packs include generic Cortex-M, RISC-V RV32 and RV64. No template text or core list is hardcoded in plugin/Agent; rendered by the plugin with `{{placeholder}}` substitution and written only after confirmation |
| Serial | `serial_position`, `serial_port`, `serial_baud`, `serial_baud_history`, `serial_data_bits`, `serial_parity`, `serial_stop_bits`, `serial_flow_control`, `serial_dtr`, `serial_rts`, `serial_auto_reconnect`, `serial_line_ending`, `serial_command_gap_ms`, `serial_idle_ms` | Serial pane position `right` / `bottom` / `tab`; default port/baud/line format (5–8 data bits, None/Even/Odd parity, 1/2 stop bits, None/Software/Hardware flow control, DTR/RTS), auto-reconnect after unexpected disconnect, line ending, TX pacing and RX-quiet wait — all editable in the serial pane's **⚙ 参数** panel |
| Serial | `serial_quick_visible`, `serial_quick_commands` | Quick-command column visibility and entries with `name` / `text` / `ending` (`CRLF` / `LF` / `NONE`); export/import JSON buttons in the column header |

**Auto-detection (read-only)**: on first project open the Agent's `project.inspect` reads
`CMakePresets.json`, `.openidea/settings.toml`, `mcu-tools.toml`, `.vscode/launch.json`,
`chips/*/chip.cmake` and `chips/*/probe-rs/*.yaml`; the plugin also checks the root for
`Kconfig` (and generates a `menuconfig` template when present). Detection only fills empty
or default fields and never overwrites user-edited values; older saved configurations are
automatically extended with new fields. `Detect toolchain` calls `toolchain.detect`
(ARM and common RISC-V GCC/GDB toolchains, including all PATH/Windows-registry candidates,
CMake, Ninja, probe-rs, J-Link). Config has a **Toolchain** group: Toolchain family
`auto/arm/riscv/custom` and an optional GCC program field (pick a detected candidate or
type a path); matching GCC/GDB are auto-filled while empty, still the ARM default, or
previously auto-selected, while explicit custom paths are preserved. Automatic detection only
probes trusted PATH / Windows-registry installations; project `TOOLCHAIN*` directories from
`CMakePresets.json` are displayed as suggestions and are never executed automatically — clicking
a hint explicitly applies its resolved GCC/GDB path. `{cc}` can be used
in Configure/Build commands. `Re-detect project` re-reads the project files.

Optional project metadata in `mcu-tools.toml` provides generic debug/flash defaults (no
chip hardcoding in the plugin): `[debug]` accepts `backend` (`jlink`/`probe-rs`), `device`
(J-Link device), `protocol` (`swd`/`jtag`/`cjtag`), `speed` (kHz) and `probe_rs_chip`;
`[flash]` accepts `backend` (`jlink`/`probe-rs`/`auto`/`command`), `file`, `address`, and
`erase`/`reset`/`run` booleans. Detection only fills default/empty fields; unsafe project
artifact paths are rejected and user-edited values are preserved.

### 1.3 Build / flash jobs

- Every job runs as a child process in the Agent and **streams** stdout/stderr to the Output tab; it can be cancelled with `Cancel`.
- `Build + Flash` runs the build first and chains Flash only on success; failures/cancellations stop there.
- The status strip refreshes the ELF path, size and modification time.
- Default command templates use `cmake --preset {preset}` when `CMakePresets.json` presets exist, otherwise
  `cmake -S . -B {build_dir}` / `cmake --build {build_dir}`. Existing projects default to their own
  `... --target flash` custom command; the new-project wizard configures Agent-native J-Link Commander /
  `probe-rs download` flashing instead (including external target-pack YAML resolution) and does not write a
  CMake flash target or debug scripts into the project.
- Build/flash output is parsed for GCC/Clang `file:line[:col]: error|warning|note` diagnostics shown above the log;
  log lines with error/failure/abort/cancel keywords are highlighted red with a `✖` prefix, warnings amber with `⚠`,
  and OK/success/done/completed/verified/build-target lines green with `✔` (appended as plain-text DOM nodes, so log
  HTML is never interpreted and copy keeps literal text; filename-like tokens such as `failed.c`/`done.c.obj` stay
  neutral); click in the Output log and use `Ctrl+A` to select the log text and `Ctrl+C` to copy it (a drag selection
  copies only the selected text); `compile_commands.json` locations are detected and reported in Config.
- J-Link tool auto-discovery: `JLinkGDBServerCL` and J-Link Commander (`JLink.exe` / `JLinkExe`) are located from
  `JLINK_GDBSERVER` / `JLINK` / `JLINK_INSTALL_PATH`, the SEGGER Windows registry
  `SOFTWARE\SEGGER\J-Link\InstallPath` (`HKLM`/`HKCU`, including `WOW6432Node`), standard
  `Program Files/SEGGER/JLink*` directories, or the directory of the configured `JLinkGDBServerCL`; adding SEGGER
  to `PATH` is not required. `probe-rs` uses the configured path or `PATH`.

### 1.4 In-IDE debugging (GDB/MI)

One uniform design: **a GDB server (one of two backends) + `arm-none-eabi-gdb -i=mi <elf>`**, with the Agent parsing MI records and forwarding them.

- **J-Link backend**: `JLinkGDBServerCL -select USB -device <device> -if SWD|JTAG|cJTAG -speed <kHz> -port <port> -LocalhostOnly 1 -nogui` (plus `-JTAGConf -1,-1` for JTAG/cJTAG); reset/halt uses separate `monitor reset` + `monitor halt` commands (J-Link rejects `monitor reset halt`). J-Link flash mirrors the EIDE Commander flow: `-ExitOnError 1 -AutoConnect 1 -Device <device> -If SWD|JTAG|cJTAG -Speed <kHz> -CommandFile <script>` (plus `-JTAGConf -1,-1` for JTAG/cJTAG); the script only runs `r`, `halt`, optional `erase`, `loadfile` (BIN with `,0x<address>`), optional `r`, optional `go`, `exit` — it does not re-select the interface or add a second `connect`.
- **probe-rs backend**: `probe-rs gdb --chip <chip> [--chip-description-path <yaml>] --protocol swd|jtag --speed <kHz> --gdb-connection-string 127.0.0.1:<port> [--reset-halt]`. probe-rs does not support cJTAG; cJTAG requests fail with a clear error instead of falling back to SWD. External target packs supply the chip-description YAML automatically when the chip is not in probe-rs' built-in table.
- The Agent waits for the server (up to 20 s; early exit includes the server log tail), then starts GDB with
  `-target-select extended-remote`, optionally `load`s the ELF, optionally halts/continues, and queries stack/variables/registers/breakpoints. GDB/server crashes clean up the other process and release the session.
- Supported actions: start/continue/halt, step over/into/out, reset and halt, **reset-to-main (`Main`)**, stop, refresh, breakpoints (`file:line` or function, plus condition/log message/enabled/disabled metadata), **Run to Cursor** (temporary breakpoint, editor context menu / `Ctrl+Alt+F10`), Watch, Memory, read-only Disassembly, frame selection, and **Build before Debug** (optional).
- Debug tab: **Watch**, **Memory**, **Disassembly**, **Breakpoints** (enable/disable, inline condition/log edit), **Call Stack**, **Variables**, **Registers**, **Debug Console**. Running-state guards prevent stale toolbar clicks from sending illegal GDB commands.
- `debug_load=true` loads the ELF first; `debug_reset_halt=false` attaches without resetting. With `run_to_main=false`, the attach/reset halt is treated as the real initial stop.
- The status strip shows states like `debug: stopped at main.c:42 (func)`; the Debug tab is activated on stop, and when a stop has a source position the matching file is opened in the IDE editor at that line.
- Port `0` (auto) tries the backend default and falls back to the first bindable loopback port; this avoids Windows/Hyper-V/WSL reserved port ranges (e.g. 1337 blocked with `os error 10013`).
- When `load` is enabled on J-Link, the Agent resets/halts again after flashing so SP/PC/VTOR come from the new image before running to `main`. For probe-rs with `load=true` and `reset_halt=true`, the Agent runs native `probe-rs download` first and then starts a fresh GDB server with `--reset-halt`, avoiding stale core state after GDB `load` (which otherwise can run into `Default_Handler`). `to_main`/`reset` use probe-rs' supported `monitor reset halt`. External target packs should be installed so probe-rs can resolve their YAML; if an external flash flow was used, disable **load** as with a native "fastest (no flash)" configuration.
- **Backend abstractions**: Agent-native flash and J-Link/probe-rs debug differences live behind `FlashBackend` / `DebugBackend` traits (server launch, readiness, reset/halt sequence, pre-flash and GDB `load` strategy), so adding another backend is a new implementation plus a factory arm rather than more `if backend ==` branches in runtime flow.
- Conditional/log/disabled breakpoints, Watch, Memory and Disassembly are persisted per project; the Debug list and editor end-of-line `● BP` markers share one breakpoint source.

### 1.5 Serial terminal

- Three positions: **right** (default, 50% of the workspace width, draggable splitter), **bottom**, or **main-area tab**.
- Connection: port dropdown + refresh (USB adapters show VID:PID/manufacturer/product/serial number in the **⚙ 参数** panel), baud input with a ▾ common-rate menu (9600...2000000) and custom values (300...4000000 accepted), connect/disconnect, status message showing the effective framing (e.g. `8N1`). The **⚙ 参数** panel in the serial pane configures data bits (5–8), parity (None/Even/Odd), stop bits (1/2), flow control (None / Software XON-XOFF / Hardware RTS-CTS), DTR/RTS toggles (useful for auto-reset/download circuits; RTS is owned by the driver under hardware flow control), optional **断线重连** (up to 5 retries with 1–5 s backoff after unexpected disconnect; manual Disconnect never retries), and TX gap / RX-idle pacing. Changing connection parameters takes effect on reconnect. A 6-second timeout resets both the page and plugin state; unexpected disconnects release the Agent session/threads and allow immediate or automatic reconnect. A single command is sent immediately; back-to-back queued commands use the TX gap / RX-idle pacing.
- Terminal: **ANSI colours** (SGR reset/bold/dim/italic/underline/inverse, 30-37/90-97 foreground, 40-47/100-107 background,
  `38;5;n` 256-colour and `38;2;r;g;b` true-colour, palette adapted to the IDE light/dark theme), timestamps toggle,
  auto-follow, pause rendering (buffers in background), keyword filter, clear, save log (written to the plugin directory and
  opened in the editor), and mirroring to the native Output channel `embedded-serial` (plain text with ANSI stripped,
  escape sequences split across chunks handled correctly). Click in the serial receive log and use `Ctrl+A` to select
  all receive text and `Ctrl+C` to copy the selection (or the whole log when nothing is selected); copies stay limited
  to the focused log pane.
- TX box: multi-line textarea (~4 lines by default), one-click expand/collapse, resizable from the bottom-right corner;
  `Enter` sends, `Shift+Enter` inserts a newline; line ending CRLF / LF / none; `↑`/`↓` recall up to 50 session commands
  (draft preserved).
- **Quick-command column** (right of the serial pane, closable): `+` adds a command (optional name, text, independent
  terminator CRLF/LF/none), edit and delete; **导出/导入** export the list as `{format:"openidea-embedded-quick-commands",version:1,commands:[...]}`
  JSON (written to the plugin directory and opened in an editor) and import a picked JSON file via the Agent (merge,
  dedupe by text+ending, max 64; paste-JSON fallback when the host file picker is unavailable); clicking sends `text + terminator`;
  visibility and list are persisted per project.
- UTF-8 is decoded across read chunks on the Agent side, so multi-byte characters are never split.

### 1.6 Misc

- `Embedded: Ping Agent` command: one-shot `system.ping` returning the protocol version.
- Probe detection: the status-strip `Detect probe` button runs `<probe program> list` and shows a summary (hover for the full output).
- Multiple open project windows do not interfere: the plugin keeps independent sessions, Agent child processes and poll timers per project root.

---

## 2. Repository layout

```
.
├─ Cargo.toml                  # root workspace (crates/embedded-protocol + agent; excludes plugin)
├─ crates/embedded-protocol/   # JSON-RPC request/response types (protocolVersion "1.0", 1 MiB line limit)
├─ agent/                      # native Agent: openidea-embedded-agent
│  └─ src/
│     ├─ main.rs               # NDJSON service loop + method dispatch + async toolchain.detect
│     ├─ jobs.rs               # long-running jobs, bounded output lanes, process-tree cleanup
│     ├─ inspect.rs            # project.inspect / file.stat / file.glob / file.read / debugHints / compile_commands
│     ├─ device.rs             # external target-pack loader, device.list, probe-rs YAML resolution (no built-in MCU data)
│     ├─ template.rs           # external project-template pack scanner/reader (template.list)
│     ├─ memory.rs             # pure-Rust ELF32/64 memory-usage analyzer
│     ├─ flash.rs              # Agent-native J-Link Commander / probe-rs download construction
│     ├─ probe.rs              # probe.list
│     ├─ serial.rs             # serial pull ring buffer, ordered TX, streaming UTF-8 decode
│     ├─ diag.rs / toolpath.rs # diagnostics ring log / merged tool PATH
│     └─ debug.rs              # GDB server + GDB/MI driver entry; modules in debug/{mi,backend,breakpoints,session}.rs
├─ targets/                    # external MCU target packs (base starter + vendor packs)
├─ templates/                  # external project-template packs (generic Cortex-M / RISC-V)
├─ plugin/                     # OpenIDEA WASM plugin (separate crate outside the root workspace)
│  ├─ plugin.toml              # manifest: views/commands/mainToolbar menus/capabilities
│  ├─ icons/*.svg              # plugin and main-toolbar icons (coloured)
│  ├─ src/config.rs            # ProjectConfig, defaults, detection merge, template expansion, command splitting
│  ├─ src/scaffold.rs          # generic external-template renderer + validation (no embedded project templates)
│  ├─ src/lib.rs               # plugin entry/state structs, Plugin/Views impl and tests
│  ├─ src/agent.rs             # persistent Agent bridge, polling and notification handling
│  ├─ src/serial.rs            # serial framing helpers and SessionState serial ops
│  ├─ src/debug_ops.rs         # debug start/commands, breakpoints and watch ops
│  ├─ src/job_ops.rs           # build/flash jobs, target resolution and toolchain ops
│  ├─ src/workbench_ops.rs     # workbench message/config/scaffold/tool ops
│  └─ web/                     # workbench.html + js/{core,config,output,debug,serial,status,messages,wiring}.js / shared.js / shared.css (single-page UI)
├─ plugin/dist/plugin.wasm     # build output (gitignored; generated locally)
├─ docs/                       # specification, verification (U01–U119), plans
├─ scripts/                    # verify.ps1/.bat, release.ps1, update-local.ps1, stress_agent.py, check_workbench.py, check_static.py
├─ .github/workflows/ci.yml    # CI: Agent tests/build, plugin wasm, UI smoke + static checks, RustSec dependency audit, stress
└─ README.md / README.zh-CN.md
```

---

## 3. Building

### 3.1 Requirements

- Rust stable (edition 2024, >= 1.85 recommended; verified on 1.101.0 locally) and Cargo.
- The `wasm32-wasip2` target (`rustup target add wasm32-wasip2`).
- Native tools (as needed): `arm-none-eabi-gcc` or a RISC-V GCC (`riscv-none-elf-gcc`, `riscv-none-embed-gcc`,
  `riscv64/32-unknown-elf-gcc`, `riscv32/64-esp-elf-gcc`), `cmake`, `ninja` (build); the matching
  `arm-none-eabi-gdb` or RISC-V GDB, `JLinkGDBServerCL.exe` or `probe-rs` (debug); serial port drivers (serial).
  Non-preset/RISC-V projects can configure Configure/Build/Rebuild/Clean and ELF patterns manually in Config.
- On Debian/Linux the Agent additionally needs `build-essential pkg-config libudev-dev` (for `serialport`) and
  Rust >= 1.88 (the code uses `let` chains; Debian 13's `trixie-backports` rustc 1.99 works).

### 3.2 SDK dependency and local build environment

- `plugin/Cargo.toml` depends on the official v0.1.61 SDK:
  `openidea-plugin = { git = "https://github.com/l0ng-ai/openidea", tag = "v0.1.61" }`.
  The first build needs access to GitHub (Cargo caches the git dependency in `~/.cargo/git`).
- Windows machines with MSVC Build Tools, and macOS/Linux machines, can use the default toolchain directly.
- The development machine used for 0.1.0/0.2.0 has no MSVC linker and builds with TDM-GCC (`stable-x86_64-pc-windows-gnu`) plus a
  local `.cargo/config.toml` pointing `LIBRARY_PATH` at a copy of `libgcc_eh.a`. Those machine-specific files are **not
  committed** (see `.gitignore`); other machines do not need them.

### 3.3 Build the Agent

From the repository root:

```powershell
cargo test --workspace
cargo build --release -p openidea-embedded-agent
# output: target\release\openidea-embedded-agent.exe
```

On Debian/Linux (verified in WSL Debian 13 with rustc 1.99.1):

```sh
apt-get install -y build-essential pkg-config libudev-dev cargo rustc
CARGO_TARGET_DIR=/tmp/embedded-target-linux cargo build --release -p openidea-embedded-agent
# output: /tmp/embedded-target-linux/release/openidea-embedded-agent
```

### 3.4 Build the plugin

```powershell
cd plugin
cargo test --release
cargo build --release --target wasm32-wasip2
Copy-Item target\wasm32-wasip2\release\openidea_embedded_plugin.wasm dist\plugin.wasm -Force
```

With the official CLI installed (`cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.61 ide-host --bin openidea-plugin`),
this is equivalent to `openidea-plugin build`; the CLI also provides `check`, `link` and `pack`.

See [`PUBLISHING.md`](PUBLISHING.md) (Chinese) for the full release, signing and marketplace registration steps.

---

## 4. Installation

The plugin id is `wjsxgd.embedded` (publisher `wjsxgd`). The `.oiplugin` package contains the WASM plugin and web page only;
**it does not contain the Agent** — the Agent is a companion binary published in the same repository's GitHub Releases.

1. **Get the Agent executable, target packs and templates**: download the assets for the current release from the GitHub Release
   (<https://github.com/wjsxgd-wj/openidea-embedded/releases>):
   - **Recommended one-download bundle**: `openidea-embedded-bundle-<version>-windows-x64.zip` or
     `openidea-embedded-bundle-<version>-linux-x64.zip`; extract it to one permanent folder (for example
     `C:\Tools\openidea-embedded\`). It contains the Agent executable, `wjsxgd.embedded-<version>.oiplugin`, `targets/`,
     `templates/` and `INSTALL.md` side by side, so target/template packs are found automatically after selecting that Agent;
   - Individual assets (for updates or custom layouts): `openidea-embedded-agent-windows-x86_64.exe` (Windows x86-64) or
     `openidea-embedded-agent-linux-x86_64` (Linux x86-64), `openidea-embedded-targets-<version>.zip` (e.g.
     `openidea-embedded-targets-0.2.6.zip`) and `openidea-embedded-templates-<version>.zip` (e.g.
     `openidea-embedded-templates-0.2.6.zip`);
   - `SHA256SUMS.txt` to verify the downloads (`Get-FileHash -Algorithm SHA256` / `sha256sum`).

   When using the individual assets, unpack the Agent to a permanent location (optionally rename the Windows download to
   `openidea-embedded-agent.exe` so it can be found on `PATH`) and unpack `targets/` and `templates/` next to it, or copy
   pack folders into `%APPDATA%\openidea-embedded\targets` / `~/.config/openidea-embedded/targets` and
   `%APPDATA%\openidea-embedded\templates` / `~/.config/openidea-embedded/templates` / the project's
   `.openidea/embedded-targets` / `.openidea/embedded-templates` (see [`targets/README.md`](targets/README.md) and
   [`templates/README.md`](templates/README.md), including `OPENIDEA_EMBEDDED_TARGET_DIRS` /
   `OPENIDEA_EMBEDDED_TEMPLATE_DIRS`). Agent has no built-in MCU table or project templates;
   alternatively build Agent from source (section 3.3) and copy this repository's `targets/` and `templates/` beside it.
2. **Install/load the plugin**:
   - Marketplace or package: Settings -> Plugins -> install from the marketplace, or the gear menu -> **Install from package file...** and pick the `.oiplugin`. The plugin and publisher key are listed in the official marketplace index, so both paths work with the default index (a custom marketplace URL must also include the `wjsxgd` publisher key);
   - Development mode: add the absolute path of this repository's `plugin` directory to the `paths` list in
     `%APPDATA%\ai.l0ng.openidea\plugins\links.json` (what `openidea-plugin link` does); then Settings -> Plugins -> Reload.
3. **Grant permissions** (Settings -> Plugins -> OpenIDEA Embedded -> Permissions):
   - `project.read` (low): read the project root and configuration files, detect Kconfig;
   - `storage` (low): store workbench configuration per project;
   - `process:openidea-embedded-agent` (high): start the Agent. Grant it by letting the IDE resolve
     `openidea-embedded-agent` from `PATH`, or choose the executable downloaded in step 1 on the permissions page; the IDE
     pins its absolute path and file hash. **After rebuilding/replacing the Agent the hash changes, so revoke and re-select it**
     (the IDE rejects an executable with an old hash).
4. Open the **Embedded** tool window in the project window (docked at the bottom by default; clicking the plugin icon on the
   IDE main toolbar also reveals it and runs the action).

### 4.1 Permissions (why each capability is needed)

The plugin requests five optional capabilities (`project.write` is only for optional new-project scaffolding; `editor.read` is only for the cursor breakpoint command) and **no** `network:` capability:

| Capability | Risk | Purpose |
|---|---|---|
| `project.read` | Low | Read the current project root and `CMakePresets.json`, `.openidea/settings.toml`, `mcu-tools.toml`, `Kconfig`, etc. to auto-fill configuration; never writes project files |
| `storage` | Low | Persist workbench configuration (preset, command templates, debug backend, serial port, quick commands) per project across reloads/restarts |
| `process:openidea-embedded-agent` | **High** | Start the local Agent process built from the same open-source repository: project inspection, toolchain detection, user-configured build/flash commands, GDB server + GDB, serial ports. OpenIDEA's WASM sandbox has no serial-port, raw TCP or long-lived process-tree APIs, and its synchronous call model does not suit long sessions, so these operations live in the native Agent |
| `project.write` | Low (optional) | Generate a minimal Cortex-M project skeleton only after the user confirms the new-project prompt in a folder without a build. Never overwrites existing files; no debug adapter or native run configuration is written |
| `editor.read` | Low (optional) | Read the active editor cursor file/line for "Embedded: Toggle Plugin Breakpoint at Cursor" and "Run to Cursor"; never edits source files |

If `process:openidea-embedded-agent` is denied, the UI still opens and configuration can be edited, but project inspection,
build, flash, debug and serial are unavailable. External tools (`cmake`, `arm-none-eabi-gcc`, `arm-none-eabi-gdb`,
`JLinkGDBServerCL` or `probe-rs`) are installed by the user and started by the Agent as child processes; the plugin does not
declare `process:` capabilities for them. When the Agent is missing or unauthorized, the workbench shows a banner with
**Open permissions** and **Download Agent** buttons.

> Note: on Windows, OpenIDEA 0.1.63 (WebView2) does not route subresources for plugin web views moved to Float/Window,
> so the page scripts never initialize (upstream issue [#14271](https://github.com/l0ng-ai/openidea/issues/14271), fixed by
> [PR #14372](https://github.com/l0ng-ai/openidea/pull/14372) on main and pending an OpenIDEA release). Keep the Embedded
> window docked on Windows until a release with that fix; Linux (WebKitGTK) works detached. The serial pane is built into
> the workbench page and needs no separate window.

---

## 5. Usage

### 5.1 Configuration

Open `Embedded` -> `Config` tab (or click the gear). Fields are pre-filled on first project open:
- Pick the active preset and optionally click `Set as default` (also switchable from the toolbar dropdown);
- Review the build command templates and ELF pattern; the status strip should show the found ELF path and size;
- Edit the debug backend, device, GDB server path, etc.; changes are saved automatically.

### 5.2 Build and flash

- `Configure` generates the build directory -> (optional) `menuconfig` -> `Build` / `Rebuild` / `Clean`, with logs streaming in the `Output` tab;
- `Flash` programs directly; `Build + Flash` programs only after a successful build; `Cancel` aborts the running job.

### 5.3 Debugging

1. Make sure the ELF exists (build once; the status strip should show it).
2. Connect the debug probe; if the board has a soft power switch, press and hold it first.
3. Click `Debug` (attaches and halts; `debug_load` loads the ELF first); the Debug tab opens automatically. Optional **Build before Debug** in Debug · target builds and refreshes the ELF first.
4. Add breakpoints in Breakpoints (`main.c:42` or a function name), or use the editor context menu / `Ctrl+Alt+F8` to toggle a plugin breakpoint at the cursor. Enable/disable, edit condition/log message, and use `Main` (reset to main), `Run to Cursor`, Watch, Memory and Disassembly while paused. `Continue` runs; `Step Over/Into/Out`, `Halt` and `Reset` control execution; errors appear in Debug Console and toasts. `Stop` ends the session and terminates GDB/GDB server (no orphan processes).

### 5.4 Serial

1. In the serial pane (right side by default, 50% width) choose port and baud, then click Connect.
2. Coloured logs stream live; toggle timestamps/follow/pause/filter, clear, save log (plain text opened in the editor), or
   reveal the native IDE Output channel `Embedded Serial` (works even with native floating windows).
3. Type in the bottom TX box; `Enter` sends, `Shift+Enter` inserts a newline; expand/collapse or drag its bottom-right corner to resize.
4. In the quick-command column click `+` to add commands with their own line ending (CRLF / LF / none); click a command to send it;
   close the column with its close button or the toolbar toggle.

---

## 6. Agent JSON-RPC protocol

Transport: UTF-8 NDJSON over stdin/stdout, one JSON-RPC 2.0 object per line, 1 MiB max input line.
Responses and notifications share one write queue; **a job's response is guaranteed to precede any notification for that job**.
The Agent stays alive until stdin closes (EOF terminates all jobs, serial ports and debug processes). Debug logs go to stderr only.

### 6.1 Requests

| Method | Params | Result / notes |
|---|---|---|
| `system.ping` | `{}` | `{ok, protocolVersion:"1.0", agent}` |
| `system.info` | `{}` | `{name, version, protocolVersion, platform, architecture}` |
| `toolchain.detect` | `{}` | async detect (5 s timeout per tool): `{armGcc, riscvGcc, cmake, ninja, gdb, riscvGdb, toolchains[], probeRs, jlinkGdbserver, cppcheck, clangTidy, armReady, riscvReady, ready}`; tool entries `{available, program, version?/error?, candidates?}`, `toolchains[]` entries `{family, prefix, gcc, gccVersion, gdb, gdbVersion}` |
| `device.list` | `{probe_rs?, include_probe_rs_chips?, chip?, chip_yaml?, pack_dirs?}` | `{targets[], probeRsChips[], packs[], jlinkDefaults{}, warnings[]}`; loads only external target packs (no built-in MCU table) + runtime `probe-rs chip list` when `include_probe_rs_chips` is not false |
| `template.list` | `{template_dirs?}` | `{templates[{id,name,description,core_family,cores,default_core,variables,files[{path,text}],dir}], warnings[]}`; scans only external `templates/<id>/template.json` packs |
| `diagnostics.snapshot` | `{}` | `{agentVersion, protocolVersion, lines[]}` (bounded diagnostic ring) |
| `flash.start` | `{tool:"jlink"\|"probe-rs", file, device?/chip?, jlink_gdbserver?/jlink_commander?/probe_rs?, chip_yaml?, protocol?, speed?, address?, erase?, reset?, run?}` | starts Agent-native flash job: `{jobId}`; creates/cleans J-Link temp scripts; J-Link tools are auto-discovered when omitted |
| `project.inspect` | `{}` | `{root, cmakePresetsFile, presets[], activeProfile, enabledPresets, mcuTools, debugHints}`, read-only over the current working directory |
| `file.stat` | `{path}` | `{exists, path, size?, modifiedMs?}` |
| `file.glob` | `{pattern}` | `{pattern, matches:[{path,size,modifiedMs}]}` (newest first, max 50; `*`/`?` per segment; rejects `..`/absolute paths) |
| `file.read` | `{path}` | `{path, size, text}` (UTF-8 text file, max 1 MiB; absolute paths allowed for host-picked files) |
| `memory.analyze` | `{elf}` | `{path, class, endian, entry, sections[], symbols[], summary{flash,ram,text,data,bss,sectionCount,symbolCount}}`; pure-Rust ELF32/64 parser, no external tools, 64 MiB cap |
| `probe.list` | `{backend?, program?, jlink_gdbserver?, jlink_commander?}` | J-Link backend reports found J-Link tool paths; probe-rs backend runs `<program> list` (10 s timeout) -> `{available, backend?, program, exitCode?, raw, error}` |
| `job.start` | `{kind, label?, program, args[]}` | `{jobId}`; child output is streamed, see notifications |
| `job.cancel` | `{jobId}` | `{cancelled: bool}` (kills the job process tree) |
| `serial.list` | `{}` | `{ports:[{port, kind, vid?, pid?, serialNumber?, manufacturer?, product?}]}` (USB metadata when available) |
| `serial.open` | `{port, baud, dataBits?, parity?, stopBits?, flowControl?, dtr?, rts?}` | `{sessionId, port, baud, dataBits, parity, stopBits, flowControl, dtr, rts, warnings[]}` (defaults 115200 8N1, no flow control, DTR/RTS on) |
| `serial.write` | `{sessionId, text, gapMs?, idleMs?}` | `{written, queued:true}` (ordered TX queue with pacing) |
| `serial.read` | `{sessionId, afterSeq?, maxChunks?, maxBytes?}` | `{chunks[{seq,ts,text}], nextSeq, lastSeq, oldestSeq, droppedBytes, overflow, closed, closedReason?}` |
| `serial.close` | `{sessionId}` | `{closed, sessionId}` |
| `debug.start` | `{backend, elf, device?, chip?, chip_yaml?, probe_rs?, jlink_gdbserver?, gdb_path?, protocol?, speed?, port?, load?, reset_halt?, run_to_main?, continue?, breakpoints?, watch?}` | `{sessionId, backend, port, elf}` |
| `debug.stop` | `{}` | `{stopped:true}`; cleanly terminates GDB/GDB server |
| `debug.continue` / `debug.halt` / `debug.step_over` / `debug.step_into` / `debug.step_out` | `{}` | `{sent:true}` (guarded while target is running) |
| `debug.reset` | `{}` | `{reset:true}`: backend-specific reset+halt, then refresh stack/variables/registers/breakpoints |
| `debug.to_main` | `{}` | `{requested:true}`: reset/halt, temporary breakpoint at `main`, continue (J-Link `monitor reset` + `monitor halt`; probe-rs `monitor reset halt`) |
| `debug.refresh` / `debug.break_list` | `{}` | `{requested:true}`: re-query stack/variables/registers/breakpoints |
| `debug.break_insert` | `{location, condition?, log_message?, enabled?}` | `{requested:true}` (e.g. `main.c:42` or `main`) |
| `debug.break_delete` | `{number}` | `{requested:true}` |
| `debug.break_sync` | `{breakpoints:[...]}` | `{requested:true}`; replaces GDB breakpoints with the saved list (queues/resumes safely when running) |
| `debug.watch` / `debug.read_memory` / `debug.disassemble` / `debug.select_frame` / `debug.run_to` | see Config/Debug UI | `{requested:true}` / `{queued:true}` (paused-only; memory <= 1 KB, disassembly <= 0x400 bytes) |

### 6.2 Notifications (no id)

| Method | Params |
|---|---|
| `job.output` | `{jobId, stream:"stdout"\|"stderr", text}` |
| `job.exit` | `{jobId, code, success, cancelled, error?}` |
| `output.overflow` | `{lane:"low", dropped}` when the bounded low-priority output lane drops lines (explicit overflow notice) |
| `serial.data` | `{sessionId, text}` (legacy push shape; current RX uses `serial.read`) |
| `serial.closed` | `{sessionId, reason}` |
| `debug.state` | `{state:"starting"\|"running"\|"halted"\|"stopped"\|"exited", ...}` |
| `debug.stopped` | `{reason, func, file, fullname, line, addr, threadId}` |
| `debug.stack` | `{frames:[{level, func, file, fullname, line, addr}]}` |
| `debug.variables` | `{variables:[{name, value, type?}]}` |
| `debug.registers` | `{registers:[{number, value}]}` |
| `debug.breakpoints` | `{breakpoints:[{number, type, enabled, func, file, fullname, line, addr, condition, location}]}` |
| `debug.watch` | `{expression, value?/error?}` |
| `debug.memory` | `{begin, contents, length}` |
| `debug.disassembly` | `{instructions:[{address, func, offset, instruction, source}]}` |
| `debug.console` | `{text}` (GDB console/log stream) |
| `debug.error` | `{msg}` |

Examples:

```powershell
'{"jsonrpc":"2.0","id":1,"method":"system.ping","params":{}}' | .\target\release\openidea-embedded-agent.exe
'{"jsonrpc":"2.0","id":2,"method":"toolchain.detect","params":{}}' | .\target\release\openidea-embedded-agent.exe
```

---

## 7. Tests

- Agent (`cargo test --workspace`, 85 tests): toolchain/unknown method, RISC-V GCC/GDB candidate detection list
  (including Nuclei prefix), project toolchain hints resolved without execution plus a mock-runner regression proving project-local `TOOLCHAIN_DIR` binaries are never probed, multi-install toolchain PATH scanning with sibling GDB, inspect/glob/stat/read plus `buildPresets`/`mcu-tools.toml` debug+flash metadata inspection, cJTAG J-Link Flash/Debug arguments and probe-rs rejection, ELF32 memory-usage analysis, job run/cancel/ordering and overflow notices,
  simulated high-throughput serial ring/UTF-8/overflow, serial line-option parsing/USB metadata, register-name mapping,
  external target-pack loading/validation (base/vendor packs, schema 1/2, multi-Flash/RAM regions and J-Link defaults,
  RISC-V probe-rs YAML core/regions; no built-in target catalog), external template pack scanning/validation/reading,
  native flash command construction/cleanup (including keeping J-Link's standard pre-flash compare so unchanged flash is skipped), J-Link field validation, project-root artifact containment
  (outside/`..`/symlink escape rejected before debug or flash), GDB/MI parsing
  (stopped/stack/variables/registers/breakpoints/watch/memory/disassembly/console/error/escapes),
  `FlashBackend`/`DebugBackend` strategy tests and run-to-main guards.
- Plugin (`cd plugin; cargo test --release`, 83 tests): response parsing, config defaults/detection merge/sanitize/template
  expansion and argv-safe command splitting/substitution (`{cc}`/`{cxx}`/`{gdb}`/`{configure_preset}` included),
  separate configure preset vs CMake build presets (`buildPresets` profiles), editable preset/target_profile/toolchain fields
  persistence, toolchain family/GCC/GDB selection with multi-ARM candidates and explicit-path preservation, serial line
  settings persistence/connect overrides/agent `serial.open` parameters, quick-command export/import merge/dedupe/cap,
  ANSI stripping across chunks, flash parameters/legacy fallback, target mapping ambiguity, generic external-template
  rendering/validation (Cortex-M/RISC-V repo templates, CMake configure+build when toolchain available),
  serial cleanup/timeout, debug notification/guards, breakpoint/watch persistence, page messages, unsafe
  detected/configured ELF/flash paths rejected before agent requests, `toolchain.detect` requests never forwarding project toolchain hints, cJTAG protocol support and probe-rs cJTAG rejection, `mcu-tools.toml` debug/flash default prefill and one-time marker, flash protocol mismatch rejection before launch, metadata recovery after a full identity reset (partial empty fields preserve explicit SWD/speed/flash), Apply project metadata no-metadata error handling, and selected-preset preference when multiple build artifacts match.
- Page: `web/workbench.html` passes `node --check` and every referenced element id exists; `scripts/ui_smoke.mjs` drives
  78 real DOM checks in headless Edge/Chrome (Config tabs incl. Tools, presets, configure preset/buildPresets profiles, target, recent target/preset ordering, toolbar and Config preset list sync, saved serial pane position restore, old-Agent version warning, project protocol vs mcu-tools mismatch hint, Apply project metadata action and disabled state without metadata, project toolchain hints applied only on explicit click, cJTAG protocol option, directly editable bounded numeric inputs including custom serial baud history and common-rate menu, Plugin/Agent version display, visible button chrome on action buttons,
  Build/Flash/Debug actions color-coded by icon only (neutral button border/background/text; no wrapper groups; Cancel independent), inline Embedded title/toolbar, Output log error/warn/ok line highlighting with icons, filename-safe matching (including hyphenated names), DOM text escaping and incremental append/reclassification with 400k cap trimming, Output right-click Clear output, Output and serial receive log click + Ctrl+A select-all and Ctrl+C copy (pane-isolated), collapsible help rows, toolchain, registers/SP, memory report, analyze command, dynamic template/core options, serial settings/history/reconnect/metadata/saved custom baud rates,
  quick-command export/import, English UI placement and serial position selector in the serial bar).
- Hardware-free simulated stress (`scripts/stress_agent.py`):
  `sim-debug --helper target/debug/examples/sim_debug_tool[.exe]` drives fake probe-rs (attach + native pre-flash) and
  fake J-Link GDB servers plus a fake GDB/MI process through start/query/breakpoint/continue/halt/read-memory/disassembly/stop;
  `job-cancel` starts a parent+child process tree and verifies cancel kills the child and emits exactly one cancelled exit.
- Config layout: top tabs are ordered **Config / Debug / Output** (Config is the default page); the UI is English-only and
  Config uses a left-side section tab bar (**Preset / Build / Flash / Debug / Tools**): Project re-detect and detected
  root/presets live in Preset, Build commands + Toolchain detection live in Build, target/probe refresh and debug
  backend/target live in Debug, ELF memory usage + static analysis + Maintenance & diagnostics live in Tools; the serial
  pane position selector lives in the serial bar; field labels sit left of inputs/selects (left-aligned), narrow windows
  stack them, and the last Config subtab is remembered. Debug registers show GDB names
  (e.g. `sp`) and the SP helper no longer assumes ARM `r13`; Target summaries show multi-region counts and all target-pack warnings.
- Pure-software gate: `pwsh -File scripts/verify.ps1` (unit tests, wasm build, manifest/package files, target assets,
  page checks, Agent JSON-RPC smoke, concurrency stress, simulated debug/job-cancel stress, release asset SHA checks,
  signed package `openidea-plugin check`, release-script syntax/CI gate checks, and `cargo audit` when installed).
- Pre-submission review: `pwsh -File scripts/pre_review.ps1` adds marketplace-oriented checks (manifest/contribution graph,
  capability explanations, no `net:`/`ide.commands`, private-path/security regression markers, zero-warning `cargo check`,
  release package vs workspace source, bundles/`SHA256SUMS`, registry draft, `PUBLISHING.md` hashes and install docs).
- CI (`.github/workflows/ci.yml`): Agent tests + release build on Windows/Linux, plugin tests + wasm build + workbench page
  check, RustSec `cargo audit` on both lockfiles, and the hardware-free simulated stress job. Release staging/version bump is scripted by
  `scripts/release.ps1` (see `PUBLISHING.md`).
  Real J-Link/probe-rs/board/serial acceptance is user-executed and tracked separately in `docs/VERIFICATION.md`.

---

## 8. Known limitations

- **Floating tool window on Windows**: in OpenIDEA 0.1.63 (WebView2), plugin web views moved to Float/Window fail to load
  their `shared.js` / `shared.css` subresources, so the page never initializes (upstream issue
  [#14271](https://github.com/l0ng-ai/openidea/issues/14271), fixed by
  [PR #14372](https://github.com/l0ng-ai/openidea/pull/14372) on main, pending an OpenIDEA release). Keep the Embedded
  window docked on Windows until then; docked views and Linux/WebKitGTK detached views work.
- **No main-toolbar separator API**: `mainToolbar` accepts commands + icons only; groups are distinguished by colour.
- **Real-hardware debugging depends on external tools**: `arm-none-eabi-gdb` plus `JLinkGDBServerCL.exe` (or `probe-rs`);
  probe-rs 0.32's built-in chip table lacks HC32F460/CIU32L051, so external target packs (`targets/<id>/target.json` + optional probe-rs YAML) supply `--chip-description-path` automatically; add a family by dropping a pack folder into the target-pack directory and refreshing targets (see `targets/README.md`);
  hold soft power switches before clicking Debug. Automated tests cover MI parsing, process orchestration and error
  reporting; real-hardware J-Link/probe-rs flash/debug and serial latency have been user-verified on Windows (U61–U66 in
  [`docs/VERIFICATION.md`](docs/VERIFICATION.md)), while clean-machine install, SmartX/RTxx regression, Linux hardware and
  soak/T01–T12 acceptance remain tracked there. Board-specific behavior still depends on the actual board, probe and firmware.
- **Debug scope**: run control, breakpoints (condition/log/disable), call stack, local variables, raw registers, GDB console,
  Watch, Memory, read-only Disassembly, Run to Cursor and reset-to-main are supported. SVD peripheral register view, Live Watch,
  and a line-number gutter dot (the plugin draws end-of-line `● BP` markers) are not implemented; native OpenIDEA DAP
  breakpoints are separate from plugin breakpoints.
- **Target packs**: Agent has no built-in MCU table; every target is a directory with `target.json` + optional probe-rs
  YAML under external `targets/` (repo ships `targets/base` starter + HC32F460/CIU32L0 packs). `jlink_defaults` can pick
  the preferred variant for an ambiguous J-Link device name. Schema 1 and schema 2 are supported; schema 2 adds validated
  `flashRegions`/`ramRegions` arrays (and probe-rs YAML multi-region maps are extracted automatically, e.g. HC32F460
  IROM1/IROM2 + IRAM1/IRAM2). Legacy scalar fields mirror region 0, so existing packs stay compatible; the new-project
  form uses the primary Flash/RAM pair. See `targets/README.md`.
- **Project templates**: Agent stores no template files; `template.list` only scans/reads external
  `templates/<id>/template.json` packs (repo ships generic Cortex-M, RISC-V RV32 and RV64 skeleton packs). The plugin
  renders `{{placeholder}}` values with single-pass substitution, validates output paths/memory values, and writes files
  only after confirmation. Add or edit templates and click **Refresh templates**; no plugin/Agent rebuild. See
  `templates/README.md`.
- **RISC-V**: toolchain detection covers common RISC-V GCC/GDB prefixes (all PATH candidates), Config has explicit
  `toolchain_family`/`toolchain_gcc` selection for ARM/RISC-V/multiple installations, the plugin adopts the matching
  detected GDB (explicit GDB paths are preserved), and probe-rs target packs/YAML with `type: riscv` / `rv32` / `rv64`
  are accepted. New-project templates are external `templates/<id>/template.json` packs; the repo ships
  `generic-cortex-m`, `generic-riscv32` (RV32IMAC/ilp32, `cmake/riscv-gcc.cmake`, `_start`, linker) and
  `generic-riscv64` (RV64IMAC/lp64). Config Preset and Target use editable controls/datalists: a preset can be typed
  when no CMakePresets exist and referenced with `{preset}`; multiple manually typed preset names are accumulated in the
  project's `saved_presets` list (up to 32) and can be selected from the toolbar dropdown, preset datalist or saved-preset
  chips while `{preset}` always expands to the current selection; a target profile can be selected or a target/chip typed
  manually. Configure/Build commands remain manually configured in Config (use
  `{build_dir}`/`{preset}`/`{cc}`/`{cxx}`/`{gdb}`), Debug registers use GDB names and the SP shortcut is architecture-neutral;
  repository target packs are Cortex-M starter/vendor examples and RISC-V real-hardware build/flash/debug paths are not yet
  user-verified.
- **probe-rs flashing**: `probe-rs download` exposes one combined `--reset` option, so Reset and Run are applied together
  for probe-rs; J-Link honours them independently. External chip descriptions are resolved from installed target packs.
- **`menuconfig` is non-interactive**: job stdin is empty, so interactive TUIs need a terminal; the button suits non-interactive
  targets — use the project's own run configuration or a terminal for interactive menus.
- **Serial**: defaults to 8N1, no flow control, DTR/RTS on; data bits 5–8, None/Even/Odd parity, 1/2 stop bits,
  None/Software/Hardware flow control, DTR/RTS and optional auto-reconnect are configurable in the serial pane
  (**Mark/Space parity is not supported by the serialport driver**). Send history is session-local (50 entries); auto
  reconnect retries at most 5 times after unexpected disconnects and never after manual Disconnect; USB port VID/PID/
  product metadata comes from the serialport driver when available. Quick commands export JSON to the plugin directory
  (opened in an editor) and import via the host file picker + Agent `file.read` (paste fallback), deduped by text+ending,
  max 64. One port per session; saved log is plain text with ANSI stripped; 2 MiB receive ring buffer with explicit
  overflow notices.
- **Tools (ELF memory / static analysis)**: `memory.analyze` reports allocated ELF sections and top symbols directly
  from ELF headers (no external `size`/`nm`); Flash/RAM totals follow allocated non-NOBITS/writable section sizes and
  do not replace the linker map for detailed region/stack analysis. Analyze command output is parsed for GCC-style
  `file:line:col: error|warning|note` lines; Cppcheck/clang-tidy themselves must be installed and configured by the user.
- **Intentionally deferred for now (documented for future AI/community work)**: Keil MDK/IAR import, board/RTOS example
  template library & online template marketplace (the generic external `templates/` pack mechanism is implemented),
  Live Watch, full `.map` view / Callgraph / stack-usage analysis / unit-test runner / CMSIS configuration
  wizard, OpenOCD / ST-Link / DAPLink / PyOCD backends, multi-project workspace, MCP/AI tool interface, 8051/STM8/MIPS
  and other architectures, ARMCC/ARMClang toolchains; also SVD peripheral view, serial HEX/search-highlight/save-path
  options, and P1 items WP5/WP7/WP8/WP9. These remain listed in `docs/SPECIFICATION.md` and
  `docs/PRODUCTIZATION_PLAN.md`; they are not implemented in 0.2.8.
- **Config size limits**: up to 64 quick commands (name <= 64 chars, text <= 500 chars); up to 64 breakpoints, 32 watch
  expressions; serial terminal shows up to 4000 lines.
- **Platforms**: the plugin UI is cross-platform; 0.2.8 ships Agent builds for Windows x86-64 and Linux x86-64 (Linux builds
  verified in WSL Debian; real-hardware debugging/serial have not been verified on Linux); macOS needs its own Agent build.
- **External debugger tools**: `probe-rs`, `arm-none-eabi-gdb`, `JLinkGDBServerCL` and J-Link Commander are user-installed and
  not downloaded by the plugin. J-Link tools are auto-discovered from environment variables, the SEGGER registry/standard
  directories, or the configured GDB server path (section 1.3); `probe-rs` can be set to an absolute path in
  Config -> `probe-rs program`, defaulting to `probe-rs` on `PATH`.

---

## 9. Historical documents

- `PHASE2_README.md`, `plugin/PLUGIN_ADAPTER_NOTES.md` and `plugin/SDK_API_NOTES.md` are early bootstrap notes; some parts are
  outdated — this README and [`README.zh-CN.md`](README.zh-CN.md) are authoritative.
