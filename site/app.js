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
              <div class="sp-nav sp-nav-ico"><svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><path d="M12 3l9 8h-3v9h-5v-6h-2v6H6v-9H3l9-8z"/></svg>Home</div>
              <div class="sp-nav on sp-nav-ico"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>Search</div>
              <div class="sp-nav sp-nav-ico"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 19V5M9 19V5M14 19l5-13"/></svg>Library</div>
              <div class="sp-side-sep"></div>
              <div class="sp-pl"><span class="sp-pl-dot liked"></span><span>Liked Songs</span></div>
              <div class="sp-pl"><span class="sp-pl-dot code"></span><span>Late Night Code</span></div>
              <div class="sp-pl"><span class="sp-pl-dot focus"></span><span>Focus Beats</span></div>
            </div>
            <div class="sp-main">
              <div class="sp-topbar">
                <div class="sp-search" id="spSearch">
                  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>
                  <span class="sim-search-ph" id="spText">What do you want to play?</span>
                </div>
                <span class="sp-user-dot" aria-hidden="true">D</span>
              </div>
              <div class="sp-chips" aria-hidden="true">
                <span class="sp-chip on">All</span>
                <span class="sp-chip">Songs</span>
                <span class="sp-chip">Artists</span>
                <span class="sp-chip">Albums</span>
                <span class="sp-chip">Playlists</span>
              </div>
              <div class="sp-label">Top result</div>
              <div class="sp-row" id="spRes">
                <div class="sp-cover sp-art-img" aria-hidden="true">
                  <img src="./assets/covers/neon-night.jpg" alt="" />
                </div>
                <div class="sp-info">
                  <strong>Starboy</strong>
                  <span id="spSub">The Weeknd, Daft Punk &middot; Explicit</span>
                </div>
                <span class="sp-eq" id="spEq" aria-hidden="true"><i></i><i></i><i></i></span>
                <span class="sp-dur">3:50</span>
                <div class="sp-playbtn" id="spPlay" aria-label="Play">
                  <svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>
                </div>
              </div>
              <div class="sp-list" id="spMore">
                <div class="sp-mini-row">
                  <div class="sp-m-art sp-art-img" aria-hidden="true"><img src="./assets/covers/twilight-ocean.jpg" alt="" /></div>
                  <div class="sp-m-meta"><strong>Blinding Lights</strong><span>The Weeknd &middot; After Hours</span></div>
                  <span class="sp-heart"><svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><path d="M12 21s-7-4.5-9.5-8.5A5.5 5.5 0 0 1 12 6a5.5 5.5 0 0 1 9.5 6.5C19 16.5 12 21 12 21z"/></svg></span>
                  <span class="sp-dur">3:20</span>
                </div>
                <div class="sp-mini-row">
                  <div class="sp-m-art sp-art-img" aria-hidden="true"><img src="./assets/covers/neon-night.jpg" alt="" /></div>
                  <div class="sp-m-meta"><strong>Save Your Tears</strong><span>The Weeknd &middot; After Hours</span></div>
                  <span class="sp-heart off"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 21s-7-4.5-9.5-8.5A5.5 5.5 0 0 1 12 6a5.5 5.5 0 0 1 9.5 6.5C19 16.5 12 21 12 21z"/></svg></span>
                  <span class="sp-dur">3:35</span>
                </div>
              </div>
            </div>
            <div class="sp-np">
              <div class="sp-np-head">Now playing</div>
              <div class="sp-np-art sp-art-img" aria-hidden="true">
                <img src="./assets/covers/neon-night.jpg" alt="" />
              </div>
              <div class="sp-np-meta">
                <strong>Starboy</strong>
                <span>The Weeknd, Daft Punk</span>
              </div>
              <span class="sp-np-state" id="spNpState">Ready to play</span>
              <div class="sp-np-about">
                <span>About the artist</span>
                <p>107.4M monthly listeners</p>
              </div>
            </div>
          </div>
          <div class="sp-now">
            <span class="sp-now-txt" id="spNowLbl">Idle</span>
            <div class="sp-ctrl-wrap">
              <div class="sp-ctrl" aria-hidden="true">
                <svg class="sp-svg-ico" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="16 3 21 3 21 8"/><line x1="4" y1="20" x2="21" y2="3"/><polyline points="21 16 21 21 16 21"/><line x1="15" y1="15" x2="21" y2="21"/></svg>
                <svg class="sp-svg-ico" width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><polygon points="19 20 9 12 19 4 19 20"/><rect x="5" y="4" width="2" height="16"/></svg>
                <span class="sp-pp" id="spFootPlay"><svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg></span>
                <svg class="sp-svg-ico" width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><polygon points="5 4 15 12 5 20 5 4"/><rect x="17" y="4" width="2" height="16"/></svg>
                <svg class="sp-svg-ico" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="17 1 21 5 17 9"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 23 3 19 7 15"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/></svg>
              </div>
              <div class="sp-prog-row">
                <span class="sp-time" id="spTimeCur">0:00</span>
                <div class="sp-bar" id="spBar"><i></i></div>
                <span class="sp-time">3:50</span>
              </div>
            </div>
            <div class="sp-vol" aria-hidden="true">
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/></svg>
              <div class="sp-vol-bar"><i></i></div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Play Starboy");
        moveCursor("44%", "26%", 420, () => {
          document.getElementById("spSearch")?.classList.add("focus");
          markStep(0);
          typeInto("spText", "Starboy", 85, () => {
            markStep(1);
            document.getElementById("spRes")?.classList.add("show");
            document.getElementById("spMore")?.classList.add("show");
            moveCursor("71%", "47%", 560, () => {
              document.getElementById("spRes")?.classList.add("playing");
              const spPlay = document.getElementById("spPlay");
              if (spPlay) {
                spPlay.classList.add("active");
                spPlay.innerHTML = '<svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/></svg>';
              }
              document.getElementById("spEq")?.classList.add("on");
              document.getElementById("spBar")?.classList.add("run");
              const fp = document.getElementById("spFootPlay");
              if (fp) fp.innerHTML = '<svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/></svg>';
              const tc = document.getElementById("spTimeCur");
              if (tc) tc.textContent = "0:42";
              const sub = document.getElementById("spSub");
              if (sub) sub.textContent = "Now playing · Verified artist";
              const nl = document.getElementById("spNowLbl");
              if (nl) nl.textContent = "Starboy · The Weeknd";
              const nps = document.getElementById("spNpState");
              if (nps) { nps.textContent = "Now playing"; nps.classList.add("live"); }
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
            <span class="br-tab"><img src="./assets/apps/gmail.svg" alt="" />Inbox (14) &mdash; Gmail</span>
            <span class="br-newtab">+</span>
            <span class="br-winbtns">&minus;&nbsp;&#9633;&nbsp;&times;</span>
          </div>
          <div class="br-omnibox">
            <span class="br-navbtns">&larr;&nbsp;&rarr;&nbsp;&#8635;</span>
            <span class="br-url"><svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/></svg><span id="ytUrlTxt">https://www.youtube.com/</span></span>
          </div>
          <div class="yt-body">
            <div class="yt-nav">
              <span class="yt-burger" aria-hidden="true"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M3 6h18M3 12h18M3 18h18"/></svg></span>
              <span class="yt-wordmark"><img src="./assets/apps/youtube.svg" alt="YouTube" />YouTube</span>
              <div class="yt-search" id="ytSearch">
                <span class="sim-search-ph" id="ytText">Search</span>
                <span class="yt-search-btn"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg></span>
              </div>
              <span class="yt-mic" aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0"/></svg></span>
              <div class="yt-topbar-icons" aria-hidden="true">
                <span class="yt-bell"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/></svg><i>3</i></span>
                <span class="yt-user-av">D</span>
              </div>
            </div>
            <div class="yt-layout">
              <div class="yt-side" aria-hidden="true">
                <div class="yt-sitem on">Home</div>
                <div class="yt-sitem">Shorts</div>
                <div class="yt-sitem">Subs</div>
                <div class="yt-sitem">You</div>
                <div class="yt-sitem">History</div>
              </div>
              <div class="yt-main-col">
                <div class="yt-chips" aria-hidden="true">
                  <span class="yt-chip on">All</span>
                  <span class="yt-chip">Live</span>
                  <span class="yt-chip">Lo-fi</span>
                  <span class="yt-chip">Music</span>
                  <span class="yt-chip">Study</span>
                  <span class="yt-chip">Mixes</span>
                </div>
                <div class="yt-card" id="ytRes">
                  <div class="yt-thumb-box yt-thumb-lofi">
                    <img class="yt-thumb-art" src="./assets/thumbs/lofi-desk.jpg" alt="" />
                    <svg class="yt-play-ico" width="24" height="24" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>
                    <span class="yt-live">LIVE</span>
                    <span class="yt-scrub" id="ytScrub"><i></i></span>
                  </div>
                  <div class="yt-meta">
                    <strong>lofi hip hop radio &mdash; beats to relax/study to</strong>
                    <span class="yt-ch"><i class="yt-av">LG</i>Lofi Girl &middot; 28K watching</span>
                    <span class="yt-desc">Thank you for listening, hope you have a calm study session...</span>
                    <span class="yt-watch" id="ytPlay">Watch now</span>
                  </div>
                </div>
                <div class="yt-more-grid" id="ytMore">
                  <div class="yt-mini-card">
                    <div class="yt-mini-thumb yt-mini-photo">
                      <img src="./assets/thumbs/dev-workspace.jpg" alt="" />
                      <span class="yt-mini-dur">1:42:10</span>
                    </div>
                    <div class="yt-mini-meta"><strong>Chill Beats to Code To</strong><span class="yt-ch"><i class="yt-av b">SB</i>Study Beats &middot; 412K views</span></div>
                  </div>
                  <div class="yt-mini-card">
                    <div class="yt-mini-thumb yt-mini-photo">
                      <img src="./assets/thumbs/tokyo-alley.jpg" alt="" />
                      <span class="yt-mini-dur">2:18:04</span>
                    </div>
                    <div class="yt-mini-meta"><strong>Late Night Tokyo Jazz</strong><span class="yt-ch"><i class="yt-av c">CM</i>Cafe Music &middot; 1.2M views</span></div>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Search YouTube");
        moveCursor("48%", "31%", 420, () => {
          document.getElementById("ytSearch")?.classList.add("focus");
          markStep(0);
          typeInto("ytText", "lofi beats", 75, () => {
            markStep(1);
            const u = document.getElementById("ytUrlTxt");
            if (u) u.textContent = "https://www.youtube.com/results?search_query=lofi+beats";
            document.getElementById("ytRes")?.classList.add("show");
            document.getElementById("ytMore")?.classList.add("show");
            moveCursor("56%", "56%", 560, () => {
              const u2 = document.getElementById("ytUrlTxt");
              if (u2) u2.textContent = "https://www.youtube.com/watch?v=jfKfPfyJRdk";
              document.getElementById("ytRes")?.classList.add("playing");
              document.getElementById("ytScrub")?.classList.add("run");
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
      island: '"Open mail from Maya and draft a reply"',
      steps: [
        { text: "Opened Maya's email", time: "0.3 s" },
        { text: "Typed reply draft", time: "0.7 s" },
        { text: "Paused before Send", time: "Safe" },
      ],
      html: `
        <div class="real-win rw-gmail">
          <div class="br-tabs">
            <span class="br-tab on"><img src="./assets/apps/gmail.svg" alt="" />Inbox (14) &mdash; Gmail<span class="br-tab-x">&times;</span></span>
            <span class="br-tab"><img src="./assets/apps/youtube.svg" alt="" />YouTube</span>
            <span class="br-newtab">+</span>
            <span class="br-winbtns">&minus;&nbsp;&#9633;&nbsp;&times;</span>
          </div>
          <div class="br-omnibox">
            <span class="br-navbtns">&larr;&nbsp;&rarr;&nbsp;&#8635;</span>
            <span class="br-url"><svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/></svg><span id="gmUrl">https://mail.google.com/mail/u/0/#inbox</span></span>
          </div>
          <div class="gm-topbar">
            <span class="gm-brand"><img src="./assets/apps/gmail.svg" alt="" width="15" height="15" />Gmail</span>
            <div class="gm-search">
              <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>
              <span>Search mail</span>
            </div>
            <span class="gm-top-av" aria-hidden="true">D</span>
          </div>
          <div class="gm-shell" id="gmShell" data-view="inbox">
            <div class="gm-side">
              <div class="gm-compose" id="gmCompBtn">
                <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>
                Compose
              </div>
              <div class="gm-nav on">Inbox<span class="gm-badge">14</span></div>
              <div class="gm-nav">Starred</div>
              <div class="gm-nav">Snoozed</div>
              <div class="gm-nav">Sent</div>
              <div class="gm-nav">Drafts<span class="gm-badge">2</span></div>
            </div>
            <div class="gm-main gm-view-list">
              <div class="gm-cat-tabs" aria-hidden="true">
                <span class="gm-cat on">Primary</span>
                <span class="gm-cat">Promotions</span>
                <span class="gm-cat">Social</span>
                <span class="gm-pager">1&ndash;5 of 14</span>
              </div>
              <div class="gm-row-rich unread" id="gmRow1">
                <img class="gm-av-photo" src="./assets/people/maya.jpg" alt="" />
                <strong>Maya Patel</strong>
                <span class="gm-subj"><b>Design review tomorrow?</b> &mdash; Does 10:00 AM work?</span>
                <span class="gm-time">9:32 AM</span>
              </div>
              <div class="gm-row-rich unread">
                <span class="gm-av-ltr gh">G</span>
                <strong>GitHub</strong>
                <span class="gm-subj"><b>[ZeroDrag] Release v1.1.0 published</b> &mdash; binaries ready</span>
                <span class="gm-time">8:45 AM</span>
              </div>
              <div class="gm-row-rich">
                <span class="gm-av-ltr ln">L</span>
                <strong>Linear</strong>
                <span class="gm-subj">Weekly sprint summary &mdash; 4 issues closed</span>
                <span class="gm-time">8:14 AM</span>
              </div>
              <div class="gm-row-rich">
                <span class="gm-av-ltr st">S</span>
                <strong>Stripe</strong>
                <span class="gm-subj">Receipt for your recent developer payout</span>
                <span class="gm-time">Yesterday</span>
              </div>
              <div class="gm-row-rich">
                <span class="gm-av-ltr nt">N</span>
                <strong>Notion</strong>
                <span class="gm-subj">Launch checklist updated by team</span>
                <span class="gm-time">Dec 17</span>
              </div>
            </div>
            <div class="gm-read-view">
              <div class="gm-r-tools" aria-hidden="true">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M19 12H5M12 19l-7-7 7-7"/></svg>
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="4" width="20" height="5" rx="1"/><path d="M4 9v9a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9"/></svg>
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14H6L5 6"/></svg>
                <span class="gm-r-chip">Inbox</span>
              </div>
              <div class="gm-r-subj">Design review tomorrow?</div>
              <div class="gm-r-from">
                <img class="gm-av-photo lg" src="./assets/people/maya.jpg" alt="" />
                <div><strong>Maya Patel</strong> <small>&lt;maya@northwind.example&gt;</small><span>to me</span></div>
                <time>9:32 AM</time>
              </div>
              <p class="gm-r-body">Hi! Are we still on for the design review tomorrow? Tuesday at 10:00 AM or Thursday at 3:30 PM both work on my end.</p>
              <div class="gm-r-reply" id="gmInlineReply">
                <div class="gm-rr-to">Reply to <b>Maya Patel</b></div>
                <div class="gm-rr-txt" id="gmReplyTxt"></div>
                <div class="gm-rr-foot">
                  <span class="gm-send-btn" id="gmSendBtn">Send</span>
                  <span class="gm-safe-tag">Paused for your approval</span>
                </div>
              </div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus("Reply to Maya");
        moveCursor("50%", "42%", 380, () => {
          document.getElementById("gmRow1")?.classList.add("active");
          document.getElementById("gmShell")?.setAttribute("data-view", "read");
          const u = document.getElementById("gmUrl");
          if (u) u.textContent = "https://mail.google.com/mail/u/0/#inbox/FMfcgzQ";
          markStep(0);
          later(() => {
            document.getElementById("gmInlineReply")?.classList.add("open");
            typeInto("gmReplyTxt", "Tuesday at 10:00 AM works great!", 38, () => {
              markStep(1);
              moveCursor("34%", "82%", 450, () => {
                document.getElementById("gmSendBtn")?.classList.add("paused");
                if (listenLabel && !listenBtn?.classList.contains("listening")) {
                  listenLabel.textContent = "Approval";
                }
                markStep(2);
              });
            });
          }, 420);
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
    if (listenLabel && !listenBtn?.classList.contains("listening")) {
      listenLabel.textContent = "Working";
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
        const tag = latest.tag_name;
        const cleanVer = tag.replace(/^v/i, "");
        const verEl = document.getElementById("metricVersion");
        if (verEl) verEl.textContent = cleanVer;
        const pillText = document.getElementById("heroReleasePillText");
        if (pillText) pillText.textContent = `Open Source · MIT · ${tag}`;
        const pillLink = document.getElementById("heroReleasePill");
        if (pillLink) pillLink.href = `https://github.com/GeekLuffy/ZeroDrag/releases/tag/${tag}`;
        const heroDlVer = document.getElementById("heroDownloadVer");
        if (heroDlVer) heroDlVer.textContent = tag;
        const notesLink = document.getElementById("releaseNotesLink");
        if (notesLink) {
          notesLink.textContent = `Release notes (${tag})`;
          notesLink.href = `https://github.com/GeekLuffy/ZeroDrag/releases/tag/${tag}`;
        }
        const footerDl = document.getElementById("footerDownloadLink");
        if (footerDl) footerDl.textContent = `Download ${tag}`;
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
