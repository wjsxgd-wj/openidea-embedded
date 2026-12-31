mod artifact;
mod debug;
mod device;
mod diag;
mod flash;
mod inspect;
mod jobs;
mod memory;
mod probe;
mod serial;
mod template;
mod toolpath;

use embedded_protocol::{MAX_LINE_BYTES, PROTOCOL_VERSION, RpcRequest, RpcResponse};
use jobs::{JobManager, Out};
use serde_json::{json, Value};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{mpsc, oneshot},
    time::timeout,
};

/// Semver from Cargo plus the 3-digit build segment bumped by `scripts/release.ps1`.
pub fn agent_version() -> String {
    format!("{}.{}", env!("CARGO_PKG_VERSION"), include_str!("../../BUILD_NUMBER").trim())
}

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
        agent_version(),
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
            let detect_params = params.clone();
            tokio::spawn(async move {
                let result = detect_toolchain(&detect_params).await;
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
            "agent": "openidea-embedded-agent",
            "agentVersion": agent_version()
        })),
        "system.info" => Ok(json!({
            "name": "OpenIDEA Embedded Agent",
            "version": env!("CARGO_PKG_VERSION"),
            "build": include_str!("../../BUILD_NUMBER").trim(),
            "fullVersion": agent_version(),
            "protocolVersion": PROTOCOL_VERSION,
            "platform": std::env::consts::OS,
            "architecture": std::env::consts::ARCH
        })),
        "diagnostics.snapshot" => Ok(json!({
            "agentVersion": agent_version(),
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
        "file.read" => {
            let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            inspect::file_read(&root, &params)
        }
        "memory.analyze" => {
            let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            memory::analyze(&root, &params)
        }
        "template.list" => template::list(&params),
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
fn riscv_toolchain_prefixes() -> Vec<&'static str> {
    vec![
        "riscv-none-elf",
        "riscv-none-embed",
        "riscv64-unknown-elf",
        "riscv32-unknown-elf",
        "riscv32-esp-elf",
        "riscv64-esp-elf",
        "riscv-nuclei-elf",
    ]
}

/// Automatic toolchain discovery only scans trusted PATH entries (process PATH
/// plus Windows registry PATH). Project-provided CMakePresets toolchain hints
/// are suggestions for explicit user approval and are never probed or run
/// automatically.
fn automatic_toolchain_path_dirs() -> Vec<PathBuf> {
    std::env::split_paths(toolpath::effective_path())
        .filter(|dir| !dir.as_os_str().is_empty())
        .collect()
}

fn riscv_gcc_candidates() -> Vec<String> {
    riscv_toolchain_prefixes()
        .into_iter()
        .map(|prefix| format!("{prefix}-gcc"))
        .collect()
}

/// All toolchain families/prefixes scanned for multiple installations on PATH.
fn toolchain_profiles() -> Vec<(&'static str, &'static str)> {
    let mut profiles = vec![("arm", "arm-none-eabi")];
    profiles.extend(
        riscv_toolchain_prefixes()
            .into_iter()
            .map(|prefix| ("riscv", prefix)),
    );
    profiles
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DetectedToolchain {
    family: &'static str,
    prefix: String,
    gcc: String,
    gdb: String,
}

fn find_tool_in_dir(dir: &Path, stem: &str) -> Option<PathBuf> {
    let with_suffix = dir.join(format!("{stem}{}", std::env::consts::EXE_SUFFIX));
    if with_suffix.is_file() {
        return Some(with_suffix);
    }
    let plain = dir.join(stem);
    plain.is_file().then_some(plain)
}

/// Walks PATH directories in order and collects all matching GCC executables
/// (with their sibling GDB when present), so multiple ARM/RISC-V installations
/// remain selectable instead of only the first one on PATH.
fn scan_toolchains_in_path_dirs(
    dirs: &[PathBuf],
    profiles: &[(&'static str, &'static str)],
) -> Vec<DetectedToolchain> {
    let mut entries = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for dir in dirs {
        for (family, prefix) in profiles {
            let Some(gcc_path) = find_tool_in_dir(dir, &format!("{prefix}-gcc")) else {
                continue;
            };
            let gcc = gcc_path.to_string_lossy().into_owned();
            let key = if cfg!(windows) { gcc.to_ascii_lowercase() } else { gcc.clone() };
            if !seen.insert(key) {
                continue;
            }
            let gdb = find_tool_in_dir(dir, &format!("{prefix}-gdb"))
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default();
            entries.push(DetectedToolchain {
                family,
                prefix: (*prefix).to_string(),
                gcc,
                gdb,
            });
            if entries.len() >= 24 {
                return entries;
            }
        }
    }
    entries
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
    for prefix in riscv_toolchain_prefixes() {
        push_candidate(format!("{prefix}-gdb"));
    }
    candidates
}

/// Process runner used by automatic toolchain probes. Production uses the real
/// `probe`; tests inject a recording mock so no project-supplied binary can be
/// launched accidentally.
trait ToolchainProber {
    fn probe<'a>(&'a self, program: &'a str, args: &'a [&'a str]) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>>;
}

struct SystemToolchainProber;

impl ToolchainProber for SystemToolchainProber {
    fn probe<'a>(&'a self, program: &'a str, args: &'a [&'a str]) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
        Box::pin(probe(program, args))
    }
}

/// Probes each candidate in order and returns the first available tool. When
/// none is available the error names every candidate tried.
async fn probe_first_with<P: ToolchainProber>(programs: &[String], prober: &P) -> Value {
    for program in programs {
        let args = ["--version"];
        let result = prober.probe(program, &args).await;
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

async fn detect_toolchain(params: &Value) -> Result<Value, (i32, String)> {
    detect_toolchain_with(params, &SystemToolchainProber).await
}

async fn detect_toolchain_with<P: ToolchainProber>(_params: &Value, prober: &P) -> Result<Value, (i32, String)> {
    let args = ["--version"];
    let gcc = prober.probe("arm-none-eabi-gcc", &args).await;
    let cmake = prober.probe(if cfg!(windows) { "cmake.exe" } else { "cmake" }, &args).await;
    let ninja = prober.probe(if cfg!(windows) { "ninja.exe" } else { "ninja" }, &args).await;
    let gdb = prober.probe("arm-none-eabi-gdb", &args).await;
    let riscv_gcc = probe_first_with(&riscv_gcc_candidates(), prober).await;
    let riscv_gdb = probe_first_with(
        &riscv_gdb_candidates(
            riscv_gcc["available"]
                .as_bool()
                .unwrap_or(false)
                .then(|| riscv_gcc["program"].as_str().unwrap_or(""))
                .filter(|program| !program.is_empty()),
        ),
        prober,
    )
    .await;
    let probe_rs = prober.probe("probe-rs", &args).await;
    let cppcheck = prober.probe(if cfg!(windows) { "cppcheck.exe" } else { "cppcheck" }, &args).await;
    let clang_tidy = prober.probe(if cfg!(windows) { "clang-tidy.exe" } else { "clang-tidy" }, &args).await;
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
    // Only trusted PATH/registry installations are scanned and probed. Any
    // project-supplied toolchain hints (including a legacy `extra_dirs`
    // parameter) are ignored here and must be applied explicitly by the user.
    let path_dirs = automatic_toolchain_path_dirs();
    let mut toolchains = Vec::new();
    for entry in scan_toolchains_in_path_dirs(&path_dirs, &toolchain_profiles()) {
        let gcc_probe = prober.probe(&entry.gcc, &args).await;
        if gcc_probe["available"] != true {
            continue;
        }
        let (gdb, gdb_version) = if entry.gdb.is_empty() {
            (String::new(), Value::Null)
        } else {
            let gdb_probe = prober.probe(&entry.gdb, &args).await;
            if gdb_probe["available"] == true {
                (entry.gdb.clone(), gdb_probe.get("version").cloned().unwrap_or(Value::Null))
            } else {
                (String::new(), Value::Null)
            }
        };
        toolchains.push(json!({
            "family": entry.family,
            "prefix": entry.prefix,
            "gcc": entry.gcc,
            "gccVersion": gcc_probe.get("version").cloned().unwrap_or(Value::Null),
            "gdb": gdb,
            "gdbVersion": gdb_version,
        }));
    }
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
        "toolchains": toolchains,
        "probeRs": probe_rs,
        "jlinkGdbserver": jlink,
        "cppcheck": cppcheck,
        "clangTidy": clang_tidy,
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
        let result = response.result.unwrap();
        assert_eq!(result["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(result["agentVersion"], agent_version());
    }

    #[test]
    fn agent_version_has_three_digit_build_segment() {
        let version = agent_version();
        let parts: Vec<&str> = version.split('.').collect();
        assert_eq!(parts.len(), 4, "{version}");
        assert_eq!(parts[3].len(), 3, "{version}");
        assert!(parts[3].chars().all(|c| c.is_ascii_digit()), "{version}");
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
            "riscv-nuclei-elf-gcc",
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

    struct RecordingProber {
        calls: std::cell::RefCell<Vec<String>>,
    }

    impl RecordingProber {
        fn new() -> Self {
            Self { calls: std::cell::RefCell::new(Vec::new()) }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl ToolchainProber for RecordingProber {
        fn probe<'a>(&'a self, program: &'a str, args: &'a [&'a str]) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
            self.calls.borrow_mut().push(program.to_string());
            Box::pin(async move {
                json!({
                    "available": false,
                    "program": program,
                    "error": format!("mock probe: {program} {}", args.join(" "))
                })
            })
        }
    }

    #[tokio::test]
    async fn detect_toolchain_never_executes_project_supplied_toolchain_hint() {
        let root = std::env::temp_dir().join(format!("openidea-toolchain-hint-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("toolchain").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let suffix = std::env::consts::EXE_SUFFIX;
        let gcc = bin.join(format!("arm-none-eabi-gcc{suffix}"));
        let gdb = bin.join(format!("arm-none-eabi-gdb{suffix}"));
        std::fs::write(&gcc, b"").unwrap();
        std::fs::write(&gdb, b"").unwrap();
        std::fs::write(
            root.join("CMakePresets.json"),
            r#"{
              "version": 3,
              "configurePresets": [
                {"name": "default", "binaryDir": "${sourceDir}/build"},
                {"name": "unused", "cacheVariables": {"TOOLCHAIN_DIR": "${sourceDir}/toolchain"}}
              ],
              "buildPresets": [{"name": "all", "configurePreset": "default"}]
            }"#,
        )
        .unwrap();
        let inspected = inspect::project_inspect(&root);
        let hints = inspected["toolchainHints"].as_array().unwrap();
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert!(hints[0]["gcc"].as_str().unwrap().ends_with(&format!("arm-none-eabi-gcc{suffix}")));

        // A legacy `extra_dirs` payload or a project-local TOOLCHAIN_DIR hint
        // must never reach the process runner during automatic detection.
        let mock = RecordingProber::new();
        let _ = detect_toolchain_with(
            &json!({ "extra_dirs": [root.join("toolchain").to_string_lossy()] }),
            &mock,
        )
        .await
        .unwrap();
        let calls = mock.calls();
        assert!(!calls.is_empty(), "automatic PATH probes should still run");
        let normalize = |value: &str| value.replace('\\', "/").to_ascii_lowercase();
        let fixture = normalize(&root.to_string_lossy());
        assert!(
            calls.iter().all(|program| !normalize(program).contains(&fixture)),
            "project-supplied toolchain hint was executed: {calls:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn toolchain_scan_finds_multiple_installs_with_sibling_gdb() {
        let root = std::env::temp_dir().join(format!("openidea-toolchain-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let arm_a = root.join("arm-a");
        let arm_b = root.join("arm-b");
        let riscv = root.join("riscv");
        for dir in [&arm_a, &arm_b, &riscv] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let suffix = std::env::consts::EXE_SUFFIX;
        std::fs::write(arm_a.join(format!("arm-none-eabi-gcc{suffix}")), b"").unwrap();
        std::fs::write(arm_a.join(format!("arm-none-eabi-gdb{suffix}")), b"").unwrap();
        std::fs::write(arm_b.join(format!("arm-none-eabi-gcc{suffix}")), b"").unwrap();
        std::fs::write(riscv.join(format!("riscv-none-elf-gcc{suffix}")), b"").unwrap();
        let dirs = vec![arm_a.clone(), arm_b.clone(), arm_a.clone(), riscv.clone()];
        let entries = scan_toolchains_in_path_dirs(&dirs, &toolchain_profiles());
        assert_eq!(entries.len(), 3, "{entries:?}");
        assert_eq!(entries[0].family, "arm");
        assert!(entries[0].gcc.ends_with(&format!("arm-none-eabi-gcc{suffix}")));
        assert!(entries[0].gdb.ends_with(&format!("arm-none-eabi-gdb{suffix}")));
        assert_eq!(entries[1].family, "arm");
        assert!(entries[1].gcc.contains("arm-b"));
        assert!(entries[1].gdb.is_empty(), "second ARM install has no sibling GDB");
        assert_eq!(entries[2].family, "riscv");
        assert_eq!(entries[2].prefix, "riscv-none-elf");
        assert!(entries[2].gdb.is_empty());
        let _ = std::fs::remove_dir_all(&root);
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
    async fn job_timeout_terminates_a_hung_process() {
        let (out, mut rx) = test_out();
        let mut jobs = JobManager::new();
        #[cfg(windows)]
        let (program, args) = ("cmd", json!(["/C", "ping", "-n", "30", "127.0.0.1"]));
        #[cfg(not(windows))]
        let (program, args) = ("sh", json!(["-c", "sleep 30"]));
        jobs.start(
            &json!({
                "kind": "flash",
                "program": program,
                "args": args,
                "timeoutMs": 1000,
            }),
            &out,
            &json!(4),
        )
        .unwrap();
        let response: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        let job_id = response["result"]["jobId"].as_u64().unwrap();
        let mut output = String::new();
        let exit = timeout(Duration::from_secs(8), async {
            let mut exit = None;
            while let Some(line) = rx.recv().await {
                let value: Value = serde_json::from_str(&line).unwrap();
                match value["method"].as_str() {
                    Some("job.output") => output.push_str(value["params"]["text"].as_str().unwrap_or("")),
                    Some("job.exit") => {
                        exit = Some(value["params"].clone());
                        break;
                    }
                    _ => {}
                }
            }
            exit
        })
        .await
        .expect("timed-out job should exit promptly");
        let exit = exit.expect("job.exit notification");
        assert_eq!(exit["jobId"], job_id);
        assert_eq!(exit["timedOut"], true);
        assert_eq!(exit["success"], false);
        assert_eq!(exit["cancelled"], false);
        assert!(exit["error"].as_str().unwrap_or("").contains("timed out"), "{exit}");
        assert!(output.contains("timed out"), "{output}");
        assert_eq!(jobs.cancel(&json!({"jobId": job_id}), &out).unwrap()["cancelled"], false);
    }

    #[tokio::test]
    async fn flash_output_flood_is_collapsed_and_aborted() {
        let (out, mut rx) = test_out();
        let mut jobs = JobManager::new();
        #[cfg(windows)]
        let (program, args) = (
            "cmd",
            json!(["/C", "for /L %i in (1,1,500) do @echo TotalIRLen = ?, IRPrint = 0x..FFFFFFFFFFFFFFFFFFFFFFFE"]),
        );
        #[cfg(not(windows))]
        let (program, args) = (
            "sh",
            json!(["-c", "i=0; while [ $i -lt 500 ]; do echo 'TotalIRLen = ?, IRPrint = 0x..FFFFFFFFFFFFFFFFFFFFFFFE'; i=$((i+1)); done"]),
        );
        jobs.start(
            &json!({
                "kind": "flash",
                "label": "Flash (test)",
                "program": program,
                "args": args,
                "timeoutMs": 10_000,
            }),
            &out,
            &json!(5),
        )
        .unwrap();
        let response: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        let job_id = response["result"]["jobId"].as_u64().unwrap();
        let mut output = String::new();
        let exit = timeout(Duration::from_secs(8), async {
            let mut exit = None;
            while let Some(line) = rx.recv().await {
                let value: Value = serde_json::from_str(&line).unwrap();
                match value["method"].as_str() {
                    Some("job.output") => output.push_str(value["params"]["text"].as_str().unwrap_or("")),
                    Some("job.exit") => {
                        exit = Some(value["params"].clone());
                        break;
                    }
                    _ => {}
                }
            }
            exit
        })
        .await
        .expect("flooded flash job should abort promptly");
        let exit = exit.expect("job.exit notification");
        assert_eq!(exit["jobId"], job_id);
        assert_eq!(exit["outputFlood"], true);
        assert_eq!(exit["success"], false);
        assert_eq!(exit["cancelled"], false);
        assert!(exit["error"].as_str().unwrap_or("").contains("flood"), "{exit}");
        assert!(output.contains("[repeated flash output suppressed:"), "{output}");
        assert!(output.contains("flood guard: suppressed"), "{output}");
        assert!(output.lines().count() < 40, "flood must collapse output: {} lines", output.lines().count());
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
