mod debug;
mod device;
mod diag;
mod flash;
mod inspect;
mod jobs;
mod probe;
mod serial;
mod toolpath;

use embedded_protocol::{MAX_LINE_BYTES, PROTOCOL_VERSION, RpcRequest, RpcResponse};
use jobs::{JobManager, Out};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{mpsc, oneshot},
    time::timeout,
};

#[tokio::main]
async fn main() {
    // stdout is the machine protocol channel. Never print diagnostics there.
    if let Err(error) = serve().await {
        eprintln!("openidea-embedded-agent: {error}");
        std::process::exit(1);
    }
}

struct ActorRequest {
    id: Value,
    method: String,
    params: Value,
}

enum DebugCommand {
    Request(ActorRequest),
    Shutdown(oneshot::Sender<()>),
}

enum SerialCommand {
    Request(ActorRequest),
    Shutdown(std_mpsc::Sender<()>),
}

struct App {
    jobs: JobManager,
    debug_tx: mpsc::UnboundedSender<DebugCommand>,
    serial_tx: std_mpsc::Sender<SerialCommand>,
}

fn send_result(out: &Out, id: Value, result: Result<Value, (i32, String)>) {
    let response = match result {
        Ok(value) => RpcResponse::success(id, value),
        Err((code, message)) => RpcResponse::failure(id, code, message),
    };
    if let Ok(line) = serde_json::to_string(&response) {
        let _ = out.send(line);
    }
}

