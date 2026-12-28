use crate::jobs::{notify_line, Out};
use serde_json::{json, Value};
use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Per-session receive buffer cap. The plugin pulls chunks by sequence number;
/// if it falls behind, the oldest chunks are dropped and `droppedBytes` is
/// reported explicitly instead of letting memory grow or blocking the reader.
const DEFAULT_RING_BYTES: usize = 2 * 1024 * 1024;
const DEFAULT_READ_CHUNKS: usize = 128;
const DEFAULT_READ_BYTES: usize = 64 * 1024;
const MAX_READ_CHUNKS: usize = 512;
const MAX_READ_BYTES: usize = 256 * 1024;

fn parse_data_bits(value: u64) -> Result<DataBits, (i32, String)> {
    match value {
        5 => Ok(DataBits::Five),
        6 => Ok(DataBits::Six),
        7 => Ok(DataBits::Seven),
        8 => Ok(DataBits::Eight),
        other => Err((-32602, format!("serial.open dataBits must be 5, 6, 7 or 8 (got {other})"))),
    }
}

fn parse_parity(value: &str) -> Result<Parity, (i32, String)> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "none" => Ok(Parity::None),
        "even" => Ok(Parity::Even),
        "odd" => Ok(Parity::Odd),
        other => Err((-32602, format!("serial.open parity must be none/even/odd (got `{other}`)"))),
    }
}

fn parse_stop_bits(value: &str) -> Result<StopBits, (i32, String)> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "1" | "1.0" => Ok(StopBits::One),
        "2" | "2.0" => Ok(StopBits::Two),
        other => Err((-32602, format!("serial.open stopBits must be 1 or 2 (got `{other}`)"))),
    }
}

fn parse_flow_control(value: &str) -> Result<FlowControl, (i32, String)> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "none" => Ok(FlowControl::None),
        "software" | "xonxoff" | "x_on_xoff" => Ok(FlowControl::Software),
        "hardware" | "rtscts" | "rts_cts" => Ok(FlowControl::Hardware),
        other => Err((-32602, format!("serial.open flowControl must be none/software/hardware (got `{other}`)"))),
    }
}

/// Serial port descriptor exposed to the workbench. USB adapters also carry
/// VID/PID and (when the driver reports them) serial number/manufacturer/product.
fn port_json(port: serialport::SerialPortInfo) -> Value {
    match port.port_type {
        serialport::SerialPortType::UsbPort(info) => json!({
            "port": port.port_name,
            "kind": "usb",
            "vid": info.vid,
            "pid": info.pid,
            "serialNumber": info.serial_number,
            "manufacturer": info.manufacturer,
            "product": info.product,
        }),
        serialport::SerialPortType::PciPort => {
            json!({ "port": port.port_name, "kind": "pci" })
        }
        serialport::SerialPortType::BluetoothPort => {
            json!({ "port": port.port_name, "kind": "bluetooth" })
        }
        serialport::SerialPortType::Unknown => {
            json!({ "port": port.port_name, "kind": "unknown" })
        }
    }
}

