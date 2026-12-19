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
        { text: "Opened Spotify Desktop", time: "0.4 s" },
        { text: 'Typed "Starboy" in search', time: "0.8 s" },
        { text: "Clicked Play (verified artist)", time: "Done" },
      ],
      html: `
        <div class="real-win rw-spotify">
          <div class="rw-chrome">
            <span class="rw-brand"><img src="./assets/apps/spotify.svg" alt="Spotify" />Spotify</span>
            <span class="rw-winbtns">&minus;&nbsp;&#9633;&nbsp;&times;</span>
          </div>
          <div class="sp-3col">
            <div class="sp-side">
              <div class="sp-nav sp-nav-ico"><svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor"><path d="M12 3l9 8h-3v9h-5v-6h-2v6H6v-9H3l9-8z"/></svg>Home</div>
              <div class="sp-nav on sp-nav-ico"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>Search</div>
              <div class="sp-nav sp-nav-ico"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 19V5M9 19V5M14 19l5-13"/></svg>Library</div>
              <div class="sp-nav sp-nav-ico"><span class="sp-liked-dot"></span>Liked Songs</div>
            </div>
            <div class="sp-main">
              <div class="sp-search" id="spSearch">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>
                <span class="sim-search-ph" id="spText">What do you want to play?</span>
              </div>
              <div class="sp-label">Top result</div>
              <div class="sp-row" id="spRes">
                <div class="sp-cover">S</div>
                <div class="sp-info">
                  <strong>Starboy</strong>
                  <span id="spSub">The Weeknd, Daft Punk &middot; Song</span>
                </div>
                <span class="sp-dur">3:50</span>
                <div class="sp-playbtn" id="spPlay" aria-label="Play">
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>
                </div>
              </div>
              <div class="sp-list" id="spMore">
                <div class="sp-mini-row">
                  <div class="sp-m-art a1"></div>
                  <div class="sp-m-meta"><strong>Blinding Lights</strong><span>The Weeknd &middot; After Hours</span></div>
                  <span class="sp-dur">3:20</span>
                </div>
                <div class="sp-mini-row">
                  <div class="sp-m-art a2"></div>
                  <div class="sp-m-meta"><strong>Save Your Tears</strong><span>The Weeknd &middot; After Hours</span></div>
                  <span class="sp-dur">3:35</span>
                </div>
              </div>
            </div>
            <div class="sp-np">
              <div class="sp-np-art">S</div>
              <div>
                <strong>Starboy</strong>
                <span>The Weeknd</span>
              </div>
              <span id="spNpState">Ready to play</span>
            </div>
          </div>
          <div class="sp-now">
            <span id="spNowLbl">Idle</span>
            <div class="sp-ctrl" aria-hidden="true">
              <span>&#9198;</span>
              <span class="sp-pp" id="spFootPlay">&#9654;</span>
              <span>&#9197;</span>
            </div>
            <div class="sp-bar" id="spBar"><i></i></div>
            <div class="sp-vol" aria-hidden="true"><span>&#128266;</span><div class="sp-vol-bar"><i></i></div></div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Play Starboy");
        moveCursor("44%", "30%", 420, () => {
          document.getElementById("spSearch")?.classList.add("focus");
          markStep(0);
          typeInto("spText", "Starboy", 85, () => {
            markStep(1);
            document.getElementById("spRes")?.classList.add("show");
            document.getElementById("spMore")?.classList.add("show");
            moveCursor("71%", "56%", 560, () => {
              document.getElementById("spRes")?.classList.add("playing");
              document.getElementById("spPlay")?.classList.add("active");
              document.getElementById("spBar")?.classList.add("run");
              const fp = document.getElementById("spFootPlay");
              if (fp) fp.innerHTML = "&#10074;&#10074;";
              const sub = document.getElementById("spSub");
              if (sub) sub.textContent = "Now playing · Verified artist";
              const nl = document.getElementById("spNowLbl");
              if (nl) nl.textContent = "Playing · Starboy";
              const nps = document.getElementById("spNpState");
              if (nps) nps.textContent = "Now playing";
              markStep(2);
            });
          });
        });
      },
    },
    {
      island: '"Open YouTube and search lofi beats"',
      steps: [
        { text: "Opened youtube.com", time: "0.3 s" },
        { text: 'Searched "lofi beats"', time: "0.9 s" },
        { text: "Started top video", time: "Done" },
      ],
      html: `
        <div class="real-win rw-yt">
          <div class="br-tabs">
            <span class="br-tab on"><img src="./assets/apps/youtube.svg" alt="" />YouTube<span class="br-tab-x">&times;</span></span>
            <span class="br-tab"><img src="./assets/apps/gmail.svg" alt="" />Inbox &mdash; Gmail</span>
            <span class="br-newtab">+</span>
            <span class="br-winbtns">&minus;&nbsp;&#9633;&nbsp;&times;</span>
          </div>
          <div class="br-omnibox">
            <span class="br-navbtns">&larr;&nbsp;&rarr;&nbsp;&#8635;</span>
            <span class="br-url"><span class="lock">&#128274;</span><span id="ytUrlTxt">https://www.youtube.com/</span></span>
          </div>
          <div class="yt-body">
            <div class="yt-nav">
              <span class="yt-wordmark"><img src="./assets/apps/youtube.svg" alt="YouTube" />YouTube</span>
              <div class="yt-search" id="ytSearch">
                <span class="sim-search-ph" id="ytText">Search</span>
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>
              </div>
              <div class="yt-topbar-icons" aria-hidden="true">
                <span class="yt-user-av">Z</span>
              </div>
            </div>
            <div class="yt-layout">
              <div class="yt-side" aria-hidden="true">
                <div class="yt-sitem on">Home</div>
                <div class="yt-sitem">Shorts</div>
                <div class="yt-sitem">Subs</div>
                <div class="yt-sitem">History</div>
                <div class="yt-sitem">Playlists</div>
              </div>
              <div class="yt-main-col">
                <div class="yt-chips" aria-hidden="true">
                  <span class="yt-chip on">All</span>
                  <span class="yt-chip">Live</span>
                  <span class="yt-chip">Music</span>
                  <span class="yt-chip">Lo-fi</span>
                  <span class="yt-chip">Playlists</span>
                </div>
                <div class="yt-card" id="ytRes">
                  <div class="yt-thumb-box">
                    <svg width="26" height="26" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>
                    <span class="yt-live">LIVE</span>
                  </div>
                  <div class="yt-meta">
                    <strong>lofi hip hop radio &mdash; beats to relax/study to</strong>
                    <span class="yt-ch"><i class="yt-av"></i>Lofi Girl &middot; 28K watching</span>
                    <span class="yt-watch" id="ytPlay">Watch now</span>
                  </div>
                </div>
                <div class="yt-more-grid" id="ytMore">
                  <div class="yt-mini-card">
                    <div class="yt-mini-thumb t1"><span class="yt-mini-dur">1:42:10</span></div>
                    <div class="yt-mini-meta"><strong>Chill Beats to Code To</strong><span class="yt-ch"><i class="yt-av b"></i>Study Beats &middot; 412K</span></div>
                  </div>
                  <div class="yt-mini-card">
                    <div class="yt-mini-thumb t2"><span class="yt-mini-dur">2:18:04</span></div>
                    <div class="yt-mini-meta"><strong>Late Night Tokyo Jazz</strong><span class="yt-ch"><i class="yt-av c"></i>Cafe Music &middot; 1.2M</span></div>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Search YouTube");
        moveCursor("50%", "34%", 420, () => {
          document.getElementById("ytSearch")?.classList.add("focus");
          markStep(0);
          typeInto("ytText", "lofi beats", 75, () => {
            markStep(1);
            const u = document.getElementById("ytUrlTxt");
            if (u) u.textContent = "https://www.youtube.com/results?search_query=lofi+beats";
            document.getElementById("ytRes")?.classList.add("show");
            document.getElementById("ytMore")?.classList.add("show");
            moveCursor("56%", "58%", 560, () => {
              const u2 = document.getElementById("ytUrlTxt");
              if (u2) u2.textContent = "https://www.youtube.com/watch?v=jfKfPfyJRdk";
              document.getElementById("ytRes")?.classList.add("playing");
              const p = document.getElementById("ytPlay");
              if (p) { p.textContent = "Playing"; p.classList.add("active"); }
              markStep(2);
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
        <div class="real-win rw-win11">
          <div class="rw-chrome">
            <span class="rw-brand">Settings</span>
            <span class="rw-winbtns">&minus;&nbsp;&#9633;&nbsp;&times;</span>
          </div>
          <div class="w11-shell">
            <div class="w11-side">
              <div class="w11-nav"><i class="w11-ico home"></i>Home</div>
              <div class="w11-nav"><i class="w11-ico sys"></i>System</div>
              <div class="w11-nav on"><i class="w11-ico bt"></i>Bluetooth &amp; devices</div>
              <div class="w11-nav"><i class="w11-ico net"></i>Network &amp; internet</div>
              <div class="w11-nav"><i class="w11-ico pers"></i>Personalization</div>
              <div class="w11-nav"><i class="w11-ico apps"></i>Apps</div>
            </div>
            <div class="w11-main">
              <div class="w11-title">Bluetooth &amp; devices</div>
              <div class="w11-dev-grid">
                <div class="w11-dev-tile" id="w11Dev1">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M3 18v-6a9 9 0 0 1 18 0v6M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z"/></svg>
                  <strong>Headset</strong>
                  <span id="w11DevSub">Paired &middot; 82%</span>
                </div>
                <div class="w11-dev-tile">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M3 18v-6a9 9 0 0 1 18 0v6"/></svg>
                  <strong>Earbuds</strong>
                  <span>Not connected</span>
                </div>
                <div class="w11-dev-tile">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M12 5v14M5 12h14"/></svg>
                  <strong>Add device</strong>
                  <span>Bluetooth</span>
                </div>
              </div>
              <div class="w11-card">
                <div class="dw-slider-head">
                  <strong>Output volume</strong>
                  <span id="setVol">70%</span>
                </div>
                <div class="dw-track"><div class="dw-fill" id="setFill" style="width:70%"></div></div>
              </div>
              <div class="w11-card w11-row">
                <div>
                  <strong>Bluetooth</strong>
                  <span id="setBtSub">Off &middot; Headphones disconnected</span>
                </div>
                <span class="dw-switch" id="setBtSw" aria-hidden="true"><i></i></span>
              </div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Windows Settings");
        markStep(0);
        moveCursor("56%", "56%", 450, () => {
          const v = document.getElementById("setVol");
          const f = document.getElementById("setFill");
          if (v) v.textContent = "40%";
          if (f) f.style.width = "40%";
          markStep(1);
          moveCursor("87%", "78%", 600, () => {
            document.getElementById("setBtSw")?.classList.add("on");
            document.getElementById("w11Dev1")?.classList.add("connected");
            const dsub = document.getElementById("w11DevSub");
            if (dsub) dsub.textContent = "Connected mic, audio";
            const sub = document.getElementById("setBtSub");
            if (sub) sub.textContent = "On · Headset connected";
            markStep(2);
          });
        });
      },
    },
    {
      island: '"Open Gmail and compose a draft"',
      steps: [
        { text: "Opened mail.google.com", time: "0.3 s" },
        { text: "Opened Compose draft", time: "0.5 s" },
        { text: "Stopped before sending", time: "Safe" },
      ],
      html: `
        <div class="real-win rw-gmail">
          <div class="br-tabs">
            <span class="br-tab on"><img src="./assets/apps/gmail.svg" alt="" />Inbox (12) &mdash; Gmail<span class="br-tab-x">&times;</span></span>
            <span class="br-tab"><img src="./assets/apps/youtube.svg" alt="" />YouTube</span>
            <span class="br-newtab">+</span>
            <span class="br-winbtns">&minus;&nbsp;&#9633;&nbsp;&times;</span>
          </div>
          <div class="br-omnibox">
            <span class="br-navbtns">&larr;&nbsp;&rarr;&nbsp;&#8635;</span>
            <span class="br-url"><span class="lock">&#128274;</span><span id="gmUrl">https://mail.google.com/mail/u/0/#inbox</span></span>
          </div>
          <div class="gm-shell">
            <div class="gm-side">
              <div class="gm-compose" id="gmCompBtn">Compose</div>
              <div class="gm-nav on">Inbox<span class="gm-badge">12</span></div>
              <div class="gm-nav">Starred</div>
              <div class="gm-nav">Sent</div>
              <div class="gm-nav">Drafts<span class="gm-badge">2</span></div>
            </div>
            <div class="gm-main">
              <div class="gm-search">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>
                Search mail
              </div>
              <div class="gm-row-rich unread" id="gmRow1">
                <span class="gm-chk"></span>
                <span class="gm-star on">&#9733;</span>
                <strong>GitHub</strong>
                <span class="gm-subj">[ZeroDrag] Release v1.1.0 published</span>
                <span class="gm-time">9:32 AM</span>
              </div>
              <div class="gm-row-rich">
                <span class="gm-chk"></span>
                <span class="gm-star">&#9734;</span>
                <strong>Linear</strong>
                <span class="gm-subj">Weekly sprint summary &middot; 4 issues closed</span>
                <span class="gm-time">8:14 AM</span>
              </div>
              <div class="gm-row-rich">
                <span class="gm-chk"></span>
                <span class="gm-star">&#9734;</span>
                <strong>Team Notes</strong>
                <span class="gm-subj">Project demo checklist ready for review</span>
                <span class="gm-time">Yesterday</span>
              </div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Open Gmail");
        markStep(0);
        moveCursor("16%", "40%", 450, () => {
          const u = document.getElementById("gmUrl");
          if (u) u.textContent = "https://mail.google.com/mail/?view=cm&fs=1";
          markStep(1);
          moveCursor("54%", "54%", 620, () => {
            document.getElementById("gmRow1")?.classList.add("active");
            markStep(2);
          });
        });
      },
    },
    {
      island: '"Calculate 12 times 4"',
      steps: [
        { text: "Opened Calculator", time: "0.3 s" },
        { text: 'Typed "12 × 4 ="', time: "0.5 s" },
        { text: "Verified result: 48", time: "Done" },
      ],
      html: `
        <div class="real-win rw-calc">
          <div class="rw-chrome">
            <span class="rw-brand">Calculator</span>
            <span class="rw-winbtns">&minus;&nbsp;&#9633;&nbsp;&times;</span>
          </div>
          <div class="calc-body">
            <div class="calc-expr" id="calcExpr">Standard</div>
            <div class="calc-disp" id="calcDisp">0</div>
            <div class="calc-grid">
              <span class="cbtn">7</span><span class="cbtn">8</span><span class="cbtn">9</span><span class="cbtn op" id="ckm">&times;</span>
              <span class="cbtn" id="ck4">4</span><span class="cbtn">5</span><span class="cbtn">6</span><span class="cbtn op">&minus;</span>
              <span class="cbtn" id="ck1">1</span><span class="cbtn" id="ck2">2</span><span class="cbtn">3</span><span class="cbtn op">+</span>
              <span class="cbtn">0</span><span class="cbtn">.</span><span class="cbtn op">C</span><span class="cbtn eq" id="cke">=</span>
            </div>
          </div>
        </div>
      `,
      run: () => {
        const hit = (id, disp, expr, delay) => {
          later(() => {
            const k = document.getElementById(id);
            if (k) { k.classList.add("hit"); later(() => k.classList.remove("hit"), 200); }
            const d = document.getElementById("calcDisp");
            const e = document.getElementById("calcExpr");
            if (d) d.textContent = disp;
            if (e) e.textContent = expr;
          }, delay);
        };
        setStatus("Calculate 12 × 4");
        markStep(0);
        moveCursor("35%", "72%", 250);
        hit("ck1", "1", "1", 400);
        later(() => moveCursor("45%", "72%"), 560);
        hit("ck2", "12", "12", 780);
        later(() => moveCursor("65%", "48%"), 940);
        hit("ckm", "12", "12 ×", 1160);
        later(() => moveCursor("35%", "60%"), 1320);
        hit("ck4", "4", "12 × 4", 1540);
        markStep(1);
        later(() => moveCursor("65%", "82%"), 1720);
        hit("cke", "48", "12 × 4 =", 2000);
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
