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
      tree: [
        { id: "#1", label: "Window · Spotify" },
        { id: "#8", label: "Combo · Quick Search" },
        { id: "#24", label: "Button · Play", active: true },
        { id: "#31", label: "Text · The Weeknd" },
        { id: "#42", label: "Slider · Volume" },
      ],
      rows: [
        { cls: "exec", text: 'Executed: launch "Spotify"' },
        { cls: "exec", text: 'Executed: press "ctrl+k"' },
        { cls: "exec", text: 'Executed: type "Starboy{ENTER}"' },
        { cls: "done", text: "Done: Starboy is now playing." },
      ],
    },
    {
      island: 'Fast-Path: "Open Gmail"',
      prompt: "Open Gmail",
      status: "Local · 18ms",
      count: "84",
      tree: [
        { id: "#1", label: "Window · Browser" },
        { id: "#5", label: "Tab · Inbox", active: true },
        { id: "#12", label: "Button · Compose" },
        { id: "#21", label: "Edit · Search mail" },
      ],
      rows: [
        { cls: "exec", text: 'Executed: open_url "https://mail.google.com" (local)' },
        { cls: "done", text: "Done: Opened Gmail with 0 API calls." },
      ],
    },
    {
      island: 'Fast-Path: "Open Settings"',
      prompt: "Open Settings",
      status: "Local · 12ms",
      count: "96",
      tree: [
        { id: "#1", label: "Window · Settings", active: true },
        { id: "#4", label: "List · System" },
        { id: "#9", label: "List · Bluetooth" },
        { id: "#14", label: "Edit · Find a setting" },
      ],
      rows: [
        { cls: "exec", text: 'Executed: launch "Settings" (local)' },
        { cls: "done", text: "Done: Settings focused (safe app, no prompt)." },
      ],
    },
    {
      island: 'Fast-Path: "Open Calculator"',
      prompt: "Open Calculator and compute 25 * 4",
      status: "Drive · Done",
      count: "48",
      tree: [
        { id: "#1", label: "Window · Calculator" },
        { id: "#6", label: "Text · Display is 100", active: true },
        { id: "#11", label: "Button · Equals" },
        { id: "#19", label: "Button · Clear" },
      ],
      rows: [
        { cls: "exec", text: 'Executed: launch "Calculator" (local)' },
        { cls: "exec", text: 'Executed: type "25*4="' },
        { cls: "done", text: "Done: Result is 100." },
      ],
    },
  ];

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