fn text_param(params: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(value) = params.get(*key)
            && !value.is_null()
        {
            return match value {
                Value::String(text) => text.trim().to_string(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                _ => String::new(),
            };
        }
    }
    String::new()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SerialChunk {
    seq: u64,
    ts_ms: u64,
    text: String,
    bytes: usize,
}

#[derive(Debug)]
struct RingBuffer {
    chunks: VecDeque<SerialChunk>,
    bytes: usize,
    max_bytes: usize,
    next_seq: u64,
    last_seq: u64,
    dropped_bytes: u64,
    closed: Option<String>,
}

impl RingBuffer {
    fn new(max_bytes: usize) -> Self {
        Self {
            chunks: VecDeque::new(),
            bytes: 0,
            max_bytes: max_bytes.max(64 * 1024),
            next_seq: 1,
            last_seq: 0,
            dropped_bytes: 0,
            closed: None,
        }
    }

    fn push(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        let bytes = text.len();
        let seq = self.next_seq;
        self.next_seq += 1;
        self.last_seq = seq;
        self.chunks.push_back(SerialChunk { seq, ts_ms: now_ms(), text, bytes });
        self.bytes += bytes;
        while self.bytes > self.max_bytes && self.chunks.len() > 1 {
            if let Some(old) = self.chunks.pop_front() {
                self.bytes = self.bytes.saturating_sub(old.bytes);
                self.dropped_bytes = self.dropped_bytes.saturating_add(old.bytes as u64);
            }
        }
    }

    fn mark_closed(&mut self, reason: String) {
        if self.closed.is_none() {
            self.closed = Some(reason);
        }
    }

    fn read(&self, after_seq: u64, max_chunks: usize, max_bytes: usize) -> Value {
        let max_chunks = max_chunks.clamp(1, MAX_READ_CHUNKS);
        let max_bytes = max_bytes.clamp(1, MAX_READ_BYTES);
        let mut chunks = Vec::new();
        let mut total = 0usize;
        let mut next_seq = after_seq;
        for chunk in &self.chunks {
            if chunk.seq <= after_seq {
                continue;
            }
            if !chunks.is_empty() && total + chunk.bytes > max_bytes {
                break;
            }
            total += chunk.bytes;
            next_seq = chunk.seq;
            chunks.push(json!({
                "seq": chunk.seq,
                "ts": chunk.ts_ms,
                "text": chunk.text,
            }));
            if chunks.len() >= max_chunks {
                break;
            }
        }
        // With no buffered data, advance an uninitialized cursor to the last
        // sequence already lost so old chunks are not requested again forever.
        if chunks.is_empty() && after_seq == 0 {
            next_seq = self.last_seq;
        }
        let oldest_seq = self.chunks.front().map(|c| c.seq).unwrap_or(self.last_seq);
        json!({
            "chunks": chunks,
            "nextSeq": next_seq,
            "lastSeq": self.last_seq,
            "oldestSeq": oldest_seq,
            "droppedBytes": self.dropped_bytes,
            "overflow": self.dropped_bytes > 0,
            "closed": self.closed.is_some(),
            "closedReason": self.closed,
        })
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

struct WriteRequest {
    text: Vec<u8>,
    gap_ms: u64,
    idle_ms: u64,
    queued_at: std::time::Instant,
}

struct Session {
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
    writer: Option<JoinHandle<()>>,
    write_tx: Option<Sender<WriteRequest>>,
    buffer: Arc<Mutex<RingBuffer>>,
    #[allow(dead_code)]
    name: String,
    #[allow(dead_code)]
    baud: u32,
}

/// Serial ports opened by the Agent. Each session has a reader thread that fills
/// a bounded ring buffer and a writer thread that sends queued TX payloads in
/// order. RX data is pulled by the plugin via `serial.read`; it is never pushed
/// through stdout, so a busy or hidden view cannot block the Agent.
pub struct SerialManager {
    next_id: u64,
    sessions: Arc<Mutex<HashMap<u64, Session>>>,
}

impl SerialManager {
    pub fn new() -> Self {
        Self { next_id: 0, sessions: Arc::new(Mutex::new(HashMap::new())) }
    }

    pub fn list(&self) -> Result<Value, (i32, String)> {
        match serialport::available_ports() {
            Ok(ports) => {
                let list: Vec<Value> = ports.into_iter().map(port_json).collect();
                Ok(json!({ "ports": list }))
            }
            Err(error) => Err((-32000, format!("serial port enumeration failed: {error}"))),
        }
    }

    pub fn open(&mut self, params: &Value, out: &Out) -> Result<Value, (i32, String)> {
        let name = params
            .get("port")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or((-32602, "serial.open needs 'port'".to_string()))?
            .to_owned();
        let baud = params.get("baud").and_then(Value::as_u64).unwrap_or(115200) as u32;
        let data_bits_raw = params
            .get("dataBits")
            .or_else(|| params.get("data_bits"))
            .and_then(Value::as_u64)
            .unwrap_or(8);
        let data_bits = parse_data_bits(data_bits_raw)?;
        let parity = parse_parity(&text_param(params, &["parity"]))?;
        let stop_bits = parse_stop_bits(&text_param(params, &["stopBits", "stop_bits"]))?;
        let flow_control = parse_flow_control(&text_param(params, &["flowControl", "flow_control"]))?;
        let dtr = params.get("dtr").and_then(Value::as_bool).unwrap_or(true);
        let rts = params.get("rts").and_then(Value::as_bool).unwrap_or(true);

        let io_timeout = Duration::from_millis(50);
        let mut port = serialport::new(&name, baud)
            .timeout(io_timeout)
            .data_bits(data_bits)
            .parity(parity)
            .stop_bits(stop_bits)
            .flow_control(flow_control)
            .dtr_on_open(dtr)
            .open()
            .map_err(|error| (-32000, format!("cannot open {name} at {baud}: {error}")))?;
        // Some virtual/USB-CDC drivers do not implement modem control lines.
        // Apply DTR/RTS explicitly and surface a warning instead of failing the
        // whole open, so the port still works for boards that do not use them.
        let mut line_warnings: Vec<String> = Vec::new();
        if let Err(error) = port.write_data_terminal_ready(dtr) {
            line_warnings.push(format!("DTR {} not applied: {error}", if dtr { "on" } else { "off" }));
        }
        if flow_control != FlowControl::Hardware
            && let Err(error) = port.write_request_to_send(rts)
        {
            line_warnings.push(format!("RTS {} not applied: {error}", if rts { "on" } else { "off" }));
        }
        let mut reader_port = port
            .try_clone()
            .map_err(|error| (-32000, format!("cannot clone {name}: {error}")))?;
        let mut writer_port = port
            .try_clone()
            .map_err(|error| (-32000, format!("cannot clone {name}: {error}")))?;
        // Windows: COMMTIMEOUTS are not reliably inherited by DuplicateHandle
        // clones. Without a finite read timeout the reader's synchronous
        // ReadFile can hold the COM file object and block the writer's
        // WriteFile until the next RX byte arrives (1-3 s stalls). Set the
        // timeout explicitly on both clones before dropping the original.
        reader_port
            .set_timeout(io_timeout)
            .map_err(|error| (-32000, format!("cannot set read timeout on {name}: {error}")))?;
        writer_port
            .set_timeout(io_timeout)
            .map_err(|error| (-32000, format!("cannot set write timeout on {name}: {error}")))?;
        drop(port);

        self.next_id += 1;
        let session_id = self.next_id;
        let stop = Arc::new(AtomicBool::new(false));
        let buffer = Arc::new(Mutex::new(RingBuffer::new(DEFAULT_RING_BYTES)));
        let last_rx_ms = Arc::new(AtomicU64::new(0));
        let last_rx_reader = last_rx_ms.clone();

        let stop_reader = stop.clone();
        let buffer_reader = buffer.clone();
        let out_reader = out.clone();
        let thread_name = name.clone();
        let reader_thread = std::thread::Builder::new()
            .name(format!("serial-rx-{name}"))
            .spawn(move || {
                let mut buf = [0u8; 1024];
                let mut pending: Vec<u8> = Vec::new();
                loop {
                    if stop_reader.load(Ordering::Relaxed) {
                        break;
                    }
                    // Do not keep a synchronous ReadFile pending while idle:
                    // on Windows that can serialize behind/against WriteFile on
                    // the same COM file object. Poll available bytes and only
                    // issue read() when data is ready.
                    if let Ok(0) = reader_port.bytes_to_read() {
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    match reader_port.read(&mut buf) {
                        Ok(0) => {
                            std::thread::sleep(Duration::from_millis(1));
                            continue;
                        }
                        Ok(n) => {
                            let text = decode_utf8_stream(&mut pending, &buf[..n]);
                            if !text.is_empty() {
                                last_rx_reader.store(now_ms(), Ordering::SeqCst);
                                if let Ok(mut guard) = buffer_reader.lock() {
                                    guard.push(text);
                                }
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => continue,
                        Err(error) => {
                            let reason = error.to_string();
                            stop_reader.store(true, Ordering::Relaxed);
                            if let Ok(mut guard) = buffer_reader.lock() {
                                guard.mark_closed(reason.clone());
                            }
                            let _ = out_reader.send(notify_line(
                                "serial.closed",
                                json!({ "sessionId": session_id, "reason": reason }),
                            ));
                            break;
                        }
                    }
                }
            })
            .map_err(|error| (-32000, format!("cannot start reader thread for {thread_name}: {error}")))?;

        let stop_writer = stop.clone();
        let buffer_writer = buffer.clone();
        let out_writer = out.clone();
        let write_name = name.clone();
        let (write_tx, write_rx) = mpsc::channel::<WriteRequest>();
        let writer_thread = match std::thread::Builder::new()
            .name(format!("serial-tx-{name}"))
            .spawn(move || {
                run_writer(
                    write_name,
                    write_rx,
                    &mut writer_port,
                    stop_writer,
                    buffer_writer,
                    out_writer,
                    session_id,
                    last_rx_ms,
                )
            })
        {
            Ok(handle) => handle,
            Err(error) => {
                // Do not leak the already-started reader thread/port clone if
                // the writer thread cannot be created.
                stop.store(true, Ordering::Relaxed);
                let _ = reader_thread.join();
                return Err((
                    -32000,
                    format!("cannot start writer thread for {name}: {error}"),
                ));
            }
        };

        self.sessions.lock().unwrap().insert(
            session_id,
            Session {
                stop,
                reader: Some(reader_thread),
                writer: Some(writer_thread),
                write_tx: Some(write_tx),
                buffer,
                name: name.clone(),
                baud,
            },
        );
        Ok(json!({
            "sessionId": session_id,
            "port": name,
            "baud": baud,
            "dataBits": data_bits_raw,
            "parity": text_param(params, &["parity"]).to_ascii_lowercase(),
            "stopBits": text_param(params, &["stopBits", "stop_bits"]),
            "flowControl": text_param(params, &["flowControl", "flow_control"]).to_ascii_lowercase(),
            "dtr": dtr,
            "rts": rts,
            "warnings": line_warnings,
        }))
    }

    /// Queues a TX payload. The writer thread sends requests in order; `gapMs`
    /// is the pacing delay inserted after this payload before the next one.
    pub fn write(&self, params: &Value) -> Result<Value, (i32, String)> {
        let session_id = session_param(params)?;
        let text = params.get("text").and_then(Value::as_str).unwrap_or("");
        let gap_ms = params.get("gapMs").and_then(Value::as_u64).unwrap_or(60).min(5000);
        let idle_ms = params.get("idleMs").and_then(Value::as_u64).unwrap_or(50).min(5000);
        let sessions = self.sessions.lock().unwrap();
        let session = sessions
            .get(&session_id)
            .ok_or((-32001, format!("serial session {session_id} is not open")))?;
        let tx = session
            .write_tx
            .as_ref()
            .ok_or((-32001, format!("serial session {session_id} is closing")))?;
        tx.send(WriteRequest {
            text: text.as_bytes().to_vec(),
            gap_ms,
            idle_ms,
            queued_at: std::time::Instant::now(),
        })
        .map_err(|_| (-32000, "serial writer is not running".to_string()))?;
        Ok(json!({ "written": text.len(), "queued": true }))
    }

    /// Returns chunks after `afterSeq` from the bounded receive buffer.
    pub fn read(&self, params: &Value) -> Result<Value, (i32, String)> {
        let session_id = session_param(params)?;
        let after_seq = params.get("afterSeq").and_then(Value::as_u64).unwrap_or(0);
        let max_chunks = params
            .get("maxChunks")
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(DEFAULT_READ_CHUNKS);
        let max_bytes = params
            .get("maxBytes")
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(DEFAULT_READ_BYTES);
        let sessions = self.sessions.lock().unwrap();
        let session = sessions
            .get(&session_id)
            .ok_or((-32001, format!("serial session {session_id} is not open")))?;
        let guard = session.buffer.lock().unwrap();
        Ok(guard.read(after_seq, max_chunks, max_bytes))
    }

    pub fn close(&mut self, params: &Value) -> Result<Value, (i32, String)> {
        let session_id = session_param(params)?;
        let removed = self.sessions.lock().unwrap().remove(&session_id);
        match removed {
            Some(mut session) => {
                session.stop.store(true, Ordering::Relaxed);
                // Dropping the sender wakes the writer queue; both threads use
                // short timeouts so close stays bounded.
                session.write_tx.take();
                if let Some(handle) = session.writer.take() {
                    let _ = handle.join();
                }
                if let Some(handle) = session.reader.take() {
                    let _ = handle.join();
                }
                Ok(json!({ "closed": true, "sessionId": session_id }))
            }
            None => Ok(json!({ "closed": false, "sessionId": session_id })),
        }
    }

    pub fn close_all(&mut self) {
        let ids: Vec<u64> = self.sessions.lock().unwrap().keys().copied().collect();
        for id in ids {
            let _ = self.close(&json!({ "sessionId": id }));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_writer(
    name: String,
    rx: Receiver<WriteRequest>,
    port: &mut Box<dyn SerialPort>,
    stop: Arc<AtomicBool>,
    buffer: Arc<Mutex<RingBuffer>>,
    out: Out,
    session_id: u64,
    last_rx_ms: Arc<AtomicU64>,
) {
    let mut last_tx_ms: u64 = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let request = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(request) => request,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Pace only back-to-back queued payloads. A single command after an idle
        // period must be written immediately; waiting for RX quiet here made a
        // normal click look like a 50-250 ms (or longer) send delay, and
        // continuous device logging could stretch every command to max_wait.
        let now0 = now_ms();
        let back_to_back = needs_write_pacing(last_tx_ms, now0, request.gap_ms);
        if back_to_back {
            let wait_started = std::time::Instant::now();
            let max_wait_ms = request.gap_ms.max(request.idle_ms).saturating_mul(4).clamp(150, 1500);
            loop {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let now = now_ms();
                let mut wait_ms = 0u64;
                let last_rx = last_rx_ms.load(Ordering::SeqCst);
                if request.idle_ms > 0 && last_rx > 0 {
                    let age = now.saturating_sub(last_rx);
                    if age < request.idle_ms {
                        wait_ms = wait_ms.max(request.idle_ms - age);
                    }
                }
                if request.gap_ms > 0 {
                    let age = now.saturating_sub(last_tx_ms);
                    if age < request.gap_ms {
                        wait_ms = wait_ms.max(request.gap_ms - age);
                    }
                }
                if wait_ms == 0 || wait_started.elapsed().as_millis() as u64 >= max_wait_ms {
                    break;
                }
                std::thread::sleep(Duration::from_millis(wait_ms.clamp(1, 15)));
            }
        }
        let queue_delay = request.queued_at.elapsed().as_millis() as u64;
        let write_started = std::time::Instant::now();
        // Do NOT call SerialPort::flush() here: on Windows it maps to
        // FlushFileBuffers(), which can block for seconds on some USB-serial
        // drivers (observed 3-5 s for a 12-byte command). WriteFile already
        // hands the bytes to the driver; other serial tools do the same.
        if let Err(error) = port.write_all(&request.text) {
            let reason = format!("serial write failed on {name}: {error}");
            stop.store(true, Ordering::Relaxed);
            if let Ok(mut guard) = buffer.lock() {
                guard.mark_closed(reason.clone());
            }
            let _ = out.send(notify_line(
                "serial.closed",
                json!({ "sessionId": session_id, "reason": reason }),
            ));
            break;
        }
        let write_ms = write_started.elapsed().as_millis() as u64;
        let total_delay = request.queued_at.elapsed().as_millis() as u64;
        if total_delay >= 100 {
            crate::diag::log(format!(
                "serial write delayed {total_delay} ms (queue/pace {queue_delay} ms, write {write_ms} ms, bytes {})",
                request.text.len()
            ));
        }
        last_tx_ms = now_ms();
    }
}

fn needs_write_pacing(last_tx_ms: u64, now_ms: u64, gap_ms: u64) -> bool {
    last_tx_ms != 0 && gap_ms > 0 && now_ms.saturating_sub(last_tx_ms) < gap_ms
}

fn session_param(params: &Value) -> Result<u64, (i32, String)> {
    params
        .get("sessionId")
        .and_then(Value::as_u64)
        .ok_or((-32602, "serial request needs 'sessionId'".to_string()))
}

/// Decodes a byte stream as UTF-8 across chunk boundaries without losing
/// multi-byte characters that a read split in half.
pub fn decode_utf8_stream(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
    pending.extend_from_slice(chunk);
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(text) => {
                out.push_str(text);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                if valid > 0 {
                    // SAFETY-free: `valid_up_to` guarantees the prefix is valid UTF-8.
                    out.push_str(std::str::from_utf8(&pending[..valid]).unwrap_or_default());
                }
                match error.error_len() {
                    Some(invalid) => {
                        out.push('\u{FFFD}');
                        pending.drain(..valid + invalid);
                    }
                    None => {
                        // Incomplete trailing sequence: keep it for the next chunk.
                        pending.drain(..valid);
                        if pending.len() > 4 {
                            out.push('\u{FFFD}');
                            pending.clear();
                        }
                        break;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        decode_utf8_stream, parse_data_bits, parse_flow_control, parse_parity, parse_stop_bits,
        port_json, text_param, RingBuffer,
    };
    use serde_json::json;

    #[test]
    fn passes_ascii_through() {
        let mut pending = Vec::new();
        assert_eq!(decode_utf8_stream(&mut pending, b"hello\r\n"), "hello\r\n");
        assert!(pending.is_empty());
    }

    #[test]
    fn joins_a_character_split_across_chunks() {
        let mut pending = Vec::new();
        let bytes = "中文\n".as_bytes();
        // First chunk ends after "中" plus the first byte of "文".
        assert_eq!(decode_utf8_stream(&mut pending, &bytes[..4]), "中");
        assert_eq!(pending, &[bytes[3]]);
        assert_eq!(decode_utf8_stream(&mut pending, &bytes[4..]), "文\n");
        assert!(pending.is_empty());
    }

    #[test]
    fn replaces_invalid_bytes() {
        let mut pending = Vec::new();
        let text = decode_utf8_stream(&mut pending, &[b'a', 0xFF, b'b']);
        assert_eq!(text, "a\u{FFFD}b");
    }

    #[test]
    fn ring_buffer_reads_by_sequence_without_losing_order() {
        let mut ring = RingBuffer::new(64 * 1024);
        ring.push("one\n".into());
        ring.push("two\n".into());
        ring.push("three\n".into());
        let page = ring.read(0, 2, 1024);
        assert_eq!(page["chunks"].as_array().unwrap().len(), 2);
        assert_eq!(page["nextSeq"], 2);
        assert_eq!(page["chunks"][0]["text"], "one\n");
        assert_eq!(page["chunks"][1]["text"], "two\n");
        let rest = ring.read(2, 8, 1024);
        assert_eq!(rest["chunks"].as_array().unwrap().len(), 1);
        assert_eq!(rest["chunks"][0]["seq"], 3);
        assert_eq!(rest["nextSeq"], 3);
        let empty = ring.read(3, 8, 1024);
        assert_eq!(empty["chunks"].as_array().unwrap().len(), 0);
        assert_eq!(empty["nextSeq"], 3);
    }

    #[test]
    fn ring_buffer_overflow_is_bounded_and_reported() {
        // RingBuffer::new clamps to a 64 KiB minimum, so exceed that.
        let mut ring = RingBuffer::new(16 * 1024);
        for i in 0..80 {
            ring.push(format!("{i:0>1023}\n"));
        }
        let page = ring.read(0, 512, 1024 * 1024);
        assert_eq!(page["overflow"], true);
        assert!(page["droppedBytes"].as_u64().unwrap() > 0);
        let chunks = page["chunks"].as_array().unwrap();
        assert!(!chunks.is_empty());
        // Newest chunk is retained, oldest chunks were dropped.
        assert!(chunks.last().unwrap()["text"].as_str().unwrap().trim_end().ends_with("79"));
        let first_seq = chunks[0]["seq"].as_u64().unwrap();
        assert!(first_seq > 1);
        let buffer_bytes: usize = chunks
            .iter()
            .map(|c| c["text"].as_str().unwrap().len())
            .sum();
        assert!(buffer_bytes <= 64 * 1024 + 1024);
    }

    #[test]
    fn only_back_to_back_writes_are_paced() {
        use super::needs_write_pacing;
        assert!(!needs_write_pacing(0, 1_000, 60), "first command must be immediate");
        assert!(needs_write_pacing(1_000, 1_020, 60), "rapid queued command waits");
        assert!(!needs_write_pacing(1_000, 1_100, 60), "idle command must be immediate");
        assert!(!needs_write_pacing(1_000, 1_020, 0), "zero gap disables pacing");
    }

    #[test]
    fn uninitialized_reader_advances_over_dropped_prefix() {
        let mut ring = RingBuffer::new(64 * 1024);
        ring.push("a".into());
        ring.push("b".into());
        // Simulate the reader starting after a gap: only oldest->newest matter.
        let page = ring.read(0, 1, 1024);
        assert_eq!(page["nextSeq"], 1);
    }

    #[test]
    fn includes_usb_metadata_in_port_list() {
        let usb = serialport::SerialPortInfo {
            port_name: "COM9".into(),
            port_type: serialport::SerialPortType::UsbPort(serialport::UsbPortInfo {
                vid: 0x1A86,
                pid: 0x7523,
                serial_number: Some("SN123".into()),
                manufacturer: Some("QinHeng".into()),
                product: Some("USB Serial".into()),
            }),
        };
        let value = port_json(usb);
        assert_eq!(value["port"], "COM9");
        assert_eq!(value["kind"], "usb");
        assert_eq!(value["vid"], 0x1A86);
        assert_eq!(value["pid"], 0x7523);
        assert_eq!(value["serialNumber"], "SN123");
        assert_eq!(value["manufacturer"], "QinHeng");
        assert_eq!(value["product"], "USB Serial");
        let unknown = serialport::SerialPortInfo {
            port_name: "COM1".into(),
            port_type: serialport::SerialPortType::Unknown,
        };
        let value = port_json(unknown);
        assert_eq!(value["port"], "COM1");
        assert_eq!(value["kind"], "unknown");
        assert!(value.get("vid").is_none());
    }

    #[test]
    fn parses_serial_line_options_and_rejects_invalid_values() {
        assert!(parse_data_bits(5).is_ok());
        assert!(parse_data_bits(8).is_ok());
        assert_eq!(parse_data_bits(4).unwrap_err().0, -32602);
        assert!(parse_parity("none").is_ok());
        assert!(parse_parity("EVEN").is_ok());
        assert!(parse_parity("odd").is_ok());
        assert_eq!(parse_parity("mark").unwrap_err().0, -32602);
        assert_eq!(parse_parity("space").unwrap_err().0, -32602);
        assert_eq!(parse_parity("bad").unwrap_err().0, -32602);
        assert!(parse_stop_bits("1").is_ok());
        assert!(parse_stop_bits("2").is_ok());
        assert_eq!(parse_stop_bits("1.5").unwrap_err().0, -32602);
        assert!(parse_flow_control("none").is_ok());
        assert!(parse_flow_control("software").is_ok());
        assert!(parse_flow_control("hardware").is_ok());
        assert_eq!(parse_flow_control("bad").unwrap_err().0, -32602);
        let params = json!({ "stopBits": 2, "flowControl": "RTSCTS", "parity": "Odd" });
        assert_eq!(text_param(&params, &["stopBits", "stop_bits"]), "2");
        assert_eq!(text_param(&params, &["flowControl"]), "RTSCTS");
        assert_eq!(text_param(&params, &["parity"]), "Odd");
    }

    #[test]
    fn simulated_high_throughput_serial_ring_stays_bounded_and_ordered() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        use std::thread;

        let ring = Arc::new(Mutex::new(RingBuffer::new(64 * 1024)));
        let done = Arc::new(AtomicBool::new(false));
        let producer = {
            let ring = ring.clone();
            let done = done.clone();
            thread::spawn(move || {
                for index in 0..4000 {
                    ring.lock()
                        .unwrap()
                        .push(format!("chunk-{index:05}-{}\n", "x".repeat(256)));
                }
                done.store(true, Ordering::SeqCst);
            })
        };
        let mut cursor = 0u64;
        let mut chunks_seen = 0usize;
        let mut last_seq = 0u64;
        loop {
            let page = {
                let guard = ring.lock().unwrap();
                guard.read(cursor, 128, 64 * 1024)
            };
            let chunks = page["chunks"].as_array().unwrap();
            for chunk in chunks {
                let seq = chunk["seq"].as_u64().unwrap();
                assert!(seq > last_seq, "sequence must never repeat or go backwards");
                let text = chunk["text"].as_str().unwrap();
                assert!(text.starts_with("chunk-"), "unexpected chunk text: {text}");
                assert!(text.ends_with('\n'));
                last_seq = seq;
                cursor = seq;
                chunks_seen += 1;
            }
            if chunks.is_empty() && done.load(Ordering::SeqCst) {
                break;
            }
            if chunks.is_empty() {
                thread::yield_now();
            }
        }
        producer.join().unwrap();
        let final_page = ring.lock().unwrap().read(cursor, 128, 64 * 1024);
        assert_eq!(final_page["chunks"].as_array().unwrap().len(), 0);
        assert!(chunks_seen > 0);
        assert!(chunks_seen <= 4000);
        assert!(
            final_page["droppedBytes"].as_u64().unwrap_or(0) > 0,
            "64 KiB ring should overflow under 4000 x ~270 B chunks"
        );
        assert_eq!(final_page["overflow"], true);
    }
}
