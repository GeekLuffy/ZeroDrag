(() => {
  const invoke = window.__TAURI__?.core?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const shell = document.getElementById("islandShell");
  const dot = document.getElementById("islandDot");
  const text = document.getElementById("islandText");
  const stopBtn = document.getElementById("islandStopBtn");
  const allowBtn = document.getElementById("islandAllowBtn");
  const denyBtn = document.getElementById("islandDenyBtn");
  const APPROVE_SETTLE_MS = 500;
  let confirmShownAt = 0;
  let pendingActionId = null;

  function setVisualState(mode) {
    if (!shell) return;
    shell.classList.remove("state-active", "state-done", "state-error");
    if (mode === "active") shell.classList.add("state-active");
    else if (mode === "done") shell.classList.add("state-done");
    else if (mode === "error") shell.classList.add("state-error");
  }

  function setConfirmMode(active) {
    allowBtn?.classList.toggle("hidden", !active);
    denyBtn?.classList.toggle("hidden", !active);
    stopBtn?.classList.toggle("hidden", active);
    if (active) {
      confirmShownAt = Date.now();
    } else {
      pendingActionId = null;
      text.title = "";
    }
  }

  allowBtn?.addEventListener("click", async () => {
    if (!invoke) return;
    // Ignore clicks in the first 500ms so an in-flight click cannot approve accidentally.
    if (Date.now() - confirmShownAt < APPROVE_SETTLE_MS) return;
    const actionId = pendingActionId;
    allowBtn.disabled = true;
    text.textContent = "Press physical F8 within 10s";
    dot.className = "dot active";
    setVisualState("active");
    try {
      await invoke("approve_pending_action", { actionId });
    } catch (e) {
      if (pendingActionId !== actionId) return;
      text.textContent = `Approve failed: ${e}`;
      dot.className = "dot error";
      setVisualState("error");
    } finally { allowBtn.disabled = false; }
  });

  denyBtn?.addEventListener("click", async () => {
    if (!invoke) return;
    const actionId = pendingActionId;
    setConfirmMode(false);
    text.textContent = "Cancelled";
    dot.className = "dot";
    setVisualState("idle");
    try {
      await invoke("reject_pending_action", { actionId });
    } catch (_) {}
  });

  stopBtn?.addEventListener("click", async () => {
    if (!invoke) return;
    try {
      await invoke("abort_agent");
      text.textContent = "Stopped";
      dot.className = "dot error";
      setVisualState("error");
    } catch (_) {}
  });

  if (listen) {
    listen("zerodrag://island-state", (ev) => {
      if (!shell) return;
      if (ev.payload === "hiding") {
        shell.classList.remove("enter");
        shell.classList.add("hiding");
      } else if (ev.payload === "show") {
        const wasHidden = shell.classList.contains("hiding") || !shell.classList.contains("enter");
        shell.classList.remove("hiding");
        if (wasHidden) {
          shell.classList.remove("enter");
          void shell.offsetWidth;
          shell.classList.add("enter");
        }
      }
    }).catch(() => {});

    listen("zerodrag://event", (ev) => {
      const p = ev.payload;
      if (!p) return;
      if (p.kind === "status") {
        setConfirmMode(false);
        const msg = p.message || "Ready";
        text.textContent = msg;
        const busy = /listening|transcrib|planning|hearing|running/i.test(msg);
        const done = /^done\b/i.test(msg);
        dot.className = busy ? "dot active" : "dot";
        setVisualState(busy ? "active" : done ? "done" : "idle");
      } else if (p.kind === "executed") {
        setConfirmMode(false);
        text.textContent = `Done: ${p.line}`;
        dot.className = "dot";
        setVisualState("done");
      } else if (p.kind === "error" || p.kind === "aborted") {
        setConfirmMode(false);
        text.textContent = p.message || "Error";
        dot.className = "dot error";
        setVisualState("error");
      } else if (p.kind === "confirm") {
        pendingActionId = typeof p.action_id === "number" ? p.action_id : null;
        text.textContent = `Allow ${p.line}?`;
        text.title = `${p.tier || "Confirm"}: ${p.reason || ""}\n${p.line || ""}`.trim();
        dot.className = "dot active";
        setVisualState("active");
        setConfirmMode(true);
      }
    }).catch(() => {});
  }
})();
