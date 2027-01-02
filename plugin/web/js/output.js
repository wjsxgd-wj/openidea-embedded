"use strict";
  // ---------- build output --------------------------------------------------------
  // `(?!\w|\.\w)` keeps filenames such as failed.c / done.c.obj out of the
  // classification while still matching `error:`, `failed (exit code 1)`, etc.
  const LOG_ERROR_RE = /\berrors?(?![\w-]|\.\w)|\bfatal(?![\w-]|\.\w)|\bfailed(?![\w-]|\.\w)|\bfailing(?![\w-]|\.\w)|\bfailure(?![\w-]|\.\w)|\bfails(?![\w-]|\.\w)|\babort(?:ed|ing)?(?![\w-]|\.\w)|\bpanic(?:ked|s)?(?![\w-]|\.\w)|\bexception(?![\w-]|\.\w)|\bcancell?ed(?![\w-]|\.\w)|\bcannot(?![\w-]|\.\w)|\bcan't\b|\bcould\s+not\b|\bcouldn't\b|\bunable\s+to\b|\bundefined\s+reference\b|\bmultiple\s+definition\b|\bunresolved\s+(?:symbol|external)\b|\bno\s+such\s+file\b|\bpermission\s+denied\b|\bconnection\s+(?:refused|failed|timed\s+out)\b|\bexit\s+(?:code|status)\s*[:=]?\s*[1-9]\d*\b|\breturned\s+(?:exit\s+)?code\s+[1-9]\d*\b|\bnot\s+found\b|\b(?:target|device|host|server|probe)\s+(?:is\s+)?unreachable\b|\[error\]|\*\*\*\s|build\s+stopped\b/i;
  const LOG_WARN_RE = /\bwarn(?:ing)?s?(?![\w-]|\.\w)|\bdeprecated(?![\w-]|\.\w)|\bskipping(?![\w-]|\.\w)/i;
  const LOG_OK_RE = /\bO\.K\.?(?!\w)|\bOK(?![\w-]|\.\w)|\bsuccess(?:fully|ful)?(?![\w-]|\.\w)|\bsucceed(?:ed|s|ing)?(?![\w-]|\.\w)|\bcompleted?(?![\w-]|\.\w)|\bfinished(?![\w-]|\.\w)|\bdone(?![\w-]|\.\w)|\bpassed(?![\w-]|\.\w)|\bverified(?![\w-]|\.\w)|\bbuilt\s+target\b|\bbuild\s+files\s+have\s+been\s+written\b/i;

  function classifyLogLine(rawLine) {
    const line = rawLine.replace(/\r$/, "");
    if (!line.trim()) return "";
    const scan = line
      .replace(/\b(?:0|no|zero)\s+errors?\b/ig, "")
      .replace(/\b0\s+warnings?\b/ig, "");
    if (LOG_ERROR_RE.test(scan)) return "error";
    if (LOG_WARN_RE.test(scan)) return "warn";
    if (LOG_OK_RE.test(scan)) return "ok";
    return "";
  }

  function setLogLineElement(span, text) {
    const level = classifyLogLine(text);
    span.className = "log-line" + (level ? " log-" + level : "");
    span.textContent = text;
  }

  function resetBuildLogDom() {
    $("build-log").textContent = "";
    buildLogPendingEl = null;
    buildLogPendingText = "";
  }

  // Append only the new lines/spans; the existing DOM nodes stay untouched.
  // A trailing partial line is reused and reclassified as chunks continue.
  function appendBuildLogChunk(text) {
    const el = $("build-log");
    const combined = buildLogPendingText + text;
    if (!combined.includes("\n")) {
      if (!buildLogPendingEl) {
        buildLogPendingEl = document.createElement("span");
        el.appendChild(buildLogPendingEl);
      }
      buildLogPendingText = combined;
      setLogLineElement(buildLogPendingEl, combined);
      return;
    }
    const parts = combined.split("\n");
    let current = buildLogPendingEl;
    if (!current) {
      current = document.createElement("span");
      el.appendChild(current);
    }
    setLogLineElement(current, parts[0]);
    el.appendChild(document.createTextNode("\n"));
    for (let i = 1; i < parts.length - 1; i += 1) {
      const span = document.createElement("span");
      setLogLineElement(span, parts[i]);
      el.appendChild(span);
      el.appendChild(document.createTextNode("\n"));
    }
    const tail = parts[parts.length - 1];
    buildLogPendingEl = null;
    buildLogPendingText = "";
    if (tail !== "") {
      const span = document.createElement("span");
      setLogLineElement(span, tail);
      el.appendChild(span);
      buildLogPendingEl = span;
      buildLogPendingText = tail;
    }
  }

  function appendBuildLog(text) {
    const wrap = $("tab-output");
    const stick = wrap.scrollHeight - wrap.scrollTop - wrap.clientHeight < 40;
    let chunk = String(text ?? "");
    if (buildLogSkipLF && chunk.startsWith("\n")) chunk = chunk.slice(1);
    buildLogSkipLF = chunk.endsWith("\r");
    chunk = chunk.replace(/\r\n?/g, "\n");
    if (!chunk) {
      if (stick) wrap.scrollTop = wrap.scrollHeight;
      return;
    }
    buildLog += chunk;
    if (buildLog.length > BUILD_LOG_CAP) {
      const keep = Math.floor(BUILD_LOG_CAP * 0.75);
      let sliced = buildLog.slice(buildLog.length - keep);
      const nl = sliced.indexOf("\n");
      if (nl >= 0 && nl < sliced.length - 1) sliced = sliced.slice(nl + 1);
      buildLog = sliced;
      resetBuildLogDom();
      appendBuildLogChunk(buildLog);
    } else {
      appendBuildLogChunk(chunk);
    }
    if (stick) wrap.scrollTop = wrap.scrollHeight;
  }

  function clearBuildOutput() {
    buildLog = "";
    buildLogSkipLF = false;
    buildDiagnostics = [];
    resetBuildLogDom();
    renderBuildProblems();
    $("tab-output").scrollTop = 0;
  }

  function hideOutputMenu() {
    $("output-context-menu").classList.add("hidden");
  }

  function showOutputMenu(x, y) {
    const menu = $("output-context-menu");
    menu.classList.remove("hidden");
    const left = Math.max(4, Math.min(x, window.innerWidth - menu.offsetWidth - 4));
    const top = Math.max(4, Math.min(y, window.innerHeight - menu.offsetHeight - 4));
    menu.style.left = left + "px";
    menu.style.top = top + "px";
  }

  function setJobStatus(text, cls = "muted") {
    const el = $("job-status");
    el.textContent = text;
    el.className = "status " + cls;
  }

  function updateJobButtons() {
    for (const id of ["btn-configure", "btn-menuconfig", "btn-build", "btn-rebuild", "btn-clean", "btn-flash", "btn-build-flash"]) {
      $(id).disabled = busy;
    }
    const analyze = $("btn-analyze-run");
    if (analyze) {
      const hasCommand = !!($("cfg-analyze_cmd").value || "").trim();
      analyze.disabled = busy || !hasCommand;
    }
    $("btn-cancel").disabled = !running;
  }

  function startJob(op) {
    if (busy) return;
    activateTab("output");
    busy = true;
    updateJobButtons();
    send(op);
  }
