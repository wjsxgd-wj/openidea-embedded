//! Serial framing helpers and SessionState serial operations (split from lib.rs).

use super::*;

/// Compact serial framing label shown next to the connection status, for
/// example `8N1`, `7E1`, or `8N1 RTS/CTS`.
pub(crate) fn serial_framing_label(config: &ProjectConfig) -> String {
    let parity = match config.serial_parity.as_str() {
        "even" => "E",
        "odd" => "O",
        _ => "N",
    };
    let base = format!("{}{}{}", config.serial_data_bits, parity, config.serial_stop_bits);
    match config.serial_flow_control.as_str() {
        "software" => format!("{base} XON/XOFF"),
        "hardware" => format!("{base} RTS/CTS"),
        _ => base,
    }
}

/// Applies optional serial line settings from a `serial.connect` message to
/// the stored config. Missing keys keep the existing config value.
pub(crate) fn apply_serial_connect_overrides(config: &mut ProjectConfig, message: &Value) {
    let text_param = |keys: &[&str]| -> Option<String> {
        keys.iter().find_map(|key| {
            message.get(*key).and_then(|value| match value {
                Value::String(text) => Some(text.trim().to_string()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
        })
    };
    if let Some(bits) = message
        .get("dataBits")
        .or_else(|| message.get("data_bits"))
        .and_then(Value::as_u64)
    {
        config.serial_data_bits = bits.min(u8::MAX as u64) as u8;
    }
    if let Some(parity) = text_param(&["parity"]) {
        config.serial_parity = parity;
    }
    if let Some(stop_bits) = text_param(&["stopBits", "stop_bits"]) {
        config.serial_stop_bits = stop_bits;
    }
    if let Some(flow_control) = text_param(&["flowControl", "flow_control"]) {
        config.serial_flow_control = flow_control;
    }
    if let Some(dtr) = message.get("dtr").and_then(Value::as_bool) {
        config.serial_dtr = dtr;
    }
    if let Some(rts) = message.get("rts").and_then(Value::as_bool) {
        config.serial_rts = rts;
    }
}

pub(crate) fn serial_open_params(config: &ProjectConfig, port: &str) -> Value {
    json!({
        "port": port,
        "baud": config.serial_baud,
        "dataBits": config.serial_data_bits,
        "parity": config.serial_parity,
        "stopBits": config.serial_stop_bits,
        "flowControl": config.serial_flow_control,
        "dtr": config.serial_dtr,
        "rts": config.serial_rts,
    })
}

impl SessionState {
    pub(crate) fn request_serial_list(&mut self) -> Result<(), String> {
        self.agent_request("serial.list", json!({}), Pending::SerialList)
    }

    pub(crate) fn check_serial_connect_timeout(&mut self) {
        if !self.serial_connecting {
            return;
        }
        let Some(started) = self.serial_connect_started else { return };
        if started.elapsed().as_secs() < 6 {
            return;
        }
        self.serial_connecting = false;
        self.serial_connect_started = None;
        self.serial_connect_timed_out = true;
        post(&json!({
            "type": "serialStatus",
            "connected": false,
            "error": "Serial connection timed out after 6 seconds.",
        }));
        post_error("serial.connect", "Serial connection timed out after 6 seconds. Check the port and try again.");
    }

    pub(crate) fn op_serial_connect(&mut self, message: &Value) {
        if self.serial_connecting {
            return;
        }
        if self.serial_session.is_some() {
            post(&json!({
                "type": "serialStatus", "connected": true, "error": "Already connected; disconnect first.",
            }));
            return;
        }
        let Some(mut config) = self.config.clone() else {
            post_error("serial.connect", "Configuration is not loaded yet");
            return;
        };
        let port = message
            .get("port")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| config.serial_port.clone());
        let baud = message
            .get("baud")
            .and_then(Value::as_u64)
            .map(|b| b as u32)
            .unwrap_or(config.serial_baud);
        if port.is_empty() {
            post(&json!({
                "type": "serialStatus", "connected": false, "error": "Select a serial port first.",
            }));
            return;
        }
        config.serial_port = port.clone();
        config.serial_baud = baud;
        apply_serial_connect_overrides(&mut config, message);
        let config = sanitize(config);
        self.config = Some(config.clone());
        self.save_config();
        post(&json!({ "type": "config", "config": config }));
        let framing = serial_framing_label(&config);
        let pending = Pending::SerialOpen {
            port: port.clone(),
            baud: config.serial_baud,
            framing,
        };
        self.serial_connecting = true;
        self.serial_connect_timed_out = false;
        self.serial_connect_started = Some(Instant::now());
        self.serial_after_seq = 0;
        self.serial_read_pending = false;
        self.serial_overflow_reported = 0;
        let open_params = serial_open_params(&config, &port);
        if let Err(error) = self.agent_request("serial.open", open_params, pending) {
            self.serial_connecting = false;
            self.serial_connect_started = None;
            post_error("serial.connect", &error);
        }
    }

    pub(crate) fn op_serial_disconnect(&mut self) {
        let Some(session_id) = self.serial_session else {
            post(&json!({ "type": "serialStatus", "connected": false }));
            return;
        };
        self.serial_read_pending = false;
        if let Err(error) = self.agent_request(
            "serial.close",
            json!({ "sessionId": session_id }),
            Pending::SerialClose { session_id },
        ) {
            post_error("serial.disconnect", &error);
        }
    }

    pub(crate) fn op_serial_send(&mut self, message: &Value) {
        self.serial_send_started = Some(Instant::now());
        let Some(session_id) = self.serial_session else {
            post(&json!({
                "type": "serialStatus", "connected": false, "error": "Not connected to a serial port.",
            }));
            return;
        };
        let text = message.get("text").and_then(Value::as_str).unwrap_or("");
        // Quick commands carry their own terminator; the send box uses the configured one.
        let ending: String = match message.get("ending").and_then(Value::as_str) {
            Some("CRLF") => "\r\n".into(),
            Some("LF") => "\n".into(),
            Some("NONE") => String::new(),
            _ => self.config.as_ref().map(|c| c.serial_line_ending.clone()).unwrap_or_else(|| "\r\n".into()),
        };
        let payload = format!("{text}{ending}");
        let (gap_ms, idle_ms) = self
            .config
            .as_ref()
            .map(|c| (c.serial_command_gap_ms, c.serial_idle_ms))
            .unwrap_or((60, 50));
        if let Err(error) = self.agent_request(
            "serial.write",
            json!({ "sessionId": session_id, "text": payload, "gapMs": gap_ms, "idleMs": idle_ms }),
            Pending::SerialWrite,
        ) {
            post_error("serial.send", &error);
        }
    }

    pub(crate) fn request_serial_read(&mut self, arm: bool) -> Result<(), String> {
        let Some(session_id) = self.serial_session else { return Ok(()) };
        if self.serial_read_pending {
            return Ok(());
        }
        self.serial_read_pending = true;
        if let Err(error) = self.agent_request_with_arm(
            "serial.read",
            json!({
                "sessionId": session_id,
                "afterSeq": self.serial_after_seq,
                "maxChunks": 64,
                "maxBytes": 65536,
            }),
            Pending::SerialRead,
            arm,
        ) {
            self.serial_read_pending = false;
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn handle_serial_chunk(&mut self, text: &str, ts: Option<u64>) {
        if text.is_empty() {
            return;
        }
        if let Some(agent_ms) = ts {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(agent_ms);
            let lag = now_ms.saturating_sub(agent_ms);
            if lag > 300 {
                host::log(
                    LogLevel::Warn,
                    &format!("openidea-embedded: serial RX drain lag {lag} ms (agent ts {agent_ms})"),
                );
            }
        }
        if let Some(started) = self.serial_send_started.take() {
            host::log(
                LogLevel::Info,
                &format!(
                    "openidea-embedded: serial first reply {} ms",
                    started.elapsed().as_millis()
                ),
            );
        }
        push_capped(&mut self.serial_log, text, SERIAL_LOG_CAP);
        // The native Output tab is plain text: strip colour codes, keeping
        // a split escape sequence for the next chunk.
        self.output_pending.push_str(text);
        let clean = strip_ansi_stream(&mut self.output_pending);
        if !clean.is_empty() {
            let _ = host::output_append(OUTPUT_CHANNEL, &clean);
        }
        // The page receives raw text (and optionally the Agent RX timestamp).
        post(&json!({ "type": "serial", "text": text, "ts": ts }));
    }

    pub(crate) fn on_serial_read(&mut self, result: Value) {
        if let Some(next_seq) = result["nextSeq"].as_u64() {
            if next_seq > self.serial_after_seq {
                self.serial_after_seq = next_seq;
            }
        }
        let dropped = result["droppedBytes"].as_u64().unwrap_or(0);
        if dropped > self.serial_overflow_reported {
            let lost = dropped - self.serial_overflow_reported;
            self.serial_overflow_reported = dropped;
            post(&json!({
                "type": "notice",
                "message": format!("Serial receive buffer overflow: {lost} bytes were dropped before they could be displayed."),
            }));
        }
        if let Some(chunks) = result["chunks"].as_array() {
            for chunk in chunks {
                let text = chunk["text"].as_str().unwrap_or("");
                let ts = chunk["ts"].as_u64();
                self.handle_serial_chunk(text, ts);
            }
        }
        if result["closed"].as_bool() == Some(true) && self.serial_session.is_some() {
            let reason = result["closedReason"].as_str().unwrap_or("serial port closed");
            self.serial_session = None;
            self.serial_read_pending = false;
            post(&json!({
                "type": "serialStatus",
                "connected": false,
                "error": reason,
            }));
        }
    }
}
