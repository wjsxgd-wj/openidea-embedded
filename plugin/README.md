# OpenIDEA Embedded

Embedded development for OpenIDEA: CMake build/flash (Cortex-M and manual RISC-V), J-Link and probe-rs debugging, ANSI serial terminal, and Cortex-M new-project scaffolding.

## Quick start

1. Install the companion **OpenIDEA Embedded Agent** and the `openidea-embedded-targets-<version>.zip` target packs from the [releases page](https://github.com/wjsxgd-wj/openidea-embedded); keep the unpacked `targets/` folder beside the Agent executable (or in `%APPDATA%\openidea-embedded\targets` / `~/.config/openidea-embedded/targets`).
2. Open a project and the **Embedded** tool window (keep it docked).
3. Grant permissions when asked, or use **Config → Permissions** in the workbench.
4. Build, flash, debug, and use the serial pane; settings are saved per project.

No debug adapter scripts or native `.openidea/run.toml` entries are required in the project.

## Features

- Main toolbar: Build, Clean, Flash, Debug and state-dependent debug controls (Halt, Step Over/Into/Out, Reset, Stop).
- Plugin breakpoints: add in Debug tab or at cursor via editor right-click / `Ctrl+Alt+F8`; persisted per project and marked with a red `● BP` at line end.
- Debug backends: **J-Link** (JLinkGDBServerCL) and **probe-rs** (`probe-rs gdb`), both driven by Agent's GDB/MI engine, with breakpoints (condition/log/disable), stepping, stack/variables/registers, Watch, memory, read-only disassembly, Run to Cursor, Halt and reset-to-main.
- Flash: **J-Link Commander** and **probe-rs download** are executed directly by the Agent (ELF/HEX/BIN, load address, erase/reset/run); legacy projects can keep their custom flash command. probe-rs download has one combined `--reset` option (reset/run applied together); J-Link handles them separately. Temporary J-Link scripts are removed automatically.
- Tool discovery: J-Link GDBServer and Commander are located from `JLINK_GDBSERVER` / `JLINK` / `JLINK_INSTALL_PATH`, the SEGGER Windows registry or standard install directories, or the configured GDBServer directory; `probe-rs` uses the configured path or `PATH`.
- Toolchain detection: detects ARM (`arm-none-eabi-gcc`/`gdb`) and common RISC-V GCC/GDB prefixes (`riscv-none-elf`, `riscv-none-embed`, `riscv64/32-unknown-elf`, `riscv32/64-esp-elf`), CMake, Ninja, probe-rs and J-Link. When ARM GDB is missing and the saved GDB path is still the default, a detected RISC-V GDB is selected automatically; explicit GDB paths are preserved.
- Target profiles: common Cortex-M targets plus external target packs loaded at runtime (HC32F460 9 variants and CIU32L0 series including CIU32L051; schema 1/2 with multi-Flash/RAM regions). The Target field accepts either a detected profile or a manually typed target/chip (including RISC-V chip names from probe-rs); selecting a profile fills J-Link device, probe-rs chip and memory layout, while device/chip fields stay manually editable. Add a folder with `target.json` + optional probe-rs YAML to the target-pack directory and click Refresh targets; no rebuild is needed. See repository `targets/README.md`.
- Serial: ANSI colours, timestamps, pause/filter/save, quick commands, per-command ending, multi-line TX, configurable TX gap / RX-idle pacing.
- Build/diagnostics: clickable GCC/Clang problems, compile_commands location detection, ELF/HEX/BIN artifact list, optional Build-before-Debug. Configure/Build/Rebuild/Clean commands and ELF pattern are editable; `{build_dir}` and `{preset}` placeholders work even when no CMakePresets are detected.
- New project: choose a target profile, generate a minimal Cortex-M CMake project (generic startup/linker, no debug scripts); existing files are never overwritten; Configure runs automatically after creation (can be turned off).
- Config: auto-detects presets, ELF, toolchain, serial and debug hints; Preset can be selected or typed manually when no CMakePresets exist, and all values can be overridden.

## Permissions

The plugin requests five optional capabilities and no network capability:

| Capability | Risk | Purpose |
|---|---|---|
| `project.read` | Low | Read project configuration files and detect presets/ELF/debug hints. |
| `storage` | Low | Save workbench configuration per project. |
| `process:openidea-embedded-agent` | **High** | Start the native Agent for project inspection, toolchain detection, jobs/flash, GDB servers and serial ports. Re-approve after replacing the Agent binary. |
| `project.write` | Low (optional) | Write minimal Cortex-M project files only after you confirm the new-project prompt. Never overwrites existing files; writes no debug scripts. |
| `editor.read` | Low (optional) | Read the current editor cursor file/line for "Embedded: Toggle Plugin Breakpoint at Cursor" and "Embedded: Run to Cursor" (`Ctrl+Alt+F8` / `Ctrl+Alt+F10`). Never edits source files. |

If the Agent is denied or missing, the workbench shows a banner with **Permissions** and Agent download help.

## Limitations

- Primary scaffold/target-pack focus is Cortex-M (CMake + arm-none-eabi-gcc); RISC-V is supported via toolchain detection, manual target/chip input, manual build commands and probe-rs/J-Link configuration, but RISC-V project generation, register names and RISC-V hardware paths are not yet verified.
- Generated projects contain generic startup/linker code, not board-specific peripheral initialization.
- Serial is 8N1 without flow control; the device must keep up with the configured TX pacing.
- Breakpoints are saved per project with optional condition, literal log message and enable flag. Add them in the Debug tab, or right-click in the editor / press `Ctrl+Alt+F8` (`Cmd+Alt+F8` on macOS) and run **Embedded: Toggle Plugin Breakpoint at Cursor**. Plugin breakpoints show a red end-of-line `● BP` marker. OpenIDEA editor-gutter breakpoints belong to the IDE's native DAP debugger and are not read or synced.
- Run to Cursor uses a temporary breakpoint from the editor cursor (`Ctrl+Alt+F10`, macOS `Meta+Alt+F10`) and requires a paused debug session.
- Disassembly is read-only; SVD/peripheral register views and live watch are not in P0.
- On Windows with OpenIDEA 0.1.63 (WebView2), keep the Embedded tool window docked: detached Float/Window plugin views fail to load subresources (upstream issue #14271, fixed on OpenIDEA main by PR #14372; wait for a release containing that fix). Linux/WebKitGTK detached views work.
- Full documentation: repository [README.md](https://github.com/wjsxgd-wj/openidea-embedded).
