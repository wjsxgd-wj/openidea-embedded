use openidea_plugin::{
    host::{self, Command},
    register_plugin, Error, Invocation, Plugin,
    views::{Body, Button, View, ViewEvent, Viewport, Views},
};
use serde_json::{json, Value};

/// Must match the `process:<program>` capability in plugin.toml. The user pins
/// the real executable (openidea-embedded-agent.exe) in Settings -> Plugins.
const AGENT_PROGRAM: &str = "openidea-embedded-agent";

#[derive(Default)]
struct EmbeddedPlugin {
    last_action: String,
    toolchain: Option<Value>,
    agent_info: Option<Value>,
}

/// Extracts the JSON-RPC `result` from the Agent's stdout (one response per line).
fn parse_agent_stdout(stdout: &str) -> Result<Value, String> {
    let line = stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .ok_or_else(|| "Agent produced no output".to_string())?;
    let response: Value =
        serde_json::from_str(line).map_err(|error| format!("Agent returned invalid JSON: {error}"))?;
    if let Some(error) = response.get("error") {
        let message = error.get("message").and_then(Value::as_str).unwrap_or("unknown error");
        return Err(format!("Agent error: {message}"));
    }
    Ok(response.get("result").cloned().unwrap_or(Value::Null))
}

/// Sends one JSON-RPC request to the Agent, closes its stdin so it exits, and
/// parses its one-line response.
fn call_agent(method: &str, ctx: &Invocation) -> Result<Value, String> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": {},
    })
    .to_string();
    let stdin = format!("{request}\n");
    let output = host::run_command(&Command::new(AGENT_PROGRAM), ctx.project().as_ref(), Some(&stdin))
        .map_err(|error| format!("Cannot run {AGENT_PROGRAM}: {error}"))?;
    match output.status {
        Some(0) => parse_agent_stdout(&output.stdout),
        Some(code) => Err(format!(
            "{AGENT_PROGRAM} exited with code {code}: {}",
            output.stderr.trim()
        )),
        None => Err(format!(
            "{AGENT_PROGRAM} was terminated by a signal: {}",
            output.stderr.trim()
        )),
    }
}

impl EmbeddedPlugin {
    /// Runs `method` on the Agent, remembers the outcome and posts a JSON reply
    /// to the web view that asked for it.
    fn run_agent_and_reply(&mut self, view: &str, method: &str, ctx: &Invocation) {
        let reply = match call_agent(method, ctx) {
            Ok(result) => {
                match method {
                    "toolchain.detect" => self.toolchain = Some(result.clone()),
                    "system.ping" | "system.info" => self.agent_info = Some(result.clone()),
                    _ => {}
                }
                self.last_action = format!("{method}: ok");
                json!({ "ok": true, "method": method, "result": result })
            }
            Err(error) => {
                self.last_action = format!("{method}: {error}");
                json!({ "ok": false, "method": method, "error": error })
            }
        };
        let _ = host::post_view_message(view, &reply.to_string());
    }

    fn project_summary(&self) -> String {
        let mut lines = vec![
            "OpenIDEA Embedded".to_string(),
            String::new(),
            format!("Agent: invoked on demand as `{AGENT_PROGRAM}`"),
        ];
        match &self.toolchain {
            Some(result) => lines.push(format!(
                "Toolchain:\n{}",
                serde_json::to_string_pretty(result).unwrap_or_default()
            )),
            None => lines.push("Toolchain: not checked".to_string()),
        }
        if let Some(info) = &self.agent_info {
            lines.push(format!(
                "Agent info:\n{}",
                serde_json::to_string_pretty(info).unwrap_or_default()
            ));
        }
        lines.join("\n")
    }
}

impl Plugin for EmbeddedPlugin {
    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "embedded.agent.ping" => match call_agent("system.ping", ctx) {
                Ok(result) => {
                    let protocol =
                        result.get("protocolVersion").and_then(Value::as_str).unwrap_or("?").to_owned();
                    let agent = result.get("agent").and_then(Value::as_str).unwrap_or(AGENT_PROGRAM).to_owned();
                    let message = format!("Agent OK: {agent} (protocol {protocol})");
                    self.agent_info = Some(result);
                    self.last_action = message.clone();
                    Ok(Some(message))
                }
                Err(error) => {
                    self.last_action = error.clone();
                    Err(Error::Failed(error))
                }
            },
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }
}

