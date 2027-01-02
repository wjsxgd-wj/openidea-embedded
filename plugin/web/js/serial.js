"use strict";
  // ---------- serial terminal ----------------------------------------------------
  function stripAnsi(text) {
    return text.replace(/\x1b\][^\x07]*(?:\x07|\x1b\\)/g, "").replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "").replace(/\x1b./g, "");
  }

  const ANSI_PALETTE = {
    light: {
      fg: ["#4b5563", "#c0392b", "#1e8449", "#9a7b0a", "#2563eb", "#8e44ad", "#0e7490", "#6b7280",
           "#6b7280", "#e74c3c", "#27ae60", "#b8860b", "#3b82f6", "#a855f7", "#0891b2", "#374151"],
      bg: ["#e5e7eb", "#fecaca", "#bbf7d0", "#fef08a", "#bfdbfe", "#e9d5ff", "#a5f3fc", "#f3f4f6",
           "#d1d5db", "#fca5a5", "#86efac", "#fde047", "#93c5fd", "#d8b4fe", "#67e8f9", "#ffffff"],
    },
    dark: {
      fg: ["#9ca3af", "#f87171", "#4ade80", "#facc15", "#60a5fa", "#c084fc", "#22d3ee", "#d1d5db",
           "#6b7280", "#fca5a5", "#86efac", "#fde047", "#93c5fd", "#d8b4fe", "#67e8f9", "#ffffff"],
      bg: ["#374151", "#7f1d1d", "#14532d", "#713f12", "#1e3a8a", "#581c87", "#164e63", "#4b5563",
           "#4b5563", "#991b1b", "#166534", "#854d0e", "#1e40af", "#6b21a8", "#155e75", "#6b7280"],
    },
  };
  let themeLight = true;

  function newAnsiState() {
    return { fg: null, bg: null, bold: false, dim: false, italic: false, underline: false, inverse: false };
  }
  let ansiState = newAnsiState();

  function detectLightTheme() {
    const color = getComputedStyle(document.body).color || "";
    const m = color.match(/\d+/g);
    if (!m || m.length < 3) return true;
    const [r, g, b] = m.slice(0, 3).map(Number);
    return (r * 299 + g * 587 + b * 114) / 1000 > 128;
  }
  function basicAnsiColor(index, background) {
    const table = (themeLight ? ANSI_PALETTE.light : ANSI_PALETTE.dark)[background ? "bg" : "fg"];
    return table[index] || null;
  }
  function color256(n, background) {
    if (!Number.isFinite(n) || n < 0 || n > 255) return null;
    if (n < 16) return basicAnsiColor(n, background);
    if (n < 232) {
      const cube = [0, 95, 135, 175, 215, 255];
      const i = n - 16;
      const r = cube[Math.floor(i / 36)], g = cube[Math.floor(i / 6) % 6], b = cube[i % 6];
      return background ? `rgba(${r}, ${g}, ${b}, ${themeLight ? 0.25 : 0.5})` : `rgb(${r}, ${g}, ${b})`;
    }
    const v = 8 + 10 * (n - 232);
    return `rgb(${v}, ${v}, ${v})`;
  }
  function applySgr(state, codes) {
    const list = codes.length ? codes : [0];
    for (let i = 0; i < list.length; i++) {
      const c = list[i];
      if (c === 0) Object.assign(state, newAnsiState());
      else if (c === 1) state.bold = true;
      else if (c === 2) state.dim = true;
      else if (c === 3) state.italic = true;
      else if (c === 4) state.underline = true;
      else if (c === 7) state.inverse = true;
      else if (c === 22) { state.bold = false; state.dim = false; }
      else if (c === 23) state.italic = false;
      else if (c === 24) state.underline = false;
      else if (c === 27) state.inverse = false;
      else if (c >= 30 && c <= 37) state.fg = basicAnsiColor(c - 30, false);
      else if (c === 39) state.fg = null;
      else if (c >= 40 && c <= 47) state.bg = basicAnsiColor(c - 40, true);
      else if (c === 49) state.bg = null;
      else if (c >= 90 && c <= 97) state.fg = basicAnsiColor(8 + c - 90, false);
      else if (c >= 100 && c <= 107) state.bg = basicAnsiColor(8 + c - 100, true);
      else if (c === 38 || c === 48) {
        const background = c === 48;
        if (list[i + 1] === 5 && i + 2 < list.length) {
          const col = color256(list[i + 2], background);
          if (background) state.bg = col; else state.fg = col;
          i += 2;
        } else if (list[i + 1] === 2 && i + 4 < list.length) {
          const col = `rgb(${list[i + 2]}, ${list[i + 3]}, ${list[i + 4]})`;
          if (background) state.bg = col; else state.fg = col;
          i += 4;
        } else {
          i += 1;
        }
      }
    }
  }
  function appendAnsi(parent, text, state) {
    let buf = "";
    const flush = () => {
      if (!buf) return;
      const span = document.createElement("span");
      let fg = state.fg, bg = state.bg;
      if (state.inverse) {
        const oldFg = fg;
        fg = bg || "var(--openidea-bg-sunken, #8882)";
        bg = oldFg || (themeLight ? "#111827" : "#f9fafb");
      }
      if (fg) span.style.color = fg;
      if (bg) span.style.backgroundColor = bg;
      if (state.bold) span.style.fontWeight = "600";
      if (state.dim) span.style.opacity = "0.7";
      if (state.italic) span.style.fontStyle = "italic";
      if (state.underline) span.style.textDecoration = "underline";
      span.textContent = buf;
      parent.appendChild(span);
      buf = "";
    };
    let i = 0;
    while (i < text.length) {
      const ch = text[i];
      if (ch === "\x1b") {
        flush();
        if (i + 1 >= text.length) break;
        const kind = text[i + 1];
        if (kind === "[") {
          let j = i + 2;
          while (j < text.length) {
            const code = text.charCodeAt(j);
            if (code >= 0x40 && code <= 0x7e) break;
            j++;
          }
          if (j >= text.length) break;
          if (text[j] === "m") {
            const body = text.slice(i + 2, j);
            const codes = body === "" ? [0] : body.split(";").map((part) => {
              const n = parseInt(part, 10);
              return Number.isFinite(n) ? n : 0;
            });
            applySgr(state, codes);
          }
          i = j + 1;
          continue;
        }
        if (kind === "]") {
          let j = i + 2;
          while (j < text.length) {
            if (text[j] === "\x07") { j++; break; }
            if (text[j] === "\x1b" && text[j + 1] === "\\") { j += 2; break; }
            j++;
          }
          i = j;
          continue;
        }
        i += 2;
        continue;
      }
      if (ch === "\r") { i++; continue; }
      if (ch.charCodeAt(0) < 0x20 && ch !== "\t") { i++; continue; }
      buf += ch;
      i++;
    }
    flush();
  }
  function terminalLineText(raw) {
    const cut = raw.lastIndexOf("\r");
    return cut >= 0 ? raw.slice(cut + 1) : raw;
  }

  function serialFramingLabel() {
    const parity = ({ none: "N", even: "E", odd: "O" })[$("serial-parity").value] || "N";
    const base = `${$("serial-data-bits").value}${parity}${$("serial-stop-bits").value}`;
    const flow = $("serial-flow").value;
    return base + (flow === "software" ? " XON/XOFF" : flow === "hardware" ? " RTS/CTS" : "");
  }

  function syncSerialSettingsState() {
    const hw = $("serial-flow").value === "hardware";
    $("serial-rts").disabled = hw;
    $("serial-rts").title = hw
      ? "RTS is controlled by the driver when hardware flow control (RTS/CTS) is enabled"
      : "RTS (used by some boards for reset/boot; default on)";
    $("serial-settings-hint").textContent =
      `Current format: ${serialFramingLabel()} · common is 8N1; 7E1/7O1 is used by some older devices; ` +
      "Hardware flow control uses RTS/CTS; DTR/RTS can be disabled for auto-reset/download circuits; connection parameter changes take effect after reconnecting.";
  }

  function serialSettingsFromControls() {
    const dataBits = parseInt($("serial-data-bits").value, 10);
    const txGap = clampBoundedNumeric($("serial-tx-gap"));
    const rxIdle = clampBoundedNumeric($("serial-idle"));
    return {
      serial_data_bits: [5, 6, 7, 8].includes(dataBits) ? dataBits : 8,
      serial_parity: ["none", "even", "odd"].includes($("serial-parity").value)
        ? $("serial-parity").value : "none",
      serial_stop_bits: ["1", "2"].includes($("serial-stop-bits").value) ? $("serial-stop-bits").value : "1",
      serial_flow_control: ["none", "software", "hardware"].includes($("serial-flow").value)
        ? $("serial-flow").value : "none",
      serial_dtr: $("serial-dtr").checked,
      serial_rts: $("serial-rts").checked,
      serial_auto_reconnect: $("serial-auto-reconnect").checked,
      serial_command_gap_ms: Number.isFinite(txGap) ? Math.max(0, Math.min(5000, txGap)) : 60,
      serial_idle_ms: Number.isFinite(rxIdle) ? Math.max(0, Math.min(5000, rxIdle)) : 50,
    };
  }

  function customBaudHistory(selected) {
    const seen = new Set();
    const values = [];
    const push = (raw) => {
      const value = Number(raw);
      if (!Number.isInteger(value) || value < 300 || value > 4_000_000 || BAUD_CHOICES.includes(value) || seen.has(value)) return;
      seen.add(value);
      values.push(value);
    };
    push(selected);
    if (cfg && Array.isArray(cfg.serial_baud_history)) {
      for (const value of cfg.serial_baud_history) push(value);
    }
    return values;
  }

  function renderBaudValue(selected) {
    const input = $("serial-baud");
    if (document.activeElement !== input) input.value = String(selected || 115200);
  }

  function hideBaudMenu() {
    const menu = $("baud-menu");
    if (menu) menu.classList.add("hidden");
  }

  function showBaudMenu() {
    const menu = $("baud-menu");
    const anchor = $("btn-baud-presets");
    if (!menu || !anchor) return;
    const current = String(clampBoundedNumeric($("serial-baud")));
    menu.textContent = "";
    const addBaudItem = (baud) => {
      const item = document.createElement("button");
      item.type = "button";
      item.setAttribute("role", "menuitem");
      item.textContent = String(baud);
      if (String(baud) === current) item.style.fontWeight = "700";
      item.addEventListener("click", () => {
        const input = $("serial-baud");
        input.value = String(baud);
        input.dispatchEvent(new Event("change", { bubbles: true }));
        hideBaudMenu();
      });
      menu.appendChild(item);
    };
    const customs = customBaudHistory(current);
    if (customs.length) {
      const label = document.createElement("span");
      label.className = "menu-label";
      label.textContent = "Saved custom";
      menu.appendChild(label);
      for (const baud of customs) addBaudItem(baud);
      const divider = document.createElement("span");
      divider.className = "menu-label";
      divider.textContent = "Common";
      menu.appendChild(divider);
    }
    for (const baud of BAUD_CHOICES) addBaudItem(baud);
    menu.classList.remove("hidden");
    const rect = anchor.getBoundingClientRect();
    const left = Math.max(4, Math.min(rect.left, window.innerWidth - menu.offsetWidth - 4));
    const top = Math.max(4, Math.min(rect.bottom + 2, window.innerHeight - menu.offsetHeight - 4));
    menu.style.left = left + "px";
    menu.style.top = top + "px";
  }

  function usbId(value) {
    return typeof value === "number" && Number.isFinite(value)
      ? value.toString(16).toUpperCase().padStart(4, "0")
      : "";
  }

  function describePort(meta) {
    if (!meta || typeof meta !== "object") return "";
    const parts = [];
    if (meta.kind) parts.push(String(meta.kind).toUpperCase());
    if (meta.vid != null && meta.pid != null) parts.push(`${usbId(meta.vid)}:${usbId(meta.pid)}`);
    if (meta.manufacturer) parts.push(meta.manufacturer);
    if (meta.product) parts.push(meta.product);
    if (meta.serialNumber) parts.push("SN " + meta.serialNumber);
    return parts.join(" · ");
  }

  function syncSerialPortInfo() {
    const el = $("serial-port-info");
    const sel = $("serial-port");
    if (!el || !sel) return;
    const port = sel.value || "";
    const desc = describePort(lastPortMeta[port]);
    el.textContent = port ? `${port}${desc ? " · " + desc : ""}` : "No serial port selected";
    el.title = el.textContent;
    sel.title = port ? (desc ? `${port} · ${desc}` : port) : "Serial port";
  }

  function renderPortOptions(ports, selected) {
    const sel = $("serial-port");
    const current = selected || sel.value || (cfg ? cfg.serial_port : "") || "";
    const list = [];
    lastPortMeta = {};
    for (const item of ports || []) {
      const port = typeof item === "string" ? item : (item && item.port) || "";
      if (!port) continue;
      if (!list.includes(port)) list.push(port);
      if (item && typeof item === "object") lastPortMeta[port] = item;
    }
    if (current && !list.includes(current)) list.unshift(current);
    sel.innerHTML = "";
    if (list.length === 0) {
      const o = document.createElement("option");
      o.value = "";
      o.textContent = "(no ports)";
      sel.appendChild(o);
    } else {
      for (const port of list) {
        const o = document.createElement("option");
        o.value = port;
        o.textContent = port;
        const meta = lastPortMeta[port];
        if (meta) o.title = describePort(meta);
        sel.appendChild(o);
      }
    }
    if (current) sel.value = current;
    syncSerialPortInfo();
  }

  function syncSerialControls() {
    if (!cfg) return;
    renderBaudValue(cfg.serial_baud || 115200);
    renderPortOptions(lastPorts, cfg.serial_port || "");
    $("serial-ending").value = ({ "\r\n": "CRLF", "\n": "LF", "\r": "CRLF", "": "NONE" })[cfg.serial_line_ending] || "CRLF";
    const dataBits = [5, 6, 7, 8].includes(cfg.serial_data_bits) ? cfg.serial_data_bits : 8;
    $("serial-data-bits").value = String(dataBits);
    $("serial-parity").value = ["none", "even", "odd"].includes(cfg.serial_parity)
      ? cfg.serial_parity : "none";
    const stopBits = String(cfg.serial_stop_bits == null ? "1" : cfg.serial_stop_bits);
    $("serial-stop-bits").value = ["1", "2"].includes(stopBits) ? stopBits : "1";
    $("serial-flow").value = ["none", "software", "hardware"].includes(cfg.serial_flow_control)
      ? cfg.serial_flow_control : "none";
    $("serial-dtr").checked = cfg.serial_dtr !== false;
    $("serial-rts").checked = cfg.serial_rts !== false;
    $("serial-auto-reconnect").checked = cfg.serial_auto_reconnect === true;
    const txGap = $("serial-tx-gap");
    if (document.activeElement !== txGap) txGap.value = cfg.serial_command_gap_ms != null ? cfg.serial_command_gap_ms : 60;
    const rxIdle = $("serial-idle");
    if (document.activeElement !== rxIdle) rxIdle.value = cfg.serial_idle_ms != null ? cfg.serial_idle_ms : 50;
    syncSerialSettingsState();
    syncSerialPortInfo();
  }

  function markSerialFast(ms = 700) {
    serialFastUntil = Math.max(serialFastUntil, performance.now() + ms);
  }

  function startSerialTick() {
    if (serialTickTimer != null) return;
    const step = () => {
      serialTickTimer = null;
      if (!serialConnected && !serialConnecting) return;
      const now = performance.now();
      // Burst at ~20 ms right after a send/receive; idle at ~60 ms. Use a timer
      // rather than requestAnimationFrame: rAF pauses/throttles when the IDE
      // window is occluded or not repainting, which made serial replies arrive
      // hundreds of milliseconds to seconds late. The host 250 ms timer remains
      // the fallback when the webview itself is fully suspended.
      const interval = now < serialFastUntil ? 20 : 60;
      if (now - serialTickLast >= interval) {
        serialTickLast = now;
        send("serial.tick");
      }
      serialTickTimer = setTimeout(step, interval);
    };
    serialTickTimer = setTimeout(step, 0);
  }

  function stopSerialTick() {
    if (serialTickTimer != null) {
      clearTimeout(serialTickTimer);
      serialTickTimer = null;
    }
  }

  function clearReconnectTimer() {
    if (serialAutoReconnectTimer != null) {
      clearTimeout(serialAutoReconnectTimer);
      serialAutoReconnectTimer = null;
    }
  }

  function setSerialConnected(connected, label) {
    serialConnected = connected;
    serialConnecting = false;
    if (serialConnectTimer != null) { clearTimeout(serialConnectTimer); serialConnectTimer = null; }
    $("btn-serial-connect").disabled = false;
    if (connected) {
      clearReconnectTimer();
      serialReconnectAttempts = 0;
      serialUserDisconnect = false;
      markSerialFast(1500);
      startSerialTick();
    } else {
      stopSerialTick();
    }
    $("btn-serial-connect").textContent = connected ? "Disconnect" : "Connect";
    $("btn-serial-connect").className = connected ? "danger" : "primary";
    $("serial-status").textContent = label || (connected ? "Connected" : "Not connected");
    $("serial-status").className = "status " + (connected ? "ok" : "muted");
  }

  function scheduleSerialReconnect(reason) {
    if (!cfg || !cfg.serial_auto_reconnect || serialUserDisconnect) return;
    if (serialAutoReconnectTimer != null || serialConnecting || serialConnected) return;
    const port = $("serial-port").value || cfg.serial_port || "";
    if (!port) return;
    if (serialReconnectAttempts >= 5) {
      $("serial-status").textContent = `Auto reconnect failed (5 attempts): ${reason || "disconnected"}`;
      $("serial-status").className = "status error";
      return;
    }
    serialReconnectAttempts += 1;
    const attempt = serialReconnectAttempts;
    const delay = Math.min(5000, 1000 * attempt);
    $("serial-status").textContent = `Disconnected; reconnecting in ${Math.round(delay / 1000)}s (${attempt}/5)`;
    $("serial-status").className = "status error";
    serialAutoReconnectTimer = setTimeout(() => {
      serialAutoReconnectTimer = null;
      if (serialConnected || serialConnecting || serialUserDisconnect) return;
      if (!cfg || !cfg.serial_auto_reconnect) return;
      connectSerial(true);
    }, delay);
  }

  function pushSerialLine(raw, ts, tx = false) {
    const text = terminalLineText(raw);
    serialLines.push({ seq: ++serialSeq, ts, raw: text, plain: stripAnsi(text), tx });
    if (serialLines.length > SERIAL_LINES_CAP) serialLines.splice(0, serialLines.length - SERIAL_LINES_CAP);
  }

  function scheduleSerialRender() {
    if (serialRenderQueued) return;
    serialRenderQueued = true;
    requestAnimationFrame(() => {
      serialRenderQueued = false;
      renderSerial();
    });
  }

  function feedSerialText(text, ts) {
    const when = ts ? new Date(ts) : new Date();
    serialPending += text.replace(/\r\n/g, "\n");
    let idx;
    while ((idx = serialPending.indexOf("\n")) >= 0) {
      const line = serialPending.slice(0, idx).replace(/\r$/, "");
      serialPending = serialPending.slice(idx + 1);
      pushSerialLine(line, when);
    }
    if (serialPending.length > 2000) {
      pushSerialLine(terminalLineText(serialPending), when);
      serialPending = "";
    }
    scheduleSerialRender();
  }

  function makeSerialLineElement(line, showTs) {
    const div = document.createElement("div");
    div.className = "serial-line";
    if (showTs && line.ts) {
      const ts = document.createElement("span");
      ts.className = "serial-ts";
      ts.textContent = `[${fmtTime(line.ts)}] `;
      div.appendChild(ts);
    }
    if (line.tx) {
      div.className = "serial-line serial-tx";
      div.textContent = line.raw;
    } else {
      appendAnsi(div, line.raw, ansiState);
    }
    return div;
  }

  function renderSerial(force = false) {
    if (serialPausedRender) return;
    const wrap = $("serial-log-wrap");
    const el = $("serial-log");
    if (!pendingEl) {
      pendingEl = document.createElement("div");
      pendingEl.className = "serial-line";
    }
    // getComputedStyle forces a style flush; checking the theme on every chunk
    // makes fast serial streams noticeably slower, so throttle it to full renders
    // or about once per second.
    const now = Date.now();
    if (force || now - lastThemeCheck > 1000) {
      lastThemeCheck = now;
      const lightNow = detectLightTheme();
      if (lightNow !== themeLight) { themeLight = lightNow; force = true; }
    }
    const stick = $("serial-follow").checked || wrap.scrollHeight - wrap.scrollTop - wrap.clientHeight < 30;
    const filter = $("serial-filter").value.trim().toLowerCase();
    const showTs = $("serial-ts").checked;
    const key = JSON.stringify([filter, showTs, themeLight]);
    const truncated = serialLines.length > 0 && lastRenderedSeq > 0 && serialLines[0].seq > lastRenderedSeq + 1;
    if (force || key !== renderKey || truncated) {
      ansiState = newAnsiState();
      el.textContent = "";
      lastRenderedSeq = serialLines.length ? serialLines[0].seq - 1 : serialSeq;
      renderKey = key;
      const frag = document.createDocumentFragment();
      for (const line of serialLines) {
        if (line.seq <= lastRenderedSeq) continue;
        const div = makeSerialLineElement(line, showTs);
        lastRenderedSeq = line.seq;
        if (!filter || line.plain.toLowerCase().includes(filter)) frag.appendChild(div);
      }
      el.appendChild(frag);
      el.appendChild(pendingEl);
    } else {
      const frag = document.createDocumentFragment();
      let added = false;
      for (const line of serialLines) {
        if (line.seq <= lastRenderedSeq) continue;
        const div = makeSerialLineElement(line, showTs);
        lastRenderedSeq = line.seq;
        if (!filter || line.plain.toLowerCase().includes(filter)) { frag.appendChild(div); added = true; }
      }
      if (added) el.insertBefore(frag, pendingEl);
      // Keep the DOM bounded like serialLines: without this the old line nodes
      // stayed in the document forever and long sessions became sluggish.
      while (el.children.length > SERIAL_LINES_CAP + 1) el.removeChild(el.firstElementChild);
    }
    pendingEl.textContent = "";
    const pendingText = terminalLineText(serialPending);
    if (pendingText && (!filter || stripAnsi(pendingText).toLowerCase().includes(filter))) {
      appendAnsi(pendingEl, pendingText, { ...ansiState });
    }
    if (stick) wrap.scrollTop = wrap.scrollHeight;
  }

  function loadSerialSnapshot(text) {
    serialLines = [];
    serialPending = "";
    lastRenderedSeq = 0;
    if (text) {
      for (const line of text.replace(/\r\n/g, "\n").split("\n")) {
        if (line.endsWith("\r")) pushSerialLine(line.slice(0, -1), null);
        else pushSerialLine(line, null);
      }
      if (serialLines.length && serialLines[serialLines.length - 1].raw === "") serialLines.pop();
    }
    renderSerial(true);
  }

  // ---------- serial quick commands -------------------------------------------
  function renderQuick() {
    $("serial-quick").classList.toggle("hidden", !quickVisible);
    $("btn-quick-toggle").classList.toggle("active", quickVisible);
    const list = $("quick-list");
    list.textContent = "";
    if (!quickCommands.length) {
      const empty = document.createElement("div");
      empty.className = "q-empty";
      empty.textContent = "No quick commands yet; click ＋ to add";
      list.appendChild(empty);
      return;
    }
    quickCommands.forEach((q, index) => {
      const row = document.createElement("div");
      row.className = "q-item";
      const run = document.createElement("button");
      run.className = "q-run";
      run.textContent = q.name || q.text || "(empty)";
      run.title = `${q.text}  [${q.ending === "NONE" ? "no ending" : q.ending}]`;
      run.addEventListener("click", () => runQuick(q));
      const end = document.createElement("span");
      end.className = "q-end";
      end.textContent = q.ending === "LF" ? "LF" : q.ending === "NONE" ? "∅" : "CRLF";
      end.title = "Line ending";
      const edit = document.createElement("button");
      edit.className = "q-act";
      edit.textContent = "✎";
      edit.title = "Edit";
      edit.addEventListener("click", () => openQuickEditor(index));
      const del = document.createElement("button");
      del.className = "q-act";
      del.textContent = "✕";
      del.title = "Delete";
      del.addEventListener("click", () => {
        quickCommands.splice(index, 1);
        if (quickEditing === index) closeQuickEditor();
        persistQuick();
      });
      row.appendChild(run);
      row.appendChild(end);
      row.appendChild(edit);
      row.appendChild(del);
      list.appendChild(row);
    });
  }
  function persistQuick() {
    if (!cfg) return;
    cfg = collectConfig();
    send("config.save", { config: cfg });
    renderQuick();
  }
  function endingChars(token) {
    return token === "LF" ? "\n" : token === "NONE" ? "" : "\r\n";
  }
  function runQuick(q) {
    if (!serialConnected) { toast("Connect the serial port first", true); return; }
    if (!q.text) return;
    markSerialFast(900);
    send("serial.send", { text: q.text, ending: q.ending || "CRLF" });
    send("serial.tick");
    pushSerialLine("→ " + q.text, new Date(), true);
    renderSerial();
  }
  function openQuickEditor(index) {
    quickEditing = index;
    const q = index >= 0 ? quickCommands[index] : { name: "", text: "", ending: "CRLF" };
    $("quick-name").value = q.name || "";
    $("quick-text").value = q.text || "";
    $("quick-ending").value = ["CRLF", "LF", "NONE"].includes(q.ending) ? q.ending : "CRLF";
    $("quick-editor").classList.remove("hidden");
    $("quick-text").focus();
  }
  function closeQuickEditor() {
    quickEditing = -1;
    $("quick-editor").classList.add("hidden");
  }
  function saveQuickEditor() {
    const text = $("quick-text").value.trim();
    const name = $("quick-name").value.trim();
    if (!text) { toast("Enter command text", true); return; }
    const item = { name, text, ending: $("quick-ending").value };
    if (quickEditing >= 0) quickCommands[quickEditing] = item;
    else quickCommands.push(item);
    closeQuickEditor();
    if (!quickVisible) quickVisible = true;
    persistQuick();
  }

  function pushSerialHistory(text) {
    if (!text) return;
    if (serialHistory[serialHistory.length - 1] !== text) serialHistory.push(text);
    if (serialHistory.length > 50) serialHistory.shift();
    serialHistoryIndex = -1;
    serialHistoryDraft = "";
  }

  function recallSerialHistory(direction) {
    const input = $("serial-send-input");
    if (!serialHistory.length) return false;
    if (serialHistoryIndex === -1) {
      if (direction > 0) return false;
      serialHistoryDraft = input.value;
      serialHistoryIndex = serialHistory.length - 1;
    } else {
      serialHistoryIndex += direction;
      if (serialHistoryIndex < 0) serialHistoryIndex = 0;
      if (serialHistoryIndex >= serialHistory.length) {
        serialHistoryIndex = -1;
        input.value = serialHistoryDraft;
        input.setSelectionRange(input.value.length, input.value.length);
        return true;
      }
    }
    input.value = serialHistory[serialHistoryIndex];
    input.setSelectionRange(input.value.length, input.value.length);
    return true;
  }

  function sendSerialInput() {
    if (!serialConnected) { toast("Connect the serial port first", true); return; }
    const input = $("serial-send-input");
    const text = input.value;
    if (!text) return;
    markSerialFast(900);
    send("serial.send", { text });
    send("serial.tick");
    for (const line of text.split(/\r?\n/)) pushSerialLine("→ " + line, new Date(), true);
    pushSerialHistory(text);
    input.value = "";
    renderSerial();
  }
