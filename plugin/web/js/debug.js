"use strict";
  // ---------- debugger UI -----------------------------------------------------------
  const DEBUG_ACTIVE = new Set(["starting", "halted", "running", "stopped"]);
  const DEBUG_STOPPED = new Set(["halted", "stopped"]);

  function debugStatusText() {
    if (debugState === "stopped") {
      const s = debugStop || {};
      const where = s.file || s.fullname || "";
      const loc = where ? `${where}${s.line != null ? ":" + s.line : ""}` : "";
      return `stopped${loc ? " at " + loc : ""}${s.func ? " (" + s.func + ")" : ""}`;
    }
    if (debugState === "halted") return "halted";
    if (debugState === "starting") return "starting…";
    return debugState || "idle";
  }

  function renderDebug() {
    const state = debugState || "idle";
    const status = $("debug-status");
    status.textContent = debugStatusText();
    status.title = status.textContent;
    status.className = "mono " + (DEBUG_STOPPED.has(state) ? "status ok" : state === "running" ? "status" : "muted");
    const stopped = DEBUG_STOPPED.has(state);
    const active = DEBUG_ACTIVE.has(state);
    document.body.classList.toggle("debug-open", active);
    const primaryBusy = state === "starting";
    $("btn-debug").disabled = primaryBusy;
    const primaryLabel = state === "running" ? "Pause" : (stopped ? "Continue" : "Debug");
    $("btn-debug-label").textContent = primaryLabel;
    $("btn-debug-icon").setAttribute("href", state === "running" ? "#i-halt" : (stopped ? "#i-continue" : "#i-debug"));
    $("btn-debug").title = state === "running"
      ? "Pause / Halt target"
      : (stopped ? "Continue full speed" : "Start a debug session");
    $("btn-debug-continue").disabled = !stopped;
    for (const id of ["btn-debug-over", "btn-debug-into", "btn-debug-out"]) $(id).disabled = !stopped;
    $("btn-debug-halt").disabled = state !== "running";
    $("btn-debug-reset").disabled = !stopped;
    $("btn-debug-main").disabled = !stopped;
    $("btn-dbg-refresh").disabled = !stopped;
    $("btn-debug-stop").disabled = !active;
    renderBreakpoints();
    renderStack();
    renderVariables();
    renderRegisters();
    renderWatch();
    $("debug-console").textContent = debugConsoleText;
    const c = $("debug-console");
    c.scrollTop = c.scrollHeight;
  }

  function breakpointKey(bp) {
    if (bp.metaKey) return bp.metaKey;
    if (bp.location) return bp.location;
    if (bp.func) return bp.func;
    if (bp.file && bp.line != null) return `${bp.file}:${bp.line}`;
    return "";
  }

  function renderBreakpoints() {
    const list = $("bp-list");
    list.textContent = "";
    if (!debugBreakpoints.length) {
      const empty = document.createElement("div");
      empty.className = "muted";
      empty.textContent = "(no breakpoints)";
      list.appendChild(empty);
      return;
    }
    for (const bp of debugBreakpoints) {
      const key = breakpointKey(bp);
      const enabled = bp.enabled !== false;
      const condition = bp.condition || "";
      const logMessage = bp.logMessage || bp.log_message || "";
      const row = document.createElement("div");
      row.className = "dbg-row bp-row-main";
      row.style.flexWrap = "wrap";
      const enable = document.createElement("input");
      enable.type = "checkbox";
      enable.checked = enabled;
      enable.title = "Enable / disable breakpoint";
      enable.addEventListener("change", () => {
        send("debug.break_update", { location: key, enabled: enable.checked });
      });
      const text = document.createElement("span");
      text.className = "grow";
      const source = bp.fullname || bp.file;
      const where = source ? `${source}${bp.line != null ? ":" + bp.line : ""}` : (bp.location || bp.addr || "");
      const label = bp.pending
        ? `#? ${where || bp.func || "?"}  (pending)`
        : `#${bp.number != null && bp.number !== "" ? bp.number : "?"} ${bp.func || "?"}  ${where}`;
      text.textContent = label + (enabled ? "" : "  [disabled]");
      text.title = text.textContent;
      const edit = document.createElement("button");
      edit.className = "small";
      edit.textContent = "✎";
      edit.title = "Edit condition / log message";
      edit.addEventListener("click", () => {
        bpEditing = bpEditing === key ? null : key;
        renderBreakpoints();
      });
      const del = document.createElement("button");
      del.className = "small";
      del.textContent = "x";
      del.title = "Remove breakpoint";
      del.addEventListener("click", () => send("debug.break_remove", {
        number: Number(bp.number) > 0 ? Number(bp.number) : null,
        location: bp.location || "",
      }));
      row.appendChild(enable);
      row.appendChild(text);
      row.appendChild(edit);
      row.appendChild(del);
      list.appendChild(row);
      if (condition || logMessage) {
        const meta = document.createElement("div");
        meta.className = "bp-meta";
        const parts = [];
        if (condition) parts.push(`if ${condition}`);
        if (logMessage) parts.push(`log: ${logMessage}`);
        meta.textContent = parts.join("  ·  ");
        list.appendChild(meta);
      }
      if (bpEditing === key) {
        const editor = document.createElement("div");
        editor.className = "bp-edit";
        const cond = document.createElement("input");
        cond.type = "text";
        cond.placeholder = "condition, e.g. count > 3 (empty = always)";
        cond.value = condition;
        const log = document.createElement("input");
        log.type = "text";
        log.placeholder = "log message (printed literally, then continue)";
        log.value = logMessage;
        const actions = document.createElement("div");
        actions.className = "row";
        const save = document.createElement("button");
        save.className = "small primary";
        save.textContent = "Save";
        save.addEventListener("click", () => {
          bpEditing = null;
          send("debug.break_update", {
            location: key,
            condition: cond.value.trim(),
            log_message: log.value.trim(),
            enabled,
          });
        });
        const cancel = document.createElement("button");
        cancel.className = "small";
        cancel.textContent = "Cancel";
        cancel.addEventListener("click", () => { bpEditing = null; renderBreakpoints(); });
        actions.appendChild(save);
        actions.appendChild(cancel);
        editor.appendChild(cond);
        editor.appendChild(log);
        editor.appendChild(actions);
        list.appendChild(editor);
      }
    }
  }

  function renderStack() {
    const list = $("stack-list");
    list.textContent = "";
    if (!debugFrames.length) { list.textContent = "(no stack)"; list.className = "list muted"; return; }
    list.className = "list";
    for (const frame of debugFrames) {
      const where = frame.file ? `${frame.file}${frame.line != null ? ":" + frame.line : ""}` : (frame.addr || "");
      const line = document.createElement("div");
      line.className = "stack-row";
      line.textContent = `#${frame.level} ${frame.func || "??"}  ${where}`;
      line.title = "Select this frame (refreshes variables and Watch)";
      line.addEventListener("click", () => send("debug.select_frame", { level: frame.level }));
      list.appendChild(line);
    }
  }

  function renderWatch() {
    const list = $("watch-list");
    list.textContent = "";
    const expressions = cfg && Array.isArray(cfg.debug_watch) ? cfg.debug_watch : [];
    if (!expressions.length) {
      list.textContent = "(no watch expressions)";
      list.className = "tool-list muted";
      return;
    }
    list.className = "tool-list";
    const byExpression = new Map();
    for (const item of debugWatchResults) {
      if (item && item.expression) byExpression.set(item.expression, item);
    }
    for (const expression of expressions) {
      const result = byExpression.get(expression) || {};
      const row = document.createElement("div");
      row.className = "watch-row" + (result.error ? " error" : "");
      const text = document.createElement("span");
      text.className = "grow";
      let value;
      if (result.error) value = `error: ${result.error}`;
      else if (result.value !== undefined && result.value !== "") value = result.value;
      else value = result.pending ? "…" : "(not evaluated)";
      text.textContent = `${expression} = ${value}`;
      text.title = text.textContent;
      const remove = document.createElement("button");
      remove.className = "small";
      remove.textContent = "x";
      remove.title = "Remove watch expression";
      remove.addEventListener("click", () => send("debug.watch_remove", { expression }));
      row.appendChild(text);
      row.appendChild(remove);
      list.appendChild(row);
    }
  }

  function formatMemory(mem) {
    const contents = String((mem && mem.contents) || "");
    const begin = String((mem && (mem.begin || mem.address)) || "");
    if (!contents || contents.length % 2 !== 0) return "(no data)";
    const bytes = [];
    for (let i = 0; i < contents.length; i += 2) {
      const value = parseInt(contents.slice(i, i + 2), 16);
      if (!Number.isFinite(value)) return "(invalid memory data)";
      bytes.push(value);
    }
    const base = /^0x/i.test(begin) ? parseInt(begin, 16) : NaN;
    const lines = [];
    for (let offset = 0; offset < bytes.length; offset += 16) {
      const chunk = bytes.slice(offset, offset + 16);
      const address = Number.isFinite(base)
        ? "0x" + (base + offset).toString(16).padStart(8, "0")
        : "+0x" + offset.toString(16).padStart(4, "0");
      const hex = chunk.map((b) => b.toString(16).padStart(2, "0")).join(" ");
      const ascii = chunk.map((b) => b >= 0x20 && b <= 0x7e ? String.fromCharCode(b) : ".").join("");
      lines.push(`${address}  ${hex.padEnd(47, " ")}  ${ascii}`);
    }
    return lines.join("\n");
  }

  function formatDisassembly(instructions) {
    if (!Array.isArray(instructions) || !instructions.length) return "(no instructions)";
    return instructions.map((item) => {
      const address = item.address || "?";
      const func = item.func ? `${item.func}${item.offset ? "+" + item.offset : ""}` : "";
      const source = item.source ? ` :${item.source}` : "";
      return `${String(address).padEnd(12, " ")} ${String(item.instruction || "").padEnd(32, " ")} ${func}${source}`.trimEnd();
    }).join("\n");
  }

  function renderVariables() {
    const list = $("vars-list");
    list.textContent = "";
    if (!debugVariables.length) { list.textContent = "(no variables)"; list.className = "list muted"; return; }
    list.className = "list";
    for (const v of debugVariables) {
      const line = document.createElement("div");
      line.textContent = `${v.name} = ${v.value}${v.type ? "  : " + v.type : ""}`;
      list.appendChild(line);
    }
  }

  function renderRegisters() {
    const list = $("reg-list");
    list.textContent = "";
    if (!debugRegisters.length) { list.textContent = "(no registers)"; list.className = "list muted"; return; }
    list.className = "list";
    for (const r of debugRegisters) {
      const line = document.createElement("div");
      const label = r.name || `r${r.number}`;
      line.textContent = `${label} = ${r.value}`;
      line.title = `register #${r.number}${r.name ? ` (${r.name})` : ""}`;
      list.appendChild(line);
    }
  }

  function appendDebugConsole(text) {
    debugConsoleText += text;
    if (debugConsoleText.length > DEBUG_CONSOLE_CAP) debugConsoleText = debugConsoleText.slice(debugConsoleText.length - Math.floor(DEBUG_CONSOLE_CAP * 0.75));
    const el = $("debug-console");
    el.textContent = debugConsoleText;
    el.scrollTop = el.scrollHeight;
  }
