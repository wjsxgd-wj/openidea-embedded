#!/usr/bin/env python3
"""JSON-RPC stress harness for openidea-embedded-agent.

Hardware modes (debug-cycle, serial-soak) are opt-in and must only be run after
the user explicitly approves using the probe/debugger and target project.

Examples (hardware-free):
  python scripts/stress_agent.py basic --agent target/debug/openidea-embedded-agent.exe
  python scripts/stress_agent.py sim-debug --agent ... --helper target/debug/examples/sim_debug_tool[.exe]
  python scripts/stress_agent.py job-cancel --agent ... --cycles 2

Hardware, only with explicit approval:
  python scripts/stress_agent.py debug-cycle --agent ... --backend jlink \
      --elf path/to/app.elf --device STM32F407VG --cycles 50
"""
from __future__ import annotations

import argparse
import json
import os
import queue
import re
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path


class AgentProcess:
    def __init__(self, program: str, cwd: str):
        # Resolve before switching the child working directory to the test project.
        program = str(Path(program).resolve())
        self.proc = subprocess.Popen(
            [program],
            cwd=cwd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        self.next_id = 0
        self.responses: dict[int, dict] = {}
        self.notifications: queue.Queue[dict] = queue.Queue()
        self.lock = threading.Condition()
        self._closed = False
        self._reader = threading.Thread(target=self._read_loop, daemon=True)
        self._reader.start()
        self._stderr = threading.Thread(target=self._drain_stderr, daemon=True)
        self._stderr.start()
        self.stderr_tail: list[str] = []

    def _drain_stderr(self) -> None:
        assert self.proc.stderr is not None
        for line in self.proc.stderr:
            self.stderr_tail.append(line.rstrip())
            del self.stderr_tail[:-200]

    def _read_loop(self) -> None:
        assert self.proc.stdout is not None
        for raw in self.proc.stdout:
            line = raw.strip()
            if not line:
                continue
            try:
                msg = json.loads(line)
            except json.JSONDecodeError:
                continue
            if "method" in msg:
                self.notifications.put(msg)
            elif "id" in msg:
                with self.lock:
                    self.responses[int(msg["id"])] = msg
                    self.lock.notify_all()
        with self.lock:
            self._closed = True
            self.lock.notify_all()

    def request(self, method: str, params: dict | None = None, timeout: float = 10.0) -> dict:
        self.next_id += 1
        rid = self.next_id
        payload = {"jsonrpc": "2.0", "id": rid, "method": method, "params": params or {}}
        assert self.proc.stdin is not None
        self.proc.stdin.write(json.dumps(payload) + "\n")
        self.proc.stdin.flush()
        deadline = time.monotonic() + timeout
        with self.lock:
            while rid not in self.responses and not self._closed:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError(f"{method} timed out after {timeout}s")
                self.lock.wait(min(remaining, 0.1))
            if rid not in self.responses:
                raise RuntimeError(f"agent exited before replying to {method}: {self.stderr_tail[-5:]}")
            return self.responses.pop(rid)

    def wait_notification(self, predicate, timeout: float) -> dict:
        deadline = time.monotonic() + timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("waiting for agent notification timed out")
            try:
                msg = self.notifications.get(timeout=min(remaining, 0.1))
            except queue.Empty:
                if self._closed:
                    raise RuntimeError(f"agent exited: {self.stderr_tail[-5:]}")
                continue
            if predicate(msg):
                return msg

    def close(self) -> None:
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
        except Exception:
            pass
        try:
            self.proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait(timeout=3)


def basic(agent: str) -> int:
    """No-hardware check: ping and serial.list stay responsive under job load."""
    with tempfile.TemporaryDirectory(prefix="embedded-stress-") as tmp:
        Path(tmp, "CMakeLists.txt").write_text("cmake_minimum_required(VERSION 3.20)\nproject(t C)\n", encoding="utf-8")
        proc = AgentProcess(agent, tmp)
        failures: list[str] = []
        try:
            ping = proc.request("system.ping", timeout=3)
            if ping.get("result", {}).get("ok") is not True:
                failures.append("system.ping failed")
            sleep_cmd = ["/C", "ping", "-n", "3", "127.0.0.1"]
            job = proc.request("job.start", {"kind": "stress", "program": "cmd", "args": sleep_cmd}, timeout=3)
            if "error" in job:
                failures.append(f"job.start failed: {job['error']}")
            latencies: list[float] = []
            rid_before = proc.next_id
            for _ in range(50):
                t0 = time.perf_counter()
                pong = proc.request("system.ping", timeout=2)
                dt = (time.perf_counter() - t0) * 1000
                latencies.append(dt)
                if pong.get("result", {}).get("ok") is not True:
                    failures.append("interleaved ping failed")
                ports = proc.request("serial.list", timeout=2)
                if "result" not in ports or "ports" not in ports["result"]:
                    failures.append("interleaved serial.list failed")
            job_id = job.get("result", {}).get("jobId")
            if job_id is not None:
                proc.request("job.cancel", {"jobId": job_id}, timeout=3)
            latencies_sorted = sorted(latencies)
            p95 = latencies_sorted[int(len(latencies_sorted) * 0.95) - 1]
            print(
                json.dumps(
                    {
                        "mode": "basic",
                        "requests": len(latencies) * 2,
                        "ping_p95_ms": round(p95, 1),
                        "ping_max_ms": round(max(latencies), 1),
                        "failures": failures,
                    },
                    ensure_ascii=False,
                )
            )
            return 1 if failures else 0
        finally:
            proc.close()


def debug_cycle(args: argparse.Namespace) -> int:
    """Hardware stress: start -> stop/run -> continue -> halt, repeated."""
    with tempfile.TemporaryDirectory(prefix="embedded-debug-stress-") as tmp:
        proc = AgentProcess(args.agent, str(Path(args.elf).resolve().parent))
        params = {
            "backend": args.backend,
            "elf": str(Path(args.elf).resolve()),
            "protocol": "swd",
            "speed": args.speed,
            "load": False,
            "reset_halt": True,
            "run_to_main": True,
            "continue": False,
        }
        if args.backend == "jlink":
            params["device"] = args.device
            if args.gdb_server:
                params["jlink_gdbserver"] = args.gdb_server
        else:
            params["chip"] = args.chip
            if args.probe_rs:
                params["probe_rs"] = args.probe_rs
        if args.gdb_path:
            params["gdb_path"] = args.gdb_path
        durations: list[float] = []
        failures: list[str] = []
        try:
            for cycle in range(args.cycles):
                start = proc.request("debug.start", params, timeout=30)
                if "error" in start:
                    failures.append(f"cycle {cycle}: start failed: {start['error']}")
                    break
                try:
                    proc.wait_notification(
                        lambda m: m.get("method") == "debug.stopped" and m.get("params", {}).get("reason") not in ("", "exited"),
                        timeout=10,
                    )
                    proc.notifications.queue.clear()
                    proc.request("debug.continue", {}, timeout=3)
                    proc.wait_notification(
                        lambda m: m.get("method") == "debug.state" and m.get("params", {}).get("state") == "running",
                        timeout=5,
                    )
                    time.sleep(args.run_delay)
                    t0 = time.perf_counter()
                    proc.request("debug.halt", {}, timeout=3)
                    proc.wait_notification(
                        lambda m: m.get("method") == "debug.stopped",
                        timeout=args.halt_timeout,
                    )
                    durations.append((time.perf_counter() - t0) * 1000)
                except Exception as exc:
                    failures.append(f"cycle {cycle}: {exc}")
                    break
                finally:
                    try:
                        proc.request("debug.stop", {}, timeout=5)
                    except Exception:
                        pass
                    proc.notifications.queue.clear()
                if args.verbose:
                    print(f"cycle {cycle + 1}/{args.cycles}: {durations[-1]:.0f} ms", flush=True)
        finally:
            proc.close()
        if durations:
            ordered = sorted(durations)
            p95_idx = max(0, int(len(ordered) * 0.95) - 1)
            print(
                json.dumps(
                    {
                        "mode": "debug-cycle",
                        "backend": args.backend,
                        "cycles": len(durations),
                        "halt_p95_ms": round(ordered[p95_idx], 1),
                        "halt_max_ms": round(max(ordered), 1),
                        "failures": failures,
                    },
                    ensure_ascii=False,
                )
            )
        else:
            print(json.dumps({"mode": "debug-cycle", "backend": args.backend, "cycles": 0, "failures": failures}))
        if failures or len(durations) != args.cycles:
            return 1
        if max(durations) > args.max_halt_ms:
            print(f"halt max {max(durations):.0f} ms exceeds {args.max_halt_ms} ms", file=sys.stderr)
            return 1
        return 0


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def pid_alive(pid: int) -> bool:
    if pid <= 0:
        return False
    if os.name == "nt":
        try:
            result = subprocess.run(
                ["tasklist", "/FI", f"PID eq {pid}", "/NH"],
                capture_output=True,
                text=True,
                errors="replace",
                timeout=10,
            )
            return str(pid) in result.stdout
        except Exception:
            return False
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def kill_pid(pid: int) -> None:
    if pid <= 0:
        return
    if os.name == "nt":
        try:
            subprocess.run(
                ["taskkill", "/PID", str(pid), "/T", "/F"],
                capture_output=True,
                timeout=10,
            )
        except Exception:
            pass
        return
    try:
        os.kill(pid, signal.SIGKILL)
    except OSError:
        pass


def sim_debug(args: argparse.Namespace) -> int:
    """Hardware-free debug flow against a fake GDB server and fake GDB/MI."""
    helper = str(Path(args.helper).resolve())
    failures: list[str] = []
    latencies: list[float] = []
    scenarios_run = 0
    if not Path(helper).is_file():
        print(json.dumps({"mode": "sim-debug", "error": f"helper not found: {helper}"}))
        return 1
    with tempfile.TemporaryDirectory(prefix="embedded-sim-debug-") as tmp:
        elf = Path(tmp, "sim.elf")
        elf.write_bytes(b"\x7fELF-simulated")
        old_pid_dir = os.environ.get("SIM_DEBUG_PID_DIR")
        os.environ["SIM_DEBUG_PID_DIR"] = tmp
        proc = AgentProcess(args.agent, tmp)
        try:
            def read_helper_pids(labels: list[str]) -> list[int]:
                pids: list[int] = []
                deadline = time.monotonic() + 2.0
                for label in labels:
                    path = Path(tmp) / label
                    while time.monotonic() < deadline and not path.is_file():
                        time.sleep(0.02)
                    if path.is_file():
                        try:
                            pids.append(int(path.read_text(encoding="utf-8").strip()))
                        except ValueError:
                            pass
                return pids

            def start_and_stop(name: str, params: dict, expect_preflash: bool, pid_labels: list[str]) -> None:
                nonlocal scenarios_run
                proc.notifications.queue.clear()
                for label in pid_labels:
                    try:
                        (Path(tmp) / label).unlink()
                    except FileNotFoundError:
                        pass
                response = proc.request("debug.start", params, timeout=15)
                if "error" in response:
                    failures.append(f"{name}: start failed: {response['error'].get('message')}")
                    return
                result = response.get("result", {})
                if result.get("backend") != params["backend"]:
                    failures.append(f"{name}: wrong backend {result.get('backend')}")
                helper_pids = read_helper_pids(pid_labels)
                if len(helper_pids) != len(pid_labels):
                    failures.append(f"{name}: helper pid files missing ({pid_labels}, got {helper_pids})")
                try:
                    if expect_preflash:
                        proc.wait_notification(
                            lambda m: m.get("method") == "debug.console"
                            and "Simulated probe-rs download complete" in m.get("params", {}).get("text", ""),
                            timeout=5,
                        )
                    stack = proc.wait_notification(
                        lambda m: m.get("method") == "debug.stack", timeout=5
                    )
                    frames = stack.get("params", {}).get("frames", [])
                    if not frames or frames[0].get("func") != "main":
                        failures.append(f"{name}: unexpected stack {frames}")
                    variables = proc.wait_notification(
                        lambda m: m.get("method") == "debug.variables", timeout=5
                    )
                    if not variables.get("params", {}).get("variables"):
                        failures.append(f"{name}: empty variables")
                    registers = proc.wait_notification(
                        lambda m: m.get("method") == "debug.registers", timeout=5
                    )
                    if len(registers.get("params", {}).get("registers", [])) < 2:
                        failures.append(f"{name}: missing registers")
                    proc.wait_notification(
                        lambda m: m.get("method") == "debug.breakpoints", timeout=5
                    )
                except Exception as exc:
                    failures.append(f"{name}: initial query notifications failed: {exc}")

                try:
                    inserted = proc.request("debug.break_insert", {"location": "main"}, timeout=3)
                    if "error" in inserted:
                        failures.append(f"{name}: break_insert failed: {inserted['error']}")
                    else:
                        breakpoints = proc.wait_notification(
                            lambda m: m.get("method") == "debug.breakpoints", timeout=5
                        )
                        if not any(
                            bp.get("func") == "main"
                            for bp in breakpoints.get("params", {}).get("breakpoints", [])
                        ):
                            failures.append(f"{name}: inserted breakpoint missing from list")
                    continued = proc.request("debug.continue", {}, timeout=3)
                    if "error" in continued:
                        failures.append(f"{name}: continue failed: {continued['error']}")
                    else:
                        proc.wait_notification(
                            lambda m: m.get("method") == "debug.state"
                            and m.get("params", {}).get("state") == "running",
                            timeout=5,
                        )
                        started = time.perf_counter()
                        ping = proc.request("system.ping", timeout=2)
                        latencies.append((time.perf_counter() - started) * 1000)
                        if ping.get("result", {}).get("ok") is not True:
                            failures.append(f"{name}: ping while running failed")
                        halted = proc.request("debug.halt", {}, timeout=3)
                        if "error" in halted:
                            failures.append(f"{name}: halt failed: {halted['error']}")
                        else:
                            stopped = proc.wait_notification(
                                lambda m: m.get("method") == "debug.stopped", timeout=5
                            )
                            if stopped.get("params", {}).get("reason") != "signal-received":
                                failures.append(f"{name}: unexpected halt reason {stopped.get('params')}")
                    memory = proc.request(
                        "debug.read_memory", {"address": "0x20000000", "length": 16}, timeout=3
                    )
                    if "error" in memory:
                        failures.append(f"{name}: read_memory failed: {memory['error']}")
                    else:
                        memory_note = proc.wait_notification(
                            lambda m: m.get("method") == "debug.memory", timeout=5
                        )
                        if memory_note.get("params", {}).get("contents") != "010203ff":
                            failures.append(f"{name}: unexpected memory {memory_note.get('params')}")
                    disassembly = proc.request(
                        "debug.disassemble", {"start": "0x08000000", "length": 8}, timeout=3
                    )
                    if "error" in disassembly:
                        failures.append(f"{name}: disassemble failed: {disassembly['error']}")
                    else:
                        disassembly_note = proc.wait_notification(
                            lambda m: m.get("method") == "debug.disassembly", timeout=5
                        )
                        if not disassembly_note.get("params", {}).get("instructions"):
                            failures.append(f"{name}: empty disassembly")
                except Exception as exc:
                    failures.append(f"{name}: session flow failed: {exc}")
                finally:
                    stopped = proc.request("debug.stop", {}, timeout=5)
                    if "error" in stopped:
                        failures.append(f"{name}: stop failed: {stopped['error']}")
                    deadline = time.monotonic() + 2.5
                    while time.monotonic() < deadline and any(pid_alive(pid) for pid in helper_pids):
                        time.sleep(0.05)
                    leftover = [pid for pid in helper_pids if pid_alive(pid)]
                    if leftover:
                        failures.append(f"{name}: helper processes still alive after debug.stop: {leftover}")
                        for pid in leftover:
                            kill_pid(pid)
                    for label in pid_labels:
                        try:
                            (Path(tmp) / label).unlink()
                        except FileNotFoundError:
                            pass
                    proc.notifications.queue.clear()
                    scenarios_run += 1

            for cycle in range(args.cycles):
                probe_port = free_port()
                probe_params = {
                    "backend": "probe-rs",
                    "elf": str(elf),
                    "probe_rs": helper,
                    "gdb_path": helper,
                    "chip": "SIM_MCU",
                    "load": False,
                    "reset_halt": True,
                    "run_to_main": False,
                    "continue": False,
                    "port": probe_port,
                }
                start_and_stop(
                    f"probe-rs attach cycle {cycle + 1}",
                    probe_params,
                    False,
                    [f"probe-rs-{probe_port}.pid", "gdb.pid"],
                )
                preflash_port = free_port()
                preflash_params = dict(probe_params)
                preflash_params["load"] = True
                preflash_params["reset_halt"] = True
                preflash_params["port"] = preflash_port
                start_and_stop(
                    f"probe-rs preflash cycle {cycle + 1}",
                    preflash_params,
                    True,
                    [f"probe-rs-{preflash_port}.pid", "gdb.pid"],
                )
                jlink_port = free_port()
                jlink_params = {
                    "backend": "jlink",
                    "elf": str(elf),
                    "device": "SIM_MCU",
                    "jlink_gdbserver": helper,
                    "gdb_path": helper,
                    "load": False,
                    "reset_halt": True,
                    "run_to_main": False,
                    "continue": False,
                    "port": jlink_port,
                }
                start_and_stop(
                    f"jlink cycle {cycle + 1}",
                    jlink_params,
                    False,
                    [f"jlink-{jlink_port}.pid", "gdb.pid"],
                )
        finally:
            proc.close()
            if old_pid_dir is None:
                os.environ.pop("SIM_DEBUG_PID_DIR", None)
            else:
                os.environ["SIM_DEBUG_PID_DIR"] = old_pid_dir
    print(
        json.dumps(
            {
                "mode": "sim-debug",
                "scenarios": scenarios_run,
                "cycles": args.cycles,
                "ping_max_ms": round(max(latencies), 1) if latencies else None,
                "failures": failures,
            },
            ensure_ascii=False,
        )
    )
    return 1 if failures else 0


def job_cancel(args: argparse.Namespace) -> int:
    """Hardware-free long-job cancellation: parent + child process tree."""
    failures: list[str] = []
    cancelled = 0
    child_script = (
        "import subprocess, sys, time\n"
        "child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])\n"
        "print(child.pid, flush=True)\n"
        "time.sleep(60)\n"
    )
    with tempfile.TemporaryDirectory(prefix="embedded-cancel-stress-") as tmp:
        proc = AgentProcess(args.agent, tmp)
        pids: list[int] = []
        try:
            for cycle in range(args.cycles):
                proc.notifications.queue.clear()
                started = proc.request(
                    "job.start",
                    {
                        "kind": "cancel-stress",
                        "program": sys.executable,
                        "args": ["-c", child_script],
                    },
                    timeout=5,
                )
                if "error" in started:
                    failures.append(f"cycle {cycle + 1}: job.start failed: {started['error']}")
                    continue
                job_id = started["result"]["jobId"]
                child_pid: int | None = None
                try:
                    output = proc.wait_notification(
                        lambda m: m.get("method") == "job.output"
                        and m.get("params", {}).get("jobId") == job_id
                        and re.search(r"\d+", m.get("params", {}).get("text", "")) is not None,
                        timeout=8,
                    )
                    match = re.search(r"\d+", output["params"]["text"])
                    if match:
                        child_pid = int(match.group(0))
                        pids.append(child_pid)
                except Exception as exc:
                    failures.append(f"cycle {cycle + 1}: no child pid output: {exc}")
                cancel = proc.request("job.cancel", {"jobId": job_id}, timeout=5)
                if cancel.get("result", {}).get("cancelled") is not True:
                    failures.append(f"cycle {cycle + 1}: cancel response {cancel}")
                try:
                    exit_note = proc.wait_notification(
                        lambda m: m.get("method") == "job.exit"
                        and m.get("params", {}).get("jobId") == job_id,
                        timeout=5,
                    )
                    params = exit_note.get("params", {})
                    if params.get("cancelled") is not True or params.get("success") is not False:
                        failures.append(f"cycle {cycle + 1}: unexpected job.exit {params}")
                except Exception as exc:
                    failures.append(f"cycle {cycle + 1}: no job.exit after cancel: {exc}")
                if child_pid is not None:
                    deadline = time.monotonic() + 3.0
                    while time.monotonic() < deadline and pid_alive(child_pid):
                        time.sleep(0.05)
                    if pid_alive(child_pid):
                        failures.append(f"cycle {cycle + 1}: child pid {child_pid} still alive after cancel")
                again = proc.request("job.cancel", {"jobId": job_id}, timeout=5)
                if again.get("result", {}).get("cancelled") is not False:
                    failures.append(f"cycle {cycle + 1}: second cancel {again}")
                cancelled += 1
        finally:
            proc.close()
            for pid in pids:
                if pid_alive(pid):
                    kill_pid(pid)
    print(
        json.dumps(
            {
                "mode": "job-cancel",
                "cycles": args.cycles,
                "cancelled": cancelled,
                "failures": failures,
            },
            ensure_ascii=False,
        )
    )
    return 1 if failures else 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["basic", "debug-cycle", "sim-debug", "job-cancel"])
    parser.add_argument("--agent", required=True)
    parser.add_argument("--helper", default="")
    parser.add_argument("--cycles", type=int, default=None)
    parser.add_argument("--backend", choices=["jlink", "probe-rs"], default="jlink")
    parser.add_argument("--elf", default="")
    parser.add_argument("--device", default="")
    parser.add_argument("--chip", default="")
    parser.add_argument("--speed", type=int, default=4000)
    parser.add_argument("--gdb-path", default="")
    parser.add_argument("--gdb-server", default="")
    parser.add_argument("--probe-rs", default="")
    parser.add_argument("--run-delay", type=float, default=0.25)
    parser.add_argument("--halt-timeout", type=float, default=3.0)
    parser.add_argument("--max-halt-ms", type=float, default=1000.0)
    parser.add_argument("--verbose", action="store_true")
    args = parser.parse_args()
    if args.mode == "debug-cycle" and not args.elf:
        parser.error("debug-cycle needs --elf (hardware use requires explicit user approval)")
    if args.mode == "sim-debug" and not args.helper:
        parser.error("sim-debug needs --helper (path to target/debug/examples/sim_debug_tool)")
    if args.mode == "debug-cycle":
        if args.cycles is None:
            args.cycles = 50
    elif args.mode in ("sim-debug", "job-cancel"):
        if args.cycles is None:
            args.cycles = 2
        args.cycles = max(1, min(args.cycles, 20))
    if args.mode == "basic":
        return basic(args.agent)
    if args.mode == "sim-debug":
        return sim_debug(args)
    if args.mode == "job-cancel":
        return job_cancel(args)
    return debug_cycle(args)


if __name__ == "__main__":
    sys.exit(main())
