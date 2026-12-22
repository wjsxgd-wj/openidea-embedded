# OpenIDEA SDK adapter notes

This plugin crate is pinned to OpenIDEA v0.1.61 / plugin API 1.24.

Implemented against the released Rust SDK contracts:
- `Plugin::run_command(&mut self, id, ctx, arg)`
- `Views::render(&mut self, view, viewport, ctx)`
- `Views::handle(&mut self, view, event, ctx)`
- `register_plugin!(EmbeddedPlugin, views)`

The Rust SDK source confirms these signatures in `sdk/rust/openidea-plugin/src/lib.rs`
and `src/views.rs` at tag `v0.1.61`.

Important: the process bridge to the standalone Agent is intentionally not wired in
this phase. No process capability is requested until the exact executable and
launch mechanism are integrated. This avoids requesting an overly broad or
nonfunctional permission. The UI and Agent protocol bootstrap remain separate
components for the next integration step.

The HTML web views are static UI shells at this stage. The Rust Views export
provides a native structured-view implementation; the next pass should consolidate
the view strategy after validating behavior in the actual OpenIDEA v0.1.61 host.
