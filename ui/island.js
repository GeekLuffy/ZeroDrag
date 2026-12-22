(() => {
  const invoke = window.__TAURI__?.core?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const dot = document.getElementById("islandDot");
  const text = document.getElementById("islandText");
  const stopBtn = document.getElementById("islandStopBtn");
  const allowBtn = document.getElementById("islandAllowBtn");
  const denyBtn = document.getElementById("islandDenyBtn");
  const APPROVE_SETTLE_MS = 500;
  let confirmShownAt = 0;
  let pendingActionId = null;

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
    try {
      await invoke("approve_pending_action", { actionId });
    } catch (e) {
      if (pendingActionId !== actionId) return;
      text.textContent = `Approve failed: ${e}`;
      dot.className = "dot error";
    } finally { allowBtn.disabled = false; }
  });

  denyBtn?.addEventListener("click", async () => {
    if (!invoke) return;
    const actionId = pendingActionId;
    setConfirmMode(false);
    text.textContent = "Cancelled";
    dot.className = "dot";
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
    } catch (_) {}
  });

  if (listen) {
    listen("zerodrag://event", (ev) => {
      const p = ev.payload;
      if (!p) return;
      if (p.kind === "status") {
        setConfirmMode(false);
        text.textContent = p.message || "Ready";
        const busy = /listening|transcrib|planning|hearing/i.test(p.message || "");
        dot.className = busy ? "dot active" : "dot";
      } else if (p.kind === "executed") {
        setConfirmMode(false);
        text.textContent = `Done: ${p.line}`;
        dot.className = "dot";
      } else if (p.kind === "error" || p.kind === "aborted") {
        setConfirmMode(false);
        text.textContent = p.message || "Error";
        dot.className = "dot error";
      } else if (p.kind === "confirm") {
        pendingActionId = typeof p.action_id === "number" ? p.action_id : null;
        text.textContent = `Allow ${p.line}?`;
        text.title = `${p.tier || "Confirm"}: ${p.reason || ""}\n${p.line || ""}`.trim();
        dot.className = "dot active";
        setConfirmMode(true);
      }
    }).catch(() => {});
  }
})();
