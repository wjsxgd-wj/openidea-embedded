# OpenIDEA Embedded

Embedded Cortex-M development for OpenIDEA: build/flash, J-Link and probe-rs debugging, ANSI serial terminal, and new-project scaffolding.

## Quick start

1. Install the companion **OpenIDEA Embedded Agent** from the [releases page](https://github.com/wjsxgd-wj/openidea-embedded).
2. Open a project and the **Embedded** tool window (keep it docked).
3. Grant permissions when asked, or use **Config → Permissions** in the workbench.
4. Build, flash, debug, and use the serial pane; settings are saved per project.

No debug adapter scripts or native `.openidea/run.toml` entries are required in the project.

## Features

- Main toolbar: Build, Clean, Flash, Debug; debugging controls expand only during a session.
- Debug backends: **J-Link** (JLinkGDBServerCL) and **probe-rs** (`probe-rs gdb`), both driven by Agent's GDB/MI engine, with breakpoints, stepping, stack/variables/registers, Halt and reset-to-main.
- Serial: ANSI colours, timestamps, pause/filter/save, quick commands, per-command ending, multi-line TX, configurable TX gap / RX-idle pacing.
- New project: use an existing ELF or generate a minimal Cortex-M CMake project from the guide; existing files are never overwritten.
- Config: auto-detects presets, ELF, toolchain, serial and debug hints; all values can be overridden.

## Permissions

The plugin requests four optional capabilities and no network capability:

| Capability | Risk | Purpose |
|---|---|---|
| `project.read` | Low | Read project configuration files and detect presets/ELF/debug hints. |
| `storage` | Low | Save workbench configuration per project. |
| `process:openidea-embedded-agent` | **High** | Start the native Agent for project inspection, toolchain detection, jobs/flash, GDB servers and serial ports. Re-approve after replacing the Agent binary. |
| `project.write` | Low (optional) | Write minimal Cortex-M project files only after you confirm the new-project prompt. Never overwrites existing files; writes no debug scripts. |

If the Agent is denied or missing, the workbench shows a banner with **Permissions** and Agent download help.

## Limitations

- Focused on Cortex-M, CMake + arm-none-eabi-gcc, J-Link and probe-rs.
- Generated projects contain generic startup/linker code, not board-specific peripheral initialization.
- Serial is 8N1 without flow control; the device must keep up with the configured TX pacing.
- Breakpoints are managed in the Debug tab and saved per project. OpenIDEA editor-gutter breakpoints belong to the IDE's native DAP debugger and are not read or synced by this plugin debugger.
- Keep the Embedded tool window docked; OpenIDEA 0.1.62 floating web views can lose messages.
- Full documentation: repository [README.md](https://github.com/wjsxgd-wj/openidea-embedded).
