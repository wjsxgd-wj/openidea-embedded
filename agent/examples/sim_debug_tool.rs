//! Hardware-free fake debugger tool for `scripts/stress_agent.py sim-debug`.
//!
//! It impersonates probe-rs (`gdb` and native `download`), SEGGER
//! JLinkGDBServerCL, and `arm-none-eabi-gdb -i=mi`, selected by the command
//! line shape that the Agent uses for each process. It never touches USB,
//! probes, serial ports or real targets.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

/// When `SIM_DEBUG_PID_DIR` is set by `scripts/stress_agent.py`, record this
/// process id so the stress harness can verify no helper process is left after
/// `debug.stop` (without depending on TIME_WAIT-sensitive port rebinding).
fn record_pid(label: &str) {
    if let Ok(dir) = std::env::var("SIM_DEBUG_PID_DIR") {
        if !dir.trim().is_empty() {
            let path = std::path::Path::new(dir.trim()).join(format!("{label}.pid"));
            let _ = std::fs::write(path, std::process::id().to_string());
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let first = args.get(1).map(String::as_str).unwrap_or("");
    let result = if first == "download" || args.iter().any(|arg| arg == "download") {
        // probe-rs native pre-flash invocation.
        println!("Simulated probe-rs download complete");
        let _ = std::io::stdout().flush();
        Ok(())
    } else if first == "-i=mi" || args.iter().any(|arg| arg == "-i=mi") {
        fake_gdb()
    } else if first == "gdb" {
        fake_probe_rs_server(&args)
    } else if args.iter().any(|arg| arg == "-LocalhostOnly")
        || args.iter().any(|arg| arg == "-device")
    {
        fake_jlink_server(&args)
    } else {
        Err(format!("unknown simulated tool invocation: {args:?}"))
    };
    if let Err(error) = result {
        eprintln!("sim_debug_tool: {error}");
        std::process::exit(1);
    }
}

fn fake_probe_rs_server(args: &[String]) -> Result<(), String> {
    let address = args
        .windows(2)
        .find(|pair| pair[0] == "--gdb-connection-string")
        .map(|pair| pair[1].clone())
        .unwrap_or_else(|| "127.0.0.1:2331".into());
    let port = address.rsplit(':').next().unwrap_or("2331");
    record_pid(&format!("probe-rs-{port}"));
    // probe-rs readiness is detected from this startup line; the Agent must
    // not open a throwaway TCP connection because probe-rs treats the first
    // accepted connection as the real GDB client.
    println!("Firing up GDB stub for simulated cores at [{address}]");
    let _ = std::io::stdout().flush();
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

fn fake_jlink_server(args: &[String]) -> Result<(), String> {
    let port = args
        .windows(2)
        .find(|pair| pair[0] == "-port")
        .and_then(|pair| pair[1].parse::<u16>().ok())
        .unwrap_or(2331);
    record_pid(&format!("jlink-{port}"));
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|error| format!("cannot bind simulated J-Link server on 127.0.0.1:{port}: {error}"))?;
    println!("JLinkGDBServerCL (simulated) listening on 127.0.0.1:{port}");
    let _ = std::io::stdout().flush();
    for stream in listener.incoming() {
        // The Agent's readiness probe connects once; J-Link accepts further
        // connections, so keep accepting and drop them harmlessly.
        drop(stream);
    }
    Ok(())
}

fn mi_response(token: &str, body: &str) -> String {
    format!("{token}{body}")
}

fn stopped_record(reason: &str) -> String {
    format!(
        "*stopped,reason=\"{reason}\",frame={{addr=\"0x08000100\",func=\"main\",args=[],file=\"main.c\",fullname=\"C:/demo/main.c\",line=\"42\"}},thread-id=\"1\",stopped-threads=\"all\""
    )
}

fn fake_gdb() -> Result<(), String> {
    record_pid("gdb");
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let reader = BufReader::new(stdin.lock());
    for line in reader.lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        let command = line.trim();
        if command.is_empty() {
            continue;
        }
        let dash = command.find('-');
        let (token, body) = match dash {
            Some(index) if index > 0 && command[..index].chars().all(|ch| ch.is_ascii_digit()) => {
                (&command[..index], &command[index..])
            }
            Some(_) => ("", command),
            None => ("", command),
        };
        let response = if body.starts_with("-gdb-exit") {
            writeln!(out, "{}^exit", token).ok();
            let _ = out.flush();
            break;
        } else if body.starts_with("-stack-list-frames") {
            mi_response(
                token,
                "^done,stack=[frame={level=\"0\",addr=\"0x08000100\",func=\"main\",file=\"main.c\",fullname=\"C:/demo/main.c\",line=\"42\"},frame={level=\"1\",addr=\"0x08000200\",func=\"Reset_Handler\",file=\"startup.c\",line=\"10\"}]",
            )
        } else if body.starts_with("-stack-list-variables") {
            mi_response(token, "^done,variables=[{name=\"count\",value=\"3\"}]")
        } else if body.starts_with("-data-list-register-names") {
            let names: Vec<String> = (0..16).map(|index| format!("\"reg{index}\"")).collect();
            mi_response(token, &format!("^done,register-names=[{}]", names.join(",")))
        } else if body.starts_with("-data-list-register-values") {
            mi_response(
                token,
                "^done,register-values=[{number=\"0\",value=\"0x0\"},{number=\"15\",value=\"0x20001000\"}]",
            )
        } else if body.starts_with("-break-list") {
            mi_response(
                token,
                "^done,BreakpointTable={nr_rows=\"1\",nr_cols=\"6\",hdr=[],body=[bkpt={number=\"1\",type=\"breakpoint\",disp=\"keep\",enabled=\"y\",addr=\"0x08000100\",func=\"main\",file=\"main.c\",line=\"42\",times=\"0\"}]}",
            )
        } else if body.starts_with("-break-insert") {
            mi_response(
                token,
                "^done,bkpt={number=\"1\",type=\"breakpoint\",disp=\"keep\",enabled=\"y\",addr=\"0x08000100\",func=\"main\",file=\"main.c\",line=\"42\",times=\"0\"}",
            )
        } else if body.starts_with("-exec-continue") {
            // Stay running until the Agent sends -exec-interrupt so the Halt
            // path and running-state guards are exercised.
            format!("{}^running", token)
        } else if body.starts_with("-exec-interrupt") {
            format!("{}\n{}", stopped_record("signal-received"), mi_response(token, "^done"))
        } else if body.starts_with("-exec-next")
            || body.starts_with("-exec-step")
            || body.starts_with("-exec-finish")
        {
            format!("{}\n{}", stopped_record("end-stepping-range"), mi_response(token, "^done"))
        } else if body.starts_with("-data-evaluate-expression") {
            mi_response(token, "^done,value=\"0\"")
        } else if body.starts_with("-data-read-memory-bytes") {
            mi_response(
                token,
                "^done,memory=[{begin=\"0x20000000\",offset=\"0x00000000\",end=\"0x20000004\",contents=\"010203ff\"}]",
            )
        } else if body.starts_with("-data-disassemble") {
            mi_response(
                token,
                "^done,asm_insns=[{address=\"0x08000000\",func-name=\"Reset_Handler\",offset=\"0x0\",instruction=\"ldr r0, [pc, #8]\"},{address=\"0x08000002\",func-name=\"Reset_Handler\",offset=\"0x2\",instruction=\"bx lr\"}]",
            )
        } else {
            mi_response(token, "^done")
        };
        if writeln!(out, "{response}").is_err() {
            break;
        }
        let _ = out.flush();
    }
    Ok(())
}
