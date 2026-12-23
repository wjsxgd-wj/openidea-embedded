use crate::jobs::{notify_line, Out};
use serde_json::{json, Value};
use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

struct Session {
    port: Mutex<Box<dyn SerialPort>>,
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
    #[allow(dead_code)]
    name: String,
    #[allow(dead_code)]
    baud: u32,
}

/// Serial ports opened by the Agent. Each open port owns a reader thread that
/// forwards received text to the plugin as `serial.data` notifications.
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
                let list: Vec<Value> = ports
                    .into_iter()
                    .map(|p| {
                        let kind = match p.port_type {
                            serialport::SerialPortType::UsbPort(_) => "usb",
                            serialport::SerialPortType::PciPort => "pci",
                            serialport::SerialPortType::BluetoothPort => "bluetooth",
                            serialport::SerialPortType::Unknown => "unknown",
                        };
                        json!({ "port": p.port_name, "kind": kind })
                    })
                    .collect();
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

        let port = serialport::new(&name, baud)
            .timeout(Duration::from_millis(100))
            .data_bits(DataBits::Eight)
            .parity(Parity::None)
            .stop_bits(StopBits::One)
            .flow_control(FlowControl::None)
            .open()
            .map_err(|error| (-32000, format!("cannot open {name} at {baud}: {error}")))?;
        let mut reader = port
            .try_clone()
            .map_err(|error| (-32000, format!("cannot clone {name}: {error}")))?;

        self.next_id += 1;
        let session_id = self.next_id;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_reader = stop.clone();
        let out_reader = out.clone();
        let thread_name = name.clone();
        let reader_thread = std::thread::Builder::new()
            .name(format!("serial-{name}"))
            .spawn(move || {
                let mut buf = [0u8; 1024];
                let mut pending: Vec<u8> = Vec::new();
                loop {
                    if stop_reader.load(Ordering::Relaxed) {
                        break;
                    }
                    match reader.read(&mut buf) {
                        Ok(0) => continue,
                        Ok(n) => {
                            let text = decode_utf8_stream(&mut pending, &buf[..n]);
                            if !text.is_empty() {
                                let _ = out_reader.send(notify_line(
                                    "serial.data",
                                    json!({ "sessionId": session_id, "text": text }),
                                ));
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => continue,
                        Err(error) => {
                            let _ = out_reader.send(notify_line(
                                "serial.closed",
                                json!({ "sessionId": session_id, "reason": error.to_string() }),
                            ));
                            break;
                        }
                    }
                }
            })
            .map_err(|error| (-32000, format!("cannot start reader thread for {thread_name}: {error}")))?;

        self.sessions.lock().unwrap().insert(
            session_id,
            Session { port: Mutex::new(port), stop, reader: Some(reader_thread), name: name.clone(), baud },
        );
        Ok(json!({ "sessionId": session_id, "port": name, "baud": baud }))
    }

    pub fn write(&self, params: &Value) -> Result<Value, (i32, String)> {
        let session_id = session_param(params)?;
        let text = params.get("text").and_then(Value::as_str).unwrap_or("");
        let sessions = self.sessions.lock().unwrap();
        let session = sessions
            .get(&session_id)
            .ok_or((-32001, format!("serial session {session_id} is not open")))?;
        let mut port = session.port.lock().unwrap();
        port.write_all(text.as_bytes()).map_err(|error| (-32000, format!("serial write failed: {error}")))?;
        port.flush().map_err(|error| (-32000, format!("serial flush failed: {error}")))?;
        Ok(json!({ "written": text.len() }))
    }

    pub fn close(&mut self, params: &Value) -> Result<Value, (i32, String)> {
        let session_id = session_param(params)?;
        let removed = self.sessions.lock().unwrap().remove(&session_id);
        match removed {
            Some(mut session) => {
                session.stop.store(true, Ordering::Relaxed);
                if let Some(handle) = session.reader.take() {
                    let _ = handle.join();
                }
                drop(session.port);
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
    use super::decode_utf8_stream;

    #[test]
    fn passes_ascii_through() {
        let mut pending = Vec::new();
        assert_eq!(decode_utf8_stream(&mut pending, b"hello\r\n"), "hello\r\n");
        assert!(pending.is_empty());
    }

    #[test]
    fn joins_a_character_split_across_chunks() {
        let mut pending = Vec::new();
        let bytes = "温度\n".as_bytes();
        // First chunk ends after "温" plus the first byte of "度".
        assert_eq!(decode_utf8_stream(&mut pending, &bytes[..4]), "温");
        assert_eq!(pending, &[bytes[3]]);
        assert_eq!(decode_utf8_stream(&mut pending, &bytes[4..]), "度\n");
        assert!(pending.is_empty());
    }

    #[test]
    fn replaces_invalid_bytes() {
        let mut pending = Vec::new();
        let text = decode_utf8_stream(&mut pending, &[b'a', 0xFF, b'b']);
        assert_eq!(text, "a\u{FFFD}b");
    }
}
