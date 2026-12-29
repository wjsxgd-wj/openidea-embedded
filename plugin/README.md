# OpenIDEA Embedded

Embedded development for OpenIDEA: CMake build/flash (Cortex-M and RISC-V), J-Link and probe-rs debugging, ANSI serial terminal, ELF memory/static-analysis tools, and Cortex-M / RISC-V new-project scaffolding.

## Quick start

1. Install the companion components from the [releases page](https://github.com/wjsxgd-wj/openidea-embedded). The recommended one-download bundle `openidea-embedded-bundle-<version>-windows-x64.zip` / `-linux-x64.zip` contains the Agent, this plugin package, `targets/`, `templates/` and `INSTALL.md`; extract it to one folder. With individual assets, keep the unpacked `targets/` and `templates/` folders beside the **OpenIDEA Embedded Agent** executable (or in `%APPDATA%\openidea-embedded\targets` / `~/.config/openidea-embedded/targets` and the matching `templates` folders).
2. Open a project and the **Embedded** tool window (keep it docked).
3. Grant permissions when asked, or use **Config → Tools → Permissions** in the workbench.
4. Build, flash, debug, and use the serial pane; settings are saved per project.

No debug adapter scripts or native `.openidea/run.toml` entries are required in the project.

## Features

- Main toolbar: Build, Clean, Flash, Debug and state-dependent debug controls (Halt, Step Over/Into/Out, Reset, Stop).
- Plugin breakpoints: add in Debug tab or at cursor via editor right-click / `Ctrl+Alt+F8`; persisted per project and marked with a red `● BP` at line end.
- Debug backends: **J-Link** (JLinkGDBServerCL) and **probe-rs** (`probe-rs gdb`), both driven by Agent's GDB/MI engine, with breakpoints (condition/log/disable), stepping, stack/variables/registers, Watch, memory, read-only disassembly, Run to Cursor, Halt and reset-to-main.
- Flash: **J-Link Commander** and **probe-rs download** are executed directly by the Agent (ELF/HEX/BIN, load address, erase/reset/run); legacy projects can keep their custom flash command. probe-rs download has one combined `--reset` option (reset/run applied together); J-Link handles them separately. Temporary J-Link scripts are removed automatically.
- Tool discovery: J-Link GDBServer and Commander are located from `JLINK_GDBSERVER` / `JLINK` / `JLINK_INSTALL_PATH`, the SEGGER Windows registry or standard install directories, or the configured GDBServer directory; `probe-rs` uses the configured path or `PATH`.
- Toolchain detection/selection: detects ARM (`arm-none-eabi-gcc`/`gdb`) and common RISC-V GCC/GDB prefixes (`riscv-none-elf`, `riscv-none-embed`, `riscv64/32-unknown-elf`, `riscv32/64-esp-elf`, `riscv-nuclei-elf`) on trusted PATH/Windows-registry entries only, plus CMake, Ninja, probe-rs and J-Link. Project toolchain directories declared in `CMakePresets.json` are shown as suggestions and are never executed automatically; clicking a hint explicitly applies its resolved GCC/GDB path. Config offers Toolchain family (`auto`/`arm`/`riscv`/`custom`) and an optional GCC program field (choose a detected candidate or type a path) which matches the sibling GDB; explicit custom GDB/GCC paths are preserved. The selected GCC is available as `{cc}` in Configure/Build commands.
- Target profiles: **no built-in MCU table**; all profiles come from external target packs loaded at runtime (`targets/base` starter + vendor packs; schema 1/2 with multi-Flash/RAM regions) and live `probe-rs chip list`. The Target field accepts either a loaded profile or a manually typed target/chip (including RISC-V chip names from probe-rs); selecting a profile fills J-Link device, probe-rs chip and memory layout, while device/chip fields stay manually editable. Add a folder with `target.json` + optional probe-rs YAML to the target-pack directory and click Refresh targets; no rebuild is needed. See repository `targets/README.md`.
- Serial: ANSI colours, timestamps, pause/filter/save, quick commands (JSON export/import with dedupe/cap), per-command ending, multi-line TX, ↑/↓ send history, USB VID/PID/product info, optional auto-reconnect after unexpected disconnect; serial-pane **⚙ Settings** panel configures data bits (5–8), parity (None/Even/Odd), stop bits (1/2), flow control (None/Software/Hardware), DTR/RTS, and TX gap / RX-idle pacing.
- Build/diagnostics: clickable GCC/Clang problems, compile_commands location detection, ELF/HEX/BIN artifact list, optional Build-before-Debug. Configure/Build/Rebuild/Clean commands and ELF pattern are editable; `{build_dir}`/`{preset}`/`{cc}`/`{cxx}`/`{gdb}` placeholders work even when no CMakePresets are detected.
- Tools (Config → Tools): ELF memory usage (pure-Rust sections/symbols/Flash/RAM summary, no external `size`/`nm`) and optional Cppcheck/clang-tidy static analysis (`analyze_cmd`) with clickable GCC-style diagnostics; toolchain detection reports cppcheck/clang-tidy availability.
- New project: rendered from **external template packs** (`templates/<id>/template.json` + files; repo includes generic Cortex-M, RISC-V RV32 and RV64 skeleton templates). Template and Core dropdown options are generated from loaded manifests; the plugin performs generic `{{placeholder}}` substitution/validation and writes files only after confirmation (existing files never overwritten; Configure runs automatically after creation and can be turned off). Add/edit templates and click Refresh templates; no rebuild is needed. See repository `templates/README.md`.
- Config: auto-detects presets, ELF, toolchain, serial and debug hints; Preset can be selected or typed manually when no CMakePresets exist, and multiple manually entered preset names are saved per project (`saved_presets`) then selectable from the toolbar dropdown, datalist or saved-preset chips (`{preset}` always uses the current selection); all values can be overridden.

## Permissions

The plugin requests five optional capabilities and no network capability:

| Capability | Risk | Purpose |
|---|---|---|
| `project.read` | Low | Read project configuration files and detect presets/ELF/debug hints. |
| `storage` | Low | Save workbench configuration per project. |
| `process:openidea-embedded-agent` | **High** | Start the native Agent for project inspection, toolchain detection, jobs/flash, GDB servers and serial ports. Re-approve after replacing the Agent binary. |
| `project.write` | Low (optional) | Write minimal Cortex-M or RISC-V project files only after you confirm the new-project prompt. Never overwrites existing files; writes no debug scripts. |
| `editor.read` | Low (optional) | Read the current editor cursor file/line for "Embedded: Toggle Plugin Breakpoint at Cursor" and "Embedded: Run to Cursor" (`Ctrl+Alt+F8` / `Ctrl+Alt+F10`). Never edits source files. |

If the Agent is denied or missing, the workbench shows a banner with **Permissions** and Agent download help.

## Limitations

- Repository target packs focus on Cortex-M starter/vendor examples; RISC-V is supported via toolchain detection/selection, manual target/chip input, manual build commands, probe-rs/J-Link configuration and external RISC-V minimal project templates (`cmake/riscv-gcc.cmake`, `_start` startup, linker script), but real RISC-V build/flash/debug paths are not yet user-verified.
- Generated projects contain generic startup/linker code, not board-specific peripheral initialization.
- Serial defaults to 8N1 without flow control; data bits (5–8), parity (None/Even/Odd), stop bits (1/2), flow control (None/Software/Hardware), DTR/RTS, optional auto-reconnect and TX pacing are configurable in the serial pane's **⚙ Settings** panel (Mark/Space parity is unsupported by the driver). Send history is session-local; quick commands export to the plugin directory and import from a picked JSON file (paste fallback), deduped by text+ending, max 64. The device must keep up with the configured TX pacing.
- Tools: ELF memory usage is computed from allocated sections and top symbols in the ELF (not a full linker `.map`/callgraph/stack analyzer); static analysis parses GCC-style diagnostics and requires user-installed cppcheck/clang-tidy.
- Breakpoints are saved per project with optional condition, literal log message and enable flag. Add them in the Debug tab, or right-click in the editor / press `Ctrl+Alt+F8` (`Cmd+Alt+F8` on macOS) and run **Embedded: Toggle Plugin Breakpoint at Cursor**. Plugin breakpoints show a red end-of-line `● BP` marker. OpenIDEA editor-gutter breakpoints belong to the IDE's native DAP debugger and are not read or synced.
- Run to Cursor uses a temporary breakpoint from the editor cursor (`Ctrl+Alt+F10`, macOS `Meta+Alt+F10`) and requires a paused debug session.
- Disassembly is read-only; SVD/peripheral register views and live watch are not implemented.
- **Intentionally deferred for now** (kept in repository docs for future AI/community work): Keil MDK/IAR import, board/RTOS example template library & online template marketplace (the generic external `templates/` mechanism is implemented), Live Watch, full `.map` view/Callgraph/stack-usage analysis/unit-test runner/CMSIS config wizard, OpenOCD/ST-Link/DAPLink/PyOCD backends, multi-project workspace, MCP/AI tool interface, 8051/STM8/MIPS and ARMCC/ARMClang; also SVD view, serial HEX/search-highlight/save-path options and P1 items WP5/WP7/WP8/WP9.
- On Windows with OpenIDEA 0.1.63 (WebView2), keep the Embedded tool window docked: detached Float/Window plugin views fail to load subresources (upstream issue #14271, fixed on OpenIDEA main by PR #14372; wait for a release containing that fix). Linux/WebKitGTK detached views work.
- Full documentation: repository [README.md](https://github.com/wjsxgd-wj/openidea-embedded).
