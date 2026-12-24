#!/usr/bin/env python3
"""JSON-RPC stress harness for openidea-embedded-agent.

Hardware modes (debug-cycle, serial-soak) are opt-in and must only be run after
the user explicitly approves using the probe/debugger and target project.

Examples:
  python scripts/stress_agent.py basic --agent target/debug/openidea-embedded-agent.exe
  # Hardware, only with explicit approval:
  python scripts/stress_agent.py debug-cycle --agent ... --backend jlink \
      --elf path/to/app.elf --device STM32F407VG --cycles 50
"""
from __future__ import annotations

import argparse
import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path


class AgentProcess:
    def __init__(self, program: str, cwd: str):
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


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["basic", "debug-cycle"])
    parser.add_argument("--agent", required=True)
    parser.add_argument("--cycles", type=int, default=50)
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
    return basic(args.agent) if args.mode == "basic" else debug_cycle(args)


if __name__ == "__main__":
    sys.exit(main())
