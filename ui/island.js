(() => {
  const invoke = window.__TAURI__?.core?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const dot = document.getElementById("islandDot");
  const text = document.getElementById("islandText");
  const stopBtn = document.getElementById("islandStopBtn");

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
        text.textContent = p.message || "Ready";
        const busy = /listening|transcrib|planning|hearing/i.test(p.message || "");
        dot.className = busy ? "dot active" : "dot";
      } else if (p.kind === "executed") {
        text.textContent = `Done: ${p.line}`;
        dot.className = "dot";
      } else if (p.kind === "error" || p.kind === "aborted") {
        text.textContent = p.message || "Error";
        dot.className = "dot error";
      } else if (p.kind === "confirm") {
        text.textContent = `Confirm: ${p.line}`;
        dot.className = "dot active";
      }
    });
  }
})();
