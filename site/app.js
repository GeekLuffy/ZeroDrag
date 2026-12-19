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

  // Multi-step animated Hero desktop demos (Spotify, YouTube, Settings, Calculator)
  const hdScene = document.getElementById("hdScene");
  const hdCursor = document.getElementById("hdCursor");
  const hdTimeline = document.getElementById("hdTimeline");
  const hdLiveStatus = document.getElementById("hdLiveStatus");
  const hdTabs = document.querySelectorAll(".hd-tab");
  let hdIdx = 0;
  let hdTimer = null;
  let stepTimers = [];

  function clearStepTimers() {
    stepTimers.forEach((id) => clearTimeout(id));
    stepTimers = [];
  }

  function later(fn, ms) {
    const id = setTimeout(fn, ms);
    stepTimers.push(id);
  }

  function setStatus(txt) {
    if (hdLiveStatus) hdLiveStatus.textContent = txt;
  }

  function moveCursor(left, top, clickAfterMs = 0, onClick = null) {
    if (!hdCursor || window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      if (onClick) onClick();
      return;
    }
    hdCursor.classList.remove("clicked", "pressing");
    hdCursor.style.left = left;
    hdCursor.style.top = top;
    if (clickAfterMs > 0) {
      later(() => {
        hdCursor.classList.add("pressing");
        later(() => {
          hdCursor.classList.remove("pressing");
          hdCursor.classList.add("clicked");
          if (onClick) onClick();
        }, 120);
      }, clickAfterMs);
    }
  }

  function typeInto(elId, text, stepMs, done) {
    const el = document.getElementById(elId);
    if (!el) return;
    el.classList.remove("sim-search-ph");
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      el.textContent = text;
      if (done) done();
      return;
    }
    el.textContent = "";
    for (let i = 1; i <= text.length; i++) {
      later(() => {
        el.textContent = text.slice(0, i);
        if (i === text.length && done) done();
      }, i * stepMs);
    }
  }

  function markStep(idx) {
    if (!hdTimeline) return;
    hdTimeline.querySelectorAll(".hd-step").forEach((li, i) => {
      li.classList.toggle("done", i <= idx);
      li.classList.toggle("pending", i > idx);
      const ic = li.querySelector("i");
      if (ic) ic.innerHTML = i <= idx ? "&#10003;" : String(i + 1);
    });
  }

  const heroScenarios = [
    {
      island: '"Open Spotify and play Starboy"',
      steps: [
        { text: "Opened Spotify", time: "0.4 s" },
        { text: 'Typed "Starboy" in search', time: "0.8 s" },
        { text: "Clicked Play (verified artist)", time: "Done" },
      ],
      html: `
        <div class="sim-win">
          <div class="sim-bar">
            <span class="sim-bar-brand"><i class="sim-dot green"></i>Spotify</span>
            <span>Desktop</span>
          </div>
          <div class="sim-body">
            <div class="sim-search" id="spSearch">
              <span class="sim-search-ph" id="spText">What do you want to play?</span>
              <span class="sim-search-btn">Search</span>
            </div>
            <div class="sim-result" id="spRes">
              <div class="sim-thumb" aria-hidden="true">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0z"/></svg>
              </div>
              <div class="sim-info">
                <strong>Starboy</strong>
                <span id="spSub">The Weeknd &middot; Song</span>
              </div>
              <span class="sim-play" id="spPlay">Play</span>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Opening Spotify...");
        moveCursor("35%", "40%", 450, () => {
          document.getElementById("spSearch")?.classList.add("focus");
          markStep(0);
          setStatus('Typing "Starboy"...');
          typeInto("spText", "Starboy", 85, () => {
            markStep(1);
            document.getElementById("spRes")?.classList.add("show");
            setStatus("Clicking Play...");
            moveCursor("82%", "68%", 550, () => {
              document.getElementById("spRes")?.classList.add("playing");
              const p = document.getElementById("spPlay");
              if (p) { p.textContent = "Playing"; p.classList.add("active"); }
              const sub = document.getElementById("spSub");
              if (sub) sub.textContent = "Now playing · Verified artist";
              markStep(2);
              setStatus("Done — playing Starboy");
            });
          });
        });
      },
    },
    {
      island: '"Open YouTube and search lofi beats"',
      steps: [
        { text: "Opened YouTube in browser", time: "0.3 s" },
        { text: 'Searched "lofi beats"', time: "0.9 s" },
        { text: "Clicked top video", time: "Done" },
      ],
      html: `
        <div class="sim-win">
          <div class="sim-bar">
            <span class="sim-bar-brand"><i class="sim-dot red"></i>YouTube</span>
            <span>youtube.com</span>
          </div>
          <div class="sim-body">
            <div class="sim-search" id="ytSearch">
              <span class="sim-search-ph" id="ytText">Search YouTube...</span>
              <span class="sim-search-btn">Go</span>
            </div>
            <div class="sim-result" id="ytRes">
              <div class="sim-thumb yt" aria-hidden="true">
                <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>
              </div>
              <div class="sim-info">
                <strong>lofi hip hop radio — beats to study</strong>
                <span id="ytSub">Lofi Girl &middot; 28K watching</span>
              </div>
              <span class="sim-play" id="ytPlay">Watch</span>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Opening YouTube...");
        moveCursor("38%", "40%", 450, () => {
          document.getElementById("ytSearch")?.classList.add("focus");
          markStep(0);
          setStatus('Typing "lofi beats"...');
          typeInto("ytText", "lofi beats", 75, () => {
            markStep(1);
            document.getElementById("ytRes")?.classList.add("show");
            setStatus("Opening top result...");
            moveCursor("81%", "68%", 550, () => {
              const p = document.getElementById("ytPlay");
              if (p) { p.textContent = "Playing"; p.classList.add("yt-active"); }
              const sub = document.getElementById("ytSub");
              if (sub) sub.textContent = "Playing now · 1080p";
              markStep(2);
              setStatus("Done — video opened");
            });
          });
        });
      },
    },
    {
      island: '"Lower volume and turn on Bluetooth"',
      steps: [
        { text: "Opened Windows Settings", time: "0.2 s" },
        { text: "Lowered volume (70% → 40%)", time: "4 ms" },
        { text: "Turned Bluetooth on", time: "Done" },
      ],
      html: `
        <div class="sim-win">
          <div class="sim-bar">
            <span class="sim-bar-brand"><i class="sim-dot blue"></i>Windows Settings</span>
            <span>ms-settings:</span>
          </div>
          <div class="sim-body">
            <div class="dw-slider-wrap">
              <div class="dw-slider-head">
                <strong>System Volume</strong>
                <span id="setVol">70%</span>
              </div>
              <div class="dw-track"><div class="dw-fill" id="setFill" style="width:70%"></div></div>
            </div>
            <div class="sim-result show" id="setBtRow">
              <div class="sim-info">
                <strong>Bluetooth</strong>
                <span id="setBtSub">Off &middot; Click to connect</span>
              </div>
              <span class="dw-switch" id="setBtSw" aria-hidden="true"><i></i></span>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Lowering volume...");
        markStep(0);
        moveCursor("44%", "40%", 450, () => {
          const v = document.getElementById("setVol");
          const f = document.getElementById("setFill");
          if (v) v.textContent = "40%";
          if (f) f.style.width = "40%";
          markStep(1);
          setStatus("Enabling Bluetooth...");
          moveCursor("82%", "70%", 600, () => {
            document.getElementById("setBtSw")?.classList.add("on");
            const sub = document.getElementById("setBtSub");
            if (sub) sub.textContent = "On · Headset connected";
            markStep(2);
            setStatus("Done — Settings updated");
          });
        });
      },
    },
    {
      island: '"Calculate 12 times 4"',
      steps: [
        { text: "Opened Calculator", time: "0.3 s" },
        { text: 'Typed "12 * 4="', time: "0.5 s" },
        { text: "Verified result: 48", time: "Done" },
      ],
      html: `
        <div class="sim-win">
          <div class="sim-bar">
            <span class="sim-bar-brand"><i class="sim-dot peach"></i>Calculator</span>
            <span>Standard</span>
          </div>
          <div class="sim-body">
            <div class="sim-calc-disp" id="calcDisp">0</div>
            <div class="sim-calc-keys">
              <span class="sim-ckey" id="ck1">1</span>
              <span class="sim-ckey" id="ck2">2</span>
              <span class="sim-ckey op" id="ckm">&times;</span>
              <span class="sim-ckey" id="ck4">4</span>
              <span class="sim-ckey op" id="cke">=</span>
            </div>
          </div>
        </div>
      `,
      run: () => {
        const hit = (id, disp, status, delay) => {
          later(() => {
            const k = document.getElementById(id);
            if (k) {
              k.classList.add("hit");
              later(() => k.classList.remove("hit"), 220);
            }
            const d = document.getElementById("calcDisp");
            if (d) d.textContent = disp;
            setStatus(status);
          }, delay);
        };
        setStatus("Opening Calculator...");
        moveCursor("16%", "72%", 250);
        markStep(0);
        hit("ck1", "1", "Entering 12...", 400);
        later(() => moveCursor("33%", "72%"), 550);
        hit("ck2", "12", "Entering 12...", 780);
        later(() => moveCursor("50%", "72%"), 920);
        hit("ckm", "12 ×", "Multiplying...", 1160);
        later(() => moveCursor("67%", "72%"), 1300);
        hit("ck4", "12 × 4", "Entering 4...", 1540);
        markStep(1);
        later(() => moveCursor("84%", "72%"), 1720);
        hit("cke", "48", "Done — result is 48", 2000);
        later(() => markStep(2), 2060);
      },
    },
  ];

  function renderHeroScenario(idx) {
    hdIdx = idx;
    const s = heroScenarios[idx];
    if (!s || !hdScene) return;
    clearStepTimers();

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
      s.steps.forEach((st, i) => {
        const li = document.createElement("li");
        li.className = "hd-step pending";
        li.innerHTML = `<span class="hd-step-l"><i>${i + 1}</i>${st.text}</span><span>${st.time}</span>`;
        hdTimeline.appendChild(li);
      });
    }

    if (hdCursor) {
      hdCursor.classList.remove("clicked", "pressing");
      hdCursor.style.left = "18%";
      hdCursor.style.top = "82%";
    }
    later(s.run, 180);
  }

  function startHeroCycle() {
    clearInterval(hdTimer);
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    hdTimer = setInterval(() => renderHeroScenario((hdIdx + 1) % heroScenarios.length), 6000);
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