async fn serve() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    diag::log(format!(
        "agent start version={} platform={} arch={}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();

    // Control responses and state events use the high-priority lane. High-volume
    // job/debug console output uses a bounded low-priority lane, so a busy build
    // or console cannot bury a Halt/serial response or grow memory without bound.
    // Serial RX never uses either lane: the plugin pulls it from the ring buffer.
    let (high_tx, mut high_rx) = mpsc::unbounded_channel::<String>();
    let (low_tx, mut low_rx) = mpsc::channel::<String>(4096);
    let out = Out::new(high_tx, low_tx);
    let writer = tokio::spawn(async move {
        let mut writer = tokio::io::BufWriter::new(stdout);
        let mut high_open = true;
        let mut low_open = true;
        while high_open || low_open {
            let line = tokio::select! {
                biased;
                line = high_rx.recv(), if high_open => match line {
                    Some(line) => line,
                    None => { high_open = false; continue; }
                },
                line = low_rx.recv(), if low_open => match line {
                    Some(line) => line,
                    None => { low_open = false; continue; }
                },
            };
            if writer.write_all(line.as_bytes()).await.is_err() {
                break;
            }
            if writer.write_all(b"\n").await.is_err() {
                break;
            }
            if writer.flush().await.is_err() {
                break;
            }
        }
    });

    // Debug and serial each run in their own actor. Long debug starts/stops or
    // blocking COM-port operations never hold up the stdin reader or each other.
    let debug_out = out.clone();
    let (debug_tx, mut debug_rx) = mpsc::unbounded_channel::<DebugCommand>();
    let debug_task = tokio::spawn(async move {
        let mut debug = debug::DebugManager::new();
        while let Some(command) = debug_rx.recv().await {
            match command {
                DebugCommand::Request(request) => {
                    let result = handle_debug(&mut debug, &request, &debug_out).await;
                    send_result(&debug_out, request.id, result);
                }
                DebugCommand::Shutdown(ack) => {
                    let _ = debug.stop(&debug_out).await;
                    let _ = ack.send(());
                    break;
                }
            }
        }
    });

    let serial_out = out.clone();
    let (serial_tx, serial_rx) = std_mpsc::channel::<SerialCommand>();
    let serial_task = std::thread::Builder::new()
        .name("serial-actor".into())
        .spawn(move || {
            let mut serial = serial::SerialManager::new();
            while let Ok(command) = serial_rx.recv() {
                match command {
                    SerialCommand::Request(request) => {
                        let result = handle_serial(&mut serial, &request, &serial_out);
                        send_result(&serial_out, request.id, result);
                    }
                    SerialCommand::Shutdown(ack) => {
                        serial.close_all();
                        let _ = ack.send(());
                        break;
                    }
                }
            }
        })?;

    let mut reader = BufReader::new(stdin);
    let mut app = App { jobs: JobManager::new(), debug_tx, serial_tx };
    let mut line = Vec::with_capacity(4096);

    loop {
        line.clear();
        let bytes = reader.read_until(b'\n', &mut line).await?;
        if bytes == 0 {
            break;
        }
        if line.len() > MAX_LINE_BYTES {
            eprintln!("request exceeded {} bytes; discarded", MAX_LINE_BYTES);
            continue;
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        if line.is_empty() {
            continue;
        }

        let response = match serde_json::from_slice::<RpcRequest>(&line) {
            Ok(request) => dispatch(request, &mut app, &out).await,
            Err(error) => {
                eprintln!("invalid JSON-RPC request: {error}");
                continue;
            }
        };

        if let Some(response) = response
            && let Ok(encoded) = serde_json::to_string(&response)
        {
            let _ = out.send(encoded);
        }
    }

    // stdin closed: stop jobs, debug sessions and serial ports, then let the
    // writer drain. Each subsystem cleans only its own process tree/handles.
    diag::log("agent stdin closed; cleaning up");
    app.jobs.cancel_all();
    let (debug_ack_tx, debug_ack_rx) = oneshot::channel();
    if app.debug_tx.send(DebugCommand::Shutdown(debug_ack_tx)).is_ok() {
        let _ = tokio::time::timeout(Duration::from_secs(3), debug_ack_rx).await;
    }
    let (serial_ack_tx, serial_ack_rx) = std_mpsc::channel();
    if app.serial_tx.send(SerialCommand::Shutdown(serial_ack_tx)).is_ok() {
        let _ = serial_ack_rx.recv_timeout(Duration::from_secs(3));
    }
    let _ = debug_task.await;
    let _ = serial_task.join();
    drop(app);
    drop(out);
    let _ = writer.await;
    Ok(())
}

async fn dispatch(request: RpcRequest, app: &mut App, out: &Out) -> Option<RpcResponse> {
    let id = request.id?;
    if request.jsonrpc != "2.0" {
        return Some(RpcResponse::failure(id, -32600, "Invalid JSON-RPC version"));
    }
    let params = if request.params.is_null() { json!({}) } else { request.params.clone() };

    // Route the two stateful, potentially blocking subsystems to their actors.
    if request.method.starts_with("debug.") {
        let actor = ActorRequest { id: id.clone(), method: request.method, params };
        return match app.debug_tx.send(DebugCommand::Request(actor)) {
            Ok(()) => None,
            Err(_) => Some(RpcResponse::failure(id, -32000, "Debug actor is not running")),
        };
    }
    if request.method.starts_with("serial.") {
        let actor = ActorRequest { id: id.clone(), method: request.method, params };
        return match app.serial_tx.send(SerialCommand::Request(actor)) {
            Ok(()) => None,
            Err(_) => Some(RpcResponse::failure(id, -32000, "Serial actor is not running")),
        };
    }

    // Detection commands can take seconds (toolchain --version, probe scan);
    // run them in background tasks so ping/serial/debug remain responsive.
    match request.method.as_str() {
        "toolchain.detect" => {
            let out = out.clone();
            let task_id = id.clone();
            tokio::spawn(async move {
                let result = detect_toolchain().await;
                send_result(&out, task_id, result);
            });
            return None;
        }
        "probe.list" => {
            let out = out.clone();
            let task_id = id.clone();
            tokio::spawn(async move {
                let result = probe::probe_list(&params).await;
                send_result(&out, task_id, result);
            });
            return None;
        }
        "device.list" => {
            let out = out.clone();
            let task_id = id.clone();
            tokio::spawn(async move {
                let result = device::list(&params).await;
                send_result(&out, task_id, result);
            });
            return None;
        }
        "job.start" => {
            return match app.jobs.start(&params, out, &id) {
                // The job manager already wrote the success response (it must come
                // before any notification from the job).
                Ok(()) => None,
                Err(error) => Some(RpcResponse::failure(id, error.0, error.1)),
            };
        }
        "flash.start" => {
            return match flash::build_command(&params) {
                Ok(built) => match app.jobs.start(&built, out, &id) {
                    Ok(()) => None,
                    Err(error) => {
                        flash::cleanup_files(&built);
                        Some(RpcResponse::failure(id, error.0, error.1))
                    }
                },
                Err(error) => Some(RpcResponse::failure(id, error.0, error.1)),
            };
        }
        _ => {}
    }

    let result = match request.method.as_str() {
        "system.ping" => Ok(json!({
            "ok": true,
            "protocolVersion": PROTOCOL_VERSION,
            "agent": "openidea-embedded-agent"
        })),
        "system.info" => Ok(json!({
            "name": "OpenIDEA Embedded Agent",
            "version": env!("CARGO_PKG_VERSION"),
            "protocolVersion": PROTOCOL_VERSION,
            "platform": std::env::consts::OS,
            "architecture": std::env::consts::ARCH
        })),
        "diagnostics.snapshot" => Ok(json!({
            "agentVersion": env!("CARGO_PKG_VERSION"),
            "protocolVersion": PROTOCOL_VERSION,
            "lines": diag::snapshot(),
        })),
        "project.inspect" => {
            let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            Ok(inspect::project_inspect(&root))
        }
        "file.stat" => {
            let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            inspect::file_stat(&root, &params)
        }
        "file.glob" => {
            let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            inspect::file_glob(&root, &params)
        }
        "job.cancel" => app.jobs.cancel(&params, out),
        _ => Err((-32601, format!("Method not found: {}", request.method))),
    };

    Some(match result {
        Ok(value) => RpcResponse::success(id, value),
        Err((code, message)) => RpcResponse::failure(id, code, message),
    })
}

async fn handle_debug(
    debug: &mut debug::DebugManager,
    request: &ActorRequest,
    out: &Out,
) -> Result<Value, (i32, String)> {
    match request.method.as_str() {
        "debug.start" => debug.start(&request.params, out).await,
        "debug.stop" => debug.stop(out).await,
        "debug.halt" => debug.halt(out).await,
        "debug.continue" => debug.simple("-exec-continue", out).await,
        "debug.step_over" => debug.simple("-exec-next", out).await,
        "debug.step_into" => debug.simple("-exec-step", out).await,
        "debug.step_out" => debug.simple("-exec-finish", out).await,
        "debug.reset" => debug.reset(out).await,
        "debug.to_main" => debug.to_main(out).await,
        "debug.refresh" | "debug.break_list" => debug.queries(out).await,
        "debug.break_insert" => debug.insert_breakpoint(&request.params, out).await,
        "debug.break_delete" => debug.delete_breakpoint(&request.params, out).await,
        "debug.break_sync" => debug.sync_breakpoints(&request.params, out).await,
        "debug.watch" => debug.watch(&request.params, out).await,
        "debug.read_memory" => debug.read_memory(&request.params, out).await,
        "debug.disassemble" => debug.disassemble(&request.params, out).await,
        "debug.run_to" => debug.run_to(&request.params, out).await,
        "debug.select_frame" => debug.select_frame(&request.params, out).await,
        _ => Err((-32601, format!("Method not found: {}", request.method))),
    }
}

fn handle_serial(
    serial: &mut serial::SerialManager,
    request: &ActorRequest,
    out: &Out,
) -> Result<Value, (i32, String)> {
    match request.method.as_str() {
        "serial.list" => serial.list(),
        "serial.open" => serial.open(&request.params, out),
        "serial.write" => serial.write(&request.params),
        "serial.read" => serial.read(&request.params),
        "serial.close" => serial.close(&request.params),
        _ => Err((-32601, format!("Method not found: {}", request.method))),
    }
}

/// Common GNU RISC-V toolchain prefixes, ordered from most to least common.
/// Detection only reports tools found on PATH; the user can still override the
/// GDB program (and build commands) manually in Config.
fn riscv_gcc_candidates() -> Vec<String> {
    [
        "riscv-none-elf-gcc",
        "riscv-none-embed-gcc",
        "riscv64-unknown-elf-gcc",
        "riscv32-unknown-elf-gcc",
        "riscv32-esp-elf-gcc",
        "riscv64-esp-elf-gcc",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

/// Prefer the GDB matching the discovered GCC prefix, then fall back to the
/// remaining common RISC-V prefixes.
fn riscv_gdb_candidates(found_gcc: Option<&str>) -> Vec<String> {
    let mut candidates = Vec::new();
    let mut push_candidate = |name: String| {
        if !name.is_empty() && !candidates.contains(&name) {
            candidates.push(name);
        }
    };
    if let Some(found) = found_gcc {
        let path = PathBuf::from(found);
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or(found);
        if let Some(prefix) = stem.strip_suffix("-gcc") {
            push_candidate(format!("{prefix}-gdb"));
        }
    }
    for gcc in riscv_gcc_candidates() {
        if let Some(prefix) = gcc.strip_suffix("-gcc") {
            push_candidate(format!("{prefix}-gdb"));
        }
    }
    candidates
}

/// Probes each candidate in order and returns the first available tool. When
/// none is available the error names every candidate tried.
async fn probe_first(programs: &[String]) -> Value {
    for program in programs {
        let result = probe(program, &["--version"]).await;
        if result["available"] == true {
            return result;
        }
    }
    json!({
        "available": false,
        "program": programs.first().cloned().unwrap_or_default(),
        "candidates": programs,
        "error": format!(
            "not found on PATH (tried: {})",
            if programs.is_empty() { "(none)".to_string() } else { programs.join(", ") }
        )
    })
}

async fn detect_toolchain() -> Result<Value, (i32, String)> {
    let gcc = probe("arm-none-eabi-gcc", &["--version"]).await;
    let cmake = probe(if cfg!(windows) { "cmake.exe" } else { "cmake" }, &["--version"]).await;
    let ninja = probe(if cfg!(windows) { "ninja.exe" } else { "ninja" }, &["--version"]).await;
    let gdb = probe("arm-none-eabi-gdb", &["--version"]).await;
    let riscv_gcc = probe_first(&riscv_gcc_candidates()).await;
    let riscv_gdb = probe_first(&riscv_gdb_candidates(
        riscv_gcc["available"]
            .as_bool()
            .unwrap_or(false)
            .then(|| riscv_gcc["program"].as_str().unwrap_or(""))
            .filter(|program| !program.is_empty()),
    ))
    .await;
    let probe_rs = probe("probe-rs", &["--version"]).await;
    let jlink = match debug::find_jlink_gdbserver() {
        Some(path) => json!({
            "available": true,
            "program": path,
            "version": "SEGGER J-Link GDB Server (path detected; not executed by Detect toolchain)"
        }),
        None => json!({
            "available": false,
            "program": if cfg!(windows) { "JLinkGDBServerCL.exe" } else { "JLinkGDBServerCL" },
            "error": "not found in standard install folders or JLINK_GDBSERVER; set the path in Config"
        }),
    };
    let cmake_ready = cmake["available"] == true;
    let ninja_ready = ninja["available"] == true;
    let arm_ready = gcc["available"] == true && cmake_ready && ninja_ready;
    let riscv_ready = riscv_gcc["available"] == true && cmake_ready && ninja_ready;

    Ok(json!({
        "armGcc": gcc,
        "riscvGcc": riscv_gcc,
        "cmake": cmake,
        "ninja": ninja,
        "gdb": gdb,
        "riscvGdb": riscv_gdb,
        "probeRs": probe_rs,
        "jlinkGdbserver": jlink,
        "armReady": arm_ready,
        "riscvReady": riscv_ready,
        "ready": arm_ready || riscv_ready
    }))
}

async fn probe(program: &str, args: &[&str]) -> Value {
    let (path_key, path_value) = toolpath::path_env();
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env(path_key, path_value)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = match timeout(Duration::from_secs(5), cmd.output()).await {
        Ok(output) => output,
        Err(_) => {
            return json!({
                "available": false,
                "program": program,
                "error": format!("`{program} {}` timed out after 5 s", args.join(" "))
            });
        }
    };

    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            let first_line = text.lines().next().unwrap_or("").trim();
            json!({
                "available": true,
                "program": program,
                "version": first_line
            })
        }
        Ok(out) => json!({
            "available": false,
            "program": program,
            "error": format!("exited with status {}", out.status)
        }),
        Err(error) => json!({
            "available": false,
            "program": program,
            "error": error.to_string()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::UnboundedReceiver;

    fn test_out() -> (Out, UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Out::for_tests(tx), rx)
    }

    fn test_app() -> App {
        let (debug_tx, _debug_rx) = mpsc::unbounded_channel();
        let (serial_tx, _serial_rx) = std_mpsc::channel();
        App { jobs: JobManager::new(), debug_tx, serial_tx }
    }

    #[tokio::test]
    async fn unknown_method_returns_method_not_found() {
        let request = RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(7)),
            method: "not.a.method".into(),
            params: Value::Null,
        };
        let mut app = test_app();
        let (out, _rx) = test_out();
        let response = dispatch(request, &mut app, &out).await.unwrap();
        assert_eq!(response.error.unwrap().code, -32601);
    }

    #[tokio::test]
    async fn ping_returns_protocol_version() {
        let request = RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(1)),
            method: "system.ping".into(),
            params: Value::Null,
        };
        let mut app = test_app();
        let (out, _rx) = test_out();
        let response = dispatch(request, &mut app, &out).await.unwrap();
        assert_eq!(response.result.unwrap()["protocolVersion"], PROTOCOL_VERSION);
    }

    #[test]
    fn cleanup_files_are_removed() {
        let dir = std::env::temp_dir().join(format!("openidea-job-cleanup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("script.jlink");
        std::fs::write(&file, b"exit").unwrap();
        jobs::remove_cleanup_files_for_test(&[file.to_string_lossy().into_owned()]);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn riscv_toolchain_candidates_match_found_gcc_prefix_and_cover_common_names() {
        let gcc = riscv_gcc_candidates();
        for expected in [
            "riscv-none-elf-gcc",
            "riscv-none-embed-gcc",
            "riscv64-unknown-elf-gcc",
            "riscv32-unknown-elf-gcc",
            "riscv32-esp-elf-gcc",
            "riscv64-esp-elf-gcc",
        ] {
            assert!(gcc.contains(&expected.to_string()), "missing {expected}");
        }
        let gdb = riscv_gdb_candidates(Some("C:/Tools/riscv-none-embed-gcc.exe"));
        assert_eq!(gdb[0], "riscv-none-embed-gdb");
        assert!(gdb.contains(&"riscv-none-elf-gdb".to_string()));
        assert_eq!(gdb.iter().filter(|name| *name == "riscv-none-embed-gdb").count(), 1);
        let fallback = riscv_gdb_candidates(None);
        assert_eq!(fallback[0], "riscv-none-elf-gdb");
        assert_eq!(fallback.len(), gcc.len());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn job_cleanup_runs_after_completion() {
        let dir = std::env::temp_dir().join(format!("openidea-job-cleanup-job-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("script.jlink");
        std::fs::write(&file, b"exit").unwrap();
        let (out, mut rx) = test_out();
        let mut jobs = JobManager::new();
        jobs.start(
            &json!({
                "kind": "custom",
                "program": "cmd",
                "args": ["/C", "echo", "cleanup"],
                "cleanup": [file.to_string_lossy()]
            }),
            &out,
            &json!(3),
        )
        .unwrap();
        while let Some(line) = rx.recv().await {
            let value: Value = serde_json::from_str(&line).unwrap();
            if value["method"] == "job.exit" {
                break;
            }
        }
        assert!(!file.exists(), "temporary script should be removed after the job exits");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn job_runs_to_completion_and_streams_its_output() {
        let (out, mut rx) = test_out();
        let mut jobs = JobManager::new();
        jobs.start(&json!({"kind": "custom", "program": "cmd", "args": ["/C", "echo", "hello-job"]}), &out, &json!(1))
            .unwrap();
        let response: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(response["id"], 1);
        let job_id = response["result"]["jobId"].as_u64().unwrap();
        let mut output = String::new();
        let mut exit = None;
        while let Some(line) = rx.recv().await {
            let value: Value = serde_json::from_str(&line).unwrap();
            match value["method"].as_str() {
                Some("job.output") => output.push_str(value["params"]["text"].as_str().unwrap()),
                Some("job.exit") => {
                    exit = Some(value["params"].clone());
                    break;
                }
                other => panic!("unexpected notification {other:?}"),
            }
        }
        assert!(output.contains("hello-job"), "{output}");
        let exit = exit.unwrap();
        assert_eq!(exit["jobId"], job_id);
        assert_eq!(exit["success"], true);
        assert_eq!(exit["code"], 0);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn job_cancel_stops_a_running_job() {
        let (out, mut rx) = test_out();
        let mut jobs = JobManager::new();
        jobs.start(
            &json!({"kind": "custom", "program": "cmd", "args": ["/C", "ping", "-n", "30", "127.0.0.1"]}),
            &out,
            &json!(2),
        )
        .unwrap();
        let response: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        let job_id = response["result"]["jobId"].as_u64().unwrap();
        let cancelled = jobs.cancel(&json!({"jobId": job_id}), &out).unwrap();
        assert_eq!(cancelled["cancelled"], true);
        let mut exit = None;
        while let Some(line) = rx.recv().await {
            let value: Value = serde_json::from_str(&line).unwrap();
            if value["method"] == "job.exit" {
                exit = Some(value["params"].clone());
                break;
            }
        }
        let exit = exit.unwrap();
        assert_eq!(exit["cancelled"], true);
        assert_eq!(exit["success"], false);
        assert_eq!(jobs.cancel(&json!({"jobId": job_id}), &out).unwrap()["cancelled"], false);
    }

    #[tokio::test]
    async fn job_response_always_precedes_notifications_even_when_start_fails() {
        let (out, mut rx) = test_out();
        let mut jobs = JobManager::new();
        jobs.start(
            &json!({"kind": "custom", "program": "openidea-definitely-missing-program-xyz", "args": []}),
            &out,
            &json!(9),
        )
        .unwrap();
        let first: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(first["id"], 9, "response first: {first}");
        assert!(first["result"]["jobId"].as_u64().is_some());
        let second: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(second["method"], "job.output");
        let third: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(third["method"], "job.exit");
        assert_eq!(third["params"]["success"], false);
    }
}
