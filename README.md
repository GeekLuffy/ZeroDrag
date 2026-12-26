<div align="center">

<img src="assets/zerodrag-hero.svg" alt="ZeroDrag — Native Rust voice and screen desktop agent for Windows 11 and Linux" width="100%" />

<br />

[![Latest Release](https://img.shields.io/github/v/release/GeekLuffy/ZeroDrag?style=flat-square&label=Release&color=c9956b&labelColor=242426)](https://github.com/GeekLuffy/ZeroDrag/releases/latest)
[![Website](https://img.shields.io/badge/Website-zerodrag.pro-6ba8dc?style=flat-square&labelColor=242426)](https://zerodrag.pro)
[![Platforms](https://img.shields.io/badge/Platforms-Windows_11_%7C_Linux_x64_%2F_ARM64-5b8def?style=flat-square&labelColor=242426&logo=windows&logoColor=white)](https://github.com/GeekLuffy/ZeroDrag/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Built_with-Pure_Rust-d97757?style=flat-square&labelColor=242426&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-34a87e?style=flat-square&labelColor=242426)](LICENSE)
[![GitHub Stars](https://img.shields.io/github/stars/GeekLuffy/ZeroDrag?style=flat-square&labelColor=242426&color=f5b041)](https://github.com/GeekLuffy/ZeroDrag/stargazers)
[![M8ven Score](https://m8ven.ai/badge/mcp/geekluffy-zerodrag-kywwkn?v=a62c4a87c614051123043d7bc9931a5c)](https://m8ven.ai/mcp/geekluffy-zerodrag-kywwkn?s=readme)

<h1>ZeroDrag</h1>
<p><strong>Talk. It drives Windows &amp; Linux — at native Rust speed.</strong></p>

<p>
  The fast, open-source <strong>Windows 11 &amp; Linux (x64 / ARM64) alternative to OpenAI Skydive</strong>.<br />
  No Python runtime. No 500 MB browser stack. No cloud lock-in.<br />
  Just <strong>one ~5.6 MB portable Rust binary</strong> with <strong>&lt;50 ms local execution</strong>, <strong>text-first UIA planning</strong>, <strong>mid-stream SSE action execution</strong>, <strong>pre-JPEG password redaction</strong>, and a <strong>built-in MCP server</strong>.
</p>

<p>
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag.exe"><strong>⬇ Windows 11 (.exe)</strong></a> ·
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag-linux-x86_64"><strong>⬇ Linux x64</strong></a> ·
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag-linux-aarch64"><strong>⬇ Linux ARM64</strong></a> ·
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest"><strong>.deb Packages</strong></a> ·
  <a href="https://zerodrag.pro"><strong>zerodrag.pro</strong></a>
</p>

<p>
  <a href="#why-zerodrag">Why ZeroDrag</a> ·
  <a href="#highlights">Highlights</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#safety--privacy">Safety</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#mcp-server">MCP</a> ·
  <a href="#linux">Linux</a>
</p>

<br />

<img src="assets/zerodrag-demo.gif" alt="ZeroDrag desktop walkthrough — Theme Studio, Dynamic Island, local fast-path execution, Usage &amp; Savings Ledger, and 2-slot Fast/Smart model routing" width="840" />

</div>

---

## Why ZeroDrag?

Most desktop computer-use agents bundle hundreds of megabytes of Python, Playwright, and screenshot-heavy loops that burn tokens on every click. **ZeroDrag is engineered like a native OS utility** — compiled to a single Rust executable directly on top of Windows 11 and Linux system APIs so common commands run locally in **under 50 ms**, complex tasks stream actions as tokens arrive, and your secrets stay locked in your OS keyring.

| | OpenAI Skydive | Typical Python Agents | **ZeroDrag** |
| :--- | :--- | :--- | :--- |
| **Platform** | macOS first (Pro rollout) | Heavy wrapper | **Windows 11 + Linux (`x64` / `ARM64` / `.deb`)** |
| **Price & License** | $100–$500/mo closed | Varies | **100% Free, MIT Open Source** |
| **Binary Size** | Full desktop suite | 500 MB+ Python/Playwright | **~5.6 MB `.exe` / ~6.6–7.1 MB Linux** |
| **Everyday Actions** | Cloud round-trip | Cloud LLM round-trip | **`<50 ms` local fast-path** (0 API calls) |
| **Vision Efficiency** | Continuous video stream | Full screenshot every step | **Text-first UIA + on-demand `look` + local `expect_*`** |
| **Models & Local Rigs** | OpenAI only | 1–2 cloud providers | **Any BYOK + Ollama / LM Studio / vLLM / Strata** |
| **Key Storage** | Account-bound | Plaintext `.env` | **OS Keyring (Windows DPAPI / Linux libsecret)** |
| **Password Safety** | Streamed live | Raw screenshots | **Auto-redacted `#000000` in RAM before JPEG** |
| **MCP Server** | — | Rarely included | **Built-in (`--mcp`, 9 stdio tools)** |
| **Emergency Stop** | Move mouse / `Esc` | Kill terminal | **`Esc × 2` global kill switch + physical takeover** |

---

## Highlights

### ⚡ Built for Speed (Local-First + Streaming Execution)
- **`<50 ms` Zero-LLM Fast-Path** — Launch apps, open Windows Settings URIs (`ms-settings:*`), jump to Gmail/YouTube searches, control Core Audio volume/media (`volume 40%`, `stop spotify`), solve math, snap windows, and replay saved routines with **zero model calls**.
- **Text-First UIA Planning + On-Demand `look`** — Sends compact, sanitized accessibility trees first (skipping heavy screenshot tokens when UI elements suffice), surfacing newly appeared controls with `[NEW]` and capturing a frame only when visual detail is needed.
- **Mid-Stream SSE Execution & Local Verification** — Executes safe actions line-by-line as SSE chunks arrive, then verifies outcomes locally via `expect_window`, `expect_text`, `expect_gone`, and ROI/UIA-diff `expect_change` without wasting another LLM round-trip.
- **Zero-Alloc Capture & Supervised UIA Worker** — Reuses DXGI frame buffers, queries element bounds in a single UIA cache RPC, and isolates Windows UI Automation inside a Job-Object-supervised `--uia-worker` subprocess so buggy third-party COM trees can never hang the app.
- **First-Class Slow Local Rig Support** — Configurable **idle-resetting LLM timeout** (`Settings → General`, `0` = auto `180s` local / `30s` cloud, custom up to `3600s`) that resets on every incoming token or reasoning chunk so 10–15 tok/s local GPUs are never cut off mid-generation.

### 🎨 Theme Studio & Dynamic Island 2.0
- **6 Curated Themes + Live OS Auto-Sync** — `System` (tracks OS dark/light live), `Midnight`, `Porcelain`, `OLED Black` (pure `#000000`), `Slate`, and `Warm Paper`.
- **8 Accent Swatches + Custom Hex Picker** — Built-in AA-tuned swatches (`Default`, `Blue`, `Amber`, `Emerald`, `Violet`, `Rose`, `Cyan`, `Teal`) plus a native `#hex` color picker with automatic relative-luminance contrast ink.
- **Typography, Surfaces & Dock Presets** — Switch fonts (`System`, `Clean Sans`, `Mono`), corner radius (`Rounded`, `Sharp`, `Soft`), dock style (`Floating`, `Compact Pill`, `Hidden` for keyboard-only `Ctrl+1–5`), UI scale (`90%–110%`), density, contrast, and glass opacity (`70%–100%`).
- **Dynamic Island 2.0** — Floating live status & inline approval pill that mirrors your exact theme, accent, font, radius, and reduced-motion setting, with an animated thinking shimmer, configurable position (`Top Center`, `Top Right`, `Bottom`, `Off`), and `Standard` / `Compact` sizing.

### 🎙️ Voice That Respects Your Room
- Hold **`Right Ctrl`** anywhere for Push-to-Talk, or toggle continuous listening with adaptive noise gating, `20 ms` frame slicing, silence trimming, and transcript-gated barge-in that ignores fans, coughs, and background music.
- Supports **Gemini Live WebSocket** duplex voice or standard voice-to-planner pipelines.

### 🧠 Smart Workflows, Routines & Observability
- **Three Control Modes** — **Drive** *(direct execution)*, **Dry-Run** *(preview & approve)*, and **Guide** *(visual callout without touching input)*.
- **2-Slot Fast / Smart Routing** — Pair a blazing fast model for routine steps with automatic escalation to a heavier reasoning model on recovery, with live `/models` discovery across cloud and local servers.
- **Usage & Savings Ledger (`Ctrl+2`)** — Real-time token accounting (including prompt cache hits), estimated spend, local fast-path savings, frame-skip metrics, and disk log search.
- **Routines, Per-App Notes & Aliases (`Ctrl+4` / `Ctrl+5`)** — Pin one-click routines to the Command Center, attach per-app rules (e.g. Gmail drafting guidelines or IDE prompt workflows for Cursor, Claude Code, Codex, and Antigravity), and define custom voice/text aliases.

---

## Architecture

<p align="center">
  <img src="assets/zerodrag-pipeline.svg" alt="ZeroDrag execution pipeline: Voice/Text to Local Fast-Path to SafetyGate to native Windows and Linux executors with automatic BYOK fallback" width="100%" />
</p>

ZeroDrag compiles from a **6-crate Cargo workspace** (`zerodrag-app`, `zerodrag-core`, `zerodrag-llm`, `zerodrag-win`, `zerodrag-ui`, `zerodrag-test-fixture`) directly against native OS primitives:

- **Windows 11:** `DXGI Desktop Duplication` + `Windows.Graphics.Capture`, Job-Object-supervised `IUIAutomation` worker, `WASAPI` audio, `SendInput` (with release-where-pressed abort recovery), `WDA_EXCLUDEFROMCAPTURE` read-back verification, and `Windows DPAPI`.
- **Linux (`x86_64` & `aarch64`):** `X11 MIT-SHM` / `Wayland grim`, `AT-SPI2`, `CPAL` (`PipeWire` / `PulseAudio` / `ALSA`), `xdotool` / `ydotool` / `wtype`, and `Secret Service` (`libsecret`).

See [ARCHITECTURE.md](ARCHITECTURE.md) for the full technical design.

---

## Safety & Privacy

ZeroDrag enforces defense-in-depth at every layer — it pauses or asks whenever risk appears:

- **Global `Esc × 2` Kill Switch** — Aborts active runs, cancels in-flight LLM streams within `25 ms`, and releases held mouse/modifier keys cleanly.
- **Instant Physical Takeover** — Moving your mouse or typing in Drive mode pauses automation immediately.
- **Pre-JPEG Password & App Redaction** — Password fields and **Excluded apps** are blacked out (`#000000`) in memory *before* JPEG encoding, with fail-closed TOCTOU foreground checks and automatic Dynamic Island hide on virtual adapters where capture exclusion is unsupported.
- **4-Tier `SafetyGate` + Physical `F8`** — Shells, deletes, untrusted executable paths, and irreversible actions require explicit confirmation (with physical `F8` hardware edge verification on critical actions); Gmail replies stop before clicking Send.
- **Strict URL & Domain Hygiene** — Blocks unknown bare-domain misfires, non-HTTP(S) schemes, and embedded credentials before launching your browser.

| Execution Mode | Data Leaving Your PC | Destination |
| :--- | :--- | :--- |
| **Local fast-path / `--doctor`** | None *(20-token API ping only if key configured)* | Local machine |
| **Local LLMs (Ollama / LM Studio / vLLM / Strata)** | None | `127.0.0.1` / your LAN |
| **Cloud BYOK (Gemini / OpenAI / Anthropic / OpenRouter / etc.)** | Redacted frames *(when `look` used)* + prompt | Your configured API endpoint |
| **Gemini Live Voice (WebSocket)** | Mic audio while actively listening | Gemini Live API |

See [SECURITY.md](SECURITY.md) for our security policy and vulnerability reporting process.

---

## Supported Providers

Bring your own API key (**BYOK**) or run 100% offline. Keys are encrypted in your OS keyring (**Windows DPAPI** / **Linux Secret Service**) and never stored in plaintext.

| Provider | Highlights |
| :--- | :--- |
| **Google Gemini** *(Recommended)* | Fast SSE planner (`gemini-3.5-flash-lite`) + persistent Live Voice WebSocket |
| **Anthropic** | Claude Messages SSE with exact prompt-cache token accounting |
| **OpenAI** | `gpt-4.1-mini`, `gpt-4.1`, and compatible chat models |
| **OpenRouter** | Unified multi-vendor routing with usage & cache reporting |
| **DeepSeek · Qwen · GLM · Kimi** | Region-matched OpenAI-compatible endpoints |
| **Local (Ollama · LM Studio · vLLM · OpenAI-Compatible)** | Loopback HTTP + idle-resetting `180s` auto timeout (configurable up to `3600s`) |

---

## Quick Start

### 1. Download a Prebuilt Binary *(Recommended)*

| Platform | Asset |
| :--- | :--- |
| **Windows 11 (x64)** | [`zerodrag.exe`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag.exe) (~5.6 MB) |
| **Linux x86_64** | [`zerodrag-linux-x86_64`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag-linux-x86_64) (~7.1 MB) · `.deb` on [Releases](https://github.com/GeekLuffy/ZeroDrag/releases/latest) |
| **Linux ARM64** | [`zerodrag-linux-aarch64`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag-linux-aarch64) (~6.6 MB) · `.deb` on [Releases](https://github.com/GeekLuffy/ZeroDrag/releases/latest) |
| **Checksums** | [`SHA256SUMS.txt`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/SHA256SUMS.txt) |

1. *(Optional)* Verify SHA-256 against [`SHA256SUMS.txt`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/SHA256SUMS.txt):
   ```powershell
   Get-FileHash .\zerodrag.exe -Algorithm SHA256
   ```
2. Launch `zerodrag.exe` — the zero-key onboarding starts safely in **Dry-Run** mode so you can try local commands immediately, or press **`Ctrl+3`** to add an API key or local endpoint.
3. *(Optional)* Run built-in diagnostics (mic, UIPI/permissions, local endpoints, and 20-token API check):
   ```powershell
   .\zerodrag.exe --doctor
   ```

> **Windows SmartScreen note:** ZeroDrag is not code-signed yet, so Windows may prompt on first run (*More info → Run anyway*). Every release includes SHA-256 checksums and VirusTotal scan links.

### 2. Build from Source (Windows 11)

Requires **Windows 11 (x64)**, stable **Rust** (`x86_64-pc-windows-msvc`), and Visual Studio C++ Build Tools:

```powershell
cargo build --release -p zerodrag-app
.\target\release\zerodrag.exe
```

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Right Ctrl` *(hold)* | **Push-to-Talk** — speak anytime, even while paused |
| `Esc × 2` | **Emergency Stop** — abort immediately & release held keys |
| `Ctrl + H` | Toggle always-on-top **Compact HUD** |
| `Ctrl + 1` | Command Workspace |
| `Ctrl + 2` | **Usage & Savings Ledger** + Disk Logs |
| `Ctrl + 3` | AI Providers, BYOK & Local Endpoints |
| `Ctrl + 4` | Open Windows, Safety & **Saved Routines** |
| `Ctrl + 5` | Settings (General, Appearance, Voice, Privacy & Rules, Shortcuts) |

---

## MCP Server

ZeroDrag ships a built-in **stdio MCP server (`--mcp`)** with **9 desktop & Google Workspace tools** sharing your live **`Esc × 2`** kill switch and `SafetyGate`:

- **Desktop:** `zerodrag_list_windows` · `zerodrag_snapshot_uia` · `zerodrag_fast_action` · `office_read_csv`
- **Google Workspace:** `gmail_list_threads` · `gmail_get_message` · `gmail_create_draft` · `sheets_read_range` · `sheets_update_range`

Register ZeroDrag in one command (Windows & Linux):

```sh
zerodrag connect claude-code
zerodrag connect codex
zerodrag connect cursor
zerodrag connect opencode
zerodrag connect antigravity
```

For manual JSON configs, tool schemas, and example prompts for **Claude Desktop, Cursor, and VS Code**, see the **[MCP Client Setup Guide](docs/mcp.md)**.

<details>
<summary><strong>Headless Linux MCP &amp; Mode Override (<code>ZERODRAG_MCP_MODE</code> / coordinate clicks)</strong></summary>

- **Execution mode override:** Set `ZERODRAG_MCP_MODE=drive|background|guide` (or `"mcp_mode"` in `config.json`; env var wins). On Linux, pointer/keyboard injection requires `drive` mode (`ZERODRAG_MCP_MODE=drive`). `SafetyGate` and permission tiers still apply identically.
- **AT-SPI position tolerance:** Headless/Xvfb environments that report `(0,0)` extents still expose non-password controls while keeping fail-closed bounds checks on password fields.
- **Exact coordinate clicks:** `zerodrag_fast_action` accepts `click 825 608`, `click at 825 608`, and `mouse click 825 608` as local `Click` actions (gated by `SafetyGate`, `Tier1Low`).

</details>

---

## Linux

Linux `x86_64` and `aarch64` binaries + `.deb` packages are built and verified in Ubuntu CI (including Xvfb EWMH/redaction tests) and live X11/Wayland desktops.

<details>
<summary><strong>Build from source on Ubuntu / Debian</strong></summary>

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libwebkit2gtk-4.1-dev \
  libayatana-appindicator3-dev librsvg2-dev libasound2-dev libxcb1-dev libxdo-dev libssl-dev \
  python3-gi gir1.2-atspi-2.0 python3-pil python3-xlib libsecret-tools libgtk-3-bin \
  xdg-utils xdotool xclip gstreamer1.0-tools gstreamer1.0-plugins-base \
  gstreamer1.0-plugins-good gstreamer1.0-x
cargo build --locked --release -p zerodrag-app
./target/release/zerodrag --doctor
./target/release/zerodrag
```

Audio captures at 16 kHz mono PCM16 via the embedded CPAL worker, falling back to `pw-record`, `parec`, or `arecord`. Install `wpctl` or `pactl` for volume controls. Credentials require an unlocked Secret Service provider (GNOME Keyring / KWallet) with no plaintext fallback.

</details>

<details>
<summary><strong>X11 / Wayland requirements, config paths &amp; validation</strong></summary>

- **X11:** Uses EWMH, Xlib, `xdotool`, and GStreamer `ximagesrc` (MIT-SHM) with Pillow XCB fallback.
- **Wayland:** Targets Sway (`swaymsg`) and Hyprland (`hyprctl`) with `grim`, `wl-clipboard`, `wtype`, and `ydotool` 1.x (`ydotoold`).
- **Accessibility & Safety:** Enable AT-SPI2 in target apps. `Esc × 2` and `Right Ctrl` use XCB on X11 or readable `evdev` on Wayland; physical `F8` confirmation uses `evdev`. `run_sh` runs via `/bin/sh -c` and always requires Tier 3 review.
- **Paths:** Config/routines live in `$XDG_CONFIG_HOME/zerodrag` (`~/.config/zerodrag`); logs/usage live in `$XDG_DATA_HOME/zerodrag/logs`.
- **MCP client paths:** `claude-code` (`~/.claude.json`), `codex` (`~/.codex/config.toml`), `cursor` (`~/.cursor/mcp.json`), `opencode` (`$XDG_CONFIG_HOME/opencode/opencode.json`), `antigravity` (`~/.gemini/antigravity/mcp_config.json`).
- **Validation:**
  ```sh
  cargo test --locked -- --skip credential
  ZERODRAG_TEST_XVFB=1 xvfb-run -a /usr/bin/python3 -I crates/zerodrag-win/src/linux/test_desktop.py
  ```

</details>

---

## Community & Contributing

Contributions are welcome — whether it's multi-monitor/mixed-DPI testing, new local fast-path commands, provider adapters in `crates/zerodrag-llm`, or stricter UIA/redaction tests in `crates/zerodrag-test-fixture`.

- **Releases & Changelog:** [GitHub Releases](https://github.com/GeekLuffy/ZeroDrag/releases) · [CHANGELOG.md](CHANGELOG.md)
- **Issues & Feature Requests:** [Open an issue](https://github.com/GeekLuffy/ZeroDrag/issues)
- **Contributing Guide:** [CONTRIBUTING.md](CONTRIBUTING.md)
- **Security Policy:** [SECURITY.md](SECURITY.md)

## License

MIT License — see [LICENSE](LICENSE).

<div align="center">
  <sub>Built in Rust for people who want their desktop agent fast, private, and actually theirs.<br />If ZeroDrag saves you time, drop a ⭐ on GitHub!</sub>
</div>
