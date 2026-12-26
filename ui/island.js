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

  function applyAppearance(cfg) {
    if (!cfg) return;
    const root = document.documentElement;
    const theme = cfg.theme === "light" ? "light" : "dark";
    const skin = cfg.skin || theme;
    root.setAttribute("data-theme", theme);
    root.setAttribute("data-skin", skin);
    const size = cfg.size === "mini" || cfg.size === "compact" ? cfg.size : "standard";
    root.setAttribute("data-size", size);
    root.setAttribute("data-font", cfg.font || "system");
    root.setAttribute("data-radius", cfg.radius || "rounded");
    root.setAttribute("data-motion", cfg.motion === "reduced" ? "reduced" : "full");
    const accent = cfg.accent || "default";
    if (accent === "default") {
      root.removeAttribute("data-accent");
    } else {
      root.setAttribute("data-accent", accent);
      if (accent === "custom" && cfg.customAccent) {
        root.style.setProperty("--custom-accent", cfg.customAccent);
      }
    }
  }

  function restoreAppearanceFromStorage() {
    try {
      const skinChoice = localStorage.getItem("zd.skin") || localStorage.getItem("zd.theme") || "dark";
      const prefersDark = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)").matches : true;
      const effectiveSkin = skinChoice === "system" ? (prefersDark ? "dark" : "light") : skinChoice;
      const effectiveTheme = effectiveSkin === "light" || effectiveSkin === "paper" ? "light" : "dark";
      applyAppearance({
        theme: effectiveTheme,
        skin: effectiveSkin,
        accent: localStorage.getItem("zd.accent") || "default",
        customAccent: localStorage.getItem("zd.customAccent") || "#6366f1",
        font: localStorage.getItem("zd.font") || "system",
        radius: localStorage.getItem("zd.radius") || "rounded",
        motion: localStorage.getItem("zd.motion") || "full",
        size: localStorage.getItem("zd.islandSize") || "standard",
      });
    } catch (_) {}
  }

  restoreAppearanceFromStorage();
  window.addEventListener("storage", restoreAppearanceFromStorage);
  window.matchMedia?.("(prefers-color-scheme: dark)")?.addEventListener?.("change", restoreAppearanceFromStorage);

  function ensureVisible() {
    if (!shell) return;
    const wasHidden = shell.classList.contains("hiding");
    shell.classList.remove("hiding");
    if (wasHidden || !shell.classList.contains("enter")) {
      shell.classList.remove("enter");
      void shell.offsetWidth;
      shell.classList.add("enter");
    }
  }

  function setVisualState(mode) {
    if (!shell) return;
    shell.classList.remove("state-active", "state-done", "state-error");
    if (mode === "active") shell.classList.add("state-active");
    else if (mode === "done") shell.classList.add("state-done");
    else if (mode === "error") shell.classList.add("state-error");
  }

  function setConfirmMode(active, showStop = false) {
    allowBtn?.classList.toggle("hidden", !active);
    denyBtn?.classList.toggle("hidden", !active);
    stopBtn?.classList.toggle("hidden", active || !showStop);
    if (active) {
      confirmShownAt = Date.now();
    } else {
      pendingActionId = null;
      text.title = "";
    }
  }

  // Start clean with Stop hidden until an active task starts.
  setConfirmMode(false, false);

  allowBtn?.addEventListener("click", async () => {
    if (!invoke) return;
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
    setConfirmMode(false, false);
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
      setConfirmMode(false, false);
      text.textContent = "Stopped";
      dot.className = "dot error";
      setVisualState("error");
    } catch (_) {}
  });

  if (listen) {
    listen("zerodrag://island-appearance", (ev) => {
      applyAppearance(ev.payload);
    }).catch(() => {});

    listen("zerodrag://island-state", (ev) => {
      if (!shell) return;
      if (ev.payload === "hiding") {
        shell.classList.remove("enter");
        shell.classList.add("hiding");
      } else if (ev.payload === "show") {
        ensureVisible();
      }
    }).catch(() => {});

    listen("zerodrag://event", (ev) => {
      const p = ev.payload;
      if (!p) return;
      ensureVisible();
      if (p.kind === "status") {
        const msg = p.message || "Ready";
        text.textContent = msg;
        const busy = /listening|transcrib|planning|hearing|running/i.test(msg);
        const done = /^done\b|ready$/i.test(msg);
        setConfirmMode(false, busy);
        dot.className = busy ? "dot active" : "dot";
        setVisualState(busy ? "active" : done ? "done" : "idle");
      } else if (p.kind === "executed") {
        setConfirmMode(false, false);
        text.textContent = `Done: ${p.line}`;
        dot.className = "dot";
        setVisualState("done");
      } else if (p.kind === "error" || p.kind === "aborted") {
        setConfirmMode(false, false);
        text.textContent = p.message || "Error";
        dot.className = "dot error";
        setVisualState("error");
      } else if (p.kind === "confirm") {
        pendingActionId = typeof p.action_id === "number" ? p.action_id : null;
        text.textContent = `Allow ${p.line}?`;
        text.title = `${p.tier || "Confirm"}: ${p.reason || ""}\n${p.line || ""}`.trim();
        dot.className = "dot active";
        setVisualState("active");
        setConfirmMode(true, false);
      }
    }).catch(() => {});
  }
})();
