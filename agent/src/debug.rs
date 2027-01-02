//! In-IDE debugging backend: a GDB Server (probe-rs or SEGGER J-Link) plus
//! `arm-none-eabi-gdb -i=mi` driven over GDB/MI. The Agent parses MI records
//! and forwards state/stop/stack/variables/registers/breakpoints as JSON-RPC
//! notifications to the plugin.

use crate::diag;
use crate::jobs::{notify_line, Out};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;

mod backend;
mod breakpoints;
mod mi;
mod session;
use backend::{
    ServerReadiness, debug_backend, non_empty, param_str, pick_free_port, probe_rs_server_ready,
};
#[cfg(test)]
use backend::jlink_gdbserver_args;
pub use backend::{find_jlink_gdbserver, find_jlink_install_dir};
use breakpoints::{
    BreakpointSpec, PendingBpOps, apply_breakpoint_sync, apply_pending_bp_ops, breakpoint_commands,
    breakpoint_insert_command, parse_breakpoints,
};
use mi::mi_string;
#[cfg(test)]
use mi::map_registers;
use session::{read_gdb_output, record_stream, tail_of, write_mi, write_watch_queries};
#[cfg(test)]
use session::{is_encoding_warning, should_skip_intermediate_stop};
use mi::{map_breakpoints, map_disassembly, map_memory, map_registers_with_names, map_stack, map_variables};
pub use mi::{parse_mi_line, MiRecord};

const TOKEN_STACK: u32 = 1;
const TOKEN_VARIABLES: u32 = 2;
const TOKEN_REGISTERS: u32 = 3;
const TOKEN_BREAKPOINTS: u32 = 4;
const TOKEN_TBREAK: u32 = 5;
const TOKEN_MEMORY: u32 = 6;
const TOKEN_DISASM: u32 = 7;
const TOKEN_RUN_TO: u32 = 8;
const TOKEN_REG_NAMES: u32 = 9;
const TOKEN_SELECT: u32 = 0;
const TOKEN_WATCH_BASE: u32 = 100;
const MAX_WATCH_EXPRS: usize = 32;
const MAX_MEMORY_BYTES: u64 = 1024;
const MAX_DISASM_RANGE: u64 = 0x400;
const LOG_BP_TOKEN_START: u32 = 1000;

fn query_lines() -> [String; 5] {
    [
        format!("{TOKEN_STACK}-stack-list-frames"),
        format!("{TOKEN_VARIABLES}-stack-list-variables --all-values"),
        format!("{TOKEN_REG_NAMES}-data-list-register-names"),
        format!("{TOKEN_REGISTERS}-data-list-register-values x"),
        format!("{TOKEN_BREAKPOINTS}-break-list"),
    ]
}

struct ActiveDebug {
    #[allow(dead_code)]
    id: u64,
    backend: String,
    /// Shared with a watcher so an early GDB-server exit ends the session and
    /// asks GDB to exit instead of leaving an orphaned arm-none-eabi-gdb.
    server: Option<Arc<AsyncMutex<Option<Child>>>>,
    gdb: Child,
    gdb_in: Arc<AsyncMutex<ChildStdin>>,
    running: Arc<AtomicBool>,
    /// During reset/startup/run-to-main, intermediate stops belong to the
    /// queued command sequence. Skip their queries/events so GDB does not get
    /// "Selected thread is running" errors when the queued continue resumes.
    skip_queries: Arc<AtomicBool>,
    /// Breakpoint writes requested while the target is running. GDB rejects
    /// break-insert/delete in that state, so queue them and flush after interrupt.
    pending_bp_ops: Arc<std::sync::Mutex<PendingBpOps>>,
    /// Tokens of log breakpoints waiting for their `^done,bkpt=...` result with
    /// the breakpoint number, mapped to the literal log message.
    log_bps: Arc<std::sync::Mutex<HashMap<u32, String>>>,
    next_bp_token: Arc<AtomicU32>,
    /// Set when `-exec-continue` must wait until log-breakpoint commands are
    /// attached (otherwise the target could hit a log breakpoint before its
    /// `silent`/`printf`/`continue` commands are installed).
    deferred_continue: Arc<AtomicBool>,
    watch_exprs: Arc<std::sync::Mutex<Vec<String>>>,
    #[allow(dead_code)]
    reader: JoinHandle<()>,
}

fn parse_watch_exprs(params: &Value, key: &str) -> Vec<String> {
    let mut expressions = Vec::new();
    if let Some(items) = params.get(key).and_then(Value::as_array) {
        for item in items {
            if let Some(expression) = item.as_str().map(str::trim).filter(|value| !value.is_empty()) {
                if !expressions.iter().any(|existing: &String| existing == expression) {
                    expressions.push(expression.to_string());
                    if expressions.len() >= MAX_WATCH_EXPRS {
                        break;
                    }
                }
            }
        }
    }
    expressions
}

fn parse_u64_value(value: Option<&Value>) -> Option<u64> {
    match value {
        Some(Value::Number(number)) => number.as_u64(),
        Some(Value::String(text)) => {
            let text = text.trim();
            if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                u64::from_str_radix(hex, 16).ok()
            } else {
                text.parse::<u64>().ok()
            }
        }
        _ => None,
    }
}

/// GDB/MI mode `1` returns assembly-only flat `asm_insns` entries. Mode `0`
/// wraps them in `src_and_asm_line`/`line_asm_insn`, which the workbench's
/// flat disassembly renderer does not consume.
fn disassemble_command(token: u32, start: u64, end: u64) -> String {
    format!("{token}-data-disassemble -s 0x{start:X} -e 0x{end:X} -- 1")
}

fn valid_memory_address(address: &str) -> bool {
    !address.is_empty()
        && address.len() <= 80
        && address
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '$' | '_' | '.' | ':' | '+' | '-'))
}

#[derive(Default)]
pub struct DebugManager {
    next_id: u64,
    session: Option<ActiveDebug>,
}

