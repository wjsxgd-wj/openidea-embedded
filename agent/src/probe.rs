use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;

/// `probe.list` — runs `probe-rs list` (or whatever program the user configured)
/// and returns its raw text for the workbench's Debug pane.
pub async fn probe_list(params: &Value) -> Result<Value, (i32, String)> {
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
