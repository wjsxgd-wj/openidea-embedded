mod debug;
mod inspect;
mod jobs;
mod probe;
mod serial;
mod toolpath;
mod ws;

use embedded_protocol::{MAX_LINE_BYTES, PROTOCOL_VERSION, RpcRequest, RpcResponse};
use jobs::{JobManager, Out};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
};

#[tokio::main]
async fn main() {
    // stdout is the machine protocol channel. Never print diagnostics there.
    if let Err(error) = serve().await {
        eprintln!("openidea-embedded-agent: {error}");
        std::process::exit(1);
    }
}

struct App {
    jobs: JobManager,
    serial: serial::SerialManager,
    debug: debug::DebugManager,
}

async fn serve() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();

    // Loopback WebSocket relay for event-driven plugins (optional: the plugin
    // falls back to stdout polling when it cannot connect).
    let (ws_tx, ws_url) = match ws::start().await {
        Some((tx, url)) => (Some(tx), Some(url)),
        None => (None, None),
    };

    // One writer task owns stdout so responses and job/serial notifications
    // never interleave mid-line. Every line is mirrored to the WebSocket relay.
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        let mut writer = tokio::io::BufWriter::new(stdout);
        while let Some(line) = out_rx.recv().await {
            if let Some(tx) = &ws_tx {
                let _ = tx.send(line.clone());
            }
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
    if let Some(url) = ws_url {
        let _ = out_tx.send(jobs::notify_line("agent.transport", json!({ "websocket": url })));
    }

    let mut reader = BufReader::new(stdin);
    let mut app = App {
        jobs: JobManager::new(),
        serial: serial::SerialManager::new(),
        debug: debug::DebugManager::new(),
    };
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
            Ok(request) => dispatch(request, &mut app, &out_tx).await,
            Err(error) => {
                eprintln!("invalid JSON-RPC request: {error}");
                continue;
            }
        };

        if let Some(response) = response
            && let Ok(encoded) = serde_json::to_string(&response)
        {
            let _ = out_tx.send(encoded);
        }
    }

    // stdin closed: stop the jobs we started, then let the writer drain.
    app.jobs.cancel_all();
    app.serial.close_all();
    let _ = app.debug.stop(&out_tx).await;
    drop(out_tx);
    let _ = writer.await;
    Ok(())
}

async fn dispatch(request: RpcRequest, app: &mut App, out: &Out) -> Option<RpcResponse> {
    let id = request.id?;
    if request.jsonrpc != "2.0" {
        return Some(RpcResponse::failure(id, -32600, "Invalid JSON-RPC version"));
    }
    let params = if request.params.is_null() { json!({}) } else { request.params.clone() };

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
        "toolchain.detect" => detect_toolchain().await,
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
        "probe.list" => probe::probe_list(&params).await,
        "job.start" => match app.jobs.start(&params, out, &id) {
            // The job manager already wrote the success response (it must come
            // before any notification from the job).
            Ok(()) => return None,
            Err(error) => Err(error),
        },
        "job.cancel" => app.jobs.cancel(&params, out),
        "serial.list" => app.serial.list(),
        "serial.open" => app.serial.open(&params, out),
        "serial.write" => app.serial.write(&params),
        "serial.close" => app.serial.close(&params),
        "debug.start" => app.debug.start(&params, out).await,
        "debug.stop" => app.debug.stop(out).await,
        "debug.continue" => app.debug.simple("-exec-continue", out).await,
        "debug.halt" => app.debug.simple("-exec-interrupt", out).await,
        "debug.step_over" => app.debug.simple("-exec-next", out).await,
        "debug.step_into" => app.debug.simple("-exec-step", out).await,
        "debug.step_out" => app.debug.simple("-exec-finish", out).await,
        "debug.reset" => app.debug.reset(out).await,
        "debug.refresh" => app.debug.queries(out).await,
        "debug.break_list" => app.debug.queries(out).await,
        "debug.break_insert" => app.debug.insert_breakpoint(&params, out).await,
        "debug.break_delete" => app.debug.delete_breakpoint(&params, out).await,
        _ => Err((-32601, format!("Method not found: {}", request.method))),
    };

    Some(match result {
        Ok(value) => RpcResponse::success(id, value),
        Err((code, message)) => RpcResponse::failure(id, code, message),
    })
}

async fn detect_toolchain() -> Result<Value, (i32, String)> {
    let gcc = probe("arm-none-eabi-gcc", &["--version"]).await;
    let cmake = probe(if cfg!(windows) { "cmake.exe" } else { "cmake" }, &["--version"]).await;
    let ninja = probe(if cfg!(windows) { "ninja.exe" } else { "ninja" }, &["--version"]).await;

    Ok(json!({
        "armGcc": gcc,
        "cmake": cmake,
        "ninja": ninja,
        "ready": gcc["available"] == true && cmake["available"] == true && ninja["available"] == true
    }))
}

async fn probe(program: &str, args: &[&str]) -> Value {
    let (path_key, path_value) = toolpath::path_env();
    let output = Command::new(program)
        .args(args)
        .env(path_key, path_value)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output()
        .await;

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

// Reserved for the next increment: resolve a project-local path without allowing
// traversal outside the selected workspace root.
#[allow(dead_code)]
fn resolve_under(root: &PathBuf, relative: &str) -> Option<PathBuf> {
    if relative.contains("..") || PathBuf::from(relative).is_absolute() {
        return None;
    }
    Some(root.join(relative))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unknown_method_returns_method_not_found() {
        let request = RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(7)),
            method: "not.a.method".into(),
            params: Value::Null,
        };
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut app = App {
            jobs: JobManager::new(),
            serial: serial::SerialManager::new(),
            debug: debug::DebugManager::new(),
        };
        let response = dispatch(request, &mut app, &tx).await.unwrap();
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
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut app = App {
            jobs: JobManager::new(),
            serial: serial::SerialManager::new(),
            debug: debug::DebugManager::new(),
        };
        let response = dispatch(request, &mut app, &tx).await.unwrap();
        assert_eq!(response.result.unwrap()["protocolVersion"], PROTOCOL_VERSION);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn job_runs_to_completion_and_streams_its_output() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut jobs = JobManager::new();
        jobs.start(&json!({"kind": "custom", "program": "cmd", "args": ["/C", "echo", "hello-job"]}), &tx, &json!(1))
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
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut jobs = JobManager::new();
        jobs.start(
            &json!({"kind": "custom", "program": "cmd", "args": ["/C", "ping", "-n", "30", "127.0.0.1"]}),
            &tx,
            &json!(2),
        )
        .unwrap();
        let response: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        let job_id = response["result"]["jobId"].as_u64().unwrap();
        let cancelled = jobs.cancel(&json!({"jobId": job_id}), &tx).unwrap();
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
        assert_eq!(jobs.cancel(&json!({"jobId": job_id}), &tx).unwrap()["cancelled"], false);
    }

    #[tokio::test]
    async fn job_response_always_precedes_notifications_even_when_start_fails() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut jobs = JobManager::new();
        jobs.start(
            &json!({"kind": "custom", "program": "openidea-definitely-missing-program-xyz", "args": []}),
            &tx,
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
