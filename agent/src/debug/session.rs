//! GDB session I/O loop and stream/log helpers (moved from debug.rs).

use super::*;
use crate::diag;
use crate::jobs::{Out, notify_line};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::Mutex as AsyncMutex;

pub(super) fn watch_expression_at(watch_exprs: &Arc<std::sync::Mutex<Vec<String>>>, index: usize) -> String {
    watch_exprs
        .lock()
        .ok()
        .and_then(|list| list.get(index).cloned())
        .unwrap_or_default()
}

/// During reset/startup/to-main sequences an intermediate stop belongs to the
/// queued command sequence; only a real breakpoint hit or program exit is
/// actionable and safe to query.
pub(super) fn should_skip_intermediate_stop(skip_queries: bool, reason: &str) -> bool {
    skip_queries && reason != "breakpoint-hit" && reason != "exited-normally" && reason != "exited"
}

/// GDB on Windows often prints a harmless CP1252 conversion warning for one
/// source-file name. It is noise for the Debug Console and confused users.
pub(super) fn is_encoding_warning(text: &str) -> bool {
    (text.contains("could not convert") && text.contains("host encoding"))
        || text.contains("from host encoding (CP1252)")
}

pub(super) fn record_stream<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    stream: Option<R>,
    log: Arc<std::sync::Mutex<String>>,
) {
    let Some(mut stream) = stream else { return };
    tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        loop {
            use tokio::io::AsyncReadExt;
            match stream.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let text = String::from_utf8_lossy(&buf[..n]);
                    diag::log_lines("server: ", &text);
                    if let Ok(mut guard) = log.lock() {
                        guard.push_str(&text);
                        if guard.len() > 8192 {
                            let cut = guard.len() - 4096;
                            let cut = (cut..guard.len()).find(|i| guard.is_char_boundary(*i)).unwrap_or(guard.len());
                            guard.drain(..cut);
                        }
                    }
                }
            }
        }
    });
}

pub(super) fn tail_of(log: &Arc<std::sync::Mutex<String>>) -> String {
    let text = log.lock().map(|g| g.clone()).unwrap_or_default();
    let trimmed = text.trim();
    if trimmed.len() <= 600 { trimmed.to_string() } else { format!("…{}", &trimmed[trimmed.len() - 600..]) }
}

pub(super) async fn write_watch_queries(
    gdb_in: &Arc<AsyncMutex<ChildStdin>>,
    watch_exprs: &Arc<std::sync::Mutex<Vec<String>>>,
) {
    let expressions = watch_exprs.lock().map(|list| list.clone()).unwrap_or_default();
    for (index, expression) in expressions.iter().take(MAX_WATCH_EXPRS).enumerate() {
        write_mi(
            gdb_in,
            &format!(
                "{}-data-evaluate-expression {}",
                TOKEN_WATCH_BASE + index as u32,
                mi_string(expression)
            ),
        )
        .await;
    }
}

pub(super) async fn write_mi(gdb_in: &Arc<AsyncMutex<ChildStdin>>, command: &str) {
    diag::log(format!("MI> {command}"));
    let mut stdin = gdb_in.lock().await;
    let _ = stdin.write_all(format!("{command}\n").as_bytes()).await;
    let _ = stdin.flush().await;
}

