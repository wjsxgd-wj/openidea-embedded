use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::task::JoinHandle;
use tokio::time::{timeout_at, Instant};

/// Output channels to the Agent writer. Control responses and state events use
/// the unbounded high-priority lane; high-volume console/job output uses a
/// bounded low-priority lane and is dropped when the consumer falls far behind
/// instead of growing without bound. Serial RX data never goes through here.
#[derive(Clone)]
pub struct Out {
    high: UnboundedSender<String>,
    low: Option<mpsc::Sender<String>>,
    dropped_low: Arc<AtomicU64>,
}

impl Out {
    pub fn new(high: UnboundedSender<String>, low: mpsc::Sender<String>) -> Self {
        Self { high, low: Some(low), dropped_low: Arc::new(AtomicU64::new(0)) }
    }

    /// Test helper: both lanes share one unbounded receiver so ordering is observable.
    #[cfg(test)]
    pub fn for_tests(high: UnboundedSender<String>) -> Self {
        Self { high, low: None, dropped_low: Arc::new(AtomicU64::new(0)) }
    }

    /// High-priority line: response or state event.
    pub fn send(&self, line: String) -> Result<(), ()> {
        self.high.send(line).map_err(|_| ())
    }

    /// Low-priority high-volume line (job output, debug console). When the
    /// bounded lane is full, drop the line and emit an explicit overflow
    /// notification instead of silently losing build/debug output.
    pub fn send_low(&self, line: String) {
        match &self.low {
            Some(tx) => {
                if tx.try_send(line).is_err() {
                    let dropped = self.dropped_low.fetch_add(1, Ordering::Relaxed) + 1;
                    if dropped == 1 || dropped % 100 == 0 {
                        let _ = self.high.send(notify_line(
                            "output.overflow",
                            json!({ "lane": "low", "dropped": dropped }),
                        ));
                    }
                }
            }
            None => {
                let _ = self.high.send(line);
            }
        }
    }
}

/// One NDJSON notification line (no `id`: notifications never expect a response).
pub fn notify_line(method: &str, params: Value) -> String {
    json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string()
}

struct JobEntry {
    #[allow(dead_code)]
    kind: String,
    #[allow(dead_code)]
    label: String,
    handle: JoinHandle<()>,
    pid: Arc<AtomicU32>,
    cleanup: Vec<String>,
    /// Ensures exactly one `job.exit` notification: either normal completion
    /// from `run_job` or explicit cancellation from `JobManager::cancel`.
    exit_claimed: Arc<AtomicBool>,
}

