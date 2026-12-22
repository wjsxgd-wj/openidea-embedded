# Phase 2 — SDK adapter added

## Build the WASM plugin

From `plugin/`:

```sh
cargo install --locked --git https://github.com/l0ng-ai/openidea ide-host --bin openidea-plugin --tag v0.1.61
openidea-plugin build
openidea-plugin check
openidea-plugin link
```

Then reload it in OpenIDEA Settings → Plugins.

## Build/test the native Agent workspace

From the project root:

```sh
cargo test --workspace
cargo build --release -p embedded-agent
```

## Current boundary

The package now includes the real SDK crate and implements the released `Plugin`
and `Views` traits. The Agent protocol and toolchain detector from Phase 1 remain
in the workspace. The plugin-to-Agent process bridge is still the next task;
the plugin does not claim that ping/build/flash already works.

This environment does not contain Rust/Cargo or OpenIDEA, so neither build nor
host installation has been executed here. Treat this as source generated against
the pinned public SDK, pending local compilation and host validation.
