//! Breakpoint specs, MI command construction and pending breakpoint operations.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio::process::ChildStdin;
use tokio::sync::Mutex as AsyncMutex;

use super::mi::mi_string;
use super::write_mi;

#[derive(Clone, Debug, Default)]
pub(super) struct BreakpointSpec {
    pub(super) location: String,
    pub(super) condition: String,
    pub(super) log_message: String,
    pub(super) enabled: bool,
}

impl BreakpointSpec {
    fn at(location: &str) -> Self {
        Self { location: location.trim().to_string(), condition: String::new(), log_message: String::new(), enabled: true }
    }
}

#[derive(Default)]
pub(super) struct PendingBpOps {
    pub(super) inserts: Vec<BreakpointSpec>,
    pub(super) deletes: Vec<u64>,
    /// Replace all GDB breakpoints with this list after the next stop.
    pub(super) sync: Option<Vec<BreakpointSpec>>,
    /// The stop was only our internal interrupt for a breakpoint edit; resume
    /// the target after applying the edit, without telling the UI it stopped.
    pub(super) resume_after: bool,
}

pub(super) fn parse_breakpoints(params: &Value) -> Vec<BreakpointSpec> {
    params
        .get("breakpoints")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    Value::String(location) => {
                        let location = location.trim();
                        if location.is_empty() {
                            None
                        } else {
                            Some(BreakpointSpec::at(location))
                        }
                    }
                    Value::Object(map) => {
                        let location = map.get("location").and_then(Value::as_str)?.trim();
                        if location.is_empty() {
                            return None;
                        }
                        Some(BreakpointSpec {
                            location: location.to_string(),
                            condition: map
                                .get("condition")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .trim()
                                .to_string(),
                            log_message: map
                                .get("log_message")
                                .or_else(|| map.get("logMessage"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .trim()
                                .to_string(),
                            enabled: map.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                        })
                    }
                    _ => None,
                })
                .take(64)
                .collect()
        })
        .unwrap_or_default()
}

/// Builds a `-break-insert` MI command. Log breakpoints get a unique token so
/// the response (`^done,bkpt={number=...}`) can attach `silent`/`printf`/
/// `continue` commands via `-break-commands`.
pub(super) fn breakpoint_insert_command(
    spec: &BreakpointSpec,
    temporary: bool,
    log_bps: &Arc<std::sync::Mutex<HashMap<u32, String>>>,
    counter: &Arc<AtomicU32>,
) -> String {
    let mut args = String::new();
    if temporary {
        args.push_str(" -t");
    }
    if !spec.enabled {
        args.push_str(" -d");
    }
    if !spec.condition.trim().is_empty() {
        args.push_str(&format!(" -c {}", mi_string(spec.condition.trim())));
    }
    args.push(' ');
    args.push_str(&mi_string(&spec.location));
    if !spec.log_message.trim().is_empty() {
        let token = counter.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut map) = log_bps.lock() {
            map.insert(token, spec.log_message.trim().to_string());
        }
        format!("{token}-break-insert{args}")
    } else {
        format!("-break-insert{args}")
    }
}

fn printf_command(message: &str) -> String {
    let mut content = String::new();
    for ch in message.chars() {
        match ch {
            '\\' => content.push_str("\\\\"),
            '"' => content.push_str("\\\""),
            '\n' => content.push_str("\\n"),
            '\r' => {}
            '%' => content.push_str("%%"),
            other => content.push(other),
        }
    }
    content.push_str("\\n");
    format!("printf \"{content}\"")
}

pub(super) fn breakpoint_commands(number: &str, message: &str) -> String {
    format!(
        "-break-commands {number} \"silent\" {} \"continue\"",
        mi_string(&printf_command(message))
    )
}

pub(super) async fn apply_breakpoint_sync(
    gdb_in: &Arc<AsyncMutex<ChildStdin>>,
    specs: &[BreakpointSpec],
    log_bps: &Arc<std::sync::Mutex<HashMap<u32, String>>>,
    counter: &Arc<AtomicU32>,
) {
    // confirm off is set at startup, so deleting all breakpoints cannot prompt.
    write_mi(gdb_in, "-interpreter-exec console \"delete breakpoints\"").await;
    for spec in specs {
        write_mi(gdb_in, &breakpoint_insert_command(spec, false, log_bps, counter)).await;
    }
}

pub(super) async fn apply_pending_bp_ops(
    gdb_in: &Arc<AsyncMutex<ChildStdin>>,
    pending: &Arc<std::sync::Mutex<PendingBpOps>>,
    log_bps: &Arc<std::sync::Mutex<HashMap<u32, String>>>,
    counter: &Arc<AtomicU32>,
) -> bool {
    let ops = pending
        .lock()
        .map(|mut ops| {
            let resume = std::mem::take(&mut ops.resume_after);
            (
                std::mem::take(&mut ops.inserts),
                std::mem::take(&mut ops.deletes),
                ops.sync.take(),
                resume,
            )
        })
        .unwrap_or_default();
    if let Some(specs) = ops.2 {
        apply_breakpoint_sync(gdb_in, &specs, log_bps, counter).await;
    } else {
        for spec in ops.0 {
            write_mi(gdb_in, &breakpoint_insert_command(&spec, false, log_bps, counter)).await;
        }
        for number in ops.1 {
            write_mi(gdb_in, &format!("-break-delete {number}")).await;
        }
    }
    ops.3
}
