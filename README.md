# OpenIDEA Embedded

**English** | [简体中文](README.zh-CN.md)

An OpenIDEA plugin plus a local native helper process (Agent) for Cortex-M / embedded
development: **project configuration, CMake build, flashing, in-IDE GDB/MI debugging and
an ANSI serial terminal** live in one `Embedded` tool window. Project settings are
auto-detected and nothing is tied to a specific firmware project.

- Target baseline: OpenIDEA **v0.1.61 / plugin API 1.24** (verified on OpenIDEA 0.1.62)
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

- Toolbar icons are inline SVG; separator bars sit before and after the debug button group; the gear opens the Config tab.
- Always-available buttons: `Cancel` (abort the current job), `Flash`, `Build + Flash` (flashes only after a successful build), `menuconfig` (shown only when a template is configured).
- Debug buttons enable/disable with state: `Debug` (start session) -> `Continue` -> `Halt` -> `Step Over / Step Into / Step Out` -> `Reset` (reset and halt) -> `Stop` (end the session).
- The IDE **main toolbar** also gets command buttons with coloured in-package SVG icons:
  `Build`, `Clean`, `Flash`, `Debug`, `Halt`, `Reset`, `Stop`; command palette entries are under `Embedded: ...`.
  The main-toolbar menu API has no separator widget, so function groups are distinguished by icon
  colour (build=blue, clean=gray, flash=orange, debug=green, halt=yellow, reset=purple, stop=red).

### 1.2 Project configuration (Config tab)

All configuration is stored per project root in plugin-private storage (`embedded.config:<root>`);
**no project file is modified**.

| Group | Fields | Notes |
|---|---|---|
| Preset | preset dropdown, `Set as default` | Presets come from `CMakePresets.json`; the default is `.openidea/settings.toml`'s `activeProfile` or the first preset; switching in the toolbar dropdown applies immediately |
| Build | `build_dir`, `elf_pattern` | Defaults `build`, `{build_dir}/*.elf` (`{build_dir}/{preset}/*.elf` when presets exist); `*`/`?` wildcards |
| Build | `configure_cmd` `menuconfig_cmd` `build_cmd` `rebuild_cmd` `clean_cmd` `flash_cmd` | Command templates with `{preset}` `{build_dir}` `{elf}` placeholders; split on whitespace/quotes without a shell; an empty `menuconfig_cmd` hides the button |
| Debug | `debug_backend` | `jlink` (J-Link GDBServer) or `probe-rs` (`probe-rs gdb`) |
| Debug | `jlink_device`, `jlink_gdbserver` | J-Link device name (e.g. `HC32F460xE`) and `JLinkGDBServerCL` path (auto-detected when empty) |
| Debug | `probe_rs_chip`, `probe_rs_chip_yaml`, `probe_rs_program` | probe-rs target chip, optional custom chip-description YAML, probe-rs executable path |
| Debug | `debug_protocol`, `debug_speed`, `debug_port`, `gdb_path` | SWD/JTAG, kHz, port (0 = auto-pick a free loopback port, preferring 2331/1337), GDB program (default `arm-none-eabi-gdb`) |
| Debug | `debug_load`, `debug_reset_halt`, `debug_run_to_main` | Whether to `load` the ELF after connecting, whether to reset and halt, and whether to set a temporary breakpoint at `main` and continue to it (default on, like a native run configuration) |
| Serial | `serial_position`, `serial_port`, `serial_baud`, `serial_line_ending` | Serial pane position `right` / `bottom` / `tab`, default port/baud/line ending |
| Serial | `serial_quick_visible`, `serial_quick_commands` | Quick-command column visibility and entries with `name` / `text` / `ending` (`CRLF` / `LF` / `NONE`) |

