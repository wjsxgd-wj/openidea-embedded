use serde_json::{json, Value};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;

/// Local tool discovery for the J-Link backend. J-Link Commander has no
/// probe-list command, so report the installed J-Link tool paths instead of
/// invoking probe-rs.
fn jlink_probe_result(params: &Value) -> Value {
    let mut found: Vec<String> = Vec::new();
    let configured = params
        .get("jlink_gdbserver")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let server = configured
        .filter(|s| Path::new(s).is_file() || !s.contains(['/', '\\']))
        .map(str::to_string)
        .or_else(crate::debug::find_jlink_gdbserver);
    if let Some(server) = server {
        found.push(format!("J-Link GDB Server: {server}"));
    }
    if let Some(commander) = crate::flash::find_jlink_commander(params) {
        found.push(format!("J-Link Commander: {commander}"));
    }
    if found.is_empty() {
        json!({
            "available": false,
            "backend": "jlink",
            "program": "J-Link",
            "raw": "",
            "error": "J-Link tools not found: install SEGGER J-Link or set the J-Link GDB Server program in Config → Debug",
        })
    } else {
        json!({
            "available": true,
            "backend": "jlink",
            "program": "J-Link",
            "exitCode": 0,
            "raw": found.join("\n"),
            "error": Value::Null,
        })
    }
}

/// `probe.list` — for the J-Link backend checks local J-Link tools; for the
/// probe-rs backend runs `probe-rs list` (or the configured program).
pub async fn probe_list(params: &Value) -> Result<Value, (i32, String)> {
    let backend = params
        .get("backend")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("probe-rs");
    if backend.eq_ignore_ascii_case("jlink") || backend.eq_ignore_ascii_case("j-link") {
        return Ok(jlink_probe_result(params));
    }
    let program = params
        .get("program")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("probe-rs")
        .to_owned();

    let mut cmd = Command::new(&program);
    let (path_key, path_value) = crate::toolpath::path_env();
    cmd.arg("list")
        .env(path_key, path_value)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    match timeout(Duration::from_secs(10), cmd.output()).await {
        Err(_) => {
            let error = format!("`{program} list` timed out");
            Ok(json!({ "available": false, "program": program, "raw": "", "error": error }))
        }
        Ok(Err(error)) => {
            let message = format!("cannot run `{program}`: {error}");
            Ok(json!({ "available": false, "program": program, "raw": "", "error": message }))
        }
        Ok(Ok(output)) => {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let raw = match (stdout.is_empty(), stderr.is_empty()) {
                (true, true) => String::new(),
                (false, true) => stdout,
                (true, false) => stderr,
                (false, false) => format!("{stdout}\n{stderr}"),
            };
            let error = if output.status.success() {
                Value::Null
            } else {
                Value::String(format!("`{program} list` exited with {:?}", output.status.code()))
            };
            Ok(json!({
                "available": true,
                "program": program,
                "exitCode": output.status.code(),
                "raw": raw,
                "error": error,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn jlink_probe_uses_local_tools_without_probe_rs() {
        let dir = std::env::temp_dir().join(format!("openidea-probe-jlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let server = dir.join(if cfg!(windows) { "JLinkGDBServerCL.exe" } else { "JLinkGDBServerCL" });
        let commander = dir.join(if cfg!(windows) { "JLink.exe" } else { "JLinkExe" });
        std::fs::write(&server, b"").unwrap();
        std::fs::write(&commander, b"").unwrap();
        let result = probe_list(&json!({
            "backend": "jlink",
            "jlink_gdbserver": server.to_string_lossy(),
            "jlink_commander": commander.to_string_lossy(),
            "program": "definitely-missing-openidea-probe-rs"
        }))
        .await
        .unwrap();
        assert_eq!(result["backend"], "jlink");
        assert_eq!(result["available"], true);
        let raw = result["raw"].as_str().unwrap_or("");
        assert!(raw.contains("J-Link GDB Server:"), "{raw}");
        assert!(raw.contains("J-Link Commander:"), "{raw}");
        assert!(raw.contains(&server.to_string_lossy().to_string()), "{raw}");
        assert!(!raw.contains("probe-rs"), "{raw}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn probe_rs_backend_still_runs_the_configured_program() {
        let result = probe_list(&json!({
            "backend": "probe-rs",
            "program": "definitely-missing-openidea-probe-rs"
        }))
        .await
        .unwrap();
        assert_eq!(result["available"], false);
        assert!(result["error"].as_str().unwrap_or("").contains("cannot run"));
        assert!(result.get("backend").is_none());
    }
}
