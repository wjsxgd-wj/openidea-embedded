# Plugin adapter implementation notes (OpenIDEA v0.1.61 / API 1.24)

This directory contains the manifest and web-view shells. Generate the Rust SDK scaffold
from the exact v0.1.61 CLI rather than copying an SDK API from a different release:

```bash
openidea-plugin new openidea-embedded-plugin
```

Then merge this manifest and web assets into that generated project.

Verified API facts from the v0.1.61 `plugins/README.md` and `wit/`:
- Plugin WIT package is `openidea:plugin@1.24.0`.
- `process.start` exposes a child handle with `poll(max_bytes)`, `write(text)`,
  `close_stdin()`, `wait(timeout_ms)`, and `kill()`.
- `process:<program>` is a high-risk capability and pins the executable approved by the user.
- `ipc.connect` exists in API 1.4+, but V1 uses process stdin/stdout to avoid a second
  high-risk IPC grant.
- A view can be declared with `[[contributes.views]]`, `web = "..."`, and a grouped location.
- The plugin must implement the SDK's `Views` trait and register it with the SDK macro.

Implementation shape:
1. `Views::render` returns a `Body::Html` (or the SDK's equivalent body constructor) for each
   declared view. Confirm exact type names in the generated v0.1.61 SDK template.
2. `Views::handle` handles `ViewEvent::Message` from `openidea.postMessage`.
3. From a user-initiated command/view action, call `host::start` with the exact approved
   executable and retain the returned `Child` in plugin state.
4. Send a single-line JSON request via `Child::write`.
5. Poll output with `Child::poll`, split complete newline-delimited responses, and post
   JSON messages back to the originating view.
6. Call `host::refresh_view` after state changes.

Do not start the process during plugin activation: the user should initiate it from an
explicit command or view action so the permission prompt and trust boundary are clear.
