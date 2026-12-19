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
    "Drive": "Acts directly · Esc × 2 stops",
    "Dry-Run": "Previews & asks before acting",
    "Guide": "Highlights only · no mouse/keys",
  };

  document.querySelectorAll(".mock-seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const mode = btn.dataset.mode;
      document.querySelectorAll(".mock-seg-btn").forEach((b) => b.classList.toggle("active", b === btn));
      const note = document.getElementById("modeNote");
      if (note && modeNotes[mode]) note.textContent = modeNotes[mode];
    });
  });

  // Hero Start / Listening toggle
  const islandEl = document.getElementById("islandText");
  const listenBtn = document.getElementById("mockListenBtn");
  const listenLabel = document.getElementById("mockListenLabel");
  listenBtn?.addEventListener("click", () => {
    const active = listenBtn.classList.toggle("listening");
    listenBtn.setAttribute("aria-pressed", String(active));
    if (listenLabel) listenLabel.textContent = active ? "Listening" : "Start";
    if (islandEl) {
      islandEl.textContent = active
        ? "Listening — speak now..."
        : "Paused — hold Right Ctrl";
    }
  });

  // Interactive Hero Click-Demo Scenarios
  const heroScenarios = [
    {
      island: '"Play Starboy on Spotify"',
      cursorStart: { left: "26%", top: "76%" },
      cursorTarget: { left: "80%", top: "52%" },
      html: `
        <div class="dw-box">
          <div class="dw-left">
            <div class="dw-art" aria-hidden="true">
              <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor"><path d="M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zm12-2a3 3 0 1 1-6 0 3 3 0 0 1 6 0z"/></svg>
            </div>
            <div class="dw-meta">
              <strong>Starboy</strong>
              <span id="dwSub0">The Weeknd · Spotify</span>
            </div>
          </div>
          <span class="dw-action" id="dwAct0">Play</span>
        </div>
      `,
      onClick: () => {
        const act = document.getElementById("dwAct0");
        const sub = document.getElementById("dwSub0");
        if (act) {
          act.textContent = "Playing";
          act.classList.add("playing");
        }
        if (sub) sub.textContent = "Now playing · Verified artist";
      },
      steps: [
        { text: 'Opened Spotify locally', time: '0.4 s' },
        { text: 'Searched "Starboy" and pressed Play', time: '0.8 s' },
      ],
    },
    {
      island: '"Turn volume down"',
      cursorStart: { left: "22%", top: "78%" },
      cursorTarget: { left: "44%", top: "56%" },
      html: `
        <div class="dw-box">
          <div class="dw-slider-wrap">
            <div class="dw-slider-head">
              <strong>System Volume</strong>
              <span id="dwVolVal">68%</span>
            </div>
            <div class="dw-track"><div class="dw-fill" id="dwVolFill"></div></div>
          </div>
        </div>
      `,
      onClick: () => {
        const val = document.getElementById("dwVolVal");
        const fill = document.getElementById("dwVolFill");
        if (val) val.textContent = "42%";
        if (fill) fill.style.width = "42%";
      },
      steps: [
        { text: 'Handled locally (0 API calls)', time: '4 ms' },
        { text: 'Lowered volume smoothly', time: 'Done' },
      ],
    },
    {
      island: '"Open Bluetooth settings"',
      cursorStart: { left: "28%", top: "78%" },
      cursorTarget: { left: "84%", top: "52%" },
      html: `
        <div class="dw-box">
          <div class="dw-left">
            <div class="dw-art blue" aria-hidden="true">
              <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M6.5 6.5l11 11L12 23V1l5.5 5.5-11 11"/></svg>
            </div>
            <div class="dw-meta">
              <strong>Bluetooth</strong>
              <span id="dwBtSub">Windows Settings · Off</span>
            </div>
          </div>
          <span class="dw-switch" id="dwBtSw" aria-hidden="true"><i></i></span>
        </div>
      `,
      onClick: () => {
        const sw = document.getElementById("dwBtSw");
        const sub = document.getElementById("dwBtSub");
        if (sw) sw.classList.add("on");
        if (sub) sub.textContent = "Connected · Headset ready";
      },
      steps: [
        { text: 'Opened ms-settings:bluetooth', time: '0.2 s' },
        { text: 'No confirmation needed', time: 'Safe' },
      ],
    },
    {
      island: '"Open command prompt"',
      cursorStart: { left: "26%", top: "76%" },
      cursorTarget: { left: "81%", top: "52%" },
      html: `
        <div class="dw-box">
          <div class="dw-left">
            <div class="dw-art amber" aria-hidden="true">
              <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>
            </div>
            <div class="dw-meta">
              <strong>cmd.exe blocked</strong>
              <span>Waiting for your approval</span>
            </div>
          </div>
          <span class="dw-action paused" id="dwSafeBtn">Asks first</span>
        </div>
      `,
      onClick: () => {
        const btn = document.getElementById("dwSafeBtn");
        if (btn) btn.textContent = "Protected";
      },
      steps: [
        { text: 'Detected system command tool', time: 'Paused', warn: true },
        { text: 'Stays idle until you say yes', time: 'Safe' },
      ],
    },
  ];

  const hdScene = document.getElementById("hdScene");
  const hdCursor = document.getElementById("hdCursor");
  const hdTimeline = document.getElementById("hdTimeline");
  const hdTabs = document.querySelectorAll(".hd-tab");
  let hdIdx = 0;
  let hdTimer = null;
  let hdClickTimeout = null;

  function renderHeroScenario(idx) {
    hdIdx = idx;
    const s = heroScenarios[idx];
    if (!s || !hdScene) return;
    clearTimeout(hdClickTimeout);

    hdTabs.forEach((t, i) => {
      const on = i === idx;
      t.classList.toggle("active", on);
      t.setAttribute("aria-selected", String(on));
    });
    if (islandEl && !listenBtn?.classList.contains("listening")) {
      islandEl.textContent = s.island;
    }

    hdScene.style.animation = "none";
    void hdScene.offsetWidth;
    hdScene.style.animation = "";
    hdScene.innerHTML = s.html;

    if (hdTimeline) {
      hdTimeline.innerHTML = "";
      s.steps.forEach((st) => {
        const li = document.createElement("li");
        li.className = `hd-step${st.warn ? " warn" : ""}`;
        li.innerHTML = `<span class="hd-step-l"><i>${st.warn ? "!" : "&#10003;"}</i>${st.text}</span><span>${st.time}</span>`;
        hdTimeline.appendChild(li);
      });
    }

    if (hdCursor && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      hdCursor.classList.remove("clicked", "pressing");
      hdCursor.style.transition = "none";
      hdCursor.style.left = s.cursorStart.left;
      hdCursor.style.top = s.cursorStart.top;
      void hdCursor.offsetWidth;
      hdCursor.style.transition = "";
      hdClickTimeout = setTimeout(() => {
        hdCursor.style.left = s.cursorTarget.left;
        hdCursor.style.top = s.cursorTarget.top;
        hdClickTimeout = setTimeout(() => {
          hdCursor.classList.add("pressing");
          setTimeout(() => {
            hdCursor.classList.remove("pressing");
            hdCursor.classList.add("clicked");
            s.onClick();
          }, 140);
        }, 720);
      }, 220);
    } else {
      s.onClick();
    }
  }

  function startHeroCycle() {
    clearInterval(hdTimer);
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    hdTimer = setInterval(() => renderHeroScenario((hdIdx + 1) % heroScenarios.length), 4200);
  }

  hdTabs.forEach((btn) => {
    btn.addEventListener("click", () => {
      renderHeroScenario(Number(btn.dataset.scenario) || 0);
      startHeroCycle();
    });
  });

  renderHeroScenario(0);
  startHeroCycle();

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