**Auto-detection (read-only)**: on first project open the Agent's `project.inspect` reads
`CMakePresets.json`, `.openidea/settings.toml`, `mcu-tools.toml`, `.vscode/launch.json`,
`chips/*/chip.cmake` and `chips/*/probe-rs/*.yaml`; the plugin also checks the root for
`Kconfig` (and generates a `menuconfig` template when present). Detection only fills empty
or default fields and never overwrites user-edited values; older saved configurations are
automatically extended with new fields. `Detect toolchain` calls `toolchain.detect`;
`Re-detect project` re-reads the project files.

### 1.3 Build / flash jobs

- Every job runs as a child process in the Agent and **streams** stdout/stderr to the Output tab; it can be cancelled with `Cancel`.
- `Build + Flash` runs the build first and chains Flash only on success; failures/cancellations stop there.
- The status strip refreshes the ELF path, size and modification time.
- Default command templates use `cmake --preset {preset}` when `CMakePresets.json` presets exist, otherwise
  `cmake -S . -B {build_dir}` / `cmake --build {build_dir}`. The default flash command is `... --target flash`
  (the project's own CMake target selects the actual programmer, e.g. J-Link).

### 1.4 In-IDE debugging (GDB/MI)

One uniform design: **a GDB server (one of two backends) + `arm-none-eabi-gdb -i=mi <elf>`**, with the Agent parsing MI records and forwarding them.

- **J-Link backend**: `JLinkGDBServerCL -select USB -device <device> -if SWD|JTAG -speed <kHz> -port <port> -nogui`, followed by `monitor reset halt` when requested.
- **probe-rs backend**: `probe-rs gdb --chip <chip> [--chip-description-path <yaml>] --protocol swd|jtag --speed <kHz> --gdb-connection-string 127.0.0.1:<port> [--reset-halt]`.
- The Agent waits for the TCP port (up to 20 s; if the server exits early its log tail is reported), then starts GDB with
  `-target-select extended-remote`, optionally `load`s the ELF, optionally halts/continues, and queries stack/variables/registers/breakpoints.
- Supported actions: start/continue/halt, step over/into/out, reset and halt, stop, add breakpoint (`file:line` or function), delete breakpoint, refresh.
- Debug tab: **Breakpoints** (list + input to add + delete), **Call Stack**, **Variables** (locals/arguments),
  **Registers** (raw numbers and values), **Debug Console** (GDB console/errors).
- `debug_load=true` loads the ELF first; `debug_reset_halt=false` attaches without resetting.
- The status strip shows states like `debug: stopped at main.c:42 (func)`; the Debug tab is activated on stop, and when a stop has a source position the matching file is opened in the IDE editor at that line (the Debug tab itself shows stack/variables/registers, not an embedded code viewer).
- Port `0` (auto) tries the backend default and falls back to the first bindable loopback port; this avoids Windows/Hyper-V/WSL reserved port ranges (e.g. 1337 blocked with `os error 10013`).
- When `load` is enabled, the Agent issues `monitor reset halt` again after flashing so SP/PC/VTOR come from the new image before running to `main`. If the project flashes with J-Link / `probe-rs download` outside the plugin (and its probe-rs flash YAML is not validated), disable **load** and use the external flash flow first, like OpenIDEA's native `debug: fastest (no flash)` configuration.

### 1.5 Serial terminal

- Three positions: **right** (default, 50% of the workspace width, draggable splitter), **bottom**, or **main-area tab**.
- Connection: port dropdown + refresh, baud dropdown (9600...2000000, custom values accepted), connect/disconnect, status message.
- Terminal: **ANSI colours** (SGR reset/bold/dim/italic/underline/inverse, 30-37/90-97 foreground, 40-47/100-107 background,
  `38;5;n` 256-colour and `38;2;r;g;b` true-colour, palette adapted to the IDE light/dark theme), timestamps toggle,
  auto-follow, pause rendering (buffers in background), keyword filter, clear, save log (written to the plugin directory and
  opened in the editor), and mirroring to the native Output channel `embedded-serial` (plain text with ANSI stripped,
  escape sequences split across chunks handled correctly).
- TX box: multi-line textarea (~4 lines by default), one-click expand/collapse, resizable from the bottom-right corner;
  `Enter` sends, `Shift+Enter` inserts a newline; line ending CRLF / LF / none.
- **Quick-command column** (right of the serial pane, closable): `+` adds a command (optional name, text, independent
  terminator CRLF/LF/none), edit and delete; clicking sends `text + terminator`; visibility and list are persisted per project.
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
│     ├─ main.rs               # NDJSON service loop + method dispatch + toolchain.detect
│     ├─ jobs.rs               # long-running jobs: job.start/output/exit/cancel
│     ├─ inspect.rs            # project.inspect / file.stat / file.glob / debugHints
│     ├─ probe.rs              # probe.list
│     ├─ serial.rs             # serial enumerate/open/reader thread/write/close + streaming UTF-8 decode
│     └─ debug.rs              # GDB server + GDB/MI driver and MI parser
├─ plugin/                     # OpenIDEA WASM plugin (separate crate outside the root workspace)
│  ├─ plugin.toml              # manifest: views/commands/mainToolbar menus/capabilities
│  ├─ icons/*.svg              # plugin and main-toolbar icons (coloured)
│  ├─ src/config.rs            # ProjectConfig, defaults, detection merge, template expansion, command splitting
│  ├─ src/lib.rs               # plugin logic: sessions, Agent bridge, jobs/debug/serial ops, config storage
│  └─ web/                     # workbench.html / shared.js / shared.css (single-page UI)
├─ plugin/dist/plugin.wasm     # build output (gitignored; generated locally)
└─ README.md / README.zh-CN.md
```

---

## 3. Building

### 3.1 Requirements

- Rust stable (edition 2024, >= 1.85 recommended; verified on 1.100.1 locally) and Cargo.
- The `wasm32-wasip2` target (`rustup target add wasm32-wasip2`).
- Native tools (as needed): `arm-none-eabi-gcc`, `cmake`, `ninja` (build); `arm-none-eabi-gdb`,
  `JLinkGDBServerCL.exe` or `probe-rs` (debug); serial port drivers (serial).
- On Debian/Linux the Agent additionally needs `build-essential pkg-config libudev-dev` (for `serialport`) and
  Rust >= 1.88 (the code uses `let` chains; Debian 13's `trixie-backports` rustc 1.99 works).

### 3.2 SDK dependency and local build environment

- `plugin/Cargo.toml` depends on the official v0.1.61 SDK:
  `openidea-plugin = { git = "https://github.com/l0ng-ai/openidea", tag = "v0.1.61" }`.
  The first build needs access to GitHub (Cargo caches the git dependency in `~/.cargo/git`).
- Windows machines with MSVC Build Tools, and macOS/Linux machines, can use the default toolchain directly.
- The development machine used for 0.1.0 has no MSVC linker and builds with TDM-GCC (`stable-x86_64-pc-windows-gnu`) plus a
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

1. **Get the Agent executable**: download `openidea-embedded-agent` from the GitHub Release
   (<https://github.com/wjsxgd-wj/openidea-embedded/releases>) — 0.1.0 provides Windows x86-64 and Linux x86-64 builds —
   and unpack it to a permanent location; or build it from this repository's source (section 3.3).
2. **Install/load the plugin**:
   - Marketplace or package: Settings -> Plugins -> install from the marketplace, or the gear menu -> **Install from package file...** and pick the `.oiplugin`;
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
| `editor.read` | Low (optional) | Read the active editor cursor line/text for "Embedded: Toggle Plugin Breakpoint at Cursor"; never edits source files |

If `process:openidea-embedded-agent` is denied, the UI still opens and configuration can be edited, but project inspection,
build, flash, debug and serial are unavailable. External tools (`cmake`, `arm-none-eabi-gcc`, `arm-none-eabi-gdb`,
`JLinkGDBServerCL` or `probe-rs`) are installed by the user and started by the Agent as child processes; the plugin does not
declare `process:` capabilities for them. When the Agent is missing or unauthorized, the workbench shows a banner with
**Open permissions** and **Download Agent** buttons.

> Note: do not set the plugin tool window to floating mode — in OpenIDEA 0.1.62 floating tool windows do not reliably
> deliver plugin web-view messages (init reaches the plugin, but replies and clicks are lost). Keep it docked; the serial
> pane is built into the workbench page and needs no separate window.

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
3. Click `Debug` (attaches and halts; `debug_load` loads the ELF first); the Debug tab opens automatically.
4. Add breakpoints in Breakpoints (`main.c:42` or a function name); `Continue` runs to them; `Step Over/Into/Out`, `Halt`
   and `Reset` control execution; inspect Call Stack / Variables / Registers; errors appear in Debug Console and toasts;
   `Stop` ends the session (and terminates GDB and the GDB server).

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
| `toolchain.detect` | `{}` | `{armGcc, cmake, ninja, ready}`, each `{available, program, version?/error?}` |
| `project.inspect` | `{}` | `{root, cmakePresetsFile, presets[], activeProfile, enabledPresets, mcuTools, debugHints}`, read-only over the current working directory |
| `file.stat` | `{path}` | `{exists, path, size?, modifiedMs?}` |
| `file.glob` | `{pattern}` | `{pattern, matches:[{path,size,modifiedMs}]}` (newest first, max 50; `*`/`?` per segment; rejects `..`/absolute paths) |
| `probe.list` | `{program?}` | runs `<program> list` (10 s timeout) -> `{available, program, exitCode, raw, error}` |
| `job.start` | `{kind, label?, program, args[]}` | `{jobId}`; child output is streamed, see notifications |
| `job.cancel` | `{jobId}` | `{cancelled: bool}` (kills the job process tree) |
| `serial.list` | `{}` | `{ports:[{port, kind}]}` |
| `serial.open` | `{port, baud}` | `{sessionId, port, baud}` (8N1, no flow control) |
| `serial.write` | `{sessionId, text}` | `{written}` |
| `serial.close` | `{sessionId}` | `{closed, sessionId}` |
| `debug.start` | `{backend, elf, device?, chip?, chip_yaml?, probe_rs?, jlink_gdbserver?, gdb_path?, protocol?, speed?, port?, load?, reset_halt?, continue?}` | `{sessionId, backend, port, elf}` |
| `debug.stop` | `{}` | `{stopped:true}` |
| `debug.continue` / `debug.halt` / `debug.step_over` / `debug.step_into` / `debug.step_out` | `{}` | `{sent:true}` |
| `debug.reset` | `{}` | `{reset:true}`: `monitor reset halt`, then refresh stack/variables/registers/breakpoints |
| `debug.refresh` / `debug.break_list` | `{}` | `{requested:true}`: re-query stack/variables/registers/breakpoints |
| `debug.break_insert` | `{location}` | `{requested:true}` (e.g. `main.c:42` or `main`) |
| `debug.break_delete` | `{number}` | `{requested:true}` |

### 6.2 Notifications (no id)

| Method | Params |
|---|---|
| `job.output` | `{jobId, stream:"stdout"\|"stderr", text}` |
| `job.exit` | `{jobId, code, success, cancelled, error?}` |
| `serial.data` | `{sessionId, text}` (UTF-8 decoded across chunks) |
| `serial.closed` | `{sessionId, reason}` |
| `debug.state` | `{state:"starting"\|"running"\|"halted"\|"stopped"\|"exited", ...}` |
| `debug.stopped` | `{reason, func, file, fullname, line, threadId}` |
| `debug.stack` | `{frames:[{level, func, file, fullname, line, addr}]}` |
| `debug.variables` | `{variables:[{name, value, type?}]}` |
| `debug.registers` | `{registers:[{number, value}]}` |
| `debug.breakpoints` | `{breakpoints:[{number, type, enabled, func, file, line, addr}]}` |
| `debug.console` | `{text}` (GDB console/log stream) |
| `debug.error` | `{msg}` |

Examples:

```powershell
'{"jsonrpc":"2.0","id":1,"method":"system.ping","params":{}}' | .\target\release\openidea-embedded-agent.exe
'{"jsonrpc":"2.0","id":2,"method":"toolchain.detect","params":{}}' | .\target\release\openidea-embedded-agent.exe
```

---

## 7. Tests

- Agent (`cargo test --workspace`, 14 on Windows): toolchain/unknown method, inspect/glob/stat parsing, job run/cancel/ordering,
  streaming UTF-8 serial decoding, GDB/MI record parsing (stopped/stack/variables/registers/breakpoints/console/error/escapes).
  On Linux/WSL Debian 12 pass (the two Windows-only job tests are `#[cfg(windows)]`).
- Plugin (`cd plugin; cargo test --release`, 26): response parsing, config defaults/detection merge/sanitize/template expansion
  and command splitting, ANSI stripping across chunks, flash chaining after job exit, menuconfig template, debug notification
  forwarding, debug start errors, etc.
- Page: `web/workbench.html` passes `node --check` and every referenced element id exists.

---

## 8. Known limitations

- **Floating tool window not supported**: in OpenIDEA 0.1.62 plugin web views in floating tool windows cannot reliably send/receive
  `openMessage` messages; keep the Embedded window docked.
- **No main-toolbar separator API**: `mainToolbar` accepts commands + icons only; groups are distinguished by colour.
- **Real-hardware debugging depends on external tools**: `arm-none-eabi-gdb` plus `JLinkGDBServerCL.exe` (or `probe-rs`);
  probe-rs 0.32's built-in chip table lacks HC32F460/CIU32L051, so external target packs (`targets/<id>/target.json` + optional probe-rs YAML) supply `--chip-description-path` automatically; add a family by dropping a pack folder into the target-pack directory and refreshing targets (see `targets/README.md`);
  hold soft power switches before clicking Debug. Debugging currently validates MI parsing, process orchestration and error
  reporting; real-hardware stepping/variables depend on the actual board.
- **Debug scope**: run control, breakpoints, call stack, local variables, raw registers, GDB console; watch expressions, memory
  view, SVD peripheral view and gutter breakpoints (enter `file:line` in the Debug tab) are not yet supported.
- **`menuconfig` is non-interactive**: job stdin is empty, so interactive TUIs need a terminal; the button suits non-interactive
  targets — use the project's own run configuration or a terminal for interactive menus.
- **Serial**: 8N1, no flow control, one port per session; saved log is plain text with ANSI stripped.
- **Config size limits**: up to 64 quick commands (name <= 64 chars, text <= 500 chars); serial terminal shows up to 4000 lines.
- **Platforms**: the plugin UI is cross-platform; 0.1.0 ships Agent builds for Windows x86-64 and Linux x86-64 (Linux built on
  WSL Debian 13, 12 unit tests and `system.ping`/`system.info` smoke tests pass), but real-hardware debugging/serial have not
  been verified on Linux; macOS needs its own Agent build.
- **External debugger tools**: `probe-rs`, `arm-none-eabi-gdb` and `JLinkGDBServerCL` are user-installed and not downloaded by
  the plugin; `probe-rs` can be set to an absolute path in Config -> `probe-rs program`, defaulting to `probe-rs` on `PATH`.

---

## 9. Historical documents

- `PHASE2_README.md`, `plugin/PLUGIN_ADAPTER_NOTES.md` and `plugin/SDK_API_NOTES.md` are early bootstrap notes; some parts are
  outdated — this README and [`README.zh-CN.md`](README.zh-CN.md) are authoritative.