pub(super) async fn resume_if_logs_ready(
    gdb_in: &Arc<AsyncMutex<ChildStdin>>,
    log_bps: &Arc<std::sync::Mutex<HashMap<u32, String>>>,
    deferred_continue: &Arc<AtomicBool>,
    running: &Arc<AtomicBool>,
) {
    let logs_ready = log_bps.lock().map(|map| map.is_empty()).unwrap_or(true);
    if logs_ready && deferred_continue.swap(false, Ordering::SeqCst) {
        running.store(true, Ordering::SeqCst);
        write_mi(gdb_in, "-exec-continue").await;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn read_gdb_output(
    stdout: tokio::process::ChildStdout,
    out: Out,
    gdb_in: Arc<AsyncMutex<ChildStdin>>,
    running: Arc<AtomicBool>,
    skip_queries: Arc<AtomicBool>,
    pending_bp_ops: Arc<std::sync::Mutex<PendingBpOps>>,
    log_bps: Arc<std::sync::Mutex<HashMap<u32, String>>>,
    next_bp_token: Arc<AtomicU32>,
    deferred_continue: Arc<AtomicBool>,
    watch_exprs: Arc<std::sync::Mutex<Vec<String>>>,
    register_names: Arc<std::sync::Mutex<Vec<String>>>,
    server: Arc<AsyncMutex<Option<Child>>>,
) {
    let mut lines = BufReader::new(stdout).lines();
    let mut last_result: Option<MiRecord> = None;
    while let Ok(Some(line)) = lines.next_line().await {
        diag::log(format!("MI< {line}"));
        let Some(record) = parse_mi_line(&line) else { continue };
        match record.kind {
            '~' | '&' | '@' => {
                if !record.text.is_empty() && !is_encoding_warning(&record.text) {
                    out.send_low(notify_line("debug.console", json!({ "text": record.text })));
                }
            }
            '*' => {
                if record.class == "stopped" {
                    running.store(false, Ordering::SeqCst);
                    let reason = record.fields["reason"].as_str().unwrap_or("stopped").to_string();
                    let exited = reason == "exited-normally" || reason == "exited";
                    // Breakpoint edits while running interrupt internally; apply
                    // them and resume without surfacing a spurious stop at PM/idle.
                    let resume_after = apply_pending_bp_ops(
                        &gdb_in,
                        &pending_bp_ops,
                        &log_bps,
                        &next_bp_token,
                    )
                    .await;
                    if resume_after && !exited {
                        skip_queries.store(false, Ordering::SeqCst);
                        running.store(true, Ordering::SeqCst);
                        write_mi(&gdb_in, &format!("{TOKEN_BREAKPOINTS}-break-list")).await;
                        let logs_pending = log_bps.lock().map(|map| !map.is_empty()).unwrap_or(false);
                        if logs_pending {
                            deferred_continue.store(true, Ordering::SeqCst);
                        } else {
                            write_mi(&gdb_in, "-exec-continue").await;
                        }
                        continue;
                    }
                    // Startup reset/attach and Main-reset can emit an intermediate
                    // stop before the queued continue runs. Do not query a thread
                    // that is about to resume; a breakpoint-hit at main is final.
                    let intermediate = should_skip_intermediate_stop(skip_queries.load(Ordering::SeqCst), &reason);
                    if intermediate {
                        continue;
                    }
                    skip_queries.store(false, Ordering::SeqCst);
                    let frame = &record.fields["frame"];
                    let stop = json!({
                        "reason": reason,
                        "func": frame["func"].as_str().unwrap_or(""),
                        "file": frame["file"].as_str().unwrap_or(""),
                        "fullname": frame["fullname"].as_str().unwrap_or(""),
                        "addr": frame["addr"].as_str().unwrap_or(""),
                        "line": frame["line"].as_str().and_then(|v| v.parse::<u32>().ok()),
                        "threadId": record.fields["thread-id"].as_str().unwrap_or(""),
                    });
                    let _ = out.send(notify_line("debug.state", json!({ "state": if exited { "exited" } else { "stopped" } })));
                    let _ = out.send(notify_line("debug.stopped", stop));
                    if !exited {
                        for query in query_lines() {
                            write_mi(&gdb_in, &query).await;
                        }
                        write_watch_queries(&gdb_in, &watch_exprs).await;
                    }
                } else if record.class == "running" {
                    running.store(true, Ordering::SeqCst);
                    skip_queries.store(false, Ordering::SeqCst);
                    let _ = out.send(notify_line("debug.state", json!({ "state": "running" })));
                }
            }
            '^' => {
                if record.class == "running" {
                    running.store(true, Ordering::SeqCst);
                    let _ = out.send(notify_line("debug.state", json!({ "state": "running" })));
                } else if record.class == "error" {
                    let message = record.fields["msg"].as_str().unwrap_or("GDB error").to_string();
                    if let Some(token) = record.token {
                        let was_log = log_bps
                            .lock()
                            .map(|mut map| map.remove(&token).is_some())
                            .unwrap_or(false);
                        if was_log {
                            resume_if_logs_ready(&gdb_in, &log_bps, &deferred_continue, &running).await;
                        }
                        if token >= TOKEN_WATCH_BASE && token < TOKEN_WATCH_BASE + MAX_WATCH_EXPRS as u32 {
                            let expression = watch_expression_at(&watch_exprs, (token - TOKEN_WATCH_BASE) as usize);
                            let _ = out.send(notify_line(
                                "debug.watch",
                                json!({ "expression": expression, "error": message }),
                            ));
                            last_result = Some(record);
                            continue;
                        }
                    }
                    let error_message = if record.token == Some(TOKEN_RUN_TO) {
                        format!("Run to Cursor failed: {message}")
                    } else {
                        message
                    };
                    let _ = out.send(notify_line("debug.error", json!({ "msg": error_message })));
                    if record.token == Some(TOKEN_TBREAK) {
                        let _ = out.send(notify_line("debug.console", json!({
                            "text": "run-to-main: no 'main' symbol; interrupting target. Add a breakpoint or disable Stop at main in Config.\n",
                        })));
                        write_mi(&gdb_in, "-exec-interrupt").await;
                    }
                } else if record.class == "done" {
                    if let Some(token) = record.token {
                        let log_message = log_bps
                            .lock()
                            .ok()
                            .and_then(|mut map| map.remove(&token));
                        if let Some(message) = log_message {
                            if let Some(number) = record.fields["bkpt"]["number"].as_str() {
                                write_mi(&gdb_in, &breakpoint_commands(number, &message)).await;
                            }
                            resume_if_logs_ready(&gdb_in, &log_bps, &deferred_continue, &running).await;
                        }
                    }
                    match record.token {
                        Some(TOKEN_STACK) => {
                            let frames = map_stack(&record.fields);
                            let _ = out.send(notify_line("debug.stack", json!({ "frames": frames })));
                        }
                        Some(TOKEN_VARIABLES) => {
                            let variables = map_variables(&record.fields);
                            let _ = out.send(notify_line("debug.variables", json!({ "variables": variables })));
                        }
                        Some(TOKEN_REG_NAMES) => {
                            let names: Vec<String> = record.fields["register-names"]
                                .as_array()
                                .map(|items| {
                                    items
                                        .iter()
                                        .map(|item| item.as_str().unwrap_or("").trim().to_string())
                                        .collect()
                                })
                                .unwrap_or_default();
                            if let Ok(mut guard) = register_names.lock() {
                                *guard = names;
                            }
                        }
                        Some(TOKEN_REGISTERS) => {
                            let names = register_names.lock().map(|guard| guard.clone()).unwrap_or_default();
                            let registers = map_registers_with_names(&record.fields, &names);
                            let _ = out.send(notify_line("debug.registers", json!({ "registers": registers })));
                        }
                        Some(TOKEN_BREAKPOINTS) => {
                            let breakpoints = map_breakpoints(&record.fields);
                            let _ = out.send(notify_line("debug.breakpoints", json!({ "breakpoints": breakpoints })));
                        }
                        Some(TOKEN_MEMORY) => {
                            let _ = out.send(notify_line("debug.memory", map_memory(&record.fields)));
                        }
                        Some(TOKEN_DISASM) => {
                            let instructions = map_disassembly(&record.fields);
                            let _ = out.send(notify_line(
                                "debug.disassembly",
                                json!({ "instructions": instructions }),
                            ));
                        }
                        Some(TOKEN_RUN_TO) => {
                            // The temporary breakpoint was inserted successfully;
                            // now it is safe to continue to the cursor location.
                            running.store(true, Ordering::SeqCst);
                            skip_queries.store(false, Ordering::SeqCst);
                            let logs_pending = log_bps.lock().map(|map| !map.is_empty()).unwrap_or(false);
                            if logs_pending {
                                deferred_continue.store(true, Ordering::SeqCst);
                            } else {
                                write_mi(&gdb_in, "-exec-continue").await;
                            }
                        }
                        Some(token)
                            if token >= TOKEN_WATCH_BASE
                                && token < TOKEN_WATCH_BASE + MAX_WATCH_EXPRS as u32 =>
                        {
                            let expression = watch_expression_at(&watch_exprs, (token - TOKEN_WATCH_BASE) as usize);
                            let value = record.fields["value"].as_str().unwrap_or("").to_string();
                            let _ = out.send(notify_line(
                                "debug.watch",
                                json!({ "expression": expression, "value": value }),
                            ));
                        }
                        _ => {}
                    }
                }
                last_result = Some(record);
            }
            _ => {}
        }
    }
    let _ = last_result;
    running.store(false, Ordering::SeqCst);
    diag::log("GDB stdout closed; ending debug session and stopping GDB server");
    // GDB can exit/crash while the GDB server is still alive; never leave the
    // server (or any probe helper) behind waiting for the next Debug click.
    if let Some(mut server) = server.lock().await.take() {
        if let Some(pid) = server.id() {
            crate::jobs::kill_process_tree(pid);
        }
        let _ = server.kill().await;
        let _ = server.wait().await;
    }
    let _ = out.send(notify_line("debug.state", json!({ "state": "exited" })));
}
