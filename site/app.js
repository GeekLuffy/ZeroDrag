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
      { threshold: 0.02, rootMargin: "0px 0px -16px 0px" }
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

  // Plain-English interactive 4-step walkthrough
  const sysStages = [
    {
      tag: "STEP 1 · LISTEN",
      meta: "Headset ready",
      html: `
        <div class="ui-tray">
          <div class="ui-tray-label">Listening</div>
          <div class="ui-card">
            <div class="ui-card-head">
              <strong><img src="./logo.svg" alt="" width="15" height="15" /> Voice control</strong>
              <span class="ui-head-right"><span>Paused</span><kbd>Right Ctrl</kbd></span>
            </div>
            <div class="ui-diff-stack">
              <div class="ui-diff-row">
                <div class="ui-thumb changed"><i></i><i></i><i></i></div>
                <div class="ui-diff-meta">
                  <strong>Bluetooth headset mic ready</strong>
                  <span>Works the moment you open ZeroDrag</span>
                </div>
                <span class="ui-badge allow">Ready</span>
              </div>
              <div class="ui-diff-row">
                <div class="ui-thumb"><i></i><i></i><i></i></div>
                <div class="ui-diff-meta">
                  <strong>Ignores background noise</strong>
                  <span>Waits until you hold Right Ctrl or click Start</span>
                </div>
                <span class="ui-badge skip">Quiet</span>
              </div>
            </div>
          </div>
        </div>
      `,
    },
    {
      tag: "STEP 2 · LOOK AT SCREEN",
      meta: "Private by default",
      html: `
        <div class="ui-tray">
          <div class="ui-tray-label">Screen check</div>
          <div class="ui-card">
            <div class="ui-card-head">
              <strong><img src="./logo.svg" alt="" width="15" height="15" /> Screen &rarr; AI model</strong>
              <span class="ui-head-right"><span>9:41</span></span>
            </div>
            <div class="ui-diff-stack">
              <div class="ui-diff-row">
                <div class="ui-thumb changed"><i></i><i></i><i></i></div>
                <div class="ui-diff-meta">
                  <strong>Search bar updated</strong>
                  <span>Only changed parts are sent &middot; passwords hidden</span>
                </div>
                <span class="ui-badge sent">Sent</span>
              </div>
              <div class="ui-diff-row">
                <div class="ui-thumb"><i></i><i></i><i></i></div>
                <div class="ui-diff-meta">
                  <strong>Nothing changed</strong>
                  <span>Skipped to keep things fast and private</span>
                </div>
                <span class="ui-badge skip">Skipped</span>
              </div>
            </div>
          </div>
        </div>
      `,
    },
    {
      tag: "STEP 3 · DECIDE SAFELY",
      meta: "Always asks on risk",
      html: `
        <div class="ui-tray">
          <div class="ui-tray-label">Safety check</div>
          <div class="ui-card">
            <div class="ui-card-head">
              <strong>Before running any action</strong>
              <span class="ui-head-right"><span>Protected</span></span>
            </div>
            <div class="ui-diff-stack">
              <div class="ui-diff-row">
                <div class="ui-thumb changed"><i></i><i></i><i></i></div>
                <div class="ui-diff-meta">
                  <strong>"Turn volume down"</strong>
                  <span>Simple task &middot; runs instantly on your PC</span>
                </div>
                <span class="ui-badge allow">Runs now</span>
              </div>
              <div class="ui-diff-row">
                <div class="ui-thumb"><i></i><i></i><i></i></div>
                <div class="ui-diff-meta">
                  <strong>"Open command prompt"</strong>
                  <span>System tool &middot; waits for your approval</span>
                </div>
                <span class="ui-badge pause">Asks first</span>
              </div>
            </div>
          </div>
        </div>
      `,
    },
    {
      tag: "STEP 4 · DO IT FOR YOU",
      meta: "Esc twice to stop",
      html: `
        <div class="ui-tray">
          <div class="ui-tray-label">Now</div>
          <div class="ui-card">
            <div class="ui-card-head">
              <strong>Play Starboy on Spotify</strong>
              <span class="ui-head-right"><span>0:07</span><span class="ui-stop-btn"><i></i>Stop</span></span>
            </div>
            <ol class="ui-timeline">
              <li class="ui-step done">
                <span class="ui-step-l"><span class="ui-dot">&#10003;</span>Heard "play Starboy on Spotify"</span>
                <span class="ui-step-t">0.9 s</span>
              </li>
              <li class="ui-step done">
                <span class="ui-step-l"><span class="ui-dot">&#10003;</span>Opened Spotify</span>
                <span class="ui-step-t">0.4 s</span>
              </li>
              <li class="ui-step done">
                <span class="ui-step-l"><span class="ui-dot">&#10003;</span>Searched "Starboy"</span>
                <span class="ui-step-t">0.8 s</span>
              </li>
              <li class="ui-step running">
                <span class="ui-step-l"><span class="ui-dot"></span>Checking song match</span>
                <span class="ui-step-t">in 1 s</span>
              </li>
              <li class="ui-step">
                <span class="ui-step-l"><span class="ui-dot"></span>Done &amp; ready for next command</span>
                <span class="ui-step-t">&mdash;</span>
              </li>
            </ol>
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
        div.style.animationDelay = `${i * 30}ms`;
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
