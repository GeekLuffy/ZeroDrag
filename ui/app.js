(() => {
  const invoke = window.__TAURI__?.core?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const appWindow = window.__TAURI__?.window?.getCurrentWindow?.();

  const state = {
    mode: "Drive",
    voiceEnabled: false,
    activePage: "command",
    logsTab: "overview",
    logFilter: "all",
    logSearch: "",
    lastGoal: "",
    diskLogsLoaded: false,
    providers: [],
    selectedProvider: "Gemini",
    activeProvider: "Gemini",
    activeModel: "gemini-3.5-flash-lite",
    running: false,
    fastPath: null,
    logs: [],
    routines: [],
  };

  function friendlyTierLabel(tier) {
    const raw = String(tier || "");
    if (raw.includes("Tier3") || raw.includes("Critical")) return "Sensitive action";
    if (raw.includes("Tier2") || raw.includes("High")) return "Needs review";
    if (raw.includes("Tier0") || raw.includes("ReadOnly")) return "Info";
    return "Standard action";
  }

  let previewTimer;
  let previewVersion = 0;
  function renderRoute() {
    const version = ++previewVersion;
    clearTimeout(previewTimer);
    const local = state.fastPath && state.mode !== "Guide";
    const button = document.getElementById("routeSettings");
    button.dataset.enabled = String(Boolean(local));
    document.getElementById("routeLabel").textContent =
      state.fastPath === null ? "Routing unavailable" :
      !state.fastPath ? "Fast path off" :
      state.mode === "Guide" ? "Guide mode" : "Local first";
    button.title = local
      ? "Supported commands run locally. Other requests may use your model. Open settings."
      : "Open fast path settings";
    const goal = document.getElementById("goalInput").value.trim();
    if (!local || !goal || !invoke || goal.length > 4096) return;
    previewTimer = setTimeout(async () => {
      try {
        const steps = await invoke("preview_local_steps", { goal, aliases: state.aliases || {} });
        if (version !== previewVersion) return;
        document.getElementById("routeLabel").textContent =
          steps == null ? "May use model" : steps === 0 ? "Local reply" :
          steps === 1 ? "1 local action" : steps + " local actions";
        button.dataset.enabled = String(steps != null);
      } catch {
        // The general routing indicator remains valid without a preview.
      }
    }, 180);
  }

  let usageTimer;
  function scheduleUsage() {
    clearTimeout(usageTimer);
    usageTimer = setTimeout(loadUsageSummary, 250);
  }

  let liveTask = {
    goal: "",
    action: "",
    steps: 0,
    startedAt: 0,
    timerId: null,
  };

  function formatElapsed(ms) {
    const totalSec = Math.max(0, Math.floor(ms / 1000));
    const mins = Math.floor(totalSec / 60);
    const secs = totalSec % 60;
    return `${mins}:${String(secs).padStart(2, "0")}`;
  }

  function showPauseState(paused) {
    const button = document.getElementById("livePause");
    button.dataset.paused = String(paused);
    button.textContent = paused ? "Resume" : "Pause";
    button.title = paused ? "Resume this task" : "Pause after the current step or batch";
    document.getElementById("runState").textContent = paused ? "Paused" : "Running";
  }

  function recordStep(p) {
    const model = p.model_used || "No model response";
    const label = (p.fallback_used ? "Fallback | " : "") + model;
    const ms = p.model_used === "Local" ? p.exec_ms : p.llm_ms;
    const metric = document.getElementById("liveMetric");
    metric.textContent = (ms < 1000 ? ms + " ms" : (ms / 1000).toFixed(1) + "s") + " · " + label;
    const row = document.createElement("li");
    const phases = document.createElement("small");
    phases.textContent = `Capture ${p.capture_ms} ms · UIA ${p.uia_ms} ms · LLM ${p.llm_ms} ms · Execute ${p.exec_ms} ms`;
    metric.title = phases.textContent;
    row.textContent = `Step ${p.step} · ${p.total_ms} ms · ${label}`;
    row.append(phases);
    document.getElementById("runSteps").prepend(row);
    document.getElementById("runTimeline").hidden = false;
    liveTask.steps = p.step;
    renderLiveTask();
  }

  function renderLiveTask() {
    const bar = document.getElementById("liveTaskBar");
    if (!bar) return;
    if (!state.running && !liveTask.startedAt) {
      bar.classList.add("hidden");
      return;
    }
    bar.classList.remove("hidden");
    const goalEl = document.getElementById("liveTaskGoal");
    const stepEl = document.getElementById("liveTaskStepBadge");
    const timeEl = document.getElementById("liveTaskElapsed");
    const actEl = document.getElementById("liveTaskAction");
    if (goalEl) goalEl.textContent = liveTask.goal || state.lastGoal || "Running task...";
    if (stepEl) stepEl.textContent = `Step ${liveTask.steps}`;
    if (timeEl) timeEl.textContent = liveTask.startedAt ? formatElapsed(Date.now() - liveTask.startedAt) : "0:00";
    if (actEl) actEl.textContent = liveTask.action || "Thinking...";
  }

  function startLiveTask(goal, action) {
    if (!liveTask.startedAt) {
      liveTask.startedAt = Date.now();
      liveTask.steps = 0;
    }
    if (goal) liveTask.goal = String(goal).trim();
    if (action) liveTask.action = String(action).trim();
    if (!liveTask.timerId) {
      liveTask.timerId = setInterval(() => {
        if (!state.running) {
          clearInterval(liveTask.timerId);
          liveTask.timerId = null;
          return;
        }
        const timeEl = document.getElementById("liveTaskElapsed");
        if (timeEl && liveTask.startedAt) {
          timeEl.textContent = formatElapsed(Date.now() - liveTask.startedAt);
        }
      }, 1000);
    }
    renderLiveTask();
  }

  function updateLiveTask(action, incrementStep) {
    if (!liveTask.startedAt) {
      startLiveTask(state.lastGoal || "", action);
    }
    if (incrementStep) liveTask.steps += 1;
    if (action) liveTask.action = String(action).trim();
    renderLiveTask();
  }

  function stopLiveTask() {
    document.getElementById("runState").textContent = "Ended";
    if (liveTask.timerId) {
      clearInterval(liveTask.timerId);
      liveTask.timerId = null;
    }
    liveTask.startedAt = 0;
    liveTask.goal = "";
    liveTask.action = "";
    liveTask.steps = 0;
    const bar = document.getElementById("liveTaskBar");
    if (bar) bar.classList.add("hidden");
  }

  function isRecoverableStepWarning(msg) {
    const lower = String(msg || "").toLowerCase();
    return (
      lower.includes("does not support") ||
      lower.includes("no enabled ui element") ||
      lower.includes("no pixel change") ||
      lower.includes("could not focus") ||
      lower.includes("protected window layout") ||
      lower.includes("foreground window changed")
    );
  }

  function setAgentRunning(running) {
    if (state.running && !running) {
      scheduleUsage();
      stopLiveTask();
    } else if (!state.running && running) {
      startLiveTask(state.lastGoal || "", "Planning...");
    }
    state.running = Boolean(running);
    const stopBtn = document.getElementById("stopAgentBtn");
    const runBtn = document.getElementById("runGoalBtn");
    const pill = document.getElementById("statusPill");
    if (stopBtn) stopBtn.classList.toggle("hidden", !state.running);
    if (runBtn) runBtn.classList.toggle("is-dim", state.running);
    if (pill) pill.classList.toggle("is-busy", state.running);
    renderLiveTask();
  }

  function isIdleStatusMessage(msg) {
    const s = String(msg || "").toLowerCase();
    return (
      !s ||
      s === "ready" ||
      s.startsWith("paused") ||
      s === "listening" ||
      s === "listening..." ||
      s === "error" ||
      s.startsWith("step error:") ||
      s === "aborted" ||
      s.startsWith("done") ||
      s.includes("cancelled") ||
      s.includes("stopped") ||
      s.includes("active and listening")
    );
  }

  function escHtml(s) {
    return String(s ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#39;");
  }

  // Persist & restore appearance preferences (legibility + density + theme studio)
  const systemDarkQuery = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
  let currentIslandPosition = "top_center";
  let currentIslandSize = "standard";

  function applyPref(attr, key, val) {
    document.documentElement.setAttribute(attr, val);
    localStorage.setItem(key, val);
  }

  function contrastInkForHex(hex) {
    const clean = String(hex || "").replace("#", "").trim();
    if (!/^[0-9a-fA-F]{6}$/.test(clean)) return "#ffffff";
    const r = parseInt(clean.slice(0, 2), 16) / 255;
    const g = parseInt(clean.slice(2, 4), 16) / 255;
    const b = parseInt(clean.slice(4, 6), 16) / 255;
    const lin = (c) => (c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4));
    const lum = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    return lum > 0.36 ? "#0b0e14" : "#ffffff";
  }

  function resolveSkin(skinChoice) {
    const allowed = ["system", "dark", "light", "oled", "slate", "paper"];
    const choice = allowed.includes(skinChoice) ? skinChoice : "dark";
    if (choice === "system") {
      const dark = systemDarkQuery ? systemDarkQuery.matches : true;
      return { choice, effectiveSkin: dark ? "dark" : "light", effectiveTheme: dark ? "dark" : "light" };
    }
    const effectiveTheme = choice === "light" || choice === "paper" ? "light" : "dark";
    return { choice, effectiveSkin: choice, effectiveTheme };
  }

  function syncIslandAppearance(overrides = {}) {
    const skinChoice = localStorage.getItem("zd.skin") || localStorage.getItem("zd.theme") || "dark";
    const resolved = resolveSkin(skinChoice);
    const accent = localStorage.getItem("zd.accent") || "default";
    const customAccent = localStorage.getItem("zd.customAccent") || "#6366f1";
    const font = localStorage.getItem("zd.font") || "system";
    const radius = localStorage.getItem("zd.radius") || "rounded";
    const motion = localStorage.getItem("zd.motion") || "full";
    const payload = {
      theme: resolved.effectiveTheme,
      skin: resolved.effectiveSkin,
      accent,
      customAccent,
      customInk: contrastInkForHex(customAccent),
      font,
      radius,
      motion,
      position: overrides.position || currentIslandPosition,
      size: overrides.size || currentIslandSize,
    };
    localStorage.setItem("zd.islandSize", payload.size);
    localStorage.setItem("zd.islandPosition", payload.position);
    if (invoke) {
      invoke("sync_island_appearance", { payload }).catch(() => {});
    }
  }

  function applySkinChoice(skinChoice, persist = true) {
    const resolved = resolveSkin(skinChoice);
    document.documentElement.setAttribute("data-theme", resolved.effectiveTheme);
    document.documentElement.setAttribute("data-skin", resolved.effectiveSkin);
    if (persist) {
      localStorage.setItem("zd.skin", resolved.choice);
      localStorage.setItem("zd.theme", resolved.effectiveTheme);
    }
    document.querySelectorAll(".theme-picker [data-skin]").forEach((b) => {
      b.classList.toggle("active", b.dataset.skin === resolved.choice);
    });
    syncIslandAppearance();
  }

  function applyAccentChoice(accent, customHex = null, persist = true) {
    const customInput = document.getElementById("customAccentInput");
    const customHexEl = document.getElementById("customAccentHex");
    const customWrap = customInput?.closest(".accent-custom-wrap");
    const hex = customHex || localStorage.getItem("zd.customAccent") || "#6366f1";
    if (accent === "custom") {
      document.documentElement.setAttribute("data-accent", "custom");
      document.documentElement.style.setProperty("--custom-accent", hex);
      document.documentElement.style.setProperty("--custom-accent-ink", contrastInkForHex(hex));
    } else if (accent === "default") {
      document.documentElement.removeAttribute("data-accent");
    } else {
      document.documentElement.setAttribute("data-accent", accent);
    }
    if (persist) {
      localStorage.setItem("zd.accent", accent);
      if (customHex) localStorage.setItem("zd.customAccent", hex);
    }
    if (customInput) customInput.value = hex;
    if (customHexEl) customHexEl.textContent = hex.toLowerCase();
    customWrap?.classList.toggle("active", accent === "custom");
    document.querySelectorAll(".accent-swatch").forEach((b) => b.classList.toggle("active", b.dataset.accent === accent));
    syncIslandAppearance();
  }

  function syncIslandButtons(pos, size) {
    currentIslandPosition = pos || "top_center";
    currentIslandSize = size || "standard";
    document.querySelectorAll(".island-pos-btn").forEach((b) => {
      b.classList.toggle("active", b.dataset.islandPos === currentIslandPosition);
    });
    document.querySelectorAll(".island-size-btn").forEach((b) => {
      b.classList.toggle("active", b.dataset.islandSize === currentIslandSize);
    });
  }

  function restorePrefs() {
    const savedSkin = localStorage.getItem("zd.skin") || localStorage.getItem("zd.theme") || "dark";
    const contrast = localStorage.getItem("zd.contrast") || "normal";
    const density = localStorage.getItem("zd.density") || "comfortable";
    const motion = localStorage.getItem("zd.motion") || "full";
    const opacity = Number(localStorage.getItem("zd.opacity") || 100);
    const scale = localStorage.getItem("zd.scale") || "100";
    const accent = localStorage.getItem("zd.accent") || "default";
    const customAccent = localStorage.getItem("zd.customAccent") || "#6366f1";
    const font = localStorage.getItem("zd.font") || "system";
    const radius = localStorage.getItem("zd.radius") || "rounded";
    const dock = localStorage.getItem("zd.dock") || "floating";
    document.documentElement.setAttribute("data-contrast", contrast);
    document.documentElement.setAttribute("data-density", density);
    document.documentElement.setAttribute("data-motion", motion);
    document.documentElement.setAttribute("data-font", font);
    document.documentElement.setAttribute("data-radius", radius);
    document.documentElement.setAttribute("data-dock", dock);
    applySkinChoice(savedSkin, false);
    applyAccentChoice(accent, customAccent, false);
    const clampedOpacity = Number.isFinite(opacity) ? Math.min(100, Math.max(70, opacity)) : 100;
    document.documentElement.style.setProperty("--ui-opacity", (clampedOpacity / 100).toFixed(2));
    const scaleRatio = Math.min(1.25, Math.max(0.85, (Number(scale) || 100) / 100));
    document.documentElement.style.setProperty("--ui-scale", scaleRatio.toFixed(2));
    const opInput = document.getElementById("cfgOpacity");
    const opVal = document.getElementById("opacityValue");
    if (opInput) opInput.value = String(clampedOpacity);
    if (opVal) opVal.textContent = `${clampedOpacity}%`;
    document.querySelectorAll(".scale-btn").forEach((b) => b.classList.toggle("active", b.dataset.scale === scale));
    document.querySelectorAll(".font-btn").forEach((b) => b.classList.toggle("active", b.dataset.font === font));
    document.querySelectorAll(".radius-btn").forEach((b) => b.classList.toggle("active", b.dataset.radius === radius));
    document.querySelectorAll(".dock-style-btn").forEach((b) => b.classList.toggle("active", b.dataset.dock === dock));
    syncIslandButtons(
      localStorage.getItem("zd.islandPosition") || "top_center",
      localStorage.getItem("zd.islandSize") || "standard",
    );
    if (localStorage.getItem("zd.onboarded") === "1") {
      document.getElementById("onboardingCard")?.classList.add("hidden");
    } else {
      document.getElementById("onboardingCard")?.classList.remove("hidden");
    }
    document.getElementById("contrastToggleBtn").textContent = contrast === "high" ? "High" : "Normal";
    document.getElementById("densityToggleBtn").textContent = density === "compact" ? "Compact" : "Comfortable";
    document.getElementById("motionToggleBtn").textContent = motion === "reduced" ? "Reduced" : "Full";
  }

  systemDarkQuery?.addEventListener?.("change", () => {
    if ((localStorage.getItem("zd.skin") || "dark") === "system") {
      applySkinChoice("system", false);
    }
  });

  // Resting-center raised-cosine dock magnification
  function initDockMagnification() {
    const dock = document.getElementById("osDock");
    const items = Array.from(dock.querySelectorAll(".dock-item"));
    let restingCenters = [];
    let targetScales = items.map(() => 1);
    let currentScales = items.map(() => 1);
    let rafId = null;

    function measureCenters() {
      restingCenters = items.map((el) => {
        const r = el.getBoundingClientRect();
        return r.left + r.width / 2;
      });
    }

    function animate() {
      let moving = false;
      for (let i = 0; i < items.length; i++) {
        const diff = targetScales[i] - currentScales[i];
        currentScales[i] += diff * 0.22;
        if (Math.abs(diff) > 0.002) moving = true;
        else currentScales[i] = targetScales[i];
        const lift = (currentScales[i] - 1) * 18;
        items[i].style.transform = `translateY(${-lift.toFixed(2)}px) scale(${currentScales[i].toFixed(3)})`;
      }
      if (moving) rafId = requestAnimationFrame(animate);
      else rafId = null;
    }

    dock.addEventListener("mouseenter", measureCenters);
    dock.addEventListener("mousemove", (e) => {
      if (document.documentElement.getAttribute("data-motion") === "reduced") return;
      if (!restingCenters.length) measureCenters();
      const radius = 140;
      targetScales = restingCenters.map((cx) => {
        const d = Math.abs(e.clientX - cx);
        if (d >= radius) return 1;
        const t = 0.5 * (1 + Math.cos((Math.PI * d) / radius));
        return 1 + 0.18 * t;
      });
      if (!rafId) rafId = requestAnimationFrame(animate);
    });

    dock.addEventListener("mouseleave", () => {
      targetScales = items.map(() => 1);
      if (!rafId) rafId = requestAnimationFrame(animate);
    });
  }

  let reloadSettings;
  function switchPage(page) {
    state.activePage = page;
    document.querySelectorAll(".page").forEach((p) => {
      p.classList.toggle("active", p.id === `page-${page}`);
    });
    document.querySelectorAll(".dock-item").forEach((d) => {
      d.classList.toggle("active", d.dataset.page === page);
    });
    if (page === "windows") {
      refreshWindows();
      refreshRoutines();
    }
    if (page === "logs") {
      if (!state.diskLogsLoaded) loadDiskLogs();
      loadUsageSummary();
      if (state.logsTab === "raw") renderStreams();
    }
    if (page === "command") {
      refreshUia();
      document.getElementById("goalInput")?.focus();
    }
    if (page === "settings") reloadSettings?.();
  }

  function classifyDiskLogLine(line) {
    const match = /^\[(\d+)\]\s+\[([A-Z]+)\]\s*(.*)$/.exec(line);
    if (!match) {
      return { kind: "info", ts: "disk", text: line };
    }
    const [, epochSec, tag, msg] = match;
    let ts = "disk";
    const num = Number(epochSec);
    if (Number.isFinite(num) && num > 0) {
      const ms = num >= 1e12 ? num : num * 1000;
      ts = new Date(ms).toLocaleTimeString();
    }
    let kind = "info";
    if (tag === "EXEC") kind = "action";
    else if (tag === "ERR" || tag === "ERROR" || tag === "WARN") kind = "error";
    else if (tag === "ABORT") kind = "abort";
    return { kind, ts, text: `[${tag}] ${msg}` };
  }

  function fmtUsd(microUsd) {
    const val = (Number(microUsd) || 0) / 1_000_000;
    return `$${val.toFixed(val >= 1 ? 2 : 4)}`;
  }

  function fmtCompact(n) {
    const num = Number(n) || 0;
    if (num >= 1_000_000) return `${(num / 1_000_000).toFixed(2)}M`;
    if (num >= 1_000) return `${(num / 1_000).toFixed(1)}k`;
    return String(num);
  }

  function renderUsageSummary(u) {
    if (!u) return;
    const inTok = Number(u.input_tokens) || 0;
    const outTok = Number(u.output_tokens) || 0;
    const cachedTok = Number(u.cached_tokens) || 0;
    const llmCalls = Number(u.llm_calls) || 0;
    const fastSaved = Number(u.fast_path_saved) || 0;
    const skipped = Number(u.frames_skipped) || 0;
    const totalActions = llmCalls + fastSaved;
    const hitPct = totalActions > 0 ? Math.round((fastSaved / totalActions) * 100) : 0;

    const spendEl = document.getElementById("usageSpendVal");
    const savedEl = document.getElementById("usageSavedSub");
    const tokEl = document.getElementById("usageTokensVal");
    const tokSub = document.getElementById("usageTokensSub");
    const fastEl = document.getElementById("usageFastVal");
    const hitEl = document.getElementById("usageHitRate");
    const barEl = document.getElementById("usageHitBar");
    const skipEl = document.getElementById("usageSkippedVal");
    const callsEl = document.getElementById("usageCallsSub");
    const modelsEl = document.getElementById("usageModelsRow");

    document.getElementById("routeLocal").textContent = fmtCompact(fastSaved);
    document.getElementById("routeCalls").textContent = fmtCompact(llmCalls);
    if (spendEl) spendEl.textContent = fmtUsd(u.estimated_cost_micro_usd);
    if (savedEl) savedEl.textContent = `Saved ${fmtUsd(u.estimated_saved_micro_usd)} locally`;
    if (tokEl) tokEl.textContent = fmtCompact(inTok + outTok);
    if (tokSub) tokSub.textContent = `${fmtCompact(inTok)} in · ${fmtCompact(outTok)} out · ${fmtCompact(cachedTok)} cached`;
    if (fastEl) fastEl.textContent = fmtCompact(fastSaved);
    if (hitEl) {
      hitEl.textContent = totalActions ? `${hitPct}% local` : "—";
      hitEl.title = "Local runs divided by local runs plus model calls. A task can include several calls.";
    }
    if (barEl) barEl.style.width = `${hitPct}%`;
    if (skipEl) skipEl.textContent = fmtCompact(skipped);
    if (callsEl) callsEl.textContent = `${fmtCompact(llmCalls)} LLM call${llmCalls === 1 ? "" : "s"}`;

    const timeline = document.getElementById("usageTimeline");
    const events = (u.recent || []).slice(0, 40).reverse();
    document.getElementById("usageRange").textContent = events.length
      ? `Last ${events.length} event${events.length === 1 ? "" : "s"} · newest on right` : "Recent activity";
    timeline.innerHTML = events.length ? events.map((event) => {
      const local = event.kind === "fast_path";
      const timestamp = new Date(event.timestamp_ms).toLocaleString();
      const label = escHtml(`${timestamp} · ${local ? "Local run" : event.model || "Model call"}`);
      return `<span role="listitem" class="${local ? "local-event" : "model-event"}" title="${label}" aria-label="${label}"></span>`;
    }).join("") : '<span class="usage-empty">Run a command to see how it was handled.</span>';

    if (modelsEl) {
      const entries = Object.entries(u.per_model || {}).sort((a, b) => (b[1].calls || 0) - (a[1].calls || 0));
      if (!entries.length) {
        modelsEl.innerHTML = fastSaved
          ? '<span class="usage-empty">All recorded runs were handled locally.</span>'
          : '<span class="usage-empty">Model calls, tokens and estimated spend will appear here.</span>';
      } else {
        modelsEl.innerHTML = entries
          .map(([model, m]) => {
            const total = (Number(m.input_tokens) || 0) + (Number(m.output_tokens) || 0);
            const calls = Number(m.calls) || 0;
            const share = llmCalls ? Math.min(100, 100 * calls / llmCalls) : 0;
            return `<div class="model-usage">
              <strong title="${escHtml(model)}">${escHtml(model)}</strong>
              <meter min="0" max="100" value="${share}" aria-label="Share of model calls"></meter>
              <span>${fmtCompact(calls)} call${calls === 1 ? "" : "s"}</span>
              <span>${fmtCompact(total)} tokens</span>
              <span>${fmtUsd(m.cost_micro_usd)}</span>
            </div>`;
          })
          .join("");
      }
    }
  }

  async function loadUsageSummary() {
    if (!invoke) return;
    try {
      const summary = await invoke("get_usage_summary");
      renderUsageSummary(summary);
    } catch (e) {
      appendLog("error", `Usage ledger load failed: ${e}`);
    }
  }

  async function loadDiskLogs() {
    if (!invoke) return;
    try {
      const lines = await invoke("tail_logs", { maxLines: 200 });
      state.diskLogsLoaded = true;
      if (Array.isArray(lines) && lines.length) {
        const parsed = lines.map(classifyDiskLogLine);
        state.logs = parsed.slice(-250);
        renderStreams();
      }
    } catch (e) {
      appendLog("error", `Load disk logs failed: ${e}`);
    }
  }

  function updateOnboardingProgress() {
    // Centered welcome overlay manages first-run visibility via zd.onboarded.
  }

  function syncOnboardingApiKeyState() {
    const btn = document.getElementById("onbApiKeyBtn");
    if (!btn) return;
    const hasKey = (state.providers || []).some((p) => Boolean(p.has_key));
    btn.classList.toggle("done", hasKey);
    if (hasKey) {
      btn.textContent = "✓ AI key connected";
      btn.setAttribute("aria-label", "AI key connected");
    } else {
      btn.textContent = "Connect AI key (Ctrl+3)";
      btn.removeAttribute("aria-label");
    }
  }

  function appendLog(kind, text) {
    const entry = { kind, text, ts: new Date().toLocaleTimeString() };
    state.logs.push(entry);
    if (state.logs.length > 250) state.logs.shift();
    if (typeof text === "string" && text.startsWith("Goal: ")) {
      const g = text.slice(6).trim();
      if (g) {
        state.lastGoal = g;
        document.getElementById("saveLastRoutineBtn")?.classList.remove("hidden");
      }
    }
    prependStreamEntry(entry);
  }

  function makeStreamNode(entry, isLatest) {
    const el = document.createElement("div");
    el.className = `stream-item ${entry.kind}${isLatest ? " latest" : ""}`;
    el.textContent = `[${entry.ts}] ${entry.text}`;
    return el;
  }

  function prependStreamEntry(entry) {
    const stepStream = document.getElementById("stepStream");
    if (stepStream) {
      stepStream.querySelector(".empty-state")?.remove();
      stepStream.querySelector(".latest")?.classList.remove("latest");
      stepStream.prepend(makeStreamNode(entry, true));
      while (stepStream.children.length > 24) {
        stepStream.lastElementChild?.remove();
      }
    }
    const logStream = document.getElementById("logStream");
    if (logStream && state.activePage === "logs" && state.logsTab === "raw") {
      const query = (state.logSearch || "").trim().toLowerCase();
      const matchesFilter = state.logFilter === "all" || entry.kind === state.logFilter;
      const matchesSearch = !query || String(entry.text || "").toLowerCase().includes(query);
      if (matchesFilter && matchesSearch) {
        logStream.querySelector(".empty-state")?.remove();
        logStream.prepend(makeStreamNode(entry, false));
        while (logStream.children.length > 250) {
          logStream.lastElementChild?.remove();
        }
      }
    }
  }

  function renderStreams() {
    const stepStream = document.getElementById("stepStream");
    const logStream = document.getElementById("logStream");

    if (stepStream) {
      const recent = state.logs.slice(-24).reverse();
      stepStream.innerHTML = recent.length
        ? recent
            .map(
              (l, i) =>
                `<div class="stream-item ${escHtml(l.kind)}${i === 0 ? " latest" : ""}">[${escHtml(l.ts)}] ${escHtml(l.text)}</div>`
            )
            .join("")
        : `<div class="empty-state">Ready. Enter a command or speak into your microphone.</div>`;
    }

    if (logStream) {
      const query = (state.logSearch || "").trim().toLowerCase();
      const filtered = state.logs
        .filter((l) => (state.logFilter === "all" || l.kind === state.logFilter) && (!query || String(l.text || "").toLowerCase().includes(query)))
        .slice()
        .reverse();
      logStream.innerHTML = filtered.length
        ? filtered.map((l) => `<div class="stream-item ${escHtml(l.kind)}">[${escHtml(l.ts)}] ${escHtml(l.text)}</div>`).join("")
        : `<div class="empty-state">${state.logs.length ? "No matches. Clear the search or select All." : "No activity yet. Run a command to see its execution log."}</div>`;
    }
  }

  function renderProviders() {
    const list = document.getElementById("providerList");
    list.innerHTML = state.providers
      .map((p) => {
        const active = p.kind === state.selectedProvider ? "active" : "";
        const badge = p.requires_key
          ? (p.has_key ? `<span class="badge badge-emerald">Stored</span>` : `<span class="badge">Not Set</span>`)
          : `<span class="badge badge-emerald">Local</span>`;
        return `<div class="provider-item ${active}" data-kind="${escHtml(p.kind)}">
          <div>
            <strong>${escHtml(p.display_name)}</strong>
            ${p.kind === state.activeProvider ? `<span class="badge badge-emerald">Active</span>` : ""}
          </div>
          ${badge}
        </div>`;
      })
      .join("");

    list.querySelectorAll(".provider-item").forEach((el) => {
      el.addEventListener("click", () => selectProviderCard(el.dataset.kind));
    });
  }

  let discoveryVersion = 0;
  function resetDiscovery() {
    discoveryVersion++;
    document.getElementById("modelPickerRow").hidden = true;
    document.getElementById("availableModels").replaceChildren();
    document.getElementById("liveModelPicker").replaceChildren();
    document.getElementById("modelDiscoveryStatus").textContent = "Load available IDs for either field.";
    document.getElementById("discoverModelsBtn").disabled = false;
  }

  const PROVIDER_KEY_URLS = {
    Gemini: "https://aistudio.google.com/apikey",
    OpenAi: "https://platform.openai.com/api-keys",
    Anthropic: "https://console.anthropic.com/settings/keys",
    DeepSeek: "https://platform.deepseek.com/api_keys",
    Qwen: "https://dashscope.console.aliyun.com/apiKey",
    Glm: "https://open.bigmodel.cn/usercenter/apikeys",
    Kimi: "https://platform.moonshot.ai/console/api-keys",
    OpenRouter: "https://openrouter.ai/keys",
    Ollama: "https://ollama.com/download",
    LmStudio: "https://lmstudio.ai",
    Vllm: "https://docs.vllm.ai",
  };

  function providerKeyLinkMeta(kind, displayName, requiresKey) {
    const p = state.providers.find((x) => x.kind === kind);
    const url = (p && p.key_url) || PROVIDER_KEY_URLS[kind] || "";
    if (!url) return null;
    if (requiresKey === false || kind === "Ollama" || kind === "LmStudio" || kind === "Vllm") {
      if (kind === "Ollama") return { url, label: "Download Ollama ↗" };
      if (kind === "LmStudio") return { url, label: "Get LM Studio ↗" };
      if (kind === "Vllm") return { url, label: "vLLM docs ↗" };
      return { url, label: "Docs ↗" };
    }
    const shortName = kind === "Gemini" ? "Gemini" : (displayName || kind).replace(/^Google\s+/i, "");
    return { url, label: `Get ${shortName} key ↗` };
  }

  function selectProviderCard(kind) {
    resetDiscovery();
    document.getElementById("smartModelInput").value = kind === state.activeProvider ? state.smartModel || "" : "";
    state.selectedProvider = kind;
    const p = state.providers.find((x) => x.kind === kind);
    if (!p) return;
    document.getElementById("selectedProviderTitle").textContent = p.display_name;
    document.getElementById("selectedProviderNote").textContent = p.note || "";
    const keyLinkBtn = document.getElementById("providerKeyLinkBtn");
    if (keyLinkBtn) {
      const meta = providerKeyLinkMeta(p.kind, p.display_name, p.requires_key);
      if (meta) {
        keyLinkBtn.textContent = meta.label;
        keyLinkBtn.dataset.url = meta.url;
        keyLinkBtn.title = meta.url;
        keyLinkBtn.classList.remove("hidden");
      } else {
        keyLinkBtn.classList.add("hidden");
        delete keyLinkBtn.dataset.url;
      }
    }
    const statusEl = document.getElementById("selectedProviderStatus");
    if (!p.requires_key) {
      statusEl.textContent = "Local Endpoint";
      statusEl.className = "badge badge-emerald";
    } else if (p.has_key) {
      statusEl.textContent = "Key saved";
      statusEl.className = "badge badge-emerald";
    } else {
      statusEl.textContent = "Key Required";
      statusEl.className = "badge";
    }
    const input = document.getElementById("modelInput");
    input.placeholder = p.default_model ? `Default: ${p.default_model}` : "Enter a model ID";
    input.value = kind === state.activeProvider && state.activeModel ? state.activeModel : p.default_model || "";
    document.getElementById("baseUrlInput").value = p.default_base_url || "";
    document.getElementById("apiKeyInput").value = "";

    const row = document.getElementById("modelPresetsRow");
    const models = [...new Set([p.default_model, input.value, ...(p.suggested_models || [])].filter(Boolean))];
    row.innerHTML = models.map((model) =>
      `<button type="button" class="chip" data-model="${escHtml(model)}">${escHtml(model)}${model === p.default_model ? " · Default" : ""}</button>`
    ).join("");
    function syncSelection() {
      row.querySelectorAll(".chip").forEach((chip) => {
        chip.setAttribute("aria-pressed", String(chip.dataset.model === (input.value.trim() || p.default_model)));
      });
    }
    input.oninput = syncSelection;
    row.onclick = (event) => {
      const model = event.target.closest("[data-model]")?.dataset.model;
      if (!model) return;
      input.value = model;
      syncSelection();
    };
    syncSelection();
    renderProviders();
  }

  let scanning = false;
  let scanQueued = false;
  async function refreshUia() {
    if (!invoke || state.activePage !== "command" ||
        document.getElementById("inspectorPanel").classList.contains("hidden")) return;
    if (scanning) {
      scanQueued = true;
      return;
    }
    scanning = true;
    try {
      const elements = await invoke("snapshot_uia");
      document.getElementById("uiaCountBadge").textContent = `${elements.length} items`;
      const container = document.getElementById("uiaList");
      container.innerHTML = elements.length
        ? elements.slice(0, 48).map((el, i) => `
          <div class="uia-item">
            <span class="uia-id">#${i + 1}</span>
            <span class="uia-type">[${escHtml(el.control_type)}]</span>
            <span>${escHtml(el.name || "(unnamed)")}</span>
          </div>`).join("")
        : `<div class="empty-state">No clickable items detected in this window.</div>`;
    } catch (e) {
      appendLog("error", `Screen scan error: ${e}`);
    } finally {
      scanning = false;
      if (scanQueued) {
        scanQueued = false;
        refreshUia();
      }
    }
  }

  async function refreshWindows() {
    if (!invoke) return;
    try {
      const wins = await invoke("list_windows");
      const container = document.getElementById("windowList");
      container.innerHTML = wins.length
        ? wins.map((w) => `
          <div class="win-item">
            <div>
              <strong>${escHtml(w.title)}</strong>
              <div class="mono-muted">${escHtml(w.process_name)} ${w.is_foreground ? "· FOREGROUND" : ""}</div>
            </div>
            <button class="btn btn-xs btn-ghost focus-win-btn" data-title="${escHtml(w.title)}">Focus</button>
          </div>`).join("")
        : `<div class="empty-state">No visible windows enumerated.</div>`;
      container.querySelectorAll(".focus-win-btn").forEach((btn) => {
        btn.addEventListener("click", async () => {
          try {
            await invoke("focus_window", { query: btn.dataset.title });
            refreshWindows();
          } catch (e) {
            appendLog("error", `Focus window failed: ${e}`);
          }
        });
      });
    } catch (e) {
      appendLog("error", `Window list error: ${e}`);
    }
  }

  function parseRoutineStepLine(raw) {
    const line = String(raw || "").trim();
    if (!line) return null;
    const match = /^(Click|Invoke|TypeSearch|Plan)\b\s*(.*)$/i.exec(line);
    if (!match) {
      return { action: "Plan", control_type: "", name: line, word_index: null };
    }
    const actionMap = {
      click: "Click",
      invoke: "Invoke",
      typesearch: "TypeSearch",
      plan: "Plan",
    };
    const action = actionMap[match[1].toLowerCase()] || "Plan";
    let rest = (match[2] || "").trim();
    if (action === "Plan" || !rest) {
      return { action: "Plan", control_type: "", name: rest, word_index: null };
    }
    let wordIndex = null;
    const idxMatch = /\s+#(\d+)$/.exec(rest);
    if (idxMatch) {
      wordIndex = Number.parseInt(idxMatch[1], 10);
      rest = rest.slice(0, idxMatch.index).trim();
    }
    const colonIdx = rest.indexOf(":");
    if (colonIdx > 0) {
      const controlType = rest.slice(0, colonIdx).trim();
      const name = rest.slice(colonIdx + 1).trim();
      return { action, control_type: controlType, name, word_index: wordIndex };
    }
    const parts = rest.split(/\s+/);
    const controlType = parts.shift() || "";
    const name = parts.join(" ");
    return { action, control_type: controlType, name, word_index: wordIndex };
  }

  async function refreshRoutines() {
    const container = document.getElementById("routineList");
    if (!container || !invoke) return;
    try {
      const routines = await invoke("list_routines");
      state.routines = Array.isArray(routines) ? routines : [];
      const pinnedRow = document.getElementById("commandRoutinesRow");
      if (pinnedRow) {
        const top = Array.isArray(routines) ? routines.slice(0, 3) : [];
        if (top.length) {
          pinnedRow.classList.remove("hidden");
          pinnedRow.innerHTML =
            `<span class="quick-label">Routines:</span>` +
            top
              .map(
                (r, i) =>
                  `<button type="button" class="chip chip-routine" data-routine-index="${i}" title="${escHtml(r.target || "")}">${escHtml(r.request || r.target || `Routine #${i + 1}`)}</button>`
              )
              .join("");
          pinnedRow.querySelectorAll(".chip-routine").forEach((btn) => {
            btn.addEventListener("click", async () => {
              const idx = Number(btn.dataset.routineIndex);
              setAgentRunning(true);
              try {
                await invoke("run_routine", { index: idx });
                appendLog("info", `Running routine #${idx + 1}`);
              } catch (e) {
                setAgentRunning(false);
                appendLog("error", `Routine run failed: ${e}`);
              }
            });
          });
        } else {
          pinnedRow.classList.add("hidden");
          pinnedRow.innerHTML = "";
        }
      }
      container.innerHTML = routines && routines.length
        ? routines.map((r, i) => {
          const steps = Array.isArray(r.steps) ? r.steps : [];
          const stepsHtml = steps
            .map((s) => {
              const label = escHtml(s.action || "Plan");
              const ctype = s.control_type ? ` [${escHtml(s.control_type)}]` : "";
              const name = s.name ? ` ${escHtml(s.name)}` : "";
              const widx = s.word_index != null ? ` (#${escHtml(s.word_index)})` : "";
              return `<li><code>${label}</code>${ctype}${name}${widx}</li>`;
            })
            .join("");
          return `
          <div class="win-item">
            <div style="min-width: 0; flex: 1;">
              <strong>${escHtml(r.request || r.target || `Routine #${i + 1}`)}</strong>
              <details class="routine-steps-details">
                <summary class="mono-muted">${escHtml(r.target || "")} · ${steps.length} step${steps.length === 1 ? "" : "s"}</summary>
                <ol class="routine-steps-list">${stepsHtml || "<li class=\"mono-muted\">No steps recorded.</li>"}</ol>
              </details>
            </div>
            <div class="row-actions">
              <button class="btn btn-xs btn-primary run-routine-btn" data-index="${i}">Run</button>
              <button class="btn btn-xs btn-ghost del-routine-btn" data-index="${i}">Delete</button>
            </div>
          </div>`;
        }).join("")
        : `<div class="empty-state">No saved routines yet.</div>`;
      container.querySelectorAll(".run-routine-btn").forEach((btn) => {
        btn.addEventListener("click", async () => {
          try {
            await invoke("run_routine", { index: Number(btn.dataset.index) });
            appendLog("info", `Queued routine #${Number(btn.dataset.index) + 1}`);
            switchPage("command");
          } catch (e) {
            appendLog("error", `Routine run failed: ${e}`);
          }
        });
      });
      container.querySelectorAll(".del-routine-btn").forEach((btn) => {
        btn.addEventListener("click", async () => {
          try {
            await invoke("delete_routine", { index: Number(btn.dataset.index) });
            refreshRoutines();
          } catch (e) {
            appendLog("error", `Routine delete failed: ${e}`);
          }
        });
      });
    } catch (e) {
      appendLog("error", `Routines load error: ${e}`);
    }
  }

  async function bootstrap() {
    restorePrefs();
    initDockMagnification();

    // Window controls
    const winMinBtn = document.getElementById("winMinBtn");
    const winMaxBtn = document.getElementById("winMaxBtn");
    const winCloseBtn = document.getElementById("winCloseBtn");
    const hudToggleBtn = document.getElementById("hudToggleBtn");
    let hudActive = false;

    async function syncMaxIcon(knownState) {
      try {
        const isMax =
          typeof knownState === "boolean"
            ? knownState
            : await appWindow?.isMaximized?.();
        if (typeof isMax === "boolean") {
          winMaxBtn.textContent = isMax ? "❐" : "□";
          winMaxBtn.title = isMax ? "Restore" : "Maximize";
        }
      } catch (_) {}
    }

    async function setHudMode(enabled) {
      hudActive = enabled;
      if (enabled && state.activePage !== "command") {
        switchPage("command");
      }
      document.body.classList.toggle("hud-mode", enabled);
      hudToggleBtn?.classList.toggle("active", enabled);
      try {
        if (invoke) {
          await invoke("win_set_hud", { enabled });
        } else if (appWindow) {
          await appWindow.setAlwaysOnTop?.(enabled);
          const LogicalSize = window.__TAURI__?.dpi?.LogicalSize;
          if (LogicalSize && appWindow.setSize) {
            if (enabled) {
              if (await appWindow.isMaximized?.()) {
                await appWindow.unmaximize?.();
              }
              await appWindow.setSize(new LogicalSize(640, 116));
            } else {
              await appWindow.setSize(new LogicalSize(760, 480));
              await appWindow.center?.();
            }
          }
        }
        await syncMaxIcon(false);
      } catch (e) {
        appendLog("error", `HUD toggle failed: ${e}`);
      }
    }

    winMinBtn.addEventListener("click", async () => {
      try {
        if (invoke) {
          await invoke("win_minimize");
        } else {
          await appWindow?.minimize?.();
        }
      } catch (_) {}
    });
    winMaxBtn.addEventListener("click", async () => {
      try {
        if (hudActive) {
          await setHudMode(false);
        }
        if (invoke) {
          const isMax = await invoke("win_toggle_maximize");
          await syncMaxIcon(isMax);
        } else {
          await appWindow?.toggleMaximize?.();
          await syncMaxIcon();
        }
      } catch (_) {}
    });
    winCloseBtn.addEventListener("click", async () => {
      try {
        if (invoke) {
          await invoke("win_close");
        } else {
          await appWindow?.close?.();
        }
      } catch (_) {}
    });
    hudToggleBtn?.addEventListener("click", () => setHudMode(!hudActive));
    window.addEventListener("keydown", (e) => {
      if (e.ctrlKey && e.key.toLowerCase() === "h") {
        e.preventDefault();
        setHudMode(!hudActive);
      }
    });
    syncMaxIcon();

    // Appearance toggles
    document.getElementById("themeToggleBtn").addEventListener("click", () => {
      const next = document.documentElement.getAttribute("data-theme") === "dark" ? "light" : "dark";
      applySkinChoice(next, true);
    });
    document.querySelectorAll(".theme-picker [data-skin]").forEach((btn) => {
      btn.addEventListener("click", () => {
        applySkinChoice(btn.dataset.skin || "dark", true);
      });
    });
    document.getElementById("contrastToggleBtn").addEventListener("click", (e) => {
      const next = document.documentElement.getAttribute("data-contrast") === "high" ? "normal" : "high";
      applyPref("data-contrast", "zd.contrast", next);
      e.target.textContent = next === "high" ? "High" : "Normal";
    });
    document.getElementById("densityToggleBtn").addEventListener("click", (e) => {
      const next = document.documentElement.getAttribute("data-density") === "compact" ? "comfortable" : "compact";
      applyPref("data-density", "zd.density", next);
      e.target.textContent = next === "compact" ? "Compact" : "Comfortable";
    });
    document.getElementById("motionToggleBtn").addEventListener("click", (e) => {
      const next = document.documentElement.getAttribute("data-motion") === "reduced" ? "full" : "reduced";
      applyPref("data-motion", "zd.motion", next);
      e.target.textContent = next === "reduced" ? "Reduced" : "Full";
      syncIslandAppearance();
    });

    // Dock & Ctrl+1..5 navigation
    document.querySelectorAll(".dock-item").forEach((btn) => {
      if (!btn.dataset.page) return;
      btn.addEventListener("click", () => switchPage(btn.dataset.page));
    });
    document.getElementById("routeSettings").addEventListener("click", () => {
      switchPage("settings");
      document.querySelector('[data-settings-tab="general"]').click();
      document.getElementById("cfgFastPathEnabled").scrollIntoView({ block: "center" });
    });
    document.getElementById("routeLedger").addEventListener("click", () => switchPage("logs"));
    document.getElementById("activeModelPill").addEventListener("click", () => switchPage("byok"));
    window.addEventListener("keydown", (e) => {
      if (e.ctrlKey && !e.altKey && !e.metaKey && e.key >= "1" && e.key <= "5") {
        e.preventDefault();
        if (hudActive) setHudMode(false);
        const map = { "1": "command", "2": "logs", "3": "byok", "4": "windows", "5": "settings" };
        switchPage(map[e.key]);
      }
    });

    // Mode switcher
    document.querySelectorAll(".seg-btn").forEach((btn) => {
      btn.addEventListener("click", async () => {
        state.mode = btn.dataset.mode;
        renderRoute();
        document.querySelectorAll(".seg-btn").forEach((b) => b.classList.toggle("active", b === btn));
        if (invoke) {
          try { await invoke("set_mode", { mode: state.mode }); }
          catch (e) { appendLog("error", `Mode change failed: ${e}`); }
        }
      });
    });

    function syncVoiceButton(enabled) {
      state.voiceEnabled = Boolean(enabled);
      const btn = document.getElementById("voiceToggleBtn");
      const label = document.getElementById("voiceLabel");
      if (btn) {
        btn.classList.toggle("active", state.voiceEnabled);
        btn.setAttribute("aria-pressed", String(state.voiceEnabled));
      }
      if (label) label.textContent = state.voiceEnabled ? "Listening" : "Voice";
    }

    // Start / Stop ZeroDrag voice listening
    document.getElementById("voiceToggleBtn").addEventListener("click", async () => {
      const next = !state.voiceEnabled;
      syncVoiceButton(next);
      if (invoke) {
        try {
          await invoke("toggle_voice", { enabled: next });
          if (!next) await invoke("abort_agent");
        } catch (e) {
          appendLog("error", `Voice toggle failed: ${e}`);
          syncVoiceButton(!next);
          document.getElementById("statusText").textContent = "Mic unavailable";
          return;
        }
      }
      document.getElementById("statusText").textContent = next ? "Listening" : "Paused";
    });

    const goalInput = document.getElementById("goalInput");
    const goalHistory = [];
    let goalHistoryIdx = -1;
    let goalHistoryDraft = "";
    function pushGoalHistory(goal) {
      if (goal && goalHistory[0] !== goal) {
        goalHistory.unshift(goal);
        if (goalHistory.length > 50) goalHistory.pop();
      }
      goalHistoryIdx = -1;
      goalHistoryDraft = "";
    }
    goalInput.addEventListener("input", renderRoute);
    goalInput.addEventListener("keydown", (e) => {
      if ((e.key !== "ArrowUp" && e.key !== "ArrowDown") || !goalHistory.length) return;
      e.preventDefault();
      if (e.key === "ArrowUp") {
        if (goalHistoryIdx === -1) goalHistoryDraft = goalInput.value;
        goalHistoryIdx = Math.min(goalHistory.length - 1, goalHistoryIdx + 1);
        goalInput.value = goalHistory[goalHistoryIdx];
      } else if (goalHistoryIdx > -1) {
        goalHistoryIdx -= 1;
        goalInput.value = goalHistoryIdx === -1 ? goalHistoryDraft : goalHistory[goalHistoryIdx];
      }
      goalInput.setSelectionRange(goalInput.value.length, goalInput.value.length);
      renderRoute();
    });
    // Goal submission & quick chips
    document.getElementById("goalForm").addEventListener("submit", async (e) => {
      e.preventDefault();
      const goal = goalInput.value.trim();
      if (!goal || !invoke) return;
      pushGoalHistory(goal);
      goalInput.value = "";
      renderRoute();
      state.lastGoal = goal;
      stopLiveTask();
      setAgentRunning(true);
      startLiveTask(goal, "Planning...");
      appendLog("info", `Goal: ${goal}`);
      try {
        await invoke("submit_goal", { goal });
      } catch (err) {
        setAgentRunning(false);
        if (!goalInput.value) {
          goalInput.value = goal;
          renderRoute();
        }
        appendLog("error", `Submit goal failed: ${err}`);
      }
    });

    document.getElementById("livePause").addEventListener("click", async (event) => {
      const button = event.currentTarget;
      const paused = button.dataset.paused !== "true";
      button.disabled = true;
      try {
        await invoke("set_task_paused", { paused });
        if (state.running && button.dataset.paused !== String(paused)) {
          button.dataset.paused = String(paused);
          button.textContent = paused ? "Resume" : "Pause";
          button.title = paused ? "Cancel pending pause" : "Pause after the current step or batch";
          document.getElementById("runState").textContent = paused ? "Pausing..." : "Running";
        }
      } catch (err) {
        appendLog("error", `Pause failed: ${err}`);
      } finally {
        button.disabled = false;
      }
    });

    async function requestAbortAgent() {
      appendLog("abort", "Stop requested from UI");
      const statusText = document.getElementById("statusText");
      if (statusText) statusText.textContent = "Stopping...";
      updateLiveTask("Stopping...", false);
      if (invoke) {
        try {
          await invoke("abort_agent");
        } catch (err) {
          appendLog("error", `Abort failed: ${err}`);
        }
      }
    }

    document.getElementById("stopAgentBtn").addEventListener("click", requestAbortAgent);
    document.getElementById("liveTaskStopBtn")?.addEventListener("click", requestAbortAgent);

    document.querySelectorAll(".chip[data-goal]").forEach((c) => {
      c.addEventListener("click", async () => {
        const goal = c.dataset.goal;
        state.lastGoal = goal;
        stopLiveTask();
        setAgentRunning(true);
        startLiveTask(goal, "Planning...");
        appendLog("info", `Goal: ${goal}`);
        if (invoke) {
          try {
            await invoke("submit_goal", { goal });
          } catch (err) {
            setAgentRunning(false);
            appendLog("error", `Submit goal failed: ${err}`);
          }
        }
      });
    });

    const refreshPerceptionBtn = document.getElementById("refreshPerceptionBtn");
    const inspectorPanel = document.getElementById("inspectorPanel");
    const toggleInspectorBtn = document.getElementById("toggleInspectorBtn");
    const commandGrid = document.querySelector(".command-grid");
    refreshPerceptionBtn.addEventListener("click", refreshUia);
    toggleInspectorBtn?.addEventListener("click", () => {
      const show = inspectorPanel.classList.contains("hidden");
      inspectorPanel.classList.toggle("hidden", !show);
      refreshPerceptionBtn.classList.toggle("hidden", !show);
      commandGrid?.classList.toggle("with-inspector", show);
      toggleInspectorBtn.setAttribute("aria-pressed", String(show));
      if (show) refreshUia();
    });
    document.getElementById("refreshWindowsBtn").addEventListener("click", refreshWindows);
    document.getElementById("refreshRoutinesBtn")?.addEventListener("click", refreshRoutines);
    document.getElementById("newRoutineForm")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!invoke) return;
      const reqEl = document.getElementById("routineRequestInput");
      const tgtEl = document.getElementById("routineTargetInput");
      const stepsEl = document.getElementById("routineStepsInput");
      const statusEl = document.getElementById("routineFormStatus");
      const request = (reqEl?.value || "").trim();
      const target = (tgtEl?.value || "").trim();
      const steps = parseLineList(stepsEl?.value || "").map(parseRoutineStepLine).filter(Boolean);
      if (!request || !target || !steps.length) {
        if (statusEl) statusEl.textContent = "Enter request, target, and at least one step.";
        return;
      }
      try {
        await invoke("save_routine", { request, target, steps });
        if (reqEl) reqEl.value = "";
        if (tgtEl) tgtEl.value = "";
        if (stepsEl) stepsEl.value = "";
        if (statusEl) statusEl.textContent = "Saved routine ✓";
        refreshRoutines();
      } catch (err) {
        if (statusEl) statusEl.textContent = `Error: ${err}`;
        appendLog("error", `Routine save failed: ${err}`);
      }
    });
    let pendingActionId = null;
    document.getElementById("approveActionBtn").addEventListener("click", async () => {
      const actionId = pendingActionId;
      if (!actionId || !invoke) return;
      const btn = document.getElementById("approveActionBtn");
      btn.disabled = true;
      btn.textContent = "Press physical F8 within 10s";
      try { await invoke("approve_pending_action", { actionId }); }
      catch (e) { appendLog("error", `Approve failed: ${e}`); }
      finally { btn.disabled = false; btn.textContent = "Allow"; }
    });
    document.getElementById("rejectActionBtn").addEventListener("click", async () => {
      const actionId = pendingActionId;
      pendingActionId = null;
      document.getElementById("approvalCard").classList.add("hidden");
      if (invoke) {
        try { await invoke("reject_pending_action", { actionId }); }
        catch (e) { appendLog("error", `Reject failed: ${e}`); }
      }
    });

    // Logs filters & actions
    document.querySelectorAll(".filter-group .filter-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        state.logFilter = btn.dataset.filter;
        document.querySelectorAll(".filter-group .filter-btn").forEach((b) => b.classList.toggle("active", b === btn));
        renderStreams();
      });
    });
    document.getElementById("logSearchInput")?.addEventListener("input", (e) => {
      state.logSearch = e.target.value || "";
      renderStreams();
    });
    document.getElementById("refreshLogsBtn")?.addEventListener("click", () => {
      loadDiskLogs();
      loadUsageSummary();
    });
    document.getElementById("refreshUsageBtn")?.addEventListener("click", () => {
      loadUsageSummary();
    });
    document.getElementById("resetUsageBtn")?.addEventListener("click", async () => {
      if (!invoke) return;
      try {
        const fresh = await invoke("reset_usage_summary");
        renderUsageSummary(fresh);
      } catch (err) {
        appendLog("error", `Reset usage ledger failed: ${err}`);
      }
    });
    document.getElementById("openLogDirBtn")?.addEventListener("click", async () => {
      if (!invoke) return;
      try {
        await invoke("open_log_dir");
      } catch (err) {
        appendLog("error", `Open log folder failed: ${err}`);
      }
    });
    let copyTimer = null;
    document.getElementById("copyLogsBtn").addEventListener("click", async () => {
      const btn = document.getElementById("copyLogsBtn");
      const text = document.getElementById("logStream").innerText.trim();
      if (!text) return;
      clearTimeout(copyTimer);
      try {
        await navigator.clipboard.writeText(text);
        btn.textContent = "Copied ✓";
        copyTimer = setTimeout(() => { btn.textContent = "Copy"; }, 1400);
      } catch {
        btn.textContent = "Failed";
        copyTimer = setTimeout(() => { btn.textContent = "Copy"; }, 1400);
      }
    });
    document.getElementById("clearLogsBtn").addEventListener("click", async () => {
      state.logs = [];
      renderStreams();
      if (invoke) {
        try {
          await invoke("clear_logs");
        } catch (err) {
          appendLog("error", `Clear logs failed: ${err}`);
        }
      }
    });

    document.getElementById("baseUrlInput").addEventListener("input", resetDiscovery);
    document.getElementById("discoverModelsBtn").addEventListener("click", async (event) => {
      if (!invoke) return;
      resetDiscovery();
      const version = discoveryVersion;
      const btn = event.currentTarget;
      const status = document.getElementById("modelDiscoveryStatus");
      const picker = document.getElementById("liveModelPicker");
      btn.disabled = true;
      status.textContent = "Fetching models…";
      try {
        const ids = await invoke("list_available_models", {
          provider: state.selectedProvider,
          baseUrl: document.getElementById("baseUrlInput").value.trim() || null,
        });
        if (version !== discoveryVersion) return;
        for (const id of ids) {
          picker.add(new Option(id, id));
          document.getElementById("availableModels").append(new Option(id, id));
        }
        document.getElementById("modelPickerRow").hidden = !ids.length;
        status.textContent = ids.length ? ids.length + " available · choose a chat or vision model" : "No models returned.";
      } catch (err) {
        if (version === discoveryVersion) status.textContent = String(err);
      } finally {
        if (version === discoveryVersion) btn.disabled = false;
      }
    });
    for (const [button,field] of [["useFastModel","modelInput"],["useSmartModel","smartModelInput"]]) {
      document.getElementById(button).addEventListener("click", () => {
        const target = document.getElementById(field);
        target.value = document.getElementById("liveModelPicker").value;
        target.dispatchEvent(new Event("input"));
      });
    }
    document.getElementById("providerKeyLinkBtn")?.addEventListener("click", async (e) => {
      const url = e.currentTarget?.dataset?.url;
      if (!url || !invoke) return;
      try {
        await invoke("open_provider_url", { url });
      } catch (err) {
        const fb = document.getElementById("byokFeedback");
        if (fb) fb.textContent = `Could not open link: ${err}`;
      }
    });

    // BYOK & Router actions
    document.getElementById("saveKeyBtn").addEventListener("click", async () => {
      const key = document.getElementById("apiKeyInput").value.trim();
      const fb = document.getElementById("byokFeedback");
      if (!key || !invoke) return;
      fb.textContent = "Verifying & encrypting...";
      try {
        await invoke("save_provider_key", { provider: state.selectedProvider, key });
        document.getElementById("apiKeyInput").value = "";
        fb.textContent = "Saved securely ✓";
        const boot = await invoke("get_bootstrap_state");
        state.providers = boot.providers;
        syncOnboardingApiKeyState();
        selectProviderCard(state.selectedProvider);
      } catch (err) {
        fb.textContent = `Error: ${err}`;
      }
    });

    document.getElementById("applyRouterBtn").addEventListener("click", async () => {
      const provider = state.selectedProvider;
      const input = document.getElementById("modelInput");
      const model = input.value.trim() || state.providers.find((p) => p.kind === provider)?.default_model;
      const baseUrl = document.getElementById("baseUrlInput").value.trim();
      const fb = document.getElementById("byokFeedback");
      if (!model) {
        fb.textContent = "Enter a model ID for this provider.";
        input.focus();
        return;
      }
      if (!invoke) return;
      input.value = model;
      input.dispatchEvent(new Event("input"));
      try {
        const smartFallbackModel = document.getElementById("smartModelInput").value.trim();
        await invoke("select_provider_model", {
          smartFallbackModel,
          provider,
          model,
          baseUrl: baseUrl || null,
        });
        state.activeProvider = provider;
        state.activeModel = model;
        state.smartModel = smartFallbackModel;
        document.getElementById("activeModelPill").textContent = `${state.activeProvider.toLowerCase()} · ${model}`;
        const preset = state.providers.find(p => p.kind === provider);
        const temporary = baseUrl && baseUrl !== preset?.default_base_url;
        fb.textContent = (temporary ? "Session only · " : "Active · ") + model + (smartFallbackModel ? " → " + smartFallbackModel : "");
        renderProviders();
      } catch (err) {
        fb.textContent = `Error: ${err}`;
      }
    });

    // Titlebar logo dropdown menu (Version + Check for Updates + quick actions)
    const brandMenuBtn = document.getElementById("brandMenuBtn");
    const brandMenu = document.getElementById("brandMenu");
    const menuSettingsBtn = document.getElementById("menuSettingsBtn");
    const menuHudBtn = document.getElementById("menuHudBtn");
    const menuVersionText = document.getElementById("menuVersionText");
    const menuCheckUpdatesBtn = document.getElementById("menuCheckUpdatesBtn");

    function closeBrandMenu() {
      if (!brandMenu || !brandMenuBtn) return;
      brandMenu.hidden = true;
      brandMenuBtn.setAttribute("aria-expanded", "false");
    }

    brandMenuBtn?.addEventListener("click", (e) => {
      e.stopPropagation();
      if (!brandMenu) return;
      const open = brandMenu.hidden;
      brandMenu.hidden = !open;
      brandMenuBtn.setAttribute("aria-expanded", String(open));
    });
    menuSettingsBtn?.addEventListener("click", () => {
      closeBrandMenu();
      if (hudActive) setHudMode(false);
      switchPage("settings");
    });
    menuHudBtn?.addEventListener("click", () => {
      closeBrandMenu();
      setHudMode(!hudActive);
    });
    menuCheckUpdatesBtn?.addEventListener("click", () => {
      closeBrandMenu();
      if (hudActive) setHudMode(false);
      switchPage("settings");
      runUpdateCheck(true);
    });
    async function openReportIssue() {
      const version = (menuVersionText?.textContent || "Version 1.4.0").replace(/^Version\s+/i, "v");
      const body = [
        "### Environment",
        `- ZeroDrag: ${version}`,
        `- Mode: ${state.mode}`,
        `- Provider / Model: ${state.activeProvider} / ${state.activeModel}`,
        "",
        "### What happened?",
        "",
        "### Steps to reproduce",
        "1. ",
        "",
        "### Optional logs (remove anything private)",
        "```text",
        "```",
      ].join("\n");
      const url = `https://github.com/GeekLuffy/ZeroDrag/issues/new?labels=bug&body=${encodeURIComponent(body)}`;
      if (invoke) {
        try {
          await invoke("open_release_url", { url });
          return;
        } catch (err) {
          appendLog("error", `Open issue link failed: ${err}`);
        }
      }
      window.open(url, "_blank", "noopener");
    }
    document.getElementById("menuReportIssueBtn")?.addEventListener("click", () => {
      closeBrandMenu();
      openReportIssue();
    });
    document.getElementById("reportIssueLogsBtn")?.addEventListener("click", openReportIssue);
    document.getElementById("reportIssueSettingsBtn")?.addEventListener("click", openReportIssue);
    document.addEventListener("click", (e) => {
      if (brandMenu && !brandMenu.hidden && !brandMenu.contains(e.target) && !brandMenuBtn?.contains(e.target)) {
        closeBrandMenu();
      }
    });
    window.addEventListener("keydown", (e) => {
      if (e.key === "Escape") closeBrandMenu();
    });

    // GitHub Releases update checker + bottom-right update toast
    let latestReleaseUrl = "";
    let currentUpdateTag = "";
    let dismissedUpdateTag = "";
    const updateStatusText = document.getElementById("updateStatusText");
    const checkUpdateBtn = document.getElementById("checkUpdateBtn");
    const openUpdateBtn = document.getElementById("openUpdateBtn");
    const restartUpdateBtn = document.getElementById("restartUpdateBtn");
    const updateToast = document.getElementById("updateToast");
    const updateToastTitle = document.getElementById("updateToastTitle");
    const updateToastNotes = document.getElementById("updateToastNotes");
    const updateToastClose = document.getElementById("updateToastClose");
    const updateToastInstallBtn = document.getElementById("updateToastInstallBtn");
    const updateToastRestartBtn = document.getElementById("updateToastRestartBtn");
    const updateToastChangelogBtn = document.getElementById("updateToastChangelogBtn");

    function formatShortNotes(raw) {
      const cleaned = String(raw || "")
        .replace(/[#*`]/g, "")
        .split(/\r?\n/)
        .map((l) => l.trim())
        .filter(Boolean)
        .slice(0, 3)
        .join(" · ");
      if (!cleaned) return "A new version of ZeroDrag is ready to install.";
      return cleaned.length > 150 ? `${cleaned.slice(0, 147)}...` : cleaned;
    }

    async function performUpdateInstall() {
      if (!invoke) return;
      if (openUpdateBtn) openUpdateBtn.disabled = true;
      if (updateToastInstallBtn) updateToastInstallBtn.disabled = true;
      if (updateStatusText) updateStatusText.textContent = "Downloading & verifying SHA-256...";
      if (updateToastNotes) updateToastNotes.textContent = "Downloading & verifying SHA-256...";
      try {
        const msg = await invoke("install_update");
        const installed = /updated to/i.test(String(msg || ""));
        if (updateStatusText) updateStatusText.textContent = installed ? `Update complete — ${msg}` : msg;
        if (updateToastTitle) updateToastTitle.textContent = installed ? "Update complete" : "Up to date";
        if (updateToastNotes) updateToastNotes.textContent = msg;
        appendLog("info", msg);
        openUpdateBtn?.classList.add("hidden");
        updateToastInstallBtn?.classList.add("hidden");
        if (installed) {
          restartUpdateBtn?.classList.remove("hidden");
          updateToastRestartBtn?.classList.remove("hidden");
        }
        updateToast?.classList.remove("hidden");
      } catch (e) {
        const reason = String(e || "unknown error").slice(0, 120);
        if (updateStatusText) updateStatusText.textContent = `Auto-update failed: ${reason}`;
        if (updateToastNotes) updateToastNotes.textContent = `Auto-update failed (${reason}) — opening release page.`;
        appendLog("error", `Auto-update failed: ${e}`);
        if (latestReleaseUrl) {
          try { await invoke("open_release_url", { url: latestReleaseUrl }); } catch {}
        }
      } finally {
        if (openUpdateBtn) openUpdateBtn.disabled = false;
        if (updateToastInstallBtn) updateToastInstallBtn.disabled = false;
      }
    }

    async function runUpdateCheck(manual = false) {
      if (!invoke || !updateStatusText) return;
      if (manual) updateStatusText.textContent = "Checking...";
      try {
        const res = await invoke("check_for_update");
        updateStatusText.textContent = res.message || `v${res.current_version}`;
        if (menuVersionText && res.current_version) {
          menuVersionText.textContent = `Version ${res.current_version}`;
        }
        latestReleaseUrl = res.release_url || "";
        if (openUpdateBtn) {
          openUpdateBtn.classList.toggle("hidden", !res.update_available);
        }
        if (res.update_available) {
          currentUpdateTag = res.latest_version || "";
          appendLog("info", `ZeroDrag update available: ${res.latest_version}`);
          if (res.latest_version !== dismissedUpdateTag || manual) {
            if (updateToastTitle) updateToastTitle.textContent = `Update available · ${res.latest_version}`;
            if (updateToastNotes) updateToastNotes.textContent = formatShortNotes(res.release_notes);
            updateToastInstallBtn?.classList.remove("hidden");
            updateToast?.classList.remove("hidden");
          }
        }
      } catch (e) {
        if (manual) updateStatusText.textContent = `Check failed`;
      }
    }

    async function performAppRestart() {
      if (!invoke) return;
      if (restartUpdateBtn) restartUpdateBtn.disabled = true;
      if (updateToastRestartBtn) updateToastRestartBtn.disabled = true;
      if (updateToastNotes) updateToastNotes.textContent = "Restarting ZeroDrag...";
      try {
        await invoke("relaunch_app");
      } catch (err) {
        if (restartUpdateBtn) restartUpdateBtn.disabled = false;
        if (updateToastRestartBtn) updateToastRestartBtn.disabled = false;
        appendLog("error", `Restart failed: ${err}`);
      }
    }

    checkUpdateBtn?.addEventListener("click", () => runUpdateCheck(true));
    openUpdateBtn?.addEventListener("click", performUpdateInstall);
    updateToastInstallBtn?.addEventListener("click", performUpdateInstall);
    restartUpdateBtn?.addEventListener("click", performAppRestart);
    updateToastRestartBtn?.addEventListener("click", performAppRestart);
    updateToastClose?.addEventListener("click", () => {
      dismissedUpdateTag = currentUpdateTag;
      updateToast?.classList.add("hidden");
    });
    updateToastChangelogBtn?.addEventListener("click", async () => {
      if (!invoke || !latestReleaseUrl) return;
      try { await invoke("open_release_url", { url: latestReleaseUrl }); } catch {}
    });

    // Dedicated Settings page with sidebar tabs + auto-save (preserves all unexposed UserConfig fields)
    const settingsSaveBtn = document.getElementById("settingsSaveBtn");
    const settingsStatus = document.getElementById("settingsStatus");
    const cfgFastPathEnabled = document.getElementById("cfgFastPathEnabled");
    const cfgLiveVoiceEnabled = document.getElementById("cfgLiveVoiceEnabled");
    const cfgShowCursorMovement = document.getElementById("cfgShowCursorMovement");
    const cfgBackgroundMode = document.getElementById("cfgBackgroundMode");
    const cfgPrivateCapture = document.getElementById("cfgPrivateCapture");
    const cfgAutoStartup = document.getElementById("cfgAutoStartup");
    const cfgLiveModel = document.getElementById("cfgLiveModel");
    const cfgVadRmsThreshold = document.getElementById("cfgVadRmsThreshold");
    const cfgEndpointSilenceMs = document.getElementById("cfgEndpointSilenceMs");
    const cfgBargeInSpeechMs = document.getElementById("cfgBargeInSpeechMs");
    const cfgPostActionCooldownMs = document.getElementById("cfgPostActionCooldownMs");
    const cfgStepDelayMs = document.getElementById("cfgStepDelayMs");
    const cfgMaxAgentSteps = document.getElementById("cfgMaxAgentSteps");
    const cfgLlmTimeoutSecs = document.getElementById("cfgLlmTimeoutSecs");
    const cfgExcludedApps = document.getElementById("cfgExcludedApps");
    const cfgAppNotes = document.getElementById("cfgAppNotes");
    const cfgCustomAliases = document.getElementById("cfgCustomAliases");
    const privacyRulesWarning = document.getElementById("privacyRulesWarning");
    let loadedUserConfig = null;
    let currentPermissionMode = "auto";

    function syncPermissionButtons(mode) {
      const valid = ["request_review", "auto", "turbo"].includes(mode) ? mode : "auto";
      currentPermissionMode = valid;
      document.querySelectorAll(".perm-option").forEach((btn) => {
        const active = btn.dataset.perm === valid;
        btn.classList.toggle("active", active);
        btn.setAttribute("aria-checked", String(active));
      });
    }

    function parseLineList(text) {
      return String(text || "")
        .split(/\r?\n/)
        .map((s) => s.trim())
        .filter(Boolean);
    }

    function parseKvLines(text, sep) {
      const map = {};
      const skipped = [];
      for (const raw of parseLineList(text)) {
        const idx = raw.indexOf(sep);
        if (idx <= 0) {
          skipped.push(raw);
          continue;
        }
        const k = raw.slice(0, idx).trim();
        const v = raw.slice(idx + sep.length).trim();
        if (k && v) map[k] = v;
        else skipped.push(raw);
      }
      return { map, skipped };
    }

    function formatKvLines(obj, sep) {
      if (!obj || typeof obj !== "object") return "";
      return Object.entries(obj)
        .map(([k, v]) => `${k}${sep}${v}`)
        .join("\n");
    }

    document.querySelectorAll(".perm-option").forEach((btn) => {
      btn.addEventListener("click", () => {
        syncPermissionButtons(btn.dataset.perm);
        saveUserConfigNow("Saved permissions");
      });
    });

    document.querySelectorAll(".settings-nav-item").forEach((btn) => {
      btn.addEventListener("click", () => {
        const tab = btn.dataset.settingsTab;
        if (!tab) return;
        document.querySelectorAll(".settings-nav-item").forEach((b) => {
          b.classList.toggle("active", b === btn);
        });
        document.querySelectorAll(".settings-pane").forEach((pane) => {
          pane.classList.toggle("active", pane.dataset.settingsPane === tab);
        });
      });
    });

    function setSettingsStatus(text, kind = "") {
      if (!settingsStatus) return;
      settingsStatus.textContent = text;
      settingsStatus.className = kind ? `settings-nav-status feedback-msg ${kind}` : "settings-nav-status feedback-msg";
    }

    reloadSettings = loadUserConfig;
    async function loadUserConfig() {
      try {
        if (!invoke) {
          setSettingsStatus("Backend unavailable.", "error");
          return;
        }
        const cfg = await invoke("get_user_config");
        loadedUserConfig = cfg || {};
        state.aliases = loadedUserConfig.custom_aliases;
        state.fastPath = Boolean(loadedUserConfig.fast_path_enabled);
        renderRoute();
        cfgFastPathEnabled.checked = Boolean(loadedUserConfig.fast_path_enabled);
        cfgLiveVoiceEnabled.checked = Boolean(loadedUserConfig.live_voice_enabled);
        cfgShowCursorMovement.checked = loadedUserConfig.show_cursor_movement !== false;
        cfgBackgroundMode.checked = Boolean(loadedUserConfig.background_mode);
        cfgPrivateCapture.checked = Boolean(loadedUserConfig.private_capture);
        cfgAutoStartup.checked = Boolean(loadedUserConfig.auto_startup);
        cfgLiveModel.value = (loadedUserConfig.live_model || "").trim() || "gemini-live-duplex-1";
        cfgVadRmsThreshold.value = loadedUserConfig.vad_rms_threshold ?? 0.025;
        if (cfgEndpointSilenceMs) cfgEndpointSilenceMs.value = loadedUserConfig.endpoint_silence_ms ?? 850;
        if (cfgBargeInSpeechMs) cfgBargeInSpeechMs.value = loadedUserConfig.barge_in_speech_ms ?? 450;
        if (cfgPostActionCooldownMs) cfgPostActionCooldownMs.value = loadedUserConfig.post_action_cooldown_ms ?? 650;
        if (cfgStepDelayMs) cfgStepDelayMs.value = loadedUserConfig.step_delay_ms ?? 80;
        cfgMaxAgentSteps.value = loadedUserConfig.max_agent_steps ?? 20;
        if (cfgLlmTimeoutSecs) cfgLlmTimeoutSecs.value = loadedUserConfig.llm_timeout_secs ?? 0;
        syncIslandButtons(
          loadedUserConfig.island_position || "top_center",
          loadedUserConfig.island_size || "standard",
        );
        syncIslandAppearance({
          position: currentIslandPosition,
          size: currentIslandSize,
        });
        syncPermissionButtons(loadedUserConfig.permission_mode || "auto");
        if (cfgExcludedApps) {
          cfgExcludedApps.value = (loadedUserConfig.excluded_apps || []).join("\n");
        }
        if (cfgAppNotes) {
          cfgAppNotes.value = formatKvLines(loadedUserConfig.app_notes, ": ");
        }
        if (cfgCustomAliases) {
          cfgCustomAliases.value = formatKvLines(loadedUserConfig.custom_aliases, " => ");
        }
        setSettingsStatus("");
      } catch (err) {
        setSettingsStatus(`Error: ${err}`, "error");
      }
    }

    async function saveUserConfigNow(label = "Saved") {
      if (!invoke) return;
      const base = loadedUserConfig ? { ...loadedUserConfig } : {};
      const vad = Number.parseFloat(cfgVadRmsThreshold.value);
      const endpointSilenceRaw = cfgEndpointSilenceMs ? Number.parseInt(cfgEndpointSilenceMs.value, 10) : NaN;
      const endpointSilence = Number.isFinite(endpointSilenceRaw)
        ? Math.min(2500, Math.max(300, endpointSilenceRaw))
        : (base.endpoint_silence_ms ?? 850);
      const bargeIn = cfgBargeInSpeechMs ? Number.parseInt(cfgBargeInSpeechMs.value, 10) : NaN;
      const cooldown = cfgPostActionCooldownMs ? Number.parseInt(cfgPostActionCooldownMs.value, 10) : NaN;
      const stepDelay = cfgStepDelayMs ? Number.parseInt(cfgStepDelayMs.value, 10) : NaN;
      const steps = Number.parseInt(cfgMaxAgentSteps.value, 10);
      const llmTimeoutRaw = cfgLlmTimeoutSecs ? Number.parseInt(cfgLlmTimeoutSecs.value, 10) : NaN;
      const llmTimeoutSecs = Number.isFinite(llmTimeoutRaw)
        ? (llmTimeoutRaw <= 0 ? 0 : Math.min(3600, Math.max(10, llmTimeoutRaw)))
        : (base.llm_timeout_secs ?? 0);
      const modelVal = cfgLiveModel.value.trim() || "gemini-live-duplex-1";
      const parsedNotes = cfgAppNotes ? parseKvLines(cfgAppNotes.value, ":") : { map: base.app_notes || {}, skipped: [] };
      const parsedAliases = cfgCustomAliases ? parseKvLines(cfgCustomAliases.value, "=>") : { map: base.custom_aliases || {}, skipped: [] };
      const warnings = [];
      if (parsedNotes.skipped.length) {
        warnings.push(`Skipped ${parsedNotes.skipped.length} malformed app note line${parsedNotes.skipped.length === 1 ? "" : "s"} (expected "app: instruction")`);
      }
      if (parsedAliases.skipped.length) {
        warnings.push(`Skipped ${parsedAliases.skipped.length} malformed alias line${parsedAliases.skipped.length === 1 ? "" : "s"} (expected "phrase => command")`);
      }
      if (privacyRulesWarning) {
        if (warnings.length) {
          privacyRulesWarning.textContent = warnings.join(" · ");
          privacyRulesWarning.classList.remove("hidden");
        } else {
          privacyRulesWarning.textContent = "";
          privacyRulesWarning.classList.add("hidden");
        }
      }
      const merged = {
        ...base,
        fast_path_enabled: Boolean(cfgFastPathEnabled.checked),
        live_voice_enabled: Boolean(cfgLiveVoiceEnabled.checked),
        show_cursor_movement: Boolean(cfgShowCursorMovement.checked),
        background_mode: Boolean(cfgBackgroundMode.checked),
        private_capture: Boolean(cfgPrivateCapture.checked),
        auto_startup: Boolean(cfgAutoStartup.checked),
        live_model: modelVal,
        vad_rms_threshold: Number.isFinite(vad) ? vad : base.vad_rms_threshold,
        endpoint_silence_ms: endpointSilence,
        barge_in_speech_ms: Number.isFinite(bargeIn) ? bargeIn : (base.barge_in_speech_ms ?? 450),
        post_action_cooldown_ms: Number.isFinite(cooldown) ? cooldown : (base.post_action_cooldown_ms ?? 650),
        step_delay_ms: Number.isFinite(stepDelay) ? stepDelay : (base.step_delay_ms ?? 80),
        max_agent_steps: Number.isFinite(steps) ? steps : base.max_agent_steps,
        llm_timeout_secs: llmTimeoutSecs,
        island_position: currentIslandPosition,
        island_size: currentIslandSize,
        permission_mode: currentPermissionMode,
        excluded_apps: cfgExcludedApps ? parseLineList(cfgExcludedApps.value) : (base.excluded_apps || []),
        app_notes: parsedNotes.map,
        custom_aliases: parsedAliases.map,
      };
      try {
        await invoke("save_user_config", { config: merged });
        loadedUserConfig = merged;
        state.aliases = loadedUserConfig.custom_aliases;
        state.fastPath = Boolean(loadedUserConfig.fast_path_enabled);
        renderRoute();
        cfgLiveModel.value = modelVal;
        if (cfgLlmTimeoutSecs) cfgLlmTimeoutSecs.value = llmTimeoutSecs;
        if (warnings.length) {
          setSettingsStatus(`${label} · ${warnings.length} warning${warnings.length === 1 ? "" : "s"}`, "error");
        } else {
          setSettingsStatus(label, "ok");
        }
      } catch (err) {
        setSettingsStatus(`Error: ${err}`, "error");
      }
    }

    cfgShowCursorMovement?.addEventListener("change", () => {
      if (cfgShowCursorMovement.checked && cfgBackgroundMode) {
        cfgBackgroundMode.checked = false;
      }
    });
    cfgBackgroundMode?.addEventListener("change", () => {
      if (cfgBackgroundMode.checked && cfgShowCursorMovement) {
        cfgShowCursorMovement.checked = false;
      }
    });

    [
      cfgFastPathEnabled,
      cfgLiveVoiceEnabled,
      cfgShowCursorMovement,
      cfgBackgroundMode,
      cfgPrivateCapture,
      cfgAutoStartup,
      cfgLiveModel,
      cfgVadRmsThreshold,
      cfgEndpointSilenceMs,
      cfgBargeInSpeechMs,
      cfgPostActionCooldownMs,
      cfgStepDelayMs,
      cfgMaxAgentSteps,
      cfgLlmTimeoutSecs,
      cfgExcludedApps,
      cfgAppNotes,
      cfgCustomAliases,
    ].forEach((el) => {
      el?.addEventListener("change", () => saveUserConfigNow("Saved"));
    });

    settingsSaveBtn?.addEventListener("click", () => {
      saveUserConfigNow("Saved · restart for runtime");
    });

    document.querySelectorAll(".voice-preset-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        if (cfgVadRmsThreshold && btn.dataset.vad) cfgVadRmsThreshold.value = btn.dataset.vad;
        if (cfgEndpointSilenceMs && btn.dataset.silence) cfgEndpointSilenceMs.value = btn.dataset.silence;
        document.querySelectorAll(".voice-preset-btn").forEach((b) => b.classList.toggle("active", b === btn));
        saveUserConfigNow(`Applied ${btn.textContent.trim()} preset`);
      });
    });

    document.getElementById("resetVoiceDefaultsBtn")?.addEventListener("click", () => {
      if (cfgVadRmsThreshold) cfgVadRmsThreshold.value = "0.025";
      if (cfgEndpointSilenceMs) cfgEndpointSilenceMs.value = "850";
      if (cfgBargeInSpeechMs) cfgBargeInSpeechMs.value = "450";
      if (cfgPostActionCooldownMs) cfgPostActionCooldownMs.value = "650";
      if (cfgStepDelayMs) cfgStepDelayMs.value = "80";
      document.querySelectorAll(".voice-preset-btn").forEach((b) => {
        b.classList.toggle("active", b.dataset.vad === "0.025" && b.dataset.silence === "850");
      });
      saveUserConfigNow("Voice defaults restored");
    });

    document.getElementById("saveLastRoutineBtn")?.addEventListener("click", async () => {
      if (!state.lastGoal) return;
      try {
        await invoke("save_routine", { request: state.lastGoal, target: "Command", steps: [] });
        appendLog("info", `Saved routine: "${state.lastGoal}"`);
        refreshRoutines();
      } catch (err) {
        appendLog("error", `Routine save failed: ${err}`);
      }
    });

    document.querySelectorAll(".logs-subtab").forEach((btn) => {
      btn.addEventListener("click", () => {
        const tab = btn.dataset.logsTab || "overview";
        state.logsTab = tab;
        document.querySelectorAll(".logs-subtab").forEach((b) => {
          const active = b === btn;
          b.classList.toggle("active", active);
          b.setAttribute("aria-selected", active ? "true" : "false");
        });
        document.getElementById("usageShell")?.classList.toggle("hidden", tab !== "overview");
        document.getElementById("rawLogsPanel")?.classList.toggle("hidden", tab !== "raw");
        if (tab === "raw") renderStreams();
      });
    });

    document.getElementById("settingsSearchInput")?.addEventListener("input", (e) => {
      const q = String(e.target.value || "").trim().toLowerCase();
      document.querySelectorAll(".settings-pane").forEach((pane) => {
        let matches = 0;
        pane.querySelectorAll(".setting-row, .perm-option").forEach((row) => {
          const hit = !q || (row.textContent || "").toLowerCase().includes(q);
          row.classList.toggle("hidden", !hit);
          if (hit) matches++;
        });
        if (q) {
          pane.classList.toggle("active", matches > 0);
        }
      });
      if (!q) {
        const activeTab = document.querySelector(".settings-nav-item.active")?.dataset.settingsTab || "general";
        document.querySelectorAll(".settings-pane").forEach((pane) => {
          pane.classList.toggle("active", pane.dataset.settingsPane === activeTab);
        });
      }
    });

    // Centered welcome overlay + interactive spotlight UI tour
    const onboardingCard = document.getElementById("onboardingCard");
    const tourOverlay = document.getElementById("uiTourOverlay");
    const tourSpotlight = document.getElementById("tourSpotlight");
    const tourPopover = document.getElementById("tourPopover");
    const tourTitle = document.getElementById("tourTitle");
    const tourCounter = document.getElementById("tourCounter");
    const tourBody = document.getElementById("tourBody");
    const tourPrevBtn = document.getElementById("tourPrevBtn");
    const tourNextBtn = document.getElementById("tourNextBtn");
    const tourSkipBtn = document.getElementById("tourSkipBtn");

    const TOUR_STEPS = [
      {
        selector: ".segmented",
        title: "Choose your control mode",
        body: "Guide highlights without clicking, Dry-Run previews every action first, and Drive acts directly. Press Esc twice anytime to stop.",
      },
      {
        selector: ".composer-card",
        title: "Type commands or run fast-paths",
        body: "Enter any task or tap a quick chip. Common app launches, Windows settings, media, and shortcuts run locally in milliseconds.",
      },
      {
        selector: "#voiceToggleBtn",
        title: "Hands-free voice & Right Ctrl",
        body: "Click Start for continuous listening, or hold Right Ctrl from any Windows app to speak on demand and release to run.",
      },
      {
        selector: "#activeModelPill",
        title: "Models & local engines",
        body: "Click here (or Ctrl+3) to pick Gemini, OpenAI, Claude, DeepSeek, or offline Ollama and LM Studio models.",
      },
      {
        selector: "#osDock",
        title: "Workspace dock",
        body: "Switch between Command (Ctrl+1), Usage & Logs (Ctrl+2), Models (Ctrl+3), Windows & Safety (Ctrl+4), Settings (Ctrl+5), or Compact HUD (Ctrl+H).",
      },
    ];
    let tourIdx = -1;

    function finishTour() {
      tourIdx = -1;
      tourOverlay?.classList.add("hidden");
      localStorage.setItem("zd.tour.done", "1");
    }

    function positionTourStep() {
      if (tourIdx < 0 || tourIdx >= TOUR_STEPS.length || !tourOverlay || !tourSpotlight || !tourPopover) return;
      const step = TOUR_STEPS[tourIdx];
      const target = document.querySelector(step.selector);
      if (!target) {
        if (tourIdx + 1 < TOUR_STEPS.length) {
          tourIdx++;
          positionTourStep();
        } else {
          finishTour();
        }
        return;
      }
      target.scrollIntoView({ block: "nearest", inline: "nearest" });
      const r = target.getBoundingClientRect();
      const padX = 7;
      const padY = 5;
      tourSpotlight.style.left = `${Math.max(4, r.left - padX)}px`;
      tourSpotlight.style.top = `${Math.max(4, r.top - padY)}px`;
      tourSpotlight.style.width = `${r.width + padX * 2}px`;
      tourSpotlight.style.height = `${r.height + padY * 2}px`;

      if (tourTitle) tourTitle.textContent = step.title;
      if (tourCounter) tourCounter.textContent = `${tourIdx + 1} / ${TOUR_STEPS.length}`;
      if (tourBody) tourBody.textContent = step.body;
      if (tourPrevBtn) tourPrevBtn.disabled = tourIdx === 0;
      if (tourNextBtn) tourNextBtn.textContent = tourIdx === TOUR_STEPS.length - 1 ? "Done" : "Next";

      const popW = Math.min(330, window.innerWidth - 28);
      const popH = tourPopover.offsetHeight || 156;
      const left = Math.min(Math.max(14, r.left + r.width / 2 - popW / 2), window.innerWidth - popW - 14);
      tourPopover.style.left = `${left}px`;
      tourPopover.style.bottom = "";
      const spaceBelow = window.innerHeight - r.bottom - 14;
      const desiredTop = spaceBelow >= popH + 14 ? r.bottom + 14 : r.top - popH - 14;
      const clampedTop = Math.min(Math.max(14, desiredTop), Math.max(14, window.innerHeight - popH - 14));
      tourPopover.style.top = `${clampedTop}px`;
    }

    function startTour() {
      if (hudActive) setHudMode(false);
      if (state.activePage !== "command") switchPage("command");
      tourIdx = 0;
      tourOverlay?.classList.remove("hidden");
      requestAnimationFrame(() => {
        positionTourStep();
        tourNextBtn?.focus();
      });
    }

    function closeOnboarding(launchTour = false) {
      onboardingCard?.classList.add("hidden");
      localStorage.setItem("zd.onboarded", "1");
      if (launchTour) startTour();
    }

    document.getElementById("dismissOnboardingBtn")?.addEventListener("click", () => {
      closeOnboarding(false);
    });
    document.getElementById("startTourBtn")?.addEventListener("click", () => closeOnboarding(true));
    tourSkipBtn?.addEventListener("click", finishTour);
    tourPrevBtn?.addEventListener("click", () => {
      if (tourIdx > 0) {
        tourIdx--;
        positionTourStep();
      }
    });
    tourNextBtn?.addEventListener("click", () => {
      if (tourIdx + 1 < TOUR_STEPS.length) {
        tourIdx++;
        positionTourStep();
      } else {
        finishTour();
      }
    });
    window.addEventListener("resize", () => {
      if (tourIdx >= 0) positionTourStep();
    });
    onboardingCard?.addEventListener("click", (e) => {
      if (e.target === onboardingCard) closeOnboarding(false);
    });
    window.addEventListener("keydown", (e) => {
      if (tourIdx >= 0) {
        if (e.key === "Escape") { e.preventDefault(); finishTour(); }
        else if (e.key === "ArrowRight") { e.preventDefault(); tourNextBtn?.click(); }
        else if (e.key === "Enter" && document.activeElement !== tourSkipBtn && document.activeElement !== tourPrevBtn) {
          e.preventDefault();
          tourNextBtn?.click();
        }
        else if (e.key === "ArrowLeft") { e.preventDefault(); tourPrevBtn?.click(); }
        return;
      }
      if (e.key === "Escape" && onboardingCard && !onboardingCard.classList.contains("hidden")) {
        closeOnboarding(false);
      }
    });
    document.getElementById("onbApiKeyBtn")?.addEventListener("click", () => {
      closeOnboarding(false);
      switchPage("byok");
    });
    const onbProviderSelect = document.getElementById("onbProviderSelect");
    const onbKeyInput = document.getElementById("onbKeyInput");
    const onbSaveKeyBtn = document.getElementById("onbSaveKeyBtn");
    const onbKeyStatus = document.getElementById("onbKeyStatus");
    const onbGetKeyLinkBtn = document.getElementById("onbGetKeyLinkBtn");
    const isLocalOnbProvider = (p) => p === "Ollama" || p === "LmStudio" || p === "Vllm";
    const syncOnbProviderUi = () => {
      const provider = onbProviderSelect?.value || "Gemini";
      const isLocal = isLocalOnbProvider(provider);
      if (onbKeyInput) onbKeyInput.classList.toggle("hidden", isLocal);
      if (onbSaveKeyBtn) onbSaveKeyBtn.textContent = isLocal ? `Use ${provider}` : "Connect";
      if (onbGetKeyLinkBtn) {
        const meta = providerKeyLinkMeta(provider, provider, !isLocal);
        if (meta) {
          onbGetKeyLinkBtn.textContent = meta.label;
          onbGetKeyLinkBtn.dataset.url = meta.url;
          onbGetKeyLinkBtn.title = meta.url;
          onbGetKeyLinkBtn.classList.remove("hidden");
        } else {
          onbGetKeyLinkBtn.classList.add("hidden");
        }
      }
      if (onbKeyStatus) {
        onbKeyStatus.classList.remove("ok", "err");
        onbKeyStatus.textContent = isLocal
          ? "Runs locally — no API key required."
          : "Skip key to use free local fast-paths first.";
      }
    };
    onbProviderSelect?.addEventListener("change", syncOnbProviderUi);
    syncOnbProviderUi();
    onbGetKeyLinkBtn?.addEventListener("click", async () => {
      const url = onbGetKeyLinkBtn.dataset.url;
      if (!url || !invoke) return;
      try {
        await invoke("open_provider_url", { url });
      } catch (err) {
        if (onbKeyStatus) {
          onbKeyStatus.classList.remove("ok");
          onbKeyStatus.classList.add("err");
          onbKeyStatus.textContent = `Could not open link: ${err}`;
        }
      }
    });
    onbSaveKeyBtn?.addEventListener("click", async () => {
      if (!invoke || !onbProviderSelect) return;
      const provider = onbProviderSelect.value;
      const isLocal = isLocalOnbProvider(provider);
      const apiKey = (onbKeyInput?.value || "").trim();
      if (!isLocal && !apiKey) {
        if (onbKeyStatus) {
          onbKeyStatus.classList.remove("ok");
          onbKeyStatus.classList.add("err");
          onbKeyStatus.textContent = "Paste an API key first, or pick a local provider / Get Started.";
        }
        onbKeyInput?.focus();
        return;
      }
      onbSaveKeyBtn.disabled = true;
      if (onbKeyStatus) {
        onbKeyStatus.classList.remove("ok", "err");
        onbKeyStatus.textContent = isLocal ? `Switching to ${provider}...` : "Verifying & saving encrypted key...";
      }
      try {
        if (!isLocal) {
          await invoke("save_provider_key", { provider, key: apiKey });
          if (onbKeyInput) onbKeyInput.value = "";
        }
        await invoke("select_provider_model", { provider, model: "", smartFallbackModel: null, baseUrl: null });
        const boot = await invoke("get_bootstrap_state");
        state.activeProvider = boot.active_provider;
        state.activeModel = boot.active_model;
        state.providers = boot.providers || [];
        syncOnboardingApiKeyState();
        selectProviderCard(boot.active_provider);
        const modelPill = document.getElementById("activeModelPill");
        if (modelPill) {
          modelPill.classList.remove("needs-key");
          modelPill.textContent = `${boot.active_provider.toLowerCase()} · ${boot.active_model}`;
        }
        if (onbKeyStatus) {
          onbKeyStatus.classList.remove("err");
          onbKeyStatus.classList.add("ok");
          onbKeyStatus.textContent = isLocal
            ? `Connected to local ${provider}.`
            : `Connected ${provider} — key encrypted in system vault.`;
        }
      } catch (err) {
        if (onbKeyStatus) {
          onbKeyStatus.classList.remove("ok");
          onbKeyStatus.classList.add("err");
          onbKeyStatus.textContent = `Could not connect: ${err}`;
        }
      } finally {
        onbSaveKeyBtn.disabled = false;
      }
    });
    const openOnboardingModal = () => {
      syncOnbProviderUi();
      onboardingCard?.classList.remove("hidden");
    };
    document.getElementById("commandHelpBtn")?.addEventListener("click", openOnboardingModal);
    document.getElementById("showOnboardingBtn")?.addEventListener("click", () => {
      localStorage.removeItem("zd.onboarded");
      localStorage.removeItem("zd.tour.done");
      openOnboardingModal();
      switchPage("command");
    });
    document.querySelectorAll(".onb-mode-pick").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const picked = btn.dataset.mode;
        if (!picked) return;
        state.mode = picked;
        renderRoute();
        document.querySelectorAll(".seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.mode === picked));
        localStorage.setItem("zd.onb.mode", "1");
        updateOnboardingProgress();
        if (invoke) {
          try { await invoke("set_mode", { mode: picked }); }
          catch (err) { appendLog("error", `Mode change failed: ${err}`); }
        }
      });
    });
    document.getElementById("tryDemoBtn")?.addEventListener("click", async () => {
      closeOnboarding();
      const demoGoal = "what time is it";
      localStorage.setItem("zd.onb.demo", "1");
      updateOnboardingProgress();
      appendLog("info", `Demo: "${demoGoal}"`);
      const status = document.getElementById("statusText");
      if (!invoke) {
        appendLog("error", "Backend unavailable.");
        return;
      }
      try {
        setAgentRunning(true);
        if (status) status.textContent = "Running demo...";
        await invoke("submit_goal", { goal: demoGoal });
      } catch (err) {
        setAgentRunning(false);
        if (status) status.textContent = "Ready";
        appendLog("error", `Demo failed: ${err}`);
      }
    });

    const cfgOpacity = document.getElementById("cfgOpacity");
    const opacityValue = document.getElementById("opacityValue");
    cfgOpacity?.addEventListener("input", () => {
      const val = Math.min(100, Math.max(70, Number(cfgOpacity.value) || 100));
      document.documentElement.style.setProperty("--ui-opacity", (val / 100).toFixed(2));
      if (opacityValue) opacityValue.textContent = `${val}%`;
      localStorage.setItem("zd.opacity", String(val));
    });

    document.querySelectorAll(".scale-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const s = btn.dataset.scale || "100";
        const scaleRatio = Math.min(1.25, Math.max(0.85, (Number(s) || 100) / 100));
        document.documentElement.style.setProperty("--ui-scale", scaleRatio.toFixed(2));
        localStorage.setItem("zd.scale", s);
        document.querySelectorAll(".scale-btn").forEach((b) => b.classList.toggle("active", b === btn));
      });
    });

    document.querySelectorAll(".accent-swatch").forEach((btn) => {
      btn.addEventListener("click", () => {
        applyAccentChoice(btn.dataset.accent || "default", null, true);
      });
    });

    const customAccentInput = document.getElementById("customAccentInput");
    customAccentInput?.addEventListener("input", () => {
      applyAccentChoice("custom", customAccentInput.value, true);
    });

    document.querySelectorAll(".font-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const font = btn.dataset.font || "system";
        applyPref("data-font", "zd.font", font);
        document.querySelectorAll(".font-btn").forEach((b) => b.classList.toggle("active", b === btn));
        syncIslandAppearance();
      });
    });

    document.querySelectorAll(".radius-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const radius = btn.dataset.radius || "rounded";
        applyPref("data-radius", "zd.radius", radius);
        document.querySelectorAll(".radius-btn").forEach((b) => b.classList.toggle("active", b === btn));
        syncIslandAppearance();
      });
    });

    document.querySelectorAll(".dock-style-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const dock = btn.dataset.dock || "floating";
        applyPref("data-dock", "zd.dock", dock);
        document.querySelectorAll(".dock-style-btn").forEach((b) => b.classList.toggle("active", b === btn));
      });
    });

    document.querySelectorAll(".island-pos-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const pos = btn.dataset.islandPos || "top_center";
        syncIslandButtons(pos, currentIslandSize);
        syncIslandAppearance({ position: pos, size: currentIslandSize });
        saveUserConfigNow("Saved");
      });
    });

    document.querySelectorAll(".island-size-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const sz = btn.dataset.islandSize || "standard";
        syncIslandButtons(currentIslandPosition, sz);
        syncIslandAppearance({ position: currentIslandPosition, size: sz });
        saveUserConfigNow("Saved");
      });
    });

    // Tauri backend bootstrap & event stream
    if (invoke) {
      try {
        const boot = await invoke("get_bootstrap_state");
        state.mode = boot.mode;
        syncVoiceButton(boot.voice_enabled);
        state.activeProvider = boot.active_provider;
        state.activeModel = boot.active_model;
        state.smartModel = boot.smart_fallback_model || "";
        state.providers = boot.providers || [];
        if (boot.app_version) {
          if (menuVersionText) menuVersionText.textContent = `Version ${boot.app_version}`;
          if (updateStatusText) updateStatusText.textContent = `v${boot.app_version}`;
        }
        syncOnboardingApiKeyState();
        const isFirstRun = localStorage.getItem("zd.onboarded") !== "1";
        const hasAnyKey = (state.providers || []).some((p) => Boolean(p.has_key));
        if (isFirstRun && !hasAnyKey && state.mode === "Drive") {
          state.mode = "DryRun";
          try { await invoke("set_mode", { mode: "DryRun" }); } catch (_) {}
        }
        document.getElementById("diskLogPath").textContent = boot.log_path;
        const activeMeta = (state.providers || []).find((p) => p.kind === boot.active_provider);
        const modelPill = document.getElementById("activeModelPill");
        if (modelPill) {
          const needsKey = Boolean(activeMeta && activeMeta.requires_key && !activeMeta.has_key);
          modelPill.classList.toggle("needs-key", needsKey);
          modelPill.textContent = needsKey
            ? "Local only · Add AI key"
            : `${boot.active_provider.toLowerCase()} · ${boot.active_model}`;
          modelPill.title = needsKey
            ? "Fast local commands work now. Click (Ctrl+3) to add an AI key or local model."
            : "Choose a model (Ctrl+3)";
        }
        document.querySelectorAll(".seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.mode === state.mode));
        selectProviderCard(boot.active_provider);
        loadUserConfig();
        scheduleUsage();
        refreshUia();
        refreshRoutines();
        runUpdateCheck(false);
        setInterval(() => runUpdateCheck(false), 6 * 60 * 60 * 1000);
      } catch (e) {
        syncVoiceButton(false);
        document.getElementById("statusText").textContent = "Backend error";
        appendLog("error", `Bootstrap failed: ${e}`);
      }
    }

    if (listen) {
      await listen("zerodrag://voice", (ev) => {
        syncVoiceButton(Boolean(ev.payload));
      });
      await listen("zerodrag://event", (ev) => {
        const p = ev.payload;
        if (!p) return;
        if (p.kind === "run_started") {
          document.getElementById("runSteps").replaceChildren();
          document.getElementById("liveMetric").textContent = "";
          document.getElementById("runTimeline").hidden = false;
          liveTask.steps = 0;
          showPauseState(false);
          return;
        }
        if (p.kind === "run_paused") return showPauseState(p.paused);
        if (p.kind === "step_timing") return recordStep(p);
        if (p.kind === "status") {
          document.getElementById("statusText").textContent = p.message;
          const planMatch = /^Planning\s*(?:\([^)]*\))?:\s*(.+?)\.{0,3}$/i.exec(String(p.message || ""));
          if (isIdleStatusMessage(p.message)) {
            setAgentRunning(false);
          } else {
            if (planMatch && planMatch[1]) {
              state.lastGoal = planMatch[1].trim();
              startLiveTask(state.lastGoal, p.message);
            }
            setAgentRunning(true);
            updateLiveTask(p.message, false);
          }
          if (p.message === "Approved action." || p.message === "Action cancelled.") {
            pendingActionId = null;
            document.getElementById("approvalCard").classList.add("hidden");
          }
          appendLog("info", p.message);
        } else if (p.kind === "executed") {
          scheduleUsage();
          setAgentRunning(true);
          document.getElementById("statusText").textContent = "Running";
          updateLiveTask(`Executed: ${p.line}`, false);
          appendLog("action", `Executed: ${p.line}`);
          refreshUia();
        } else if (p.kind === "error") {
          pendingActionId = null;
          document.getElementById("approvalCard").classList.add("hidden");
          if (state.running && isRecoverableStepWarning(p.message)) {
            document.getElementById("statusText").textContent = "Recovering...";
            updateLiveTask(`Warning: ${p.message}`, false);
          } else {
            setAgentRunning(false);
            document.getElementById("statusText").textContent = "Error";
          }
          appendLog("error", p.message);
        } else if (p.kind === "aborted") {
          pendingActionId = null;
          setAgentRunning(false);
          document.getElementById("approvalCard").classList.add("hidden");
          document.getElementById("statusText").textContent = "Aborted";
          appendLog("abort", `ABORTED: ${p.message}`);
        } else if (p.kind === "confirm") {
          pendingActionId = typeof p.action_id === "number" ? p.action_id : null;
          setAgentRunning(true);
          document.getElementById("approvalCommand").textContent = p.line;
          document.getElementById("approvalReason").textContent = p.reason;
          const riskBadge = document.getElementById("approvalRiskBadge");
          riskBadge.textContent = friendlyTierLabel(p.tier);
          riskBadge.title = p.tier || "";
          document.getElementById("approvalCard").classList.remove("hidden");
          appendLog("info", `Awaiting approval (${p.tier}): ${p.line}`);
        }
      });
    }
  }

  document.addEventListener("DOMContentLoaded", bootstrap);
})();
