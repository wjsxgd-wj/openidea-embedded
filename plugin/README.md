# OpenIDEA Embedded (`wjsxgd.embedded`)

**English** | [简体中文](README.zh-CN.md)

Cortex-M embedded development inside OpenIDEA: project detection, CMake build/flash,
an in-IDE GDB/MI debugger, an ANSI serial terminal and per-project configuration, all
in one **Embedded** tool window.

Source, releases and the companion Agent executable: <https://github.com/wjsxgd-wj/openidea-embedded>

## What the plugin does

- **Embedded workbench** (single web view): toolbar, status strip, `Output`, `Debug`
  and `Config` tabs, plus a dockable serial pane (right / bottom / tab).
- **Build / flash**: Configure, menuconfig, Build, Rebuild, Clean, Flash, Build + Flash,
  Cancel. Commands are configurable templates expanded with `{preset}`, `{build_dir}`
  and `{elf}`; long-running jobs stream output to the Output tab.
- **Project configuration**: presets from `CMakePresets.json`, ELF pattern, build/flash
  command templates, debug backend (SEGGER J-Link GDBServer or `probe-rs gdb`), GDB
  path, serial port/baud, quick commands. Stored per project in plugin storage; the
  project's own files are only read, never modified.
- **In-IDE debugging** (GDB/MI): start/continue/halt, step over/into/out, reset, stop,
  breakpoints (`file:line` or function), call stack, variables, registers, GDB console.
- **Serial terminal**: ANSI colour rendering, timestamps, pause/filter/save log,
  mirror to the native Output channel, multi-line TX box, quick-command column with
  per-command line endings.
- **Main toolbar commands**: Build, Clean, Flash, Debug, Halt, Reset, Stop.

## Requirements

- OpenIDEA **0.1.61 or newer** (plugin API `^1.24`).
- The companion **OpenIDEA Embedded Agent** (`openidea-embedded-agent.exe`), published
  as a separate asset in the same GitHub release as this plugin. The Agent is a native
  helper process; the plugin cannot work without it.
- For building/flashing: `cmake` and `ninja`, an ARM GCC toolchain
  (`arm-none-eabi-gcc`), and whatever flash tool the project's flash command uses.
- For debugging (optional): `arm-none-eabi-gdb` plus either SEGGER J-Link
  (`JLinkGDBServerCL`) or `probe-rs` (and a chip description YAML if the chip is not
  in probe-rs's built-in table).
- Platform status: the plugin UI is platform independent. 0.1.0 ships Agent builds for
  Windows x86-64 and Linux x86-64 (built and smoke-tested on WSL Debian 13); real
  hardware debugging and serial access have not been verified on Linux, and macOS needs
  its own Agent build.

## Installation

1. Install the plugin from the OpenIDEA marketplace, or from a `.oiplugin` package
   via **Settings › Plugins › gear menu › Install from package file…**.
2. Download `openidea-embedded-agent` from the GitHub **Releases** page of
   <https://github.com/wjsxgd-wj/openidea-embedded> and unpack it to a permanent location.
3. Open **Settings › Plugins › OpenIDEA Embedded › Permissions** and grant:
   - `project.read`
   - `storage`
   - `process:openidea-embedded-agent` — choose the downloaded Agent executable when
     asked (the IDE pins its path and file hash; after replacing the executable,
     re-approve it);
   - `project.write` (optional) — only needed when you confirm the new-project prompt to generate a minimal Cortex-M CMake project. Existing files are never overwritten; debug settings are not written to the project.
4. Open the **Embedded** tool window in a project. Dock it; do not use a floating
   tool window in OpenIDEA 0.1.62 (floating web views lose messages).

If the Agent is missing or its permission was denied, the workbench shows a banner
with buttons to open the plugin's permission page and the Agent download page.

## Why these capabilities are needed

The plugin requests four optional capabilities, including `project.write` only for optional new-project scaffolding and **no** `network:` capability:

| Capability | Risk | Why it is needed |
|---|---|---|
| `project.read` | Low | Reads the open project's root and configuration files (`CMakePresets.json`, `.openidea/settings.toml`, `mcu-tools.toml`, `Kconfig`) to detect presets, build commands and debug settings. The plugin never writes project files. |
| `storage` | Low | Persists the workbench configuration (preset, command templates, debug backend, serial port, quick commands) per project in the plugin's private storage so it survives reloads and restarts. |
| `process:openidea-embedded-agent` | **High** | Starts the companion OpenIDEA Embedded Agent, a native helper built from the same open-source repository. The Agent inspects the project, detects the toolchain, runs the user-configured build/flash commands, launches the configured GDB server / GDB, and opens serial ports. OpenIDEA's WASM sandbox has no serial-port, raw TCP or long-lived process-tree APIs, so these operations must run in a native helper. |
| `project.write` | Low (optional) | Writes the minimal Cortex-M project files (`CMakeLists.txt`, `CMakePresets.json`, toolchain file, startup, linker script, `main.c`, README, `.gitignore`) only after you confirm the prompt in an empty/no-build folder. Never overwrites existing files. No debug adapter scripts or native run configurations are generated. |

If `process:openidea-embedded-agent` is denied, the UI still opens and configuration
can be edited, but project inspection, builds, flashing, debugging and serial are
unavailable. The Agent is invoked only as `openidea-embedded-agent`; external tools
such as `cmake`, `arm-none-eabi-gdb`, `JLinkGDBServerCL` or `probe-rs` are started by
the Agent, not directly by the plugin, and must be installed separately by the user.

## Known limitations

- Real-hardware stepping/variables have not yet been verified on hardware in CI; the
  debugger currently validates MI parsing, process orchestration and error reporting.
- `menuconfig` is non-interactive (the job has no TTY); use the project's own run
  configuration or a terminal for interactive menus.
- Serial is 8N1 without flow control, one port per session; saved logs are plain text
  with ANSI sequences stripped.
- Floating tool windows do not deliver plugin web-view messages reliably in
  OpenIDEA 0.1.62; keep the Embedded window docked.
- Full documentation (Chinese) is in the repository `README.md`.

## License

MIT. See `LICENSE`.