fn claim_exit(flag: &AtomicBool) -> bool {
    flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

fn remove_cleanup_files(files: &[String]) {
    for path in files {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
pub fn remove_cleanup_files_for_test(files: &[String]) {
    remove_cleanup_files(files);
}

/// Terminates the whole process tree rooted at `pid` (e.g. cmake -> ninja ->
/// python/menuconfig) so Cancel also closes tools that spawned children.
/// On Unix the child is spawned as its own process-group leader (`process_group(0)`),
/// so signalling `-pid` also reaches grandchildren.
pub(crate) fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let group = format!("-{pid}");
        // Ask politely first, then force any remaining members of the group.
        for signal in ["-TERM", "-KILL"] {
            let _ = std::process::Command::new("kill")
                .args([signal, &group])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// Long-running child processes (cmake, ninja, flash tools) started by the Agent.
pub struct JobManager {
    next_id: u64,
    jobs: Arc<Mutex<HashMap<u64, JobEntry>>>,
}

impl JobManager {
    pub fn new() -> Self {
        Self { next_id: 0, jobs: Arc::new(Mutex::new(HashMap::new())) }
    }

    /// Starts a job and writes its JSON-RPC response directly to `out`, before
    /// the job can emit any `job.output` / `job.exit` notification. The caller
    /// must not also send a response for `request_id`.
    pub fn start(&mut self, params: &Value, out: &Out, request_id: &Value) -> Result<(), (i32, String)> {
        let program = params
            .get("program")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or((-32602, "job.start needs a non-empty 'program'".to_string()))?;
        let args: Vec<String> = params
            .get("args")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let kind = params.get("kind").and_then(Value::as_str).unwrap_or("custom").to_owned();
        let label = params.get("label").and_then(Value::as_str).unwrap_or(program).to_owned();
        let cleanup: Vec<String> = params
            .get("cleanup")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let timeout = params
            .get("timeoutMs")
            .and_then(Value::as_u64)
            .map(|ms| Duration::from_millis(ms.clamp(1_000, 3_600_000)));
        let is_flash = kind == "flash";

        self.next_id += 1;
        let job_id = self.next_id;

        // The task waits on `go` so the response is queued and the job is
        // registered before the job can finish and unregister itself.
        let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();
        let jobs = self.jobs.clone();
        let job_out = out.clone();
        let program = program.to_owned();
        let pid = Arc::new(AtomicU32::new(0));
        let job_pid = pid.clone();
        let exit_claimed = Arc::new(AtomicBool::new(false));
        let job_exit_claimed = exit_claimed.clone();
        let task_cleanup = cleanup.clone();
        let handle = tokio::spawn(async move {
            if go_rx.await.is_err() {
                remove_cleanup_files(&task_cleanup);
                return;
            }
            run_job(job_id, program, args, job_out, job_pid, job_exit_claimed, timeout, is_flash).await;
            jobs.lock().unwrap().remove(&job_id);
            remove_cleanup_files(&task_cleanup);
        });

        let response = json!({ "jsonrpc": "2.0", "id": request_id, "result": { "jobId": job_id } }).to_string();
        let _ = out.send(response);
        self.jobs.lock().unwrap().insert(job_id, JobEntry { kind, label, handle, pid, cleanup, exit_claimed });
        let _ = go_tx.send(());
        Ok(())
    }

    pub fn cancel(&self, params: &Value, out: &Out) -> Result<Value, (i32, String)> {
        let job_id = params
            .get("jobId")
            .and_then(Value::as_u64)
            .ok_or((-32602, "job.cancel needs 'jobId'".to_string()))?;
        let entry = self.jobs.lock().unwrap().remove(&job_id);
        match entry {
            Some(entry) => {
                // Claim the single `job.exit` notification before killing: the
                // process may already wake `child.wait()` in `run_job`, and
                // without this claim it could emit a duplicate `cancelled:false`
                // exit before/after the authoritative cancelled exit.
                let claimed = claim_exit(&entry.exit_claimed);
                // Kill the whole tree before aborting the watcher task: on
                // Windows `taskkill /T` needs the parent alive to find its
                // children, otherwise aborting/kill_on_drop orphans them.
                kill_process_tree(entry.pid.load(Ordering::SeqCst));
                entry.handle.abort();
                remove_cleanup_files(&entry.cleanup);
                if claimed {
                    let _ = out.send(notify_line(
                        "job.exit",
                        json!({ "jobId": job_id, "code": Value::Null, "success": false, "cancelled": true }),
                    ));
                }
                Ok(json!({ "cancelled": claimed }))
            }
            None => Ok(json!({ "cancelled": false })),
        }
    }

    pub fn cancel_all(&self) {
        let entries: Vec<JobEntry> = self.jobs.lock().unwrap().drain().map(|(_, entry)| entry).collect();
        for entry in entries {
            let _ = claim_exit(&entry.exit_claimed);
            kill_process_tree(entry.pid.load(Ordering::SeqCst));
            entry.handle.abort();
            remove_cleanup_files(&entry.cleanup);
        }
    }
}

/// Collapses repetitive J-Link/Flash probe diagnostics and stops a flash job
/// before a failed target connection can flood the editor with thousands of
/// `TotalIRLen` / `TDO is constant high` lines.
#[derive(Default)]
struct FlashOutputGuard {
    pending: String,
    counts: HashMap<String, u32>,
    suppressed: u64,
}

const FLASH_OUTPUT_REPEAT_LIMIT: u32 = 6;
const FLASH_OUTPUT_FLOOD_LIMIT: u64 = 200;
const FLASH_OUTPUT_KEY_LIMIT: usize = 1024;

impl FlashOutputGuard {
    fn push(&mut self, text: &str) -> (String, bool) {
        self.pending.push_str(text);
        let mut out = String::new();
        while let Some(pos) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=pos).collect();
            self.push_line(&line, &mut out);
        }
        if self.pending.len() > 16_384 {
            let line = std::mem::take(&mut self.pending);
            self.push_line(&line, &mut out);
        }
        (out, self.suppressed >= FLASH_OUTPUT_FLOOD_LIMIT)
    }

    fn push_line(&mut self, line: &str, out: &mut String) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push_str(line);
            return;
        }
        let key = if trimmed.starts_with("TotalIRLen = ?") {
            "TotalIRLen = ?".to_string()
        } else if trimmed.contains("Could not measure total IR len") {
            "Could not measure total IR len".to_string()
        } else {
            trimmed.to_string()
        };
        if !self.counts.contains_key(&key) && self.counts.len() >= FLASH_OUTPUT_KEY_LIMIT {
            out.push_str(line);
            return;
        }
        let count = self.counts.entry(key).or_insert(0);
        *count += 1;
        if *count <= FLASH_OUTPUT_REPEAT_LIMIT {
            out.push_str(line);
        } else {
            self.suppressed += 1;
            if *count == FLASH_OUTPUT_REPEAT_LIMIT + 1 {
                out.push_str(&format!("[repeated flash output suppressed: {trimmed}]\n"));
            }
        }
    }

    fn finish(&mut self, out: &mut String) {
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.push_line(&line, out);
        }
        if self.suppressed > 0 {
            out.push_str(&format!(
                "[flash output flood guard: suppressed {} repeated line(s)]\n",
                self.suppressed
            ));
        }
    }
}

