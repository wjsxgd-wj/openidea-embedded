use embedded_protocol::{MAX_LINE_BYTES, PROTOCOL_VERSION, RpcRequest, RpcResponse};
use serde_json::{json, Value};
use std::{path::PathBuf, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};

#[tokio::main]
async fn main() {
    // stdout is the machine protocol channel. Never print diagnostics there.
    if let Err(error) = serve().await {
        eprintln!("openidea-embedded-agent: {error}");
        std::process::exit(1);
    }
}

async fn serve() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let mut reader = BufReader::new(stdin);
    let mut writer = tokio::io::BufWriter::new(stdout);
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
            Ok(request) => dispatch(request).await,
            Err(error) => {
                eprintln!("invalid JSON-RPC request: {error}");
                continue;
            }
        };

        if let Some(response) = response {
            // stdout is the machine protocol channel: one compact JSON object per line.
            let mut encoded = serde_json::to_vec(&response)?;
            encoded.push(b'\n');
            writer.write_all(&encoded).await?;
            writer.flush().await?;
        }
    }
    Ok(())
}

async fn dispatch(request: RpcRequest) -> Option<RpcResponse> {
    let id = request.id?;
    if request.jsonrpc != "2.0" {
        return Some(RpcResponse::failure(id, -32600, "Invalid JSON-RPC version"));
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
        "toolchain.detect" => detect_toolchain().await,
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
    let output = Command::new(program)
        .args(args)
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
        let response = dispatch(request).await.unwrap();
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
        let response = dispatch(request).await.unwrap();
        assert_eq!(response.result.unwrap()["protocolVersion"], PROTOCOL_VERSION);
    }
}