impl Views for EmbeddedPlugin {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        // The manifest declares these views with `web = ...`, so the IDE shows the
        // HTML pages. This stays as a fallback for hosts that render natively.
        let result = match view {
            "embedded.project" => {
                let summary = self.project_summary();
                let status = self.last_action.clone();
                View::new(Body::Message(summary))
                    .button(Button::new("refresh", "Refresh").icon("refresh"))
                    .status(&status)
            }

            "embedded.build" => View::new(Body::Message(
                "Build\n\nCMake configure/build awaits the next increment.".into(),
            ))
            .status("Waiting for project"),

            "embedded.debug" => View::new(Body::Message(
                "Debug\n\nJ-Link GDB Server + ARM GDB/GDB-MI integration is planned.".into(),
            ))
            .status("Not connected"),

            "embedded.serial" => View::new(Body::Message(
                "Serial\n\nLocal serial enumeration and terminal I/O are planned.".into(),
            ))
            .status("Not connected"),

            _ => View::message("Unknown Embedded view"),
        };
        Ok(result)
    }

    fn handle(
        &mut self,
        view: &str,
        event: ViewEvent,
        ctx: &Invocation,
    ) -> Result<(), Error> {
        match event {
            ViewEvent::Button(id) if id == "refresh" => {
                self.run_agent_and_reply(view, "toolchain.detect", ctx);
            }
            ViewEvent::Message(text) => {
                let op = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|value| value.get("op").and_then(Value::as_str).map(str::to_owned));
                match op.as_deref() {
                    Some("toolchain.detect") => self.run_agent_and_reply(view, "toolchain.detect", ctx),
                    Some("system.ping") => self.run_agent_and_reply(view, "system.ping", ctx),
                    Some(other) => {
                        let reply = json!({ "ok": false, "error": format!("Unsupported operation: {other}") });
                        let _ = host::post_view_message(view, &reply.to_string());
                    }
                    None => {
                        let reply = json!({
                            "ok": false,
                            "error": "Malformed message: expected JSON with an \"op\" field",
                        });
                        let _ = host::post_view_message(view, &reply.to_string());
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

register_plugin!(EmbeddedPlugin, views);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::{mock::MockHost, ProcessOutput};

    const CAPS: &[&str] = &["process:openidea-embedded-agent"];
    const PING_REPLY: &str =
        r#"{"jsonrpc":"2.0","id":1,"result":{"ok":true,"protocolVersion":"1.0","agent":"openidea-embedded-agent"}}"#;
    const DETECT_REPLY: &str =
        r#"{"jsonrpc":"2.0","id":1,"result":{"armGcc":{"available":true,"program":"arm-none-eabi-gcc","version":"gcc 14"},"cmake":{"available":true,"program":"cmake.exe","version":"cmake 4"},"ninja":{"available":true,"program":"ninja.exe","version":"1.12"},"ready":true}}"#;

    fn host_with_agent(stdout: &'static str) -> MockHost {
        let host = MockHost::install().with_capabilities(CAPS);
        host.on_process(AGENT_PROGRAM, move |_args, _stdin| {
            Ok(ProcessOutput { status: Some(0), stdout: stdout.into(), stderr: String::new() })
        });
        host
    }

    #[test]
    fn parses_a_successful_response() {
        let value = parse_agent_stdout(PING_REPLY).unwrap();
        assert_eq!(value["protocolVersion"], "1.0");
    }

    #[test]
    fn parses_an_rpc_error() {
        let error = parse_agent_stdout(
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found: x"}}"#,
        )
        .unwrap_err();
        assert!(error.contains("Method not found: x"), "{error}");
    }

    #[test]
    fn rejects_empty_or_invalid_output() {
        assert!(parse_agent_stdout("  \n").unwrap_err().contains("no output"));
        assert!(parse_agent_stdout("not json").unwrap_err().contains("invalid JSON"));
    }

    #[test]
    fn detect_message_runs_the_agent_and_replies_to_the_view() {
        let host = host_with_agent(DETECT_REPLY);
        let mut plugin = EmbeddedPlugin::default();
        plugin
            .handle(
                "embedded.project",
                ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into()),
                &host.invocation(),
            )
            .unwrap();

        let runs = host.process_runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].program, AGENT_PROGRAM);

        let messages = host.view_messages();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].0, "embedded.project");
        let reply: Value = serde_json::from_str(&messages[0].1).unwrap();
        assert_eq!(reply["ok"], true);
        assert_eq!(reply["result"]["ready"], true);
        assert_eq!(reply["result"]["armGcc"]["available"], true);
        assert_eq!(plugin.toolchain.as_ref().unwrap()["ready"], true);
    }

    #[test]
    fn missing_capability_is_reported_to_the_view() {
        let host = MockHost::install().with_capabilities(&[]);
        let mut plugin = EmbeddedPlugin::default();
        plugin
            .handle(
                "embedded.project",
                ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into()),
                &host.invocation(),
            )
            .unwrap();
        let messages = host.view_messages();
        let reply: Value = serde_json::from_str(&messages[0].1).unwrap();
        assert_eq!(reply["ok"], false);
        assert!(reply["error"].as_str().unwrap().contains("process:openidea-embedded-agent"), "{reply}");
        assert!(host.process_runs().is_empty());
    }

    #[test]
    fn agent_failure_is_reported_to_the_view() {
        let host = MockHost::install().with_capabilities(CAPS);
        host.on_process(AGENT_PROGRAM, |_args, _stdin| {
            Ok(ProcessOutput { status: Some(2), stdout: String::new(), stderr: "boom".into() })
        });
        let mut plugin = EmbeddedPlugin::default();
        plugin
            .handle(
                "embedded.project",
                ViewEvent::Message(r#"{"op":"toolchain.detect"}"#.into()),
                &host.invocation(),
            )
            .unwrap();
        let reply: Value = serde_json::from_str(&host.view_messages()[0].1).unwrap();
        assert_eq!(reply["ok"], false);
        assert!(reply["error"].as_str().unwrap().contains("exited with code 2: boom"), "{reply}");
    }

    #[test]
    fn unknown_operation_gets_an_error_reply() {
        let host = MockHost::install();
        let mut plugin = EmbeddedPlugin::default();
        plugin
            .handle(
                "embedded.project",
                ViewEvent::Message(r#"{"op":"flash"}"#.into()),
                &host.invocation(),
            )
            .unwrap();
        let reply: Value = serde_json::from_str(&host.view_messages()[0].1).unwrap();
        assert_eq!(reply["ok"], false);
        assert!(reply["error"].as_str().unwrap().contains("flash"));
        assert!(host.process_runs().is_empty());
    }

    #[test]
    fn ping_command_returns_agent_protocol_status() {
        let host = host_with_agent(PING_REPLY);
        let mut plugin = EmbeddedPlugin::default();
        let result = plugin.run_command("embedded.agent.ping", &host.invocation(), None).unwrap();
        assert_eq!(result.as_deref(), Some("Agent OK: openidea-embedded-agent (protocol 1.0)"));
    }
}
