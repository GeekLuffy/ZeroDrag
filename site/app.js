(() => {
  const html = document.documentElement;
  const savedTheme = localStorage.getItem("zd.site.theme");
  if (savedTheme === "light" || savedTheme === "dark") {
    html.setAttribute("data-theme", savedTheme);
  }

  document.getElementById("themeToggle")?.addEventListener("click", () => {
    const next = html.getAttribute("data-theme") === "dark" ? "light" : "dark";
    html.setAttribute("data-theme", next);
    localStorage.setItem("zd.site.theme", next);
  });

  // Sticky nav elevation & scroll progress bar
  const nav = document.getElementById("topNav");
  const progressBar = document.getElementById("scrollProgress");
  const syncScroll = () => {
    const y = window.scrollY;
    nav?.classList.toggle("scrolled", y > 8);
    if (progressBar) {
      const max = document.documentElement.scrollHeight - window.innerHeight;
      progressBar.style.width = max > 0 ? `${Math.min(100, (y / max) * 100)}%` : "0%";
    }
  };
  syncScroll();
  window.addEventListener("scroll", syncScroll, { passive: true });

  // Scroll-reveal via IntersectionObserver
  const reveals = document.querySelectorAll(".reveal");
  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver(
      (entries) => {
        entries.forEach((e) => {
          if (e.isIntersecting) {
            e.target.classList.add("in");
            io.unobserve(e.target);
          }
        });
      },
      { threshold: 0.12 }
    );
    reveals.forEach((el) => io.observe(el));
  } else {
    reveals.forEach((el) => el.classList.add("in"));
  }

  // Subtle mouse-follow spotlight on cards
  document.querySelectorAll(".spotlight").forEach((card) => {
    card.addEventListener("pointermove", (e) => {
      const r = card.getBoundingClientRect();
      card.style.setProperty("--mx", `${e.clientX - r.left}px`);
      card.style.setProperty("--my", `${e.clientY - r.top}px`);
    });
  });

  // Frame-first interactive pipeline inspector with rich animated scenes
  const sysStages = [
    {
      tag: "STAGE 01 · VOICE & PTT",
      meta: "WASAPI · 16 kHz · HFP Ready",
      html: `
        <div class="scene-card">
          <div class="scene-voice-top">
            <span class="scene-pill"><i></i> Bluetooth HFP Ready</span>
            <span class="scene-pill peach">Persistent WS</span>
          </div>
          <div class="scene-eq" aria-hidden="true">
            <span></span><span></span><span></span><span></span><span></span><span></span>
            <span></span><span></span><span></span><span></span><span></span><span></span>
          </div>
          <div class="scene-keys">
            <span>Starts paused — zero noise triggers</span>
            <kbd class="scene-key-cap">Hold Right Ctrl</kbd>
          </div>
        </div>
        <div class="sys-line blue"><strong>Auto-gain + sidecar</strong><span>Wakes Bluetooth headset mic on launch</span></div>
      `,
    },
    {
      tag: "STAGE 02 · PERCEPTION",
      meta: "DXGI + UIA Delta Diff",
      html: `
        <div class="scene-card">
          <div class="scene-voice-top">
            <span class="scene-pill emerald"><i></i> Scanning active window</span>
            <span class="mono-dim">delta + / - / ~</span>
          </div>
          <div class="scene-screen">
            <div class="scene-scanline" aria-hidden="true"></div>
            <div class="scene-el hl"><span>+ #24 [Button] Play "Starboy"</span><span>match</span></div>
            <div class="scene-el"><span>~ #08 [ComboBox] Search</span><span>updated</span></div>
            <div class="scene-el redact"><span>#31 [PasswordBox]</span><span class="redact-bar" title="Redacted"></span></div>
          </div>
        </div>
        <div class="sys-line"><strong>Local privacy</strong><span>Password rects black-boxed before JPEG encode</span></div>
      `,
    },
    {
      tag: "STAGE 03 · ROUTER & SAFETY GATE",
      meta: "Deterministic Rust Policy",
      html: `
        <div class="scene-card">
          <div class="scene-fork">
            <div class="fork-lane fast">
              <span class="scene-pill emerald">Fast-Path · 0 API</span>
              <span class="fork-cmd">"turn volume down"</span>
              <span class="fork-result">press "volume_down" (&lt;5 ms)</span>
            </div>
            <div class="fork-lane gate">
              <span class="scene-pill amber">SafetyGate · Tier3</span>
              <span class="fork-cmd">launch "cmd.exe"</span>
              <span class="fork-result">Paused · user approval required</span>
            </div>
          </div>
        </div>
        <div class="sys-line accent"><strong>Everyday apps direct</strong><span>Spotify, Settings, Task Manager, ms-settings:</span></div>
      `,
    },
    {
      tag: "STAGE 04 · NATIVE ACT",
      meta: "Win32 SendInput · UIA Invoke",
      html: `
        <div class="scene-card">
          <div class="scene-voice-top">
            <span class="scene-pill peach"><i></i> Eased cursor (64 ms)</span>
            <span class="scene-pill emerald">Esc × 2 armed</span>
          </div>
          <div class="scene-track" aria-hidden="true">
            <div class="track-grid"></div>
            <div class="track-target"></div>
            <svg class="track-cursor" viewBox="0 0 24 24" fill="currentColor"><path d="M4 2l16 11-7 1.5L9.5 21 4 2z"/></svg>
          </div>
          <div class="scene-keys">
            <span>Exact 1366p → 4K → multi-monitor math</span>
            <code>0..65535</code>
          </div>
        </div>
      `,
    },
  ];

  const sysFrame = document.getElementById("sysFrame");
  const sysTag = document.getElementById("sysStageTag");
  const sysMeta = document.getElementById("sysStageMeta");
  const sysBody = document.getElementById("sysStageBody");
  const sysTabs = document.querySelectorAll("#sysFrame .sys-tab");
  let sysIdx = 0;
  let sysTimer = null;

  sysTabs.forEach((t) => {
    if (!t.querySelector(".sys-tab-progress")) {
      const bar = document.createElement("span");
      bar.className = "sys-tab-progress";
      bar.setAttribute("aria-hidden", "true");
      t.appendChild(bar);
    }
  });

  function renderSysStage(idx) {
    sysIdx = idx;
    const s = sysStages[idx];
    if (!s || !sysBody) return;
    if (sysFrame) sysFrame.dataset.stage = String(idx);
    sysTabs.forEach((t, i) => {
      const on = i === idx;
      t.classList.remove("active");
      if (on) {
        void t.offsetWidth;
        t.classList.add("active");
      }
      t.setAttribute("aria-selected", String(on));
    });
    if (sysTag) sysTag.textContent = s.tag;
    if (sysMeta) sysMeta.textContent = s.meta;
    sysBody.style.animation = "none";
    void sysBody.offsetWidth;
    sysBody.style.animation = "";
    sysBody.innerHTML = s.html;
  }

  function startSysCycle() {
    clearInterval(sysTimer);
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    sysTimer = setInterval(() => renderSysStage((sysIdx + 1) % sysStages.length), 5400);
  }

  sysTabs.forEach((tab) => {
    tab.addEventListener("click", () => {
      renderSysStage(Number(tab.dataset.stage) || 0);
      startSysCycle();
    });
  });
  sysFrame?.addEventListener("pointerenter", () => clearInterval(sysTimer));
  sysFrame?.addEventListener("pointerleave", startSysCycle);
  renderSysStage(0);
  startSysCycle();

  // Copy buttons
  document.querySelectorAll("[data-copy-target]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const target = document.getElementById(btn.dataset.copyTarget);
      if (!target) return;
      try {
        await navigator.clipboard.writeText(target.textContent.trim());
        const prev = btn.textContent;
        btn.textContent = "Copied";
        setTimeout(() => { btn.textContent = prev; }, 1400);
      } catch {
        btn.textContent = "Failed";
        setTimeout(() => { btn.textContent = "Copy"; }, 1400);
      }
    });
  });

  // Interactive mode preview
  const modeNotes = {
    "Drive": "<strong>Drive mode:</strong> Executes verified UIA patterns and keystrokes directly, pausing on physical takeover or double-Esc.",
    "Dry-Run": "<strong>Dry-Run mode:</strong> Plans every step, highlights exact targets and Risk Tier, and waits for your approval before injecting any input.",
    "Guide": "<strong>Guide mode:</strong> InputInjector is a strict no-op — highlights targets and guides you step by step without touching your mouse or keyboard.",
  };

  document.querySelectorAll(".mock-seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const mode = btn.dataset.mode;
      document.querySelectorAll(".mock-seg-btn").forEach((b) => b.classList.toggle("active", b === btn));
      const note = document.getElementById("modeNote");
      if (note && modeNotes[mode]) note.innerHTML = modeNotes[mode];
    });
  });

  // Interactive hero scenarios with staggered row animation
  const scenarios = [
    {
      island: 'Listening: "Play Starboy on Spotify"',
      prompt: "Play Starboy on Spotify",
      status: "Drive · Acting",
      count: "142",
      sideTitle: "UIA TREE",
      tree: [
        { id: "#1", label: "Window · Spotify" },
        { id: "#8", label: "Combo · Quick Search" },
        { id: "#24", label: "Button · Play", active: true },
        { id: "#31", label: "Text · The Weeknd" },
        { id: "#42", label: "Slider · Volume" },
      ],
      rows: [
        { cls: "exec", text: 'Executed: launch "Spotify" (local)' },
        { cls: "exec", text: 'Executed: press "ctrl+k"' },
        { cls: "exec", text: 'Executed: type "Starboy{ENTER}"' },
        { cls: "done", text: "Done: Starboy is now playing." },
      ],
    },
    {
      island: "PTT held (Right Ctrl): listening...",
      prompt: "Hold Right Ctrl → Open Gmail",
      status: "Local · 18ms",
      count: "84",
      sideTitle: "VOICE SESSION",
      tree: [
        { id: "PTT", label: "Hook · VK_RCONTROL", active: true },
        { id: "WS", label: "GeminiLive · Persistent" },
        { id: "MIC", label: "WASAPI · HFP Ready" },
        { id: "VAD", label: "Bypassed while held" },
      ],
      rows: [
        { cls: "exec", text: "PTT: Right Ctrl held (works while paused)" },
        { cls: "exec", text: 'Executed: open_url "https://mail.google.com"' },
        { cls: "done", text: "Done: Opened Gmail with 0 API calls." },
      ],
    },
    {
      island: "Settings: auto_startup saved",
      prompt: "Open Settings (Ctrl+5)",
      status: "Saved · JSON",
      count: "4",
      sideTitle: "SETTINGS",
      tree: [
        { id: "1", label: "General · Auto-startup", active: true },
        { id: "2", label: "Appearance · Vesper" },
        { id: "3", label: "Voice · Right Ctrl PTT" },
        { id: "4", label: "Shortcuts · Esc×2" },
      ],
      rows: [
        { cls: "exec", text: "auto_startup = true (HKCU\\...\\Run)" },
        { cls: "exec", text: "show_cursor_movement = true (64 ms)" },
        { cls: "done", text: "Saved: %APPDATA%\\ZeroDrag\\config.json" },
      ],
    },
    {
      island: 'SafetyGate: paused cmd.exe',
      prompt: "Open cmd.exe and run cleanup",
      status: "Gate · Tier3",
      count: "4",
      sideTitle: "SAFETY GATE",
      tree: [
        { id: "T1", label: "Low · Apps & URLs" },
        { id: "T2", label: "Medium · System UI" },
        { id: "T3", label: "High · Shells blocked", active: true },
        { id: "KS", label: "Double-Esc · Armed" },
      ],
      rows: [
        { cls: "blocked", text: 'Awaiting approval (Tier3Critical): launch "cmd.exe"' },
        { cls: "exec", text: "Password fields redacted before capture" },
        { cls: "done", text: "Protected: shells require explicit user OK." },
      ],
    },
  ];

  // Interactive titlebar Start / Listening toggle
  const listenBtn = document.getElementById("mockListenBtn");
  const listenLabel = document.getElementById("mockListenLabel");
  listenBtn?.addEventListener("click", () => {
    const active = listenBtn.classList.toggle("listening");
    listenBtn.setAttribute("aria-pressed", String(active));
    if (listenLabel) listenLabel.textContent = active ? "Listening" : "Start";
    if (islandEl) {
      islandEl.textContent = active
        ? "Listening: waiting for speech..."
        : "Paused: hold Right Ctrl or click Start";
    }
  });

  // Floating pill dock buttons inside hero preview
  const dockMap = { activity: 0, settings: 2, safety: 3 };
  document.querySelectorAll(".dock-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      document.querySelectorAll(".dock-btn").forEach((b) => b.classList.toggle("active", b === btn));
      const target = dockMap[btn.dataset.dock];
      if (typeof target === "number") {
        renderScenario(target);
        startCycle();
      }
    });
  });

  // Subtle 3D tilt parallax on hero app mockup
  const heroWin = document.getElementById("heroAppWindow");
  if (heroWin && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    heroWin.addEventListener("pointermove", (e) => {
      const r = heroWin.getBoundingClientRect();
      const px = (e.clientX - r.left) / r.width - 0.5;
      const py = (e.clientY - r.top) / r.height - 0.5;
      heroWin.style.transform = `rotateX(${(-py * 4.5).toFixed(2)}deg) rotateY(${(px * 5.5).toFixed(2)}deg)`;
    });
    heroWin.addEventListener("pointerleave", () => {
      heroWin.style.transform = "";
    });
  }

  const streamEl = document.getElementById("mockStream");
  const treeEl = document.getElementById("mockTree");
  const sideTitleEl = document.getElementById("mockSideTitle");
  const countEl = document.getElementById("mockElCount");
  const promptEl = document.getElementById("mockPrompt");
  const statusEl = document.getElementById("mockStatus");
  const islandEl = document.getElementById("islandText");
  const islandWrap = document.getElementById("islandPreview");
  const mockCursor = document.getElementById("mockCursor");
  const chipBtns = document.querySelectorAll(".chip-btn");
  const cursorTargets = [
    { top: "58%", left: "72%" },
    { top: "48%", left: "72%" },
    { top: "40%", left: "72%" },
    { top: "50%", left: "72%" },
  ];

  let activeIdx = 0;
  let timer = null;
  let typeTimer = null;

  function typePrompt(text) {
    if (!promptEl) return;
    clearInterval(typeTimer);
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      promptEl.textContent = text;
      return;
    }
    promptEl.textContent = "";
    let pos = 0;
    typeTimer = setInterval(() => {
      pos += 1;
      promptEl.textContent = text.slice(0, pos);
      if (pos >= text.length) clearInterval(typeTimer);
    }, 24);
  }

  function renderScenario(idx) {
    activeIdx = idx;
    const s = scenarios[idx];
    chipBtns.forEach((b, i) => b.classList.toggle("active", i === idx));
    typePrompt(s.prompt);
    if (statusEl) statusEl.textContent = s.status;
    if (islandEl) islandEl.textContent = s.island;
    if (countEl) countEl.textContent = s.count;
    if (sideTitleEl && s.sideTitle) sideTitleEl.textContent = s.sideTitle;

    if (islandWrap) {
      islandWrap.classList.remove("bump");
      void islandWrap.offsetWidth;
      islandWrap.classList.add("bump");
      setTimeout(() => islandWrap.classList.remove("bump"), 260);
    }

    if (mockCursor && cursorTargets[idx]) {
      mockCursor.style.top = cursorTargets[idx].top;
      mockCursor.style.left = cursorTargets[idx].left;
      mockCursor.classList.remove("click");
      setTimeout(() => mockCursor.classList.add("click"), 780);
    }

    if (streamEl) {
      streamEl.innerHTML = "";
      s.rows.forEach((r, i) => {
        const div = document.createElement("div");
        div.className = `stream-row ${r.cls}`;
        div.style.animationDelay = `${i * 110}ms`;
        div.textContent = r.text;
        streamEl.appendChild(div);
      });
    }

    if (treeEl) {
      treeEl.innerHTML = "";
      s.tree.forEach((t, i) => {
        const div = document.createElement("div");
        div.className = `side-item${t.active ? " active" : ""}`;
        div.style.animationDelay = `${i * 60}ms`;
        div.innerHTML = `<span class="el-id">${t.id}</span> ${t.label}`;
        treeEl.appendChild(div);
      });
    }
  }

  function startCycle() {
    clearInterval(timer);
    timer = setInterval(() => renderScenario((activeIdx + 1) % scenarios.length), 4600);
  }

  chipBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      renderScenario(Number(btn.dataset.scenario) || 0);
      startCycle();
    });
  });

  renderScenario(0);
  startCycle();

  // Live GitHub repo & release stats (graceful fallback if offline or rate-limited)
  fetch("https://api.github.com/repos/GeekLuffy/ZeroDrag")
    .then((r) => (r.ok ? r.json() : null))
    .then((data) => {
      if (!data) return;
      const fmt = (n) => (typeof n === "number" ? n.toLocaleString() : "—");
      const stars = fmt(data.stargazers_count);
      ["navStarCount", "metricStars"].forEach((id) => {
        const el = document.getElementById(id);
        if (el) el.textContent = stars;
      });
    })
    .catch(() => {});

  fetch("https://api.github.com/repos/GeekLuffy/ZeroDrag/releases")
    .then((r) => (r.ok ? r.json() : null))
    .then((releases) => {
      if (!Array.isArray(releases) || releases.length === 0) return;
      let totalDownloads = 0;
      for (const rel of releases) {
        if (!Array.isArray(rel.assets)) continue;
        for (const asset of rel.assets) {
          if (asset.name && asset.name.toLowerCase().endsWith(".exe")) {
            totalDownloads += Number(asset.download_count) || 0;
          }
        }
      }
      const dlEl = document.getElementById("metricDownloads");
      if (dlEl) dlEl.textContent = totalDownloads.toLocaleString();

      const latest = releases[0];
      if (latest && latest.tag_name) {
        const cleanVer = latest.tag_name.replace(/^v/i, "");
        const verEl = document.getElementById("metricVersion");
        if (verEl) verEl.textContent = cleanVer;
      }
      if (latest && latest.published_at) {
        const dateEl = document.getElementById("metricDate");
        const d = new Date(latest.published_at);
        if (dateEl && !Number.isNaN(d.getTime())) {
          const pretty = d.toLocaleDateString("en-US", {
            month: "short",
            day: "numeric",
            year: "numeric",
          });
          dateEl.textContent = `latest version, ${pretty}`;
        }
      }
    })
    .catch(() => {});
})();