fn forward_job_output(
    out: &Out,
    job_id: u64,
    is_err: bool,
    text: &str,
    guard: Option<&mut FlashOutputGuard>,
) -> bool {
    match guard {
        Some(guard) => {
            let (text, flood) = guard.push(text);
            if !text.is_empty() {
                send_output(out, job_id, is_err, &text);
            }
            flood
        }
        None => {
            send_output(out, job_id, is_err, text);
            false
        }
    }
}

async fn run_job(
    job_id: u64,
    program: String,
    args: Vec<String>,
    out: Out,
    pid: Arc<AtomicU32>,
    exit_claimed: Arc<AtomicBool>,
    timeout: Option<Duration>,
    is_flash: bool,
) {
    let mut cmd = Command::new(&program);
    let (path_key, path_value) = crate::toolpath::path_env();
    cmd.args(&args)
        .env(path_key, path_value)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            let text = format!("Failed to start `{program}`: {error}\n");
            out.send_low(notify_line(
                "job.output",
                json!({ "jobId": job_id, "stream": "stderr", "text": text }),
            ));
            if claim_exit(&exit_claimed) {
                let _ = out.send(notify_line(
                    "job.exit",
                    json!({
                        "jobId": job_id,
                        "code": Value::Null,
                        "success": false,
                        "cancelled": false,
                        "error": format!("failed to start `{program}`: {error}"),
                    }),
                ));
            }
            return;
        }
    };
    if let Some(child_pid) = child.id() {
        pid.store(child_pid, Ordering::SeqCst);
    }

    let (chunk_tx, mut chunk_rx) = tokio::sync::mpsc::unbounded_channel::<(bool, String)>();
    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(pump(stdout, false, chunk_tx.clone()));
    }
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(pump(stderr, true, chunk_tx.clone()));
    }
    drop(chunk_tx);

    let mut forwarding = true;
    let deadline = timeout.map(|duration| Instant::now() + duration);
    let mut flash_guard = is_flash.then(FlashOutputGuard::default);
    let mut flood_aborted = false;
    loop {
        let timeout_future = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            chunk = chunk_rx.recv(), if forwarding => {
                match chunk {
                    Some((is_err, text)) => {
                        if forward_job_output(&out, job_id, is_err, &text, flash_guard.as_mut()) {
                            kill_process_tree(pid.load(Ordering::SeqCst));
                            let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
                            flood_aborted = true;
                            break;
                        }
                    }
                    None => forwarding = false,
                }
            }
            status = child.wait() => {
                // Give the reader tasks a moment to hand over the last bytes.
                let drain_deadline = Instant::now() + Duration::from_millis(200);
                while let Ok(Some((is_err, text))) = timeout_at(drain_deadline, chunk_rx.recv()).await {
                    if forward_job_output(&out, job_id, is_err, &text, flash_guard.as_mut()) {
                        flood_aborted = true;
                    }
                }
                if flood_aborted {
                    break;
                }
                let mut summary = String::new();
                if let Some(guard) = flash_guard.as_mut() {
                    guard.finish(&mut summary);
                }
                if !summary.is_empty() {
                    send_output(&out, job_id, true, &summary);
                }
                let success = matches!(&status, Ok(s) if s.success());
                let code = status.ok().and_then(|s| s.code());
                if claim_exit(&exit_claimed) {
                    let _ = out.send(notify_line(
                        "job.exit",
                        json!({ "jobId": job_id, "code": code, "success": success, "cancelled": false }),
                    ));
                }
                break;
            }
            _ = timeout_future => {
                kill_process_tree(pid.load(Ordering::SeqCst));
                let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
                let seconds = timeout.map(|duration| duration.as_secs()).unwrap_or(0);
                let message = format!("Job timed out after {seconds} s and was terminated.\n");
                out.send_low(notify_line(
                    "job.output",
                    json!({ "jobId": job_id, "stream": "stderr", "text": message }),
                ));
                if claim_exit(&exit_claimed) {
                    let _ = out.send(notify_line(
                        "job.exit",
                        json!({
                            "jobId": job_id,
                            "code": Value::Null,
                            "success": false,
                            "cancelled": false,
                            "timedOut": true,
                            "error": format!("timed out after {seconds} s"),
                        }),
                    ));
                }
                break;
            }
        }
    }
    if flood_aborted {
        let mut summary = String::new();
        if let Some(guard) = flash_guard.as_mut() {
            guard.finish(&mut summary);
        }
        if !summary.is_empty() {
            send_output(&out, job_id, true, &summary);
        }
        if claim_exit(&exit_claimed) {
            let _ = out.send(notify_line(
                "job.exit",
                json!({
                    "jobId": job_id,
                    "code": Value::Null,
                    "success": false,
                    "cancelled": false,
                    "timedOut": false,
                    "outputFlood": true,
                    "error": "flash output flood detected; J-Link reported repeated target-connection errors and was stopped",
                }),
            ));
        }
    }
}

fn send_output(out: &Out, job_id: u64, is_stderr: bool, text: &str) {
    out.send_low(notify_line(
        "job.output",
        json!({
            "jobId": job_id,
            "stream": if is_stderr { "stderr" } else { "stdout" },
            "text": text,
        }),
    ));
}

async fn pump<R: AsyncRead + Unpin>(mut reader: R, is_stderr: bool, tx: UnboundedSender<(bool, String)>) {
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                if tx.send((is_stderr, text)).is_err() {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_lane_overflow_is_reported_on_the_high_lane() {
        let (high_tx, mut high_rx) = mpsc::unbounded_channel();
        let (low_tx, _low_rx) = mpsc::channel(1);
        let out = Out::new(high_tx, low_tx);
        out.send_low("queued".into());
        out.send_low("dropped".into());
        let line = high_rx.try_recv().expect("overflow notification");
        let value: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["method"], "output.overflow");
        assert_eq!(value["params"]["dropped"], 1);
    }
}
