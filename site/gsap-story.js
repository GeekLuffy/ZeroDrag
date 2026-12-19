/* ==========================================================================
   ZeroDrag — Silky GSAP 3 + ScrollTrigger Storytelling (gsap-story.js)
   Built using official GSAP Core, ScrollTrigger & Performance best practices:
   - GPU-only transforms (x, y, scale, rotation, autoAlpha)
   - clearProps on hero stage so text stays 100% pixel-sharp (zero blur)
   - gsap.matchMedia() respecting prefers-reduced-motion
   - ScrollTrigger.batch() for efficient staggered section choreography
   - Single-source-of-truth ScrollTrigger scrub inertia (scrub: 0.85)
   ========================================================================== */

(() => {
  if (typeof gsap === "undefined" || typeof ScrollTrigger === "undefined") {
    // Graceful fallback: ensure elements stay visible if CDN is blocked offline
    document.querySelectorAll(".reveal").forEach((el) => el.classList.add("in"));
    document.getElementById("speed")?.querySelector(".speed-grid")?.classList.add("in");
    return;
  }

  gsap.registerPlugin(ScrollTrigger);

  // Neutralize CSS .reveal opacity hiding so GSAP owns entrances without conflict
  document.documentElement.classList.add("gsap-ready");

  const mm = gsap.matchMedia();

  // Reduced-motion users: show everything cleanly at rest
  mm.add("(prefers-reduced-motion: reduce)", () => {
    gsap.set(".reveal, #heroCopy, #heroAppWindow, .zd-hero-accent, .sw-term-line", {
      clearProps: "all",
      autoAlpha: 1,
    });
    document.querySelector(".speed-grid")?.classList.add("in");
  });

  // Full silky storytelling experience
  mm.add("(prefers-reduced-motion: no-preference)", () => {
    const defaults = { ease: "power3.out", duration: 0.78 };

    /* ----------------------------------------------------------------------
       1. GPU-Composited Scroll Progress Bar (replaces layout width thrash)
       ---------------------------------------------------------------------- */
    const progressBar = document.getElementById("scrollProgress");
    if (progressBar) {
      progressBar.style.width = "100%";
      progressBar.style.transformOrigin = "left center";
      progressBar.style.transform = "scaleX(0)";
      gsap.to(progressBar, {
        scaleX: 1,
        ease: "none",
        scrollTrigger: {
          start: 0,
          end: "max",
          scrub: 0.15,
        },
      });
    }

    /* ----------------------------------------------------------------------
       2. Hero Entrance Choreography (crisp & immediate, zero stage blur!)
       ---------------------------------------------------------------------- */
    const heroTl = gsap.timeline({ defaults: { ease: "power3.out" } });
    const heroCopy = document.getElementById("heroCopy");
    if (heroCopy) {
      heroTl
        .from(
          heroCopy.querySelectorAll(".release-pill, h1, .lead, .hero-ctas, .hero-meta-strip"),
          {
            y: 22,
            autoAlpha: 0,
            duration: 0.72,
            stagger: 0.065,
            clearProps: "transform",
          }
        )
        .from(
          "#heroAppWindow",
          {
            y: 26,
            autoAlpha: 0,
            duration: 0.85,
            // CRITICAL: clearProps strips transform so Chromium keeps text 100% razor-sharp!
            clearProps: "transform",
          },
          "-=0.45"
        )
        .from(
          ".zd-hero-accent",
          {
            autoAlpha: 0,
            scale: 0.94,
            duration: 1.05,
            stagger: 0.14,
            ease: "power2.out",
          },
          0.1
        );
    }

    /* ----------------------------------------------------------------------
       3. Hero Scrubbed Parallax Depth (copy lifts & corner art drifts)
       ---------------------------------------------------------------------- */
    if (document.getElementById("heroSection")) {
      if (heroCopy) {
        gsap.to(heroCopy, {
          y: -38,
          autoAlpha: 0.22,
          scale: 0.965,
          ease: "none",
          scrollTrigger: {
            trigger: "#heroSection",
            start: "top top",
            end: "bottom 35%",
            scrub: 0.8,
          },
        });
      }

      if (document.getElementById("heroAccentTR")) {
        gsap.to("#heroAccentTR", {
          y: 68,
          x: 16,
          autoAlpha: 0,
          ease: "none",
          scrollTrigger: {
            trigger: "#heroSection",
            start: "top top",
            end: "40% top",
            scrub: 0.75,
          },
        });
      }

      if (document.getElementById("heroAccentBR")) {
        gsap.to("#heroAccentBR", {
          y: -36,
          x: -12,
          autoAlpha: 0,
          ease: "none",
          scrollTrigger: {
            trigger: "#heroSection",
            start: "top top",
            end: "32% top",
            scrub: 0.75,
          },
        });
      }
    }

    /* ----------------------------------------------------------------------
       4. Metrics Strip Wave
       ---------------------------------------------------------------------- */
    const metricCards = gsap.utils.toArray(".metrics-grid .metric-card");
    if (metricCards.length) {
      gsap.from(metricCards, {
        y: 22,
        autoAlpha: 0,
        duration: 0.65,
        stagger: 0.08,
        ease: "power2.out",
        clearProps: "transform",
        scrollTrigger: {
          trigger: ".metrics-grid",
          start: "top 86%",
          once: true,
        },
      });
    }

    /* ----------------------------------------------------------------------
       5. Section Headings Storytelling Rhythm
       ---------------------------------------------------------------------- */
    gsap.utils.toArray(".section-head, .speed-head, .sw-mode-head, .sw-kb-head, .sys-head, .dl-head").forEach((head) => {
      const items = head.children;
      if (!items.length) return;
      gsap.from(items, {
        y: 24,
        autoAlpha: 0,
        duration: 0.72,
        stagger: 0.08,
        ease: "power3.out",
        clearProps: "transform",
        scrollTrigger: {
          trigger: head,
          start: "top 86%",
          once: true,
        },
      });
    });

    /* ----------------------------------------------------------------------
       6. Speed Benchmark (#speed) — Cards + Glowing Bar Fill
       ---------------------------------------------------------------------- */
    const speedGrid = document.querySelector(".speed-grid");
    if (speedGrid) {
      gsap.from(speedGrid.querySelectorAll(".speed-card"), {
        y: 28,
        autoAlpha: 0,
        duration: 0.76,
        stagger: 0.14,
        ease: "power3.out",
        clearProps: "transform",
        scrollTrigger: {
          trigger: speedGrid,
          start: "top 82%",
          once: true,
          onEnter: () => speedGrid.classList.add("in"),
        },
      });
    }

    /* ----------------------------------------------------------------------
       7. Interactive Mode Switcher (#modes) — Sequential Bubble Choreography
       ---------------------------------------------------------------------- */
    const modeShell = document.getElementById("swModeShell");
    if (modeShell) {
      const modeTl = gsap.timeline({
        scrollTrigger: {
          trigger: modeShell,
          start: "top 82%",
          once: true,
        },
      });
      modeTl
        .from(modeShell, { y: 30, autoAlpha: 0, duration: 0.75, ease: "power3.out", clearProps: "transform" })
        .from(
          modeShell.querySelectorAll(".sw-bubble-in, .sw-bubble-out"),
          { y: 16, autoAlpha: 0, duration: 0.56, stagger: 0.16, ease: "power2.out", clearProps: "transform" },
          "-=0.35"
        );
    }

    /* ----------------------------------------------------------------------
       8. Scroll-Linked Perspective Tilt Keyboard (#anywhere) — Silky Scrub!
       ---------------------------------------------------------------------- */
    const kbStage = document.getElementById("swKbStage");
    const kbChassis = document.getElementById("swKbChassis");
    if (kbStage && kbChassis) {
      gsap.fromTo(
        kbChassis,
        { y: 34, rotation: -9.5 },
        {
          y: -30,
          rotation: 6.5,
          ease: "none",
          scrollTrigger: {
            trigger: kbStage,
            start: "top bottom",
            end: "bottom top",
            scrub: 0.9,
          },
        }
      );
    }

    /* ----------------------------------------------------------------------
       9. Capabilities Horizontal Deck — quick fade-in (scrub handled by pin below)
       ---------------------------------------------------------------------- */
    const hcapCards = gsap.utils.toArray("#zdHcapTrack .zd-hcap-card");
    if (hcapCards.length) {
      gsap.from(hcapCards, {
        y: 22,
        autoAlpha: 0,
        duration: 0.65,
        stagger: 0.06,
        ease: "power2.out",
        clearProps: "transform",
        scrollTrigger: {
          trigger: "#features",
          start: "top 86%",
          once: true,
        },
      });
    }

    /* ----------------------------------------------------------------------
       10. Safety Shield Scrub + Guardrail Cards + Circular Trust Seals
       ---------------------------------------------------------------------- */
    const shieldArt = document.querySelector(".shield-art");
    if (shieldArt) {
      gsap.fromTo(
        shieldArt,
        { rotation: -8, scale: 0.92 },
        {
          rotation: 4,
          scale: 1.03,
          ease: "none",
          scrollTrigger: {
            trigger: "#safety",
            start: "top bottom",
            end: "bottom top",
            scrub: 0.85,
          },
        }
      );
    }

    const safetyCards = gsap.utils.toArray(".safety-grid .card");
    if (safetyCards.length) {
      gsap.set(safetyCards, { y: 24, autoAlpha: 0 });
      ScrollTrigger.batch(safetyCards, {
        start: "top 88%",
        once: true,
        onEnter: (batch) =>
          gsap.to(batch, {
            y: 0,
            autoAlpha: 1,
            duration: 0.68,
            stagger: 0.09,
            ease: "power2.out",
            overwrite: true,
            clearProps: "transform",
          }),
      });
    }

    const trustSeals = gsap.utils.toArray(".trust-seal");
    if (trustSeals.length) {
      gsap.from(trustSeals, {
        scale: 0.82,
        autoAlpha: 0,
        duration: 0.58,
        stagger: 0.08,
        ease: "back.out(1.55)",
        clearProps: "transform",
        scrollTrigger: {
          trigger: ".trust-strip",
          start: "top 88%",
          once: true,
        },
      });
    }

    /* ----------------------------------------------------------------------
       11. MCP Terminal Storytelling (#mcp-terminal) — Live Sequence Feel
       ---------------------------------------------------------------------- */
    const termBox = document.querySelector(".sw-terminal");
    if (termBox) {
      const termTl = gsap.timeline({
        scrollTrigger: {
          trigger: termBox,
          start: "top 82%",
          once: true,
        },
      });
      termTl
        .from(termBox, { x: 28, autoAlpha: 0, duration: 0.78, ease: "power3.out", clearProps: "transform" })
        .from(
          termBox.querySelectorAll(".sw-ascii-box, .sw-term-cmd, .sw-term-out, .sw-term-spin"),
          { y: 12, autoAlpha: 0, duration: 0.5, stagger: 0.14, ease: "power2.out", clearProps: "transform" },
          "-=0.4"
        );
    }

    /* ----------------------------------------------------------------------
       12. Batched Reveals: Compare, Community, FAQ, Download Cards
       ---------------------------------------------------------------------- */
    const batchSelectors = ".usecase-grid .card, .contrib-grid .card, .dl-grid .dl-card, .faq-item";
    const batchEls = gsap.utils.toArray(batchSelectors);
    if (batchEls.length) {
      gsap.set(batchEls, { y: 24, autoAlpha: 0 });
      ScrollTrigger.batch(batchEls, {
        start: "top 90%",
        once: true,
        onEnter: (batch) =>
          gsap.to(batch, {
            y: 0,
            autoAlpha: 1,
            duration: 0.65,
            stagger: 0.075,
            ease: "power2.out",
            overwrite: true,
            clearProps: "transform",
          }),
      });
    }

    const soloFrames = gsap.utils.toArray("#sysFrame, .compare-wrap, .roadmap-strip, .cta-band, .faq-helper");
    soloFrames.forEach((el) => {
      gsap.from(el, {
        y: 26,
        autoAlpha: 0,
        duration: defaults.duration,
        ease: defaults.ease,
        clearProps: "transform",
        scrollTrigger: {
          trigger: el,
          start: "top 86%",
          once: true,
        },
      });
    });

    /* ----------------------------------------------------------------------
       13. Cinema End-Title Footer Wordmark Scrub
       ---------------------------------------------------------------------- */
    const wordmark = document.querySelector(".footer-wordmark");
    if (wordmark) {
      gsap.fromTo(
        wordmark,
        { y: 38, autoAlpha: 0.35 },
        {
          y: 0,
          autoAlpha: 1,
          ease: "none",
          scrollTrigger: {
            trigger: ".footer",
            start: "top bottom",
            end: "bottom bottom",
            scrub: 0.9,
          },
        }
      );
    }

    /* ----------------------------------------------------------------------
       14. Floating Chapter Story Rail (Tight 7-chapter launch flow)
       ---------------------------------------------------------------------- */
    const chapters = [
      { id: "heroSection", label: "Demo" },
      { id: "speed", label: "Speed" },
      { id: "how-it-works", label: "Flow" },
      { id: "features", label: "Win32" },
      { id: "safety", label: "Safety" },
      { id: "mcp-terminal", label: "MCP" },
      { id: "download", label: "Get" },
    ].filter((c) => document.getElementById(c.id));

    if (chapters.length > 2) {
      let rail = document.getElementById("zdStoryRail");
      if (!rail) {
        rail = document.createElement("nav");
        rail.id = "zdStoryRail";
        rail.className = "zd-story-rail";
        rail.setAttribute("aria-label", "Page chapters");
        rail.innerHTML = chapters
          .map(
            (c, i) =>
              `<a class="zd-rail-dot${i === 0 ? " active" : ""}" href="#${c.id}" data-rail-id="${c.id}" aria-label="${c.label}"><span>${c.label}</span><i></i></a>`
          )
          .join("");
        document.body.appendChild(rail);
      }

      const dots = Array.from(rail.querySelectorAll(".zd-rail-dot"));
      const setDot = (id) => dots.forEach((d) => d.classList.toggle("active", d.dataset.railId === id));

      chapters.forEach((c) => {
        ScrollTrigger.create({
          trigger: `#${c.id}`,
          start: "top 35%",
          end: "bottom 35%",
          onEnter: () => setDot(c.id),
          onEnterBack: () => setDot(c.id),
        });
      });

      return () => rail?.remove();
    }
  });

  /* ------------------------------------------------------------------------
     15. USEFUL PINNED SCROLL LOCKS (Desktop >= 960px — snappy, zero bloat!)
     ------------------------------------------------------------------------ */
  mm.add("(min-width: 960px) and (prefers-reduced-motion: no-preference)", () => {
    // A) Pinned 4-Step Interactive Story Theatre (#how-it-works) — tightened to +=1050
    const howSection = document.getElementById("how-it-works");
    if (howSection && document.getElementById("sysFrame")) {
      let lastStage = -1;
      ScrollTrigger.create({
        trigger: howSection,
        start: "top 68px",
        end: "+=1050",
        pin: true,
        pinSpacing: true,
        scrub: true,
        anticipatePin: 1,
        onUpdate: (self) => {
          const nextStage = Math.min(3, Math.floor(self.progress * 4));
          if (nextStage !== lastStage && typeof window.zdSetSysStage === "function") {
            lastStage = nextStage;
            window.zdSetSysStage(nextStage);
          }
        },
      });
    }

    // B) Pinned Horizontal Scroll-Left Capabilities Deck (#features)
    // Locks viewport cleanly while scrolling glides all 6 REAL Win32 cards sideways!
    const featSection = document.getElementById("features");
    const hcapTrack = document.getElementById("zdHcapTrack");
    const hcapBar = document.getElementById("zdHcapBar");
    const hcapPct = document.getElementById("zdHcapPct");
    const hcapCount = document.getElementById("zdHcapCount");

    if (featSection && hcapTrack) {
      const getScrollDist = () => Math.max(0, hcapTrack.scrollWidth - window.innerWidth + 48);

      gsap.to(hcapTrack, {
        x: () => -getScrollDist(),
        ease: "none",
        scrollTrigger: {
          trigger: featSection,
          start: "top 64px",
          end: () => `+=${Math.max(900, Math.min(1550, getScrollDist()))}`,
          pin: true,
          scrub: 0.75,
          invalidateOnRefresh: true,
          anticipatePin: 1,
          onUpdate: (self) => {
            const p = self.progress;
            if (hcapBar) hcapBar.style.transform = `scaleX(${p.toFixed(4)})`;
            if (hcapPct) hcapPct.textContent = `${Math.round(p * 100)}%`;
            if (hcapCount) {
              const idx = Math.min(6, Math.max(1, Math.round(1 + p * 5)));
              hcapCount.textContent = `0${idx} / 06`;
            }
          },
        },
      });
    }
  });
})();
