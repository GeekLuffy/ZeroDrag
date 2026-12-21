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
  };
  syncScroll();
  window.addEventListener("scroll", syncScroll, { passive: true });

  // Active nav pill scroll-spy
  const navAnchors = Array.from(document.querySelectorAll('.nav-links a[href^="#"]'));
  const spyTargets = navAnchors
    .map((a) => ({ a, el: document.querySelector(a.getAttribute("href")) }))
    .filter((x) => x.el);
  if (spyTargets.length) {
    const updateSpy = () => {
      const y = window.scrollY + 180;
      let current = null;
      for (const t of spyTargets) {
        if (t.el.offsetTop <= y) current = t;
      }
      navAnchors.forEach((a) => a.classList.toggle("active", Boolean(current && current.a === a)));
    };
    updateSpy();
    window.addEventListener("scroll", updateSpy, { passive: true });
  }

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
  window.zdSetSysStage = (idx) => {
    const safeIdx = Math.max(0, Math.min(sysStages.length - 1, idx));
    if (safeIdx !== sysIdx) {
      clearInterval(sysTimer);
      renderSysStage(safeIdx);
    }
  };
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

  // Ultra-real Windows 11 Hero desktop demos (YouTube, Gmail, Spotify, Settings, Calculator)
  const hdScene = document.getElementById('hdScene');
  const hdCursor = document.getElementById('hdCursor');
  const zdTrail = document.getElementById('zdTrail');
  const hdTimeline = document.getElementById('hdTimeline');
  const hdLiveStatus = document.getElementById('hdLiveStatus');
  const hdElapsed = document.getElementById('hdElapsed');
  const hdTabs = document.querySelectorAll('.hd-tab');
  const heroShell = document.getElementById('heroAppWindow');
  const reduceMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  let hdIdx = 0;
  let hdTimer = null;
  let clockTimer = null;
  let startSec = 0;
  let stepTimers = [];
  let cursorPos = { x: 24, y: 72 };
  let isPaused = false;

  const winCtrls = '<span class="w11-win-ctrls"><span class="w11-wc">&minus;</span><span class="w11-wc">&#9633;</span><span class="w11-wc close">&times;</span></span>';

  function clearStepTimers() {
    stepTimers.forEach((id) => clearTimeout(id));
    stepTimers = [];
    clearInterval(clockTimer);
  }

  function later(fn, ms) {
    const id = setTimeout(fn, ms);
    stepTimers.push(id);
  }

  function setStatus(txt, mode = 'working') {
    if (hdLiveStatus) hdLiveStatus.textContent = txt;
    if (listenBtn) listenBtn.dataset.state = mode;
    if (listenLabel && !listenBtn?.classList.contains('listening')) {
      listenLabel.textContent = mode === 'done' ? 'Done' : mode === 'listen' ? 'Listening' : 'Working';
    }
  }

  function startClock() {
    startSec = 0;
    if (hdElapsed) hdElapsed.textContent = '0:00';
    clearInterval(clockTimer);
    clockTimer = setInterval(() => {
      startSec += 1;
      if (hdElapsed) hdElapsed.textContent = '0:' + String(startSec).padStart(2, '0');
    }, 1000);
  }

  function clearTrail() {
    if (zdTrail) zdTrail.innerHTML = '';
  }

  function drawTrail(fromPct, toPct) {
    if (!zdTrail || reduceMotion()) return;
    const w = zdTrail.clientWidth || 640;
    const h = zdTrail.clientHeight || 440;
    const x0 = (fromPct.x / 100) * w;
    const y0 = (fromPct.y / 100) * h;
    const x2 = (toPct.x / 100) * w;
    const y2 = (toPct.y / 100) * h;
    const dx = x2 - x0;
    const dy = y2 - y0;
    const dist = Math.hypot(dx, dy);
    if (dist < 18) return;
    const cx = (x0 + x2) / 2 - dy * 0.16;
    const cy = (y0 + y2) / 2 + dx * 0.12;
    const count = Math.min(13, Math.max(5, Math.round(dist / 26)));

    clearTrail();
    const NS = 'http://www.w3.org/2000/svg';
    const circles = [];
    for (let i = 1; i < count; i++) {
      const t = i / count;
      const mt = 1 - t;
      const px = mt * mt * x0 + 2 * mt * t * cx + t * t * x2;
      const py = mt * mt * y0 + 2 * mt * t * cy + t * t * y2;
      const c = document.createElementNS(NS, 'circle');
      c.setAttribute('cx', px.toFixed(1));
      c.setAttribute('cy', py.toFixed(1));
      c.setAttribute('r', (1.4 + t * 1.9).toFixed(2));
      c.setAttribute('fill', '#f06436');
      c.style.opacity = '0';
      c.style.transition = 'opacity 0.24s ease';
      zdTrail.appendChild(c);
      circles.push(c);
      later(() => { c.style.opacity = (0.28 + t * 0.62).toFixed(2); }, i * 42);
    }
    later(() => {
      circles.forEach((c, idx) => {
        later(() => { c.style.opacity = '0'; }, idx * 24);
      });
    }, 640);
  }

  function moveCursor(leftPct, topPct, clickAfterMs = 0, onClick = null) {
    const next = { x: parseFloat(leftPct), y: parseFloat(topPct) };
    if (!hdCursor || reduceMotion()) {
      cursorPos = next;
      if (onClick) onClick();
      return;
    }
    drawTrail(cursorPos, next);
    cursorPos = next;
    hdCursor.classList.remove('clicked', 'pressing');
    hdCursor.style.left = leftPct;
    hdCursor.style.top = topPct;
    if (clickAfterMs > 0) {
      later(() => {
        hdCursor.classList.add('pressing');
        later(() => {
          hdCursor.classList.remove('pressing');
          hdCursor.classList.add('clicked');
          if (onClick) onClick();
        }, 115);
      }, clickAfterMs);
    }
  }

  function streamVoice(phrase) {
    if (!islandEl || listenBtn?.classList.contains('listening')) return;
    if (reduceMotion()) {
      islandEl.textContent = phrase;
      return;
    }
    const words = phrase.split(' ');
    islandEl.textContent = '';
    words.forEach((w, i) => {
      later(() => {
        if (!listenBtn?.classList.contains('listening')) {
          islandEl.textContent = words.slice(0, i + 1).join(' ');
        }
      }, i * 95);
    });
  }

  function typeInto(elId, text, stepMs, done) {
    const el = document.getElementById(elId);
    if (!el) return;
    el.classList.remove('ph', 'sim-search-ph');
    if (reduceMotion()) {
      el.textContent = text;
      if (done) done();
      return;
    }
    el.innerHTML = '<span class="zd-caret"></span>';
    for (let i = 1; i <= text.length; i++) {
      later(() => {
        const cur = document.getElementById(elId);
        if (!cur) return;
        cur.innerHTML = text.slice(0, i).replace(/</g, '&lt;') + '<span class="zd-caret"></span>';
        if (i === text.length) {
          later(() => {
            const doneEl = document.getElementById(elId);
            if (doneEl) doneEl.textContent = text;
          }, 220);
          if (done) done();
        }
      }, i * stepMs);
    }
  }

  function setStepState(activeIdx) {
    if (!hdTimeline) return;
    hdTimeline.querySelectorAll('.hd-step').forEach((li, i) => {
      const done = i < activeIdx;
      const now = i === activeIdx;
      li.classList.toggle('done', done);
      li.classList.toggle('now', now);
      li.classList.toggle('pending', i > activeIdx);
      const ic = li.querySelector('i');
      if (ic) ic.innerHTML = done ? '&#10003;' : '';
      const tm = li.querySelector('span:last-child');
      if (tm) tm.textContent = done ? tm.dataset.done : '';
    });
  }

  function finishAllSteps() {
    if (!hdTimeline) return;
    hdTimeline.querySelectorAll('.hd-step').forEach((li) => {
      li.classList.add('done');
      li.classList.remove('now', 'pending');
      const ic = li.querySelector('i');
      if (ic) ic.innerHTML = '&#10003;';
      const tm = li.querySelector('span:last-child');
      if (tm) tm.textContent = tm.dataset.done;
    });
    const stopBtn = document.querySelector('.dp-now-head .ui-stop-btn');
    if (stopBtn) {
      stopBtn.classList.add('is-done');
      stopBtn.innerHTML = '&#8635; Replay';
      stopBtn.onclick = () => renderHeroScenario(hdIdx);
    }
    clearInterval(clockTimer);
  }

  function pulseLoadBar(id) {
    const bar = document.getElementById(id);
    if (!bar) return;
    bar.classList.remove('go');
    void bar.offsetWidth;
    bar.classList.add('go');
    later(() => { bar.style.opacity = '0'; }, 620);
    later(() => { bar.classList.remove('go'); bar.style.opacity = ''; }, 900);
  }

  const heroScenarios = [
    /* 0. YOUTUBE — Authentic White Chrome + Real 16:9 Thumbnails + Home -> Results -> Watch */
    {
      island: '\u201cFind lofi beats to study on YouTube\u201d',
      duration: 8400,
      steps: [
        { text: 'Opened youtube.com', time: '0.3 s' },
        { text: 'Typed \u201clofi beats\u201d', time: '0.9 s' },
        { text: 'Filtered search results', time: '0.6 s' },
        { text: 'Started top video', time: 'Done' },
      ],
      html: `
        <div class="real-win rw-yt-real">
          <div class="w11-br-tabs">
            <span class="w11-br-tab on"><img src="./assets/apps/youtube.svg" alt="" />YouTube<span class="w11-br-tab-x">&times;</span></span>
            <span class="w11-br-tab"><img src="./assets/apps/gmail.svg" alt="" />Inbox (3) &mdash; Gmail</span>
            <span class="w11-br-new">+</span>
            ${winCtrls}
          </div>
          <div class="w11-br-omni">
            <span class="w11-br-nav"><span>&larr;</span><span>&rarr;</span><span>&#8635;</span></span>
            <span class="w11-br-url" id="ytOmni">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/></svg>
              <span id="ytUrlTxt">youtube.com</span>
            </span>
            <span class="w11-br-avatar">Z</span>
            <div class="w11-br-loadbar" id="ytLoad"></div>
          </div>
          <div class="ytr-body">
            <div class="ytr-topbar">
              <span class="ytr-brand"><img src="./assets/apps/youtube.svg" alt="" />YouTube</span>
              <div class="ytr-search-wrap">
                <div class="ytr-searchbox" id="ytSearchBox">
                  <span class="ytr-search-in ph" id="ytText">Search</span>
                  <span class="ytr-search-btn"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg></span>
                </div>
                <span class="ytr-mic-btn"><svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor"><path d="M12 14a3 3 0 0 0 3-3V6a3 3 0 0 0-6 0v5a3 3 0 0 0 3 3zm5-3a1 1 0 1 0-2 0 3 3 0 0 1-6 0 1 1 0 1 0-2 0 5 5 0 0 0 4 4.9V19H9a1 1 0 1 0 0 2h6a1 1 0 1 0 0-2h-2v-3.1A5 5 0 0 0 17 11z"/></svg></span>
              </div>
              <div class="ytr-actions">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M18 8a6 6 0 0 0-12 0c0 7-3 9-3 9h18s-3-2-3-9M13.73 21a2 2 0 0 1-3.46 0"/></svg>
              </div>
            </div>
            <div class="ytr-chips">
              <span class="ytr-chip on">All</span>
              <span class="ytr-chip">Music</span>
              <span class="ytr-chip">Lo-fi</span>
              <span class="ytr-chip">Live</span>
              <span class="ytr-chip">Coding</span>
              <span class="ytr-chip">Jazz</span>
            </div>

            <div class="ytr-view active" id="ytViewHome">
              <div class="ytr-home-grid">
                <div class="ytr-hcard">
                  <div class="ytr-thumb"><img src="./assets/demos/yt-lofi.jpg" alt="" /><span class="ytr-dur live">LIVE</span></div>
                  <div class="ytr-hmeta"><span class="ytr-chav g1">L</span><div><strong>lofi hip hop radio &mdash; beats to study to</strong><span>Lofi Girl &middot; 28K watching</span></div></div>
                </div>
                <div class="ytr-hcard">
                  <div class="ytr-thumb"><img src="./assets/demos/yt-code.jpg" alt="" /><span class="ytr-dur">1:42:10</span></div>
                  <div class="ytr-hmeta"><span class="ytr-chav g2">S</span><div><strong>Chill Beats to Code To &mdash; Deep Focus</strong><span>Study Beats &middot; 412K views</span></div></div>
                </div>
                <div class="ytr-hcard">
                  <div class="ytr-thumb"><img src="./assets/demos/yt-tokyo.jpg" alt="" /><span class="ytr-dur">2:18:04</span></div>
                  <div class="ytr-hmeta"><span class="ytr-chav g3">C</span><div><strong>Late Night Tokyo Jazz &amp; Rain</strong><span>Cafe Music &middot; 1.2M views</span></div></div>
                </div>
              </div>
            </div>

            <div class="ytr-view" id="ytViewRes">
              <div class="ytr-res-list">
                <div class="ytr-rrow" id="ytResRow1">
                  <div class="ytr-thumb"><img src="./assets/demos/yt-lofi.jpg" alt="" /><span class="ytr-dur live">LIVE</span></div>
                  <div class="ytr-rmeta">
                    <strong>lofi hip hop radio &mdash; beats to relax/study to</strong>
                    <span class="ytr-rstats">28K watching now &middot; Streaming live</span>
                    <span class="ytr-rch"><span class="ytr-chav g1">L</span>Lofi Girl</span>
                    <p class="ytr-rdesc">Warm analog beats, gentle rain ambience, and zero lyrics for deep focus sessions.</p>
                  </div>
                </div>
                <div class="ytr-rrow">
                  <div class="ytr-thumb"><img src="./assets/demos/yt-code.jpg" alt="" /><span class="ytr-dur">1:42:10</span></div>
                  <div class="ytr-rmeta">
                    <strong>Chill Beats to Code To (Minimalist Mix)</strong>
                    <span class="ytr-rstats">412K views &middot; 2 weeks ago</span>
                    <span class="ytr-rch"><span class="ytr-chav g2">S</span>Study Beats</span>
                    <p class="ytr-rdesc">Smooth instrumental hip hop crafted for late-night programming and flow state.</p>
                  </div>
                </div>
              </div>
            </div>

            <div class="ytr-view" id="ytViewWatch">
              <div class="ytr-player">
                <img src="./assets/demos/yt-lofi.jpg" alt="" />
                <div class="ytr-poverlay">
                  <div class="ytr-pbar"><i></i></div>
                  <div class="ytr-pctrl">
                    <span>&#10074;&#10074;&nbsp;&nbsp;LIVE &middot; 28,412 watching</span>
                    <span>HD &middot; 1080p</span>
                  </div>
                </div>
              </div>
              <div class="ytr-pinfo">
                <strong>lofi hip hop radio &mdash; beats to relax/study to</strong>
                <span class="ytr-sub-pill">Subscribed</span>
              </div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus('Search YouTube', 'working');
        setStepState(0);
        later(() => {
          setStepState(1);
          moveCursor('46%', '25%', 680, () => {
            document.getElementById('ytSearchBox')?.classList.add('focus');
            document.getElementById('ytOmni')?.classList.add('editing');
            typeInto('ytText', 'lofi beats', 68, () => {
              pulseLoadBar('ytLoad');
              document.getElementById('ytOmni')?.classList.remove('editing');
              const u = document.getElementById('ytUrlTxt');
              if (u) u.textContent = 'youtube.com/results?search_query=lofi+beats';
              document.getElementById('ytViewHome')?.classList.remove('active');
              document.getElementById('ytViewRes')?.classList.add('active');
              setStepState(2);
              later(() => {
                moveCursor('27%', '54%', 760, () => {
                  document.getElementById('ytResRow1')?.classList.add('hover');
                  later(() => {
                    pulseLoadBar('ytLoad');
                    const u2 = document.getElementById('ytUrlTxt');
                    if (u2) u2.textContent = 'youtube.com/watch?v=jfKfPfyJRdk';
                    document.getElementById('ytViewRes')?.classList.remove('active');
                    document.getElementById('ytViewWatch')?.classList.add('active');
                    finishAllSteps();
                    setStatus('Playing lofi beats', 'done');
                  }, 320);
                });
              }, 420);
            });
          });
        }, 280);
      },
    },

    /* 1. GMAIL — Authentic Material You Inbox -> Open Thread -> Live Reply Draft */
    {
      island: '\u201cReply to Alex: Tuesday at 2 PM works\u201d',
      duration: 8400,
      steps: [
        { text: 'Opened Gmail inbox', time: '0.3 s' },
        { text: 'Opened Alex\u2019s message', time: '0.5 s' },
        { text: 'Drafted reply text', time: '1.1 s' },
        { text: 'Paused before Send', time: 'Safe' },
      ],
      html: `
        <div class="real-win rw-gm-real">
          <div class="w11-br-tabs">
            <span class="w11-br-tab on"><img src="./assets/apps/gmail.svg" alt="" />Inbox (3) &mdash; Gmail<span class="w11-br-tab-x">&times;</span></span>
            <span class="w11-br-tab"><img src="./assets/apps/youtube.svg" alt="" />YouTube</span>
            <span class="w11-br-new">+</span>
            ${winCtrls}
          </div>
          <div class="w11-br-omni">
            <span class="w11-br-nav"><span>&larr;</span><span>&rarr;</span><span>&#8635;</span></span>
            <span class="w11-br-url">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/></svg>
              <span id="gmUrlTxt">mail.google.com/mail/u/0/#inbox</span>
            </span>
            <span class="w11-br-avatar">Z</span>
            <div class="w11-br-loadbar" id="gmLoad"></div>
          </div>
          <div class="gmr-shell">
            <aside class="gmr-side">
              <div class="gmr-compose"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M12 20h9M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"/></svg>Compose</div>
              <div class="gmr-nav on"><span>Inbox</span><b>3</b></div>
              <div class="gmr-nav"><span>Starred</span></div>
              <div class="gmr-nav"><span>Sent</span></div>
              <div class="gmr-nav"><span>Drafts</span><b>1</b></div>
              <div class="gmr-nav"><span>More</span></div>
            </aside>
            <div class="gmr-main">
              <div class="gmr-search">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>
                Search mail
              </div>
              <div class="gmr-sheet">
                <div id="gmInboxView">
                  <div class="gmr-tabs">
                    <span class="gmr-tab on">Primary</span>
                    <span class="gmr-tab">Updates</span>
                    <span class="gmr-tab">Promotions</span>
                  </div>
                  <div class="gmr-list">
                    <div class="gmr-row unread" id="gmRowAlex">
                      <span class="gmr-chk"></span><span class="gmr-star on">&#9733;</span>
                      <span>Alex Rivera</span>
                      <span class="gmr-subj">Demo sync tomorrow &mdash; <em>can we move to 2 PM?</em></span>
                      <span class="gmr-time">9:32 AM</span>
                    </div>
                    <div class="gmr-row unread">
                      <span class="gmr-chk"></span><span class="gmr-star">&#9734;</span>
                      <span>GitHub</span>
                      <span class="gmr-subj">[ZeroDrag] v1.3.0 release CI passed <em>&mdash; all checks green</em></span>
                      <span class="gmr-time">8:48 AM</span>
                    </div>
                    <div class="gmr-row unread">
                      <span class="gmr-chk"></span><span class="gmr-star">&#9734;</span>
                      <span>Linear</span>
                      <span class="gmr-subj">Weekly digest <em>&mdash; 6 issues shipped this cycle</em></span>
                      <span class="gmr-time">8:10 AM</span>
                    </div>
                    <div class="gmr-row">
                      <span class="gmr-chk"></span><span class="gmr-star on">&#9733;</span>
                      <span>Maya Patel</span>
                      <span class="gmr-subj">Updated launch deck <em>&mdash; attached final PDF</em></span>
                      <span class="gmr-time">Yesterday</span>
                    </div>
                    <div class="gmr-row">
                      <span class="gmr-chk"></span><span class="gmr-star">&#9734;</span>
                      <span>Cloudflare</span>
                      <span class="gmr-subj">SSL certificate renewed <em>&mdash; zerodrag.pro</em></span>
                      <span class="gmr-time">Dec 16</span>
                    </div>
                  </div>
                </div>

                <div class="gmr-thread" id="gmThreadView" style="display:none">
                  <div class="gmr-thread-h">Demo sync tomorrow</div>
                  <div class="gmr-sender">
                    <span class="gmr-av">AR</span>
                    <div><strong>Alex Rivera &lt;alex@northwind.example&gt;</strong><span>to me &middot; 9:32 AM</span></div>
                  </div>
                  <p class="gmr-msg">Hey! Quick check &mdash; can we move tomorrow&rsquo;s Windows demo sync to 2:00 PM? Let me know if that works for you.</p>
                  <div class="gmr-reply-box" id="gmReplyBox">
                    <div class="gmr-reply-text" id="gmReplyTxt"></div>
                    <div class="gmr-reply-foot">
                      <span class="gmr-send-btn" id="gmSendBtn">Send</span>
                      <span class="gmr-safe-note" id="gmSafeNote"></span>
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus('Reply to Alex', 'working');
        setStepState(0);
        later(() => {
          moveCursor('48%', '46%', 680, () => {
            document.getElementById('gmRowAlex')?.classList.add('target');
            setStepState(1);
            later(() => {
              pulseLoadBar('gmLoad');
              const u = document.getElementById('gmUrlTxt');
              if (u) u.textContent = 'mail.google.com/mail/u/0/#inbox/FMfcgz';
              const inv = document.getElementById('gmInboxView');
              const thr = document.getElementById('gmThreadView');
              if (inv) inv.style.display = 'none';
              if (thr) thr.style.display = 'flex';
              setStepState(2);
              moveCursor('48%', '70%', 520, () => {
                document.getElementById('gmReplyBox')?.classList.add('focus');
                typeInto('gmReplyTxt', 'Tuesday at 2 PM works great! I\u2019ll send the updated link shortly.', 42, () => {
                  setStepState(3);
                  moveCursor('32%', '81%', 600, () => {
                    document.getElementById('gmSendBtn')?.classList.add('ready');
                    const sn = document.getElementById('gmSafeNote');
                    if (sn) sn.textContent = 'Ready for your review';
                    finishAllSteps();
                    setStatus('Ready to send', 'done');
                  });
                });
              });
            }, 300);
          });
        }, 280);
      },
    },

    /* 2. SPOTIFY — Authentic #121212 Desktop + Real Album Covers */
    {
      island: '\u201cOpen Spotify and play Starboy\u201d',
      duration: 7200,
      steps: [
        { text: 'Opened Spotify Desktop', time: '0.4 s' },
        { text: 'Typed \u201cStarboy\u201d in search', time: '0.8 s' },
        { text: 'Matched verified track', time: '0.2 s' },
        { text: 'Clicked Play', time: 'Done' },
      ],
      html: `
        <div class="real-win rw-sp-real">
          <div class="spr-chrome">
            <span class="rw-brand"><img src="./assets/apps/spotify.svg" alt="" width="15" height="15" />Spotify</span>
            ${winCtrls}
          </div>
          <div class="spr-grid">
            <aside class="spr-side">
              <div class="spr-nav"><svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor"><path d="M12 3l9 8h-3v9h-5v-6h-2v6H6v-9H3l9-8z"/></svg>Home</div>
              <div class="spr-nav on"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>Search</div>
              <div class="spr-nav"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 19V5M9 19V5M14 19l5-13"/></svg>Library</div>
              <div class="spr-nav"><span class="sp-liked-dot"></span>Liked Songs</div>
            </aside>
            <div class="spr-main">
              <div class="spr-search" id="spSearch">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/></svg>
                <span class="ph" id="spText">What do you want to play?</span>
              </div>
              <div class="spr-sec-lbl">Top result</div>
              <div class="spr-top" id="spRes">
                <img class="spr-cover" src="./assets/demos/sp-starboy.jpg" alt="" />
                <div class="spr-tinfo">
                  <strong>Starboy <span class="spr-eq" id="spEq"><i></i><i></i><i></i></span></strong>
                  <span id="spSub">The Weeknd, Daft Punk &middot; Song</span>
                </div>
                <span class="spr-dur">3:50</span>
                <div class="spr-play" id="spPlay">
                  <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>
                </div>
              </div>
              <div class="spr-sec-lbl">Songs</div>
              <div class="spr-songs">
                <div class="spr-srow">
                  <img src="./assets/demos/sp-afterhours.jpg" alt="" />
                  <div class="spr-smeta"><strong>Blinding Lights</strong><span>The Weeknd &middot; After Hours</span></div>
                  <span class="spr-dur">3:20</span>
                </div>
                <div class="spr-srow">
                  <img src="./assets/demos/sp-savetears.jpg" alt="" />
                  <div class="spr-smeta"><strong>Save Your Tears</strong><span>The Weeknd &middot; After Hours</span></div>
                  <span class="spr-dur">3:35</span>
                </div>
              </div>
            </div>
            <aside class="spr-np">
              <span class="spr-np-title">Now playing</span>
              <img src="./assets/demos/sp-starboy.jpg" alt="" />
              <div>
                <strong>Starboy</strong>
                <span id="spNpSub">The Weeknd, Daft Punk</span>
              </div>
            </aside>
          </div>
          <div class="spr-bar-foot">
            <span id="spNowLbl">Ready</span>
            <div class="spr-pwrap">
              <div class="spr-pbtns"><span>&#9198;</span><span class="pp" id="spFootPP">&#9654;</span><span>&#9197;</span></div>
              <div class="spr-track" id="spBar"><i></i></div>
            </div>
            <span style="text-align:right;font-family:var(--font-mono);font-size:10px">3:50</span>
          </div>
        </div>
      `,
      run: () => {
        setStatus('Play Starboy', 'working');
        setStepState(0);
        later(() => {
          setStepState(1);
          moveCursor('42%', '16%', 620, () => {
            document.getElementById('spSearch')?.classList.add('focus');
            typeInto('spText', 'Starboy', 78, () => {
              setStepState(2);
              moveCursor('71%', '35%', 680, () => {
                document.getElementById('spRes')?.classList.add('playing');
                const spPlayEl = document.getElementById('spPlay');
                if (spPlayEl) {
                  spPlayEl.classList.add('active');
                  spPlayEl.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></svg>';
                }
                document.getElementById('spEq')?.classList.add('on');
                document.getElementById('spBar')?.classList.add('run');
                const fp = document.getElementById('spFootPP');
                if (fp) fp.innerHTML = '&#10074;&#10074;';
                const sub = document.getElementById('spSub');
                if (sub) sub.textContent = 'Now playing \u00b7 Verified artist';
                const nl = document.getElementById('spNowLbl');
                if (nl) nl.textContent = 'Playing \u00b7 Starboy';
                finishAllSteps();
                setStatus('Now playing', 'done');
              });
            });
          });
        }, 250);
      },
    },

    /* 3. WINDOWS 11 SETTINGS — Authentic Fluent Mica Light */
    {
      island: '\u201cLower volume to 40% and turn on Bluetooth\u201d',
      duration: 6800,
      steps: [
        { text: 'Opened Windows Settings', time: '0.2 s' },
        { text: 'Volume 70% \u2192 40%', time: '4 ms' },
        { text: 'Turned Bluetooth ON', time: '0.3 s' },
        { text: 'Connected headset', time: 'Done' },
      ],
      html: `
        <div class="real-win rw-w11-real">
          <div class="w11r-chrome">
            <span>Settings</span>
            ${winCtrls}
          </div>
          <div class="w11r-shell">
            <aside class="w11r-side">
              <div class="w11r-prof">
                <span class="w11r-pav">ZD</span>
                <div><strong>Workspace</strong><span>Local account</span></div>
              </div>
              <div class="w11r-nav"><i class="w11-ico home"></i>Home</div>
              <div class="w11r-nav"><i class="w11-ico sys"></i>System</div>
              <div class="w11r-nav on"><i class="w11-ico bt"></i>Bluetooth &amp; devices</div>
              <div class="w11r-nav"><i class="w11-ico net"></i>Network &amp; internet</div>
              <div class="w11r-nav"><i class="w11-ico pers"></i>Personalization</div>
              <div class="w11r-nav"><i class="w11-ico apps"></i>Apps</div>
            </aside>
            <div class="w11r-main">
              <h4>Bluetooth &amp; devices</h4>
              <div class="w11r-devs">
                <div class="w11r-tile" id="w11Dev1">
                  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#27272a" stroke-width="1.8"><path d="M3 18v-6a9 9 0 0 1 18 0v6M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z"/></svg>
                  <strong>WH-1000XM5</strong>
                  <span id="w11DevSub">Paired &middot; 82%</span>
                </div>
                <div class="w11r-tile">
                  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#52525b" stroke-width="1.8"><rect x="5" y="4" width="14" height="16" rx="3"/><circle cx="12" cy="14" r="2"/></svg>
                  <strong>MX Master 3S</strong>
                  <span>Connected &middot; 94%</span>
                </div>
                <div class="w11r-tile">
                  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#0067c0" stroke-width="2"><path d="M12 5v14M5 12h14"/></svg>
                  <strong>Add device</strong>
                  <span>Bluetooth</span>
                </div>
              </div>
              <div class="w11r-card">
                <div class="w11r-slider-head">
                  <strong>Output volume</strong>
                  <span id="setVol">70%</span>
                </div>
                <div class="w11r-track"><div class="w11r-fill" id="setFill" style="width:70%"></div></div>
              </div>
              <div class="w11r-card row">
                <div>
                  <strong>Bluetooth</strong>
                  <span id="setBtSub">Off &middot; Headphones disconnected</span>
                </div>
                <span class="w11r-sw" id="setBtSw"><i></i></span>
              </div>
            </div>
          </div>
        </div>
      `,
      run: () => {
        setStatus('Windows Settings', 'working');
        setStepState(0);
        later(() => {
          setStepState(1);
          moveCursor('54%', '59%', 640, () => {
            const v = document.getElementById('setVol');
            const f = document.getElementById('setFill');
            if (v) v.textContent = '40%';
            if (f) f.style.width = '40%';
            setStepState(2);
            later(() => {
              moveCursor('90%', '65%', 680, () => {
                document.getElementById('setBtSw')?.classList.add('on');
                document.getElementById('w11Dev1')?.classList.add('connected');
                const d = document.getElementById('w11DevSub');
                if (d) d.textContent = 'Connected mic, audio';
                const sub = document.getElementById('setBtSub');
                if (sub) sub.textContent = 'On \u00b7 Headset connected';
                finishAllSteps();
                setStatus('Settings updated', 'done');
              });
            }, 340);
          });
        }, 250);
      },
    },

    /* 4. WINDOWS 11 CALCULATOR — Full Fluent Standard Layout */
    {
      island: '\u201cCalculate 12 times 4\u201d',
      duration: 7200,
      steps: [
        { text: 'Opened Calculator', time: '0.2 s' },
        { text: 'Clicked \u201c12 \u00d7 4\u201d', time: '0.6 s' },
        { text: 'Verified result: 48', time: 'Done' },
      ],
      html: `
        <div class="real-win rw-calc-real">
          <div class="calcr-top">
            <span>Calculator</span>
            ${winCtrls}
          </div>
          <div class="calcr-mode">
            <span>&#9776;&nbsp;&nbsp;Standard</span>
            <span style="opacity:.65;font-size:13px">&#128337;</span>
          </div>
          <div class="calcr-expr" id="calcExpr">&nbsp;</div>
          <div class="calcr-disp" id="calcDisp">0</div>
          <div class="calcr-mem">
            <span class="off">MC</span><span class="off">MR</span><span>M+</span><span>M&minus;</span><span>MS</span><span class="off">M&#9662;</span>
          </div>
          <div class="calcr-grid">
            <span class="cbtnr op">%</span><span class="cbtnr op">CE</span><span class="cbtnr op">C</span><span class="cbtnr op">&#9003;</span>
            <span class="cbtnr op">1/x</span><span class="cbtnr op">x&sup2;</span><span class="cbtnr op">&radic;x</span><span class="cbtnr op">&divide;</span>
            <span class="cbtnr">7</span><span class="cbtnr">8</span><span class="cbtnr">9</span><span class="cbtnr op" id="ckm">&times;</span>
            <span class="cbtnr" id="ck4">4</span><span class="cbtnr">5</span><span class="cbtnr">6</span><span class="cbtnr op">&minus;</span>
            <span class="cbtnr" id="ck1">1</span><span class="cbtnr" id="ck2">2</span><span class="cbtnr">3</span><span class="cbtnr op">+</span>
            <span class="cbtnr">+/&minus;</span><span class="cbtnr">0</span><span class="cbtnr">.</span><span class="cbtnr eq" id="cke">=</span>
          </div>
        </div>
      `,
      run: () => {
        const hit = (id, disp, expr, delay) => {
          later(() => {
            const k = document.getElementById(id);
            if (k) { k.classList.add('hit'); later(() => k.classList.remove('hit'), 190); }
            const d = document.getElementById('calcDisp');
            const e = document.getElementById('calcExpr');
            if (d) d.textContent = disp;
            if (e) e.textContent = expr;
          }, delay);
        };
        setStatus('Calculate 12 \u00d7 4', 'working');
        setStepState(0);
        moveCursor('30%', '77%', 340);
        hit('ck1', '1', '1', 500);
        later(() => { moveCursor('43%', '77%'); }, 660);
        hit('ck2', '12', '12', 940);
        later(() => { moveCursor('70%', '60%'); }, 1120);
        hit('ckm', '12', '12 \u00d7', 1420);
        setStepState(1);
        later(() => { moveCursor('30%', '69%'); }, 1620);
        hit('ck4', '4', '12 \u00d7 4', 1920);
        later(() => { moveCursor('70%', '86%'); }, 2120);
        hit('cke', '48', '12 \u00d7 4 =', 2460);
        later(() => {
          finishAllSteps();
          setStatus('Result: 48', 'done');
        }, 2560);
      },
    },
  ];

  function scheduleNext() {
    clearTimeout(hdTimer);
    if (reduceMotion() || isPaused) return;
    const dur = heroScenarios[hdIdx]?.duration || 7600;
    hdTimer = setTimeout(() => {
      renderHeroScenario((hdIdx + 1) % heroScenarios.length);
    }, dur);
  }

  function renderHeroScenario(idx) {
    hdIdx = idx;
    const s = heroScenarios[idx];
    if (!s || !hdScene) return;
    clearStepTimers();
    clearTrail();

    hdTabs.forEach((t, i) => {
      const on = i === idx;
      t.classList.remove('active');
      t.style.setProperty('--tab-dur', `${(s.duration || 7600) / 1000}s`);
      if (on) {
        void t.offsetWidth;
        t.classList.add('active');
      }
      t.setAttribute('aria-selected', String(on));
    });

    streamVoice(s.island);

    hdScene.style.animation = 'none';
    void hdScene.offsetWidth;
    hdScene.style.animation = '';
    hdScene.innerHTML = s.html;

    if (hdTimeline) {
      hdTimeline.innerHTML = '';
      s.steps.forEach((st) => {
        const li = document.createElement('li');
        li.className = 'hd-step pending';
        li.innerHTML = `<span class="hd-step-l"><i></i>${st.text}</span><span data-done="${st.time}"></span>`;
        hdTimeline.appendChild(li);
      });
    }

    if (hdCursor) {
      hdCursor.classList.remove('clicked', 'pressing');
      hdCursor.style.left = '22%';
      hdCursor.style.top = '72%';
      cursorPos = { x: 22, y: 72 };
    }

    startClock();
    const stopBtn = document.querySelector('.dp-now-head .ui-stop-btn');
    if (stopBtn) {
      stopBtn.classList.remove('is-done');
      stopBtn.innerHTML = '<i></i>Stop';
      stopBtn.onclick = null;
    }
    later(s.run, 220);
    scheduleNext();
  }

  hdTabs.forEach((btn) => {
    btn.addEventListener('click', () => {
      isPaused = false;
      renderHeroScenario(Number(btn.dataset.scenario) || 0);
    });
  });

  renderHeroScenario(0);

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
        const mcpVer = document.getElementById("mcpVersionLine");
        if (mcpVer) mcpVer.textContent = `${tag} · Win32 / UIA / DXGI`;
        const exeAsset = Array.isArray(latest.assets)
          ? latest.assets.find((a) => a.name && a.name.toLowerCase() === "zerodrag.exe")
          : null;
        if (exeAsset && Number(exeAsset.size) > 0) {
          const mb = (Number(exeAsset.size) / (1024 * 1024)).toFixed(1);
          document.querySelectorAll("[data-exe-size]").forEach((el) => {
            const kind = el.getAttribute("data-exe-size");
            if (kind === "portable") el.textContent = `~${mb} MB portable .exe`;
            else if (kind === "native") el.textContent = `~${mb} MB native .exe`;
            else if (kind === "single") el.textContent = `Single ~${mb} MB .exe`;
          });
        }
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

  // Interactive Hue-Shifting Mode Switcher (Guide / Dry-Run / Drive / MCP)
  const swModeData = {
    guide: {
      text: "Highlights the exact button on screen with a soft non-blocking overlay. Your mouse and keyboard stay completely untouched.",
      cap: "No input injected · Visual overlay only",
    },
    dryrun: {
      text: "Plans every step, flags the risk tier (PowerShell = Tier 3), and waits for your explicit click before touching anything.",
      cap: "Previews action plan · Asks before acting",
    },
    drive: {
      text: "Executes directly via UIA patterns & local fast-path. Tap Esc twice or touch your mouse anytime to pause immediately.",
      cap: "Tier 0–1 auto · Tier 2–3 confirm",
    },
    mcp: {
      text: "Exposes compact UIA diffs, window listing, and password-redacted tools over stdio so Claude Code or Cursor can drive Windows safely.",
      cap: "zerodrag.exe --mcp · Same local safety gate",
    },
  };
  const swModeShell = document.getElementById("swModeShell");
  const swModeBubble = document.getElementById("swModeBubble");
  const swModeCap = document.getElementById("swModeCap");
  const swModeTabs = document.querySelectorAll("[data-sw-mode]");
  swModeTabs.forEach((tab) => {
    tab.addEventListener("click", () => {
      const mode = tab.dataset.swMode;
      const d = swModeData[mode];
      if (!d || !swModeShell) return;
      swModeShell.dataset.active = mode;
      swModeTabs.forEach((t) => {
        const on = t === tab;
        t.classList.toggle("active", on);
        t.setAttribute("aria-selected", String(on));
      });
      if (swModeBubble) swModeBubble.textContent = d.text;
      if (swModeCap) swModeCap.textContent = d.cap;
    });
  });

  // Hero parallax & keyboard tilt are now powered by GSAP ScrollTrigger (gsap-story.js)
  // for silky 60fps scrubbed storytelling with zero duplicate scroll listeners.

  // Liquid Glass Navbar: gliding spring lens & morphing mobile drawer
  const lgNav = document.getElementById("topNav");
  const lgLinksWrap = document.getElementById("lgNavLinks");
  const lgLens = document.getElementById("lgLens");
  const lgBurger = document.getElementById("lgBurger");
  const lgDrawer = document.getElementById("lgDrawer");

  if (lgLinksWrap && lgLens) {
    const links = Array.from(lgLinksWrap.querySelectorAll("a"));
    const moveLensTo = (el) => {
      if (!el) return;
      const parentRect = lgLinksWrap.getBoundingClientRect();
      const r = el.getBoundingClientRect();
      lgLens.style.width = `${r.width.toFixed(1)}px`;
      lgLens.style.transform = `translate3d(${(r.left - parentRect.left).toFixed(1)}px, 0, 0)`;
      lgLens.classList.add("visible");
    };
    links.forEach((a) => {
      a.addEventListener("mouseenter", () => moveLensTo(a));
      a.addEventListener("focus", () => moveLensTo(a));
    });
    lgLinksWrap.addEventListener("mouseleave", () => {
      const active = lgLinksWrap.querySelector("a.active");
      if (active) {
        moveLensTo(active);
      } else {
        lgLens.classList.remove("visible");
      }
    });
  }

  if (lgBurger && lgNav) {
    const setMenu = (open) => {
      lgNav.classList.toggle("is-open", open);
      lgBurger.setAttribute("aria-expanded", String(open));
      lgBurger.setAttribute("aria-label", open ? "Close menu" : "Open menu");
    };
    lgBurger.addEventListener("click", () => setMenu(!lgNav.classList.contains("is-open")));
    lgDrawer?.querySelectorAll("a").forEach((a) => {
      a.addEventListener("click", () => setMenu(false));
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && lgNav.classList.contains("is-open")) setMenu(false);
    });
    window.addEventListener("resize", () => {
      if (window.innerWidth > 880 && lgNav.classList.contains("is-open")) setMenu(false);
    });
  }
})();
