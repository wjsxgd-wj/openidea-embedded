//! Small in-process diagnostic ring for the "Export diagnostics" action.
//!
//! It records GDB/MI traffic and GDB-server/Agent lifecycle lines, never
//! secrets. Keep the cap small so a long debug session cannot grow memory or
//! the diagnostics file without bound.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LINES: usize = 900;
const MAX_LINE_CHARS: usize = 1200;

static LINES: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();

fn ring() -> &'static Mutex<VecDeque<String>> {
    LINES.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_LINES)))
}

pub fn log(line: impl AsRef<str>) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let text: String = line.as_ref().chars().take(MAX_LINE_CHARS).collect();
    let entry = format!("[{now}] {text}");
    if let Ok(mut guard) = ring().lock() {
        if guard.len() >= MAX_LINES {
            guard.pop_front();
        }
        guard.push_back(entry);
    }
}

pub fn log_lines(prefix: &str, text: &str) {
    for line in text.lines() {
        if !line.trim().is_empty() {
            log(format!("{prefix}{line}"));
        }
    }
}

pub fn snapshot() -> Vec<String> {
    ring().lock().map(|guard| guard.iter().cloned().collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_is_bounded_and_keeps_newest() {
        for i in 0..(MAX_LINES + 30) {
            log(format!("line-{i}"));
        }
        let snap = snapshot();
        assert!(snap.len() <= MAX_LINES);
        assert!(snap.last().unwrap().contains(&format!("line-{}", MAX_LINES + 29)));
        assert!(!snap.iter().any(|line| line.contains("line-0")));
    }
}