impl DebugManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn start(&mut self, params: &Value, out: &Out) -> Result<Value, (i32, String)> {
        let root = std::env::current_dir()
            .map_err(|error| (-32000, format!("debug: cannot resolve project root: {error}")))?;
        self.start_in(&root, params, out).await
    }

    pub(crate) async fn start_in(
        &mut self,
        root: &Path,
        params: &Value,
        out: &Out,
    ) -> Result<Value, (i32, String)> {
        self.stop_internal(out, false).await;

        let backend = debug_backend(params.get("backend").and_then(Value::as_str).unwrap_or(""))?;
        let backend_key = backend.key().to_string();
        let raw_elf = param_str(params, "elf");
        if raw_elf.is_empty() {
            return Err((-32602, "debug.start needs 'elf'".into()));
        }
        let elf_path = crate::artifact::resolve_project_artifact(root, &raw_elf, "debug: ELF file")?;
        let elf = elf_path.to_string_lossy().into_owned();
        diag::log(format!("debug.start backend={backend_key} elf={elf} port_requested={}", params.get("port").and_then(Value::as_u64).unwrap_or(0)));
        let protocol = match param_str(params, "protocol").to_lowercase().as_str() {
            "jtag" => "jtag".to_string(),
            "cjtag" | "cjt" => "cjtag".to_string(),
            _ => "swd".to_string(),
        };
        let speed = params.get("speed").and_then(Value::as_u64).unwrap_or(4000).max(100);
        let default_port = backend.default_port();
        let requested_port = params
            .get("port")
            .and_then(Value::as_u64)
            .filter(|p| (1024..=65535).contains(p))
            .map(|p| p as u16);
        // Port 0 means automatic: use the backend default when it can be bound on
        // loopback, otherwise find a free port. On Windows/Hyper-V/WSL the default
        // 1337 often falls inside a reserved (`excludedportrange`) range, which makes
        // probe-rs fail with WSAEACCES (os error 10013).
        let port = match requested_port {
            Some(port) => port,
            None => pick_free_port(default_port).ok_or_else(|| {
                (-32000, "debug: no free loopback TCP port is available for the GDB server".to_string())
            })?,
        };
        let load = params.get("load").and_then(Value::as_bool).unwrap_or(false);
        let reset_halt = params.get("reset_halt").and_then(Value::as_bool).unwrap_or(true);
        let run_to_main = params.get("run_to_main").and_then(Value::as_bool).unwrap_or(false);
        let continue_after = params.get("continue").and_then(Value::as_bool).unwrap_or(false);

        let server_spec = backend.server_spec(params, &protocol, speed, port, reset_halt)?;
        let server_program = server_spec.program.clone();
        let server_args = server_spec.args.clone();

        // probe-rs with load+reset_halt: flash natively before launching the
        // GDB server so the server's --reset-halt produces fresh core state.
        if backend.uses_native_preflash(load, reset_halt) {
            let program = server_spec
                .probe_rs_program
                .clone()
                .ok_or_else(|| (-32000, "debug: missing probe-rs flash parameters".to_string()))?;
            let chip = server_spec.chip.clone().unwrap_or_default();
            let chip_yaml = server_spec.chip_yaml.clone().unwrap_or_default();
            let proto = server_spec.protocol.clone();
            let mut flash_params = params.clone();
            flash_params["tool"] = json!("probe-rs");
            flash_params["file"] = json!(elf);
            flash_params["probe_rs"] = json!(program.clone());
            flash_params["chip"] = json!(chip);
            flash_params["chip_yaml"] = json!(chip_yaml);
            flash_params["protocol"] = json!(proto);
            flash_params["speed"] = json!(speed);
            flash_params["erase"] = json!(false);
            flash_params["reset"] = json!(false);
            flash_params["run"] = json!(false);
            let built = crate::flash::build_command(&flash_params)
                .map_err(|(code, message)| (code, format!("debug: probe-rs flash: {message}")))?;
            let flash_program = built["program"].as_str().unwrap_or("probe-rs").to_string();
            let flash_args: Vec<String> = built["args"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|value| value.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let mut flash_cmd = Command::new(&flash_program);
            let (path_key, path_value) = crate::toolpath::path_env();
            flash_cmd
                .args(&flash_args)
                .env(path_key, path_value)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            #[cfg(unix)]
            flash_cmd.process_group(0);
            let flash_result = match tokio::time::timeout(
                Duration::from_secs(180),
                flash_cmd.output(),
            )
            .await
            {
                Ok(result) => result,
                Err(_) => {
                    crate::flash::cleanup_files(&built);
                    return Err((-32000, "debug: probe-rs flash timed out after 180 s".to_string()));
                }
            };
            crate::flash::cleanup_files(&built);
            match flash_result {
                Ok(output) if output.status.success() => {
                    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
                    text.push_str(&String::from_utf8_lossy(&output.stderr));
                    let summary = text.trim();
                    if !summary.is_empty() {
                        let tail: String = summary.chars().rev().take(4000).collect::<Vec<_>>().into_iter().rev().collect();
                        let _ = out.send_low(notify_line("debug.console", json!({ "text": tail })));
                    }
                    diag::log(format!(
                        "probe-rs native preflash ok chip={chip} args={}",
                        flash_args.join(" ")
                    ));
                }
                Ok(output) => {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    let detail = if stderr.trim().is_empty() { stdout } else { stderr };
                    let tail: String = detail.trim().chars().rev().take(2000).collect::<Vec<_>>().into_iter().rev().collect();
                    return Err((
                        -32000,
                        format!(
                            "debug: probe-rs download failed ({}): {tail}",
                            output.status
                        ),
                    ));
                }
                Err(error) => {
                    return Err((
                        -32000,
                        format!("debug: cannot run probe-rs download `{flash_program}`: {error}"),
                    ));
                }
            }
        }

        let server_log: Arc<std::sync::Mutex<String>> = Arc::new(std::sync::Mutex::new(String::new()));
        let mut server_cmd = Command::new(&server_program);
        let (path_key, path_value) = crate::toolpath::path_env();
        server_cmd
            .args(&server_args)
            .env(path_key, path_value)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        server_cmd.process_group(0);
        let mut server = server_cmd.spawn().map_err(|error| {
            (-32000, format!("debug: cannot start GDB server `{server_program}`: {error}"))
        })?;
        record_stream(server.stdout.take(), server_log.clone());
        record_stream(server.stderr.take(), server_log.clone());

        // Wait until the GDB server listens on the port (or dies while starting).
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut ready = false;
        loop {
            if let Ok(Some(status)) = server.try_wait() {
                let log = tail_of(&server_log);
                let mut message = format!("GDB server exited before accepting connections ({status}). {log}");
                if log.contains("10013") || log.contains("access permissions") || log.contains("访问套接字") {
                    message.push_str(&format!(
                        " Hint: TCP port {port} is blocked or reserved on this machine (Windows/Hyper-V/WSL excluded port range or another process). Set Debug → Port to 0 (auto) or another free port."
                    ));
                }
                let _ = out.send(notify_line("debug.error", json!({ "msg": message })));
                return Err((-32000, format!("debug: GDB server exited early: {status}. {message}")));
            }
            match backend.readiness() {
                ServerReadiness::LogLine => {
                    // probe-rs `gdb` treats the first accepted TCP connection as
                    // the real GDB client. A probe-connect-and-drop makes it read
                    // EOF ("failed to fill whole buffer") and exit. Detect
                    // readiness from its startup log instead; never touch the
                    // listening socket.
                    let log = server_log.lock().map(|g| g.clone()).unwrap_or_default();
                    if probe_rs_server_ready(&log, port) {
                        ready = true;
                        break;
                    }
                }
                ServerReadiness::TcpProbe => {
                    // JLinkGDBServerCL accepts another connection after a probe.
                    if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
                        ready = true;
                        break;
                    }
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        if !ready {
            let log = tail_of(&server_log);
            let _ = server.kill().await;
            let message = format!("debug: GDB server did not open port {port} within 20 s. {log}");
            let _ = out.send(notify_line("debug.error", json!({ "msg": message })));
            return Err((-32000, message));
        }

        let server = Arc::new(AsyncMutex::new(Some(server)));
        let gdb_path = non_empty(param_str(params, "gdb_path"), "arm-none-eabi-gdb");
        let mut gdb_cmd = Command::new(&gdb_path);
        let (path_key, path_value) = crate::toolpath::path_env();
        gdb_cmd
            .args(["-i=mi", "-q", &elf])
            .env(path_key, path_value)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        gdb_cmd.process_group(0);
        let mut gdb = gdb_cmd
            .spawn()
            .map_err(|error| (-32000, format!("debug: cannot start GDB `{gdb_path}`: {error}")))?;
        let gdb_stdin = gdb.stdin.take().ok_or((-32000, "debug: GDB stdin unavailable".to_string()))?;
        let gdb_in = Arc::new(AsyncMutex::new(gdb_stdin));
        let stdout = gdb.stdout.take().ok_or((-32000, "debug: GDB stdout unavailable".to_string()))?;

        self.next_id += 1;
        let session_id = self.next_id;
        let running = Arc::new(AtomicBool::new(continue_after || run_to_main));
        let skip_queries = Arc::new(AtomicBool::new(continue_after || run_to_main));
        let pending_bp_ops = Arc::new(std::sync::Mutex::new(PendingBpOps::default()));
        let log_bps: Arc<std::sync::Mutex<HashMap<u32, String>>> = Arc::new(std::sync::Mutex::new(HashMap::new()));
        let next_bp_token = Arc::new(AtomicU32::new(LOG_BP_TOKEN_START));
        let deferred_continue = Arc::new(AtomicBool::new(false));
        let watch_exprs = Arc::new(std::sync::Mutex::new(parse_watch_exprs(params, "watch")));
        let register_names: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let out_reader = out.clone();
        let gdb_in_reader = gdb_in.clone();
        let running_reader = running.clone();
        let skip_reader = skip_queries.clone();
        let pending_reader = pending_bp_ops.clone();
        let log_reader = log_bps.clone();
        let token_reader = next_bp_token.clone();
        let deferred_reader = deferred_continue.clone();
        let watch_reader = watch_exprs.clone();
        let register_names_reader = register_names.clone();
        let server_reader = server.clone();
        let reader = tokio::spawn(async move {
            read_gdb_output(
                stdout,
                out_reader,
                gdb_in_reader,
                running_reader,
                skip_reader,
                pending_reader,
                log_reader,
                token_reader,
                deferred_reader,
                watch_reader,
                register_names_reader,
                server_reader,
            )
            .await;
        });

        // If JLinkGDBServerCL / probe-rs gdb exits unexpectedly (probe conflict,
        // target power loss, bad GDB connection), GDB can remain alive waiting
        // on stdin. Watch the server and tell GDB to exit and report the state.
        let server_watch = server.clone();
        let server_log_watch = server_log.clone();
        let gdb_in_watch = gdb_in.clone();
        let out_watch = out.clone();
        let running_watch = running.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let exit_reason = {
                    let mut guard = server_watch.lock().await;
                    match guard.as_mut() {
                        Some(child) => match child.try_wait() {
                            Ok(Some(status)) => Some(format!("status {status}")),
                            Ok(None) => None,
                            Err(error) => Some(format!("wait error: {error}")),
                        },
                        None => return,
                    }
                };
                if let Some(reason) = exit_reason {
                    running_watch.store(false, Ordering::SeqCst);
                    let tail = tail_of(&server_log_watch);
                    let message = if tail.is_empty() {
                        format!("GDB server exited ({reason}); ending debug session. No server output was captured.")
                    } else {
                        format!("GDB server exited ({reason}); ending debug session. Server output: {tail}")
                    };
                    let _ = out_watch.send(notify_line("debug.error", json!({ "msg": message })));
                    let _ = out_watch.send(notify_line("debug.state", json!({ "state": "exited" })));
                    write_mi(&gdb_in_watch, "-gdb-exit").await;
                    break;
                }
            }
        });

        // GDB/MI defaults to synchronous mode; without async mode -exec-interrupt
        // can be left queued while the target runs (SEGGER's stop-mode behaviour).
        let mut commands: Vec<String> = vec![
            "-gdb-set mi-async on".into(),
            "-gdb-set confirm off".into(),
            format!("{TOKEN_SELECT}-target-select extended-remote 127.0.0.1:{port}"),
        ];
        if backend.sends_startup_reset() && reset_halt {
            commands.extend(backend.reset_halt_commands());
        }
        let gdb_load = backend.uses_gdb_load(load, reset_halt);
        if gdb_load {
            commands.push("-interpreter-exec console \"load\"".into());
        }
        // After flashing with GDB `load` on J-Link, reset/halt again so SP/PC/
        // VTOR come from the freshly programmed vector table. probe-rs with
        // load+reset_halt was already preflashed natively and the fresh GDB
        // server's --reset-halt supplies the clean reset state.
        if gdb_load && reset_halt && backend.resets_after_gdb_load() {
            commands.extend(backend.reset_halt_commands());
        }
        for spec in parse_breakpoints(params) {
            commands.push(breakpoint_insert_command(&spec, false, &log_bps, &next_bp_token));
        }
        let has_log_breakpoints = log_bps.lock().map(|map| !map.is_empty()).unwrap_or(false);
        if continue_after {
            if has_log_breakpoints {
                deferred_continue.store(true, Ordering::SeqCst);
            } else {
                commands.push("-exec-continue".into());
            }
        } else if run_to_main {
            // Stop at main like a native IDE run configuration: a temporary
            // breakpoint at main, then continue from the reset/attach halt.
            // The TOKEN_TBREAK error path interrupts the target if main is missing.
            commands.push(format!("{TOKEN_TBREAK}-break-insert -t main"));
            if has_log_breakpoints {
                deferred_continue.store(true, Ordering::SeqCst);
            } else {
                commands.push("-exec-continue".into());
            }
        } else {
            commands.extend(query_lines());
            let initial_watch = watch_exprs.lock().map(|list| list.clone()).unwrap_or_default();
            for (index, expression) in initial_watch.iter().take(MAX_WATCH_EXPRS).enumerate() {
                commands.push(format!(
                    "{}-data-evaluate-expression {}",
                    TOKEN_WATCH_BASE + index as u32,
                    mi_string(expression)
                ));
            }
        }
        for command in commands {
            write_mi(&gdb_in, &command).await;
        }

        if continue_after || !run_to_main {
            let _ = out.send(notify_line("debug.state", json!({
                "state": if continue_after { "running" } else { "halted" },
                "sessionId": session_id,
                "backend": backend_key,
                "port": port,
            })));
        }

        self.session = Some(ActiveDebug {
            id: session_id,
            backend: backend_key.clone(),
            server: Some(server),
            gdb,
            gdb_in,
            running,
            skip_queries,
            pending_bp_ops,
            log_bps,
            next_bp_token,
            deferred_continue,
            watch_exprs,
            reader,
        });
        Ok(json!({ "sessionId": session_id, "backend": backend_key, "port": port, "elf": elf }))
    }

    /// Sends one MI command to the running GDB.
    pub async fn simple(&mut self, command: &str, out: &Out) -> Result<Value, (i32, String)> {
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        let exec = command.starts_with("-exec-") && !command.starts_with("-exec-interrupt");
        if exec && session.running.load(Ordering::SeqCst) {
            // A main-toolbar button can race the UI state. Never send step/continue
            // to GDB while the target is already running; reject cleanly instead.
            return Err((-32000, "Target is already running; pause before stepping or continuing.".into()));
        }
        if exec {
            session.running.store(true, Ordering::SeqCst);
            session.skip_queries.store(false, Ordering::SeqCst);
        }
        let log_pending = session.log_bps.lock().map(|map| !map.is_empty()).unwrap_or(false);
        if command == "-exec-continue" && log_pending {
            session.deferred_continue.store(true, Ordering::SeqCst);
        } else {
            write_mi(&session.gdb_in, command).await;
        }
        let _ = out;
        Ok(json!({ "sent": true }))
    }

    /// Stores/replaces the Watch list and evaluates it when the target is
    /// paused. While running, the list is remembered and evaluated at the next
    /// stop (the reader refreshes it automatically on every stop).
    pub async fn watch(&mut self, params: &Value, _out: &Out) -> Result<Value, (i32, String)> {
        let expressions = parse_watch_exprs(params, "expressions");
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if let Ok(mut list) = session.watch_exprs.lock() {
            *list = expressions.clone();
        }
        if session.running.load(Ordering::SeqCst) {
            return Ok(json!({ "queued": true, "count": expressions.len() }));
        }
        write_watch_queries(&session.gdb_in, &session.watch_exprs).await;
        Ok(json!({ "requested": true, "count": expressions.len() }))
    }

    /// Reads memory with `-data-read-memory-bytes` while paused.
    pub async fn read_memory(&mut self, params: &Value, _out: &Out) -> Result<Value, (i32, String)> {
        let address = param_str(params, "address");
        if !valid_memory_address(&address) {
            return Err((-32602, "debug.read_memory needs a valid 'address' (e.g. 0x20000000)".into()));
        }
        let length = parse_u64_value(params.get("length")).unwrap_or(64).clamp(1, MAX_MEMORY_BYTES);
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if session.running.load(Ordering::SeqCst) {
            return Err((-32000, "Target is running; pause before reading memory.".into()));
        }
        write_mi(
            &session.gdb_in,
            &format!("{TOKEN_MEMORY}-data-read-memory-bytes {address} {length}"),
        )
        .await;
        Ok(json!({ "requested": true, "address": address, "length": length }))
    }

    /// Disassembles an address range with `-data-disassemble ... -- 1`
    /// (assembly-only, flat `asm_insns` list handled by `map_disassembly`).
    pub async fn disassemble(&mut self, params: &Value, _out: &Out) -> Result<Value, (i32, String)> {
        let start = parse_u64_value(params.get("start").or_else(|| params.get("address")))
            .ok_or((-32602, "debug.disassemble needs 'start' (e.g. 0x08000000)".to_string()))?;
        let end = match parse_u64_value(params.get("end")) {
            Some(end) => end,
            None => {
                let length = parse_u64_value(params.get("length")).unwrap_or(0x80).max(2);
                start.saturating_add(length)
            }
        };
        if end <= start {
            return Err((-32602, "debug.disassemble needs end > start".into()));
        }
        if end - start > MAX_DISASM_RANGE {
            return Err((-32602, format!("debug.disassemble range is limited to 0x{MAX_DISASM_RANGE:X} bytes")));
        }
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if session.running.load(Ordering::SeqCst) {
            return Err((-32000, "Target is running; pause before disassembling.".into()));
        }
        write_mi(
            &session.gdb_in,
            &disassemble_command(TOKEN_DISASM, start, end),
        )
        .await;
        Ok(json!({ "requested": true, "start": format!("0x{start:08X}"), "end": format!("0x{end:08X}") }))
    }

    /// Run to Cursor: installs a temporary breakpoint and continues only after
    /// the insertion succeeded (the reader sends `-exec-continue`).
    pub async fn run_to(&mut self, params: &Value, _out: &Out) -> Result<Value, (i32, String)> {
        let location = param_str(params, "location");
        if location.is_empty() {
            return Err((-32602, "debug.run_to needs 'location' (file:line or function)".into()));
        }
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if session.running.load(Ordering::SeqCst) {
            return Err((-32000, "Target is running; pause before Run to Cursor.".into()));
        }
        write_mi(
            &session.gdb_in,
            &format!("{TOKEN_RUN_TO}-break-insert -t {}", mi_string(&location)),
        )
        .await;
        Ok(json!({ "requested": true, "location": location }))
    }

    /// Selects a stack frame and refreshes variables/watch for that frame.
    pub async fn select_frame(&mut self, params: &Value, _out: &Out) -> Result<Value, (i32, String)> {
        let level = parse_u64_value(params.get("level"))
            .ok_or((-32602, "debug.select_frame needs 'level'".to_string()))?;
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if session.running.load(Ordering::SeqCst) {
            return Err((-32000, "Target is running; pause before selecting a frame.".into()));
        }
        write_mi(&session.gdb_in, &format!("-stack-select-frame {level}")).await;
        for line in query_lines() {
            write_mi(&session.gdb_in, &line).await;
        }
        write_watch_queries(&session.gdb_in, &session.watch_exprs).await;
        Ok(json!({ "selected": level }))
    }

    /// Resets and halts the target, then runs with a temporary breakpoint at
    /// `main`. Unlike GDB `jump main`, this restores a consistent CPU/stack
    /// state (important for RTOS projects) and stops at the real entry point.
    /// Call while the target is halted/stopped.
    pub async fn to_main(&mut self, _out: &Out) -> Result<Value, (i32, String)> {
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if session.running.load(Ordering::SeqCst) {
            return Err((-32000, "Target is running; pause before Main.".into()));
        }
        session.skip_queries.store(true, Ordering::SeqCst);
        let commands = debug_backend(&session.backend)
            .map_err(|(code, message)| (code, message))?
            .reset_halt_commands();
        for command in commands {
            write_mi(&session.gdb_in, &command).await;
        }
        session.running.store(true, Ordering::SeqCst);
        write_mi(&session.gdb_in, &format!("{TOKEN_TBREAK}-break-insert -t main")).await;
        write_mi(&session.gdb_in, "-exec-continue").await;
        Ok(json!({ "requested": true, "action": "reset-to-main" }))
    }

    /// Interrupts a running target. MI's `-exec-interrupt` is the primary path;
    /// if no stop arrives, fall back to Ctrl-C on GDB stdin (the classic GDB
    /// interrupt) and, for J-Link, a final `monitor halt`. The reader task owns
    /// the true state: this never pretends the target is halted.
    pub async fn halt(&mut self, out: &Out) -> Result<Value, (i32, String)> {
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if !session.running.load(Ordering::SeqCst) {
            return Ok(json!({ "sent": false, "already_stopped": true }));
        }
        session.running.store(true, Ordering::SeqCst);
        write_mi(&session.gdb_in, "-exec-interrupt").await;
        let gdb_in = session.gdb_in.clone();
        let running = session.running.clone();
        let halt_fallback = debug_backend(&session.backend)
            .ok()
            .and_then(|backend| backend.halt_fallback_command());
        let out = out.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(350)).await;
            if !running.load(Ordering::SeqCst) {
                return;
            }
            out.send_low(notify_line(
                "debug.console",
                json!({ "text": "halt: no stop from -exec-interrupt; sending Ctrl-C (0x03)\n" }),
            ));
            {
                let mut stdin = gdb_in.lock().await;
                let _ = stdin.write_all(&[0x03]).await;
                let _ = stdin.flush().await;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            if !running.load(Ordering::SeqCst) {
                return;
            }
            if let Some(command) = halt_fallback {
                out.send_low(notify_line(
                    "debug.console",
                    json!({ "text": "halt: still running; sending J-Link monitor halt\n" }),
                ));
                write_mi(&gdb_in, command).await;
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            if running.load(Ordering::SeqCst) {
                let _ = out.send(notify_line(
                    "debug.error",
                    json!({ "msg": "Halt timed out: the target did not report a stop. Check the debug console and GDB/MI log." }),
                ));
            }
        });
        Ok(json!({ "sent": true, "interrupt": "async" }))
    }

    pub async fn queries(&mut self, out: &Out) -> Result<Value, (i32, String)> {
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if session.running.load(Ordering::SeqCst) {
            return Err((-32000, "Target is running; pause before refreshing.".into()));
        }
        if let Some(session) = self.session.as_ref() {
            for line in query_lines() {
                write_mi(&session.gdb_in, &line).await;
            }
        }
        let _ = out;
        Ok(json!({ "requested": true }))
    }

    pub async fn reset(&mut self, out: &Out) -> Result<Value, (i32, String)> {
        if self.session.is_none() {
            return Err((-32001, "No debug session is running".into()));
        }
        if let Some(session) = self.session.as_ref() {
            if session.running.load(Ordering::SeqCst) {
                return Err((-32000, "Target is running; pause before Reset.".into()));
            }
            let commands = debug_backend(&session.backend)
                .map_err(|(code, message)| (code, message))?
                .reset_halt_commands();
            for command in commands {
                write_mi(&session.gdb_in, &command).await;
            }
            for line in query_lines() {
                write_mi(&session.gdb_in, &line).await;
            }
            let _ = out;
            // Do not emit a synthetic halted state: the reader task reports the
            // real *stopped record (or the reset failure).
        }
        Ok(json!({ "reset": true }))
    }

    pub async fn insert_breakpoint(&mut self, params: &Value, out: &Out) -> Result<Value, (i32, String)> {
        let location = param_str(params, "location");
        if location.is_empty() {
            return Err((-32602, "debug.break_insert needs 'location' (file:line or function)".into()));
        }
        let spec = BreakpointSpec {
            location,
            condition: param_str(params, "condition"),
            log_message: params
                .get("log_message")
                .or_else(|| params.get("logMessage"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            enabled: params.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        };
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if session.running.load(Ordering::SeqCst) {
            session
                .pending_bp_ops
                .lock()
                .map_err(|_| (-32000, "breakpoint queue is poisoned".to_string()))?
                .inserts
                .push(spec);
            if let Ok(mut ops) = session.pending_bp_ops.lock() {
                ops.resume_after = true;
            }
            // GDB refuses break-insert while the target runs; interrupt, then
            // the reader flushes queued breakpoints and resumes the target.
            write_mi(&session.gdb_in, "-exec-interrupt").await;
            return Ok(json!({ "requested": true, "queued": true }));
        }
        let command = breakpoint_insert_command(&spec, false, &session.log_bps, &session.next_bp_token);
        write_mi(&session.gdb_in, &command).await;
        write_mi(&session.gdb_in, &format!("{TOKEN_BREAKPOINTS}-break-list")).await;
        let _ = out;
        Ok(json!({ "requested": true }))
    }

    pub async fn delete_breakpoint(&mut self, params: &Value, out: &Out) -> Result<Value, (i32, String)> {
        let number = params.get("number").and_then(Value::as_u64).ok_or((-32602, "debug.break_delete needs 'number'".into()))?;
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        if session.running.load(Ordering::SeqCst) {
            session
                .pending_bp_ops
                .lock()
                .map_err(|_| (-32000, "breakpoint queue is poisoned".to_string()))?
                .deletes
                .push(number);
            if let Ok(mut ops) = session.pending_bp_ops.lock() {
                ops.resume_after = true;
            }
            write_mi(&session.gdb_in, "-exec-interrupt").await;
            return Ok(json!({ "requested": true, "queued": true }));
        }
        write_mi(&session.gdb_in, &format!("-break-delete {number}")).await;
        write_mi(&session.gdb_in, &format!("{TOKEN_BREAKPOINTS}-break-list")).await;
        let _ = out;
        Ok(json!({ "requested": true }))
    }

    /// Replace all GDB breakpoints with the plugin's saved list. Used after
    /// every add/remove so the Debug list, editor marker and GDB stay identical.
    pub async fn sync_breakpoints(&mut self, params: &Value, _out: &Out) -> Result<Value, (i32, String)> {
        let specs = parse_breakpoints(params);
        let Some(session) = self.session.as_ref() else {
            return Err((-32001, "No debug session is running".into()));
        };
        diag::log(format!("break_sync count={} running={}", specs.len(), session.running.load(Ordering::SeqCst)));
        if session.running.load(Ordering::SeqCst) {
            session
                .pending_bp_ops
                .lock()
                .map_err(|_| (-32000, "breakpoint queue is poisoned".to_string()))?
                .sync = Some(specs);
            if let Ok(mut ops) = session.pending_bp_ops.lock() {
                ops.resume_after = true;
            }
            write_mi(&session.gdb_in, "-exec-interrupt").await;
            return Ok(json!({ "requested": true, "queued": true }));
        }
        apply_breakpoint_sync(&session.gdb_in, &specs, &session.log_bps, &session.next_bp_token).await;
        for query in query_lines() {
            write_mi(&session.gdb_in, &query).await;
        }
        Ok(json!({ "requested": true, "synced": specs.len() }))
    }

    pub async fn stop(&mut self, out: &Out) -> Result<Value, (i32, String)> {
        self.stop_internal(out, true).await;
        Ok(json!({ "stopped": true }))
    }

    async fn stop_internal(&mut self, out: &Out, notify: bool) {
        if let Some(mut session) = self.session.take() {
            session.reader.abort();
            if let Some(pid) = session.gdb.id() {
                crate::jobs::kill_process_tree(pid);
            }
            let _ = session.gdb.kill().await;
            let _ = session.gdb.wait().await;
            if let Some(server) = session.server.take() {
                let mut guard = server.lock().await;
                if let Some(mut server) = guard.take() {
                    if let Some(pid) = server.id() {
                        crate::jobs::kill_process_tree(pid);
                    }
                    let _ = server.kill().await;
                    let _ = server.wait().await;
                }
            }
            if notify {
                let _ = out.send(notify_line("debug.state", json!({ "state": "exited" })));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_external_elf_before_starting_server() {
        let base = std::env::temp_dir().join(format!(
            "openidea-debug-escape-test-{}",
            std::process::id()
        ));
        let project = base.join("project");
        let other = base.join("other");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("fixture.elf"), b"ELF").unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let out = Out::for_tests(tx);
        let mut manager = DebugManager::new();
        let error = manager
            .start_in(
                &project,
                &json!({
                    "backend": "jlink",
                    "elf": "../other/fixture.elf",
                    "device": "X"
                }),
                &out,
            )
            .await
            .unwrap_err();
        assert!(
            error.1.contains("outside the project root"),
            "external ELF must fail closed: {error:?}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn intermediate_startup_stops_are_not_queried() {
        assert!(should_skip_intermediate_stop(true, "stopped"));
        assert!(should_skip_intermediate_stop(true, "signal-received"));
        assert!(!should_skip_intermediate_stop(true, "breakpoint-hit"));
        assert!(!should_skip_intermediate_stop(true, "exited"));
        assert!(!should_skip_intermediate_stop(false, "stopped"));
    }

    #[test]
    fn debug_backend_trait_encapsulates_backend_behaviour() {
        let jlink = debug_backend("jlink").unwrap();
        assert_eq!(jlink.key(), "jlink");
        assert_eq!(jlink.default_port(), 2331);
        assert_eq!(jlink.readiness(), ServerReadiness::TcpProbe);
        assert!(!jlink.uses_native_preflash(true, true));
        assert!(jlink.uses_gdb_load(true, true));
        assert!(jlink.sends_startup_reset());
        assert!(jlink.resets_after_gdb_load());
        assert_eq!(
            jlink.reset_halt_commands(),
            vec![
                "-interpreter-exec console \"monitor reset\"".to_string(),
                "-interpreter-exec console \"monitor halt\"".to_string(),
            ]
        );
        assert_eq!(
            jlink.halt_fallback_command(),
            Some("-interpreter-exec console \"monitor halt\"")
        );

        let probe = debug_backend("probe-rs").unwrap();
        assert_eq!(probe.key(), "probe-rs");
        assert_eq!(probe.default_port(), 1337);
        assert_eq!(probe.readiness(), ServerReadiness::LogLine);
        assert!(probe.uses_native_preflash(true, true));
        assert!(!probe.uses_gdb_load(true, true));
        assert!(!probe.uses_native_preflash(false, true));
        assert!(!probe.uses_native_preflash(true, false));
        assert!(probe.uses_gdb_load(true, false));
        assert!(!probe.sends_startup_reset());
        assert!(!probe.resets_after_gdb_load());
        assert_eq!(
            probe.reset_halt_commands(),
            vec!["-interpreter-exec console \"monitor reset halt\"".to_string()]
        );
        assert_eq!(probe.halt_fallback_command(), None);

        assert_eq!(debug_backend("probers").unwrap().key(), "probe-rs");
        assert_eq!(debug_backend("").unwrap().key(), "jlink");
        let unknown = debug_backend("openocd").err().unwrap();
        assert_eq!(unknown.0, -32602);
        assert!(unknown.1.contains("unsupported backend"), "{}", unknown.1);
    }

    #[test]
    fn debug_backend_server_specs_apply_loopback_and_chip_resolution() {
        let specs = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("targets");
        let params = json!({
            "device": "HC32F460xE",
            "jlink_gdbserver": "JLinkGDBServerCL",
            "chip": "HC32F460xE",
            "pack_dirs": [specs.to_string_lossy()],
        });
        let jlink = debug_backend("jlink")
            .unwrap()
            .server_spec(&params, "SWD", 4000, 2331, true)
            .unwrap();
        assert_eq!(jlink.program, "JLinkGDBServerCL");
        assert!(jlink.args.windows(2).any(|pair| pair[0] == "-LocalhostOnly" && pair[1] == "1"));
        assert!(jlink.args.windows(2).any(|pair| pair[0] == "-device" && pair[1] == "HC32F460xE"));

        let missing_device = json!({});
        let error = debug_backend("jlink")
            .unwrap()
            .server_spec(&missing_device, "SWD", 4000, 2331, true)
            .err()
            .unwrap();
        assert_eq!(error.0, -32602);

        let probe = debug_backend("probe-rs")
            .unwrap()
            .server_spec(&params, "SWD", 4000, 1337, true)
            .unwrap();
        assert!(probe.args.contains(&"gdb".to_string()));
        assert!(probe.args.contains(&"HC32F460KETA".to_string()), "{:?}", probe.args);
        assert!(probe.chip_yaml.as_deref().unwrap_or("").ends_with("HC32F460-Series.yaml"));
        assert!(probe.args.contains(&"--reset-halt".to_string()));
        assert_eq!(probe.probe_rs_program.as_deref(), Some("probe-rs"));
    }

    #[test]
    fn suppresses_host_encoding_console_warning() {
        assert!(is_encoding_warning(
            "warning: could not convert 'applications/system/main.c' from host encoding (CP1252)\n"
        ));
        assert!(!is_encoding_warning("Breakpoint 1 at 0x08000100: file src/main.c, line 42.\n"));
    }

    #[test]
    fn probe_rs_readiness_uses_server_log_without_tcp_probe() {
        assert!(probe_rs_server_ready(
            "Firing up GDB stub for Armv7em cores at [127.0.0.1:2331]",
            2331
        ));
        assert!(!probe_rs_server_ready("waiting for probe", 2331));
    }

    #[test]
    fn jlink_gdbserver_binds_to_loopback_only() {
        let args = jlink_gdbserver_args("HC32F460xE", "SWD", 4000, 2331);
        assert!(args.windows(2).any(|pair| pair[0] == "-LocalhostOnly" && pair[1] == "1"));
        assert!(args.windows(2).any(|pair| pair[0] == "-device" && pair[1] == "HC32F460xE"));
        assert!(args.windows(2).any(|pair| pair[0] == "-port" && pair[1] == "2331"));
        assert!(args.iter().any(|arg| arg == "-nogui"));
        assert!(!args.iter().any(|arg| arg == "-JTAGConf"), "SWD should not add JTAGConf");
    }

    #[test]
    fn jlink_gdbserver_cjtag_uses_jtagconf_and_probe_rs_rejects_cjtag() {
        let args = jlink_gdbserver_args("GD32VW553HMQ6", "cjtag", 8000, 2331);
        let if_pos = args.iter().position(|arg| arg == "-if").unwrap();
        assert_eq!(args[if_pos + 1], "cJTAG");
        assert!(args.windows(2).any(|pair| pair[0] == "-JTAGConf" && pair[1] == "-1,-1"), "{args:?}");
        assert!(args.windows(2).any(|pair| pair[0] == "-device" && pair[1] == "GD32VW553HMQ6"));

        let params = json!({"chip": "X"});
        let error = debug_backend("probe-rs")
            .unwrap()
            .server_spec(&params, "cjtag", 4000, 1337, true)
            .unwrap_err();
        assert_eq!(error.0, -32602);
        assert!(error.1.contains("cJTAG") && error.1.contains("J-Link"), "{}", error.1);
    }

    #[test]
    fn parses_a_stopped_record_with_frame() {
        let line = r#"*stopped,reason="breakpoint-hit",disp="keep",bkptno="1",frame={addr="0x08000100",func="main",args=[],file="src/main.c",fullname="C:/p/src/main.c",line="42"},thread-id="1",stopped-threads="all""#;
        let record = parse_mi_line(line).unwrap();
        assert_eq!(record.kind, '*');
        assert_eq!(record.class, "stopped");
        assert_eq!(record.fields["reason"], "breakpoint-hit");
        assert_eq!(record.fields["frame"]["func"], "main");
        assert_eq!(record.fields["frame"]["file"], "src/main.c");
        assert_eq!(record.fields["frame"]["line"], "42");
        assert_eq!(record.fields["thread-id"], "1");
    }

    #[test]
    fn parses_tokenised_stack_and_variables() {
        let line = r#"12^done,stack=[frame={level="0",addr="0x08000100",func="main",file="main.c",line="42"},frame={level="1",addr="0x08000200",func="Reset_Handler",file="startup.c",line="10"}]"#;
        let record = parse_mi_line(line).unwrap();
        assert_eq!(record.token, Some(12));
        assert_eq!(record.class, "done");
        let frames = map_stack(&record.fields);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0]["func"], "main");
        assert_eq!(frames[0]["line"], 42);
        assert_eq!(frames[1]["func"], "Reset_Handler");

        let vars = parse_mi_line(r#"2^done,variables=[{name="count",value="3"},{name="name",value="\"abc\""}]"#).unwrap();
        let vars = map_variables(&vars.fields);
        assert_eq!(vars[0]["name"], "count");
        assert_eq!(vars[0]["value"], "3");
        assert_eq!(vars[1]["value"], "\"abc\"");
    }

    #[test]
    fn parses_register_values_and_breakpoints() {
        let regs = parse_mi_line(r#"3^done,register-values=[{number="0",value="0x0"},{number="15",value="0x20001000"}]"#).unwrap();
        let regs = map_registers(&regs.fields);
        assert_eq!(regs[1]["value"], "0x20001000");

        let names = vec![
            "zero".to_string(), "ra".to_string(), "sp".to_string(),
        ];
        let named = parse_mi_line(r#"3^done,register-values=[{number="0",value="0x0"},{number="1",value="0x1"},{number="2",value="0x20001000"},{number="9",value="0x9"}]"#).unwrap();
        let named = map_registers_with_names(&named.fields, &names);
        assert_eq!(named[0]["name"], "zero");
        assert_eq!(named[1]["name"], "ra");
        assert_eq!(named[2]["name"], "sp");
        assert!(named[3].get("name").is_none());

        let table = r#"4^done,BreakpointTable={nr_rows="1",nr_cols="6",hdr=[],body=[bkpt={number="1",type="breakpoint",disp="keep",enabled="y",addr="0x08000100",func="main",file="main.c",line="42",thread-groups=["i1"],times="0"}]}"#;
        let bp = parse_mi_line(table).unwrap();
        let bps = map_breakpoints(&bp.fields);
        assert_eq!(bps.len(), 1);
        assert_eq!(bps[0]["number"], "1");
        assert_eq!(bps[0]["func"], "main");
        assert_eq!(bps[0]["line"], 42);
        assert_eq!(bps[0]["enabled"], true);
    }

    #[test]
    fn parses_memory_and_disassembly_results() {
        let memory = parse_mi_line(
            r#"6^done,memory=[{begin="0x20000000",offset="0x00000000",end="0x20000004",contents="010203ff"}]"#,
        )
        .unwrap();
        let memory = map_memory(&memory.fields);
        assert_eq!(memory["begin"], "0x20000000");
        assert_eq!(memory["contents"], "010203ff");
        assert_eq!(memory["length"], 4);

        let disassembly = parse_mi_line(
            r#"7^done,asm_insns=[{address="0x08000000",func-name="Reset_Handler",offset="0x0",instruction="ldr r0, [pc, #8]"},{address="0x08000002",func-name="Reset_Handler",offset="0x2",instruction="bx lr"}]"#,
        )
        .unwrap();
        let instructions = map_disassembly(&disassembly.fields);
        assert_eq!(instructions.len(), 2);
        assert_eq!(instructions[0]["func"], "Reset_Handler");
        assert_eq!(instructions[0]["instruction"], "ldr r0, [pc, #8]");
        assert_eq!(instructions[1]["address"], "0x08000002");
        assert_eq!(instructions[1]["offset"], "0x2");
        assert_eq!(
            disassemble_command(TOKEN_DISASM, 0x0800_0000, 0x0800_0080),
            "7-data-disassemble -s 0x8000000 -e 0x8000080 -- 1"
        );
    }

    #[test]
    fn breakpoint_specs_build_condition_disabled_and_log_commands() {
        let specs = parse_breakpoints(&json!({
            "breakpoints": [
                {"location": "main", "condition": " count > 3 ", "log_message": "hit %d", "enabled": false},
                "src/a.c:12"
            ]
        }));
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].condition, "count > 3");
        assert_eq!(specs[0].log_message, "hit %d");
        assert!(!specs[0].enabled);
        assert!(specs[1].enabled);

        let log_bps = Arc::new(std::sync::Mutex::new(HashMap::new()));
        let counter = Arc::new(AtomicU32::new(LOG_BP_TOKEN_START));
        let command = breakpoint_insert_command(&specs[0], false, &log_bps, &counter);
        assert_eq!(command, "1000-break-insert -d -c \"count > 3\" \"main\"");
        assert_eq!(log_bps.lock().unwrap().get(&1000).map(String::as_str), Some("hit %d"));
        let normal = breakpoint_insert_command(&specs[1], false, &log_bps, &counter);
        assert_eq!(normal, "-break-insert \"src/a.c:12\"");

        let commands = breakpoint_commands("7", "hit %d");
        assert!(commands.starts_with("-break-commands 7 \"silent\" "));
        assert!(commands.contains("printf \\\"hit %%d\\\\n\\\""));
        assert!(commands.ends_with(" \"continue\""));
    }

    #[test]
    fn watch_lists_are_trimmed_deduplicated_and_bounded() {
        let mut items: Vec<Value> = vec![json!(" count "), json!("count"), json!("")];
        for index in 0..40 {
            items.push(json!(format!("x{index}")));
        }
        let expressions = parse_watch_exprs(&json!({"expressions": items}), "expressions");
        assert_eq!(expressions.len(), MAX_WATCH_EXPRS);
        assert_eq!(expressions[0], "count");
        assert_eq!(expressions[1], "x0");
    }

    #[test]
    fn parses_console_and_errors_and_escapes() {
        let console = parse_mi_line(r#"~"Loading section .text, size 0x400 lma 0x8000000\n""#).unwrap();
        assert_eq!(console.kind, '~');
        assert_eq!(console.text, "Loading section .text, size 0x400 lma 0x8000000\n");
        let error = parse_mi_line(r#"^error,msg="No symbol table is loaded.  Use the \"file\" command.""#).unwrap();
        assert_eq!(error.class, "error");
        assert_eq!(error.fields["msg"], "No symbol table is loaded.  Use the \"file\" command.");
        assert!(parse_mi_line("(gdb)").is_none());
        assert!(parse_mi_line("=thread-selected,id=\"1\"").is_some());
    }
}
