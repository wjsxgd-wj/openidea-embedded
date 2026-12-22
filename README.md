# OpenIDEA Embedded V1 — bootstrap

This is the first executable bootstrap for the Embedded Agent side of the project.
It targets the OpenIDEA v0.1.61 / plugin API 1.24 baseline.

## Scope in this bootstrap

- Rust Agent using JSON-RPC 2.0 over newline-delimited JSON (NDJSON) on stdin/stdout.
- `system.ping`, `system.info`, and `toolchain.detect`.
- Toolchain detection for `arm-none-eabi-gcc`, CMake, and Ninja.
- OpenIDEA plugin manifest draft with four native tool-window contributions.
- UI web-view starter files and the plugin integration checklist.

The plugin adapter is intentionally not represented as a finished, compiling WASM component:
the exact Rust SDK view callback signatures and process child handling must be compiled
against the pinned v0.1.61 SDK. The manifest and web view structure are based on the
v0.1.61 plugin documentation. Use `openidea-plugin new` from the v0.1.61 checkout
to generate the SDK-owned scaffold, then merge `plugin/plugin.toml` and `plugin/web/`.

## Build the Agent

Requirements: Rust stable, Cargo.

```bash
cargo test --workspace
cargo build --release -p openidea-embedded-agent
```

The executable is `target/release/openidea-embedded-agent` (Windows adds `.exe`).

## Run the protocol smoke test

```bash
cargo run -p openidea-embedded-agent
```

Then type one JSON object per line:

```json
{"jsonrpc":"2.0","id":1,"method":"system.ping","params":{}}
{"jsonrpc":"2.0","id":2,"method":"toolchain.detect","params":{}}
```

Each response is one JSON object per line on stdout. Diagnostics belong on stderr.
This transport deliberately uses the process API's stdin/stdout child stream. It avoids
needing a second IPC permission and is simpler to supervise for V1. The process executable
must still be explicitly approved by the user with a `process:<exact-program>` grant.

## OpenIDEA plugin bootstrap

Install/build the CLI from the exact OpenIDEA tag:

```bash
cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.61 ide-host --bin openidea-plugin
openidea-plugin new openidea-embedded-plugin
```

Then:
1. Copy the four `[[contributes.views]]` entries and the web assets from `plugin/`.
2. Add a `process:<exact-agent-executable>` capability. Do not use a broad shell grant.
3. Implement the `Views` provider using the generated SDK scaffold and the v0.1.61 SDK docs.
4. In a user-initiated view action/command, start the approved Agent with `host::start`.
5. Keep the child handle alive in plugin state; send JSON lines with `write`, read output with `poll`.
6. Parse each returned line and refresh the relevant view.
7. Run `openidea-plugin check`, `openidea-plugin build`, and `openidea-plugin link`.

The exact process path is installation-specific. Do not hard-code a guessed path in the manifest.
Use the executable name/path that the user installs and approves.

## Protocol

Transport: UTF-8 NDJSON, one JSON-RPC 2.0 object per line. Max input line: 1 MiB.
The protocol supports request/response messages. Async events will be added when build tasks
are introduced. Request IDs may be strings or numbers.

Current methods:
- `system.ping`
- `system.info`
- `toolchain.detect`

## Important V1 boundary

The Agent runs local native tools only. It does not yet implement CMake configure/build,
J-Link flash, GDB, or serial access. Those are the next increments after the OpenIDEA
plugin-to-Agent process bridge is proven on the user's machine.
