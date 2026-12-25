<div align="center">

<img src="assets/zerodrag-hero.svg" alt="ZeroDrag — Native Rust voice and screen desktop agent for Windows 11 and Linux" width="100%" />

<br />

[![Release](https://img.shields.io/badge/Release-v1.4.1-c9956b?style=flat-square&labelColor=242426)](https://github.com/GeekLuffy/ZeroDrag/releases/tag/v1.4.1)
[![Website](https://img.shields.io/badge/Website-zerodrag.pro-6ba8dc?style=flat-square&labelColor=242426)](https://zerodrag.pro)
[![Platform](https://img.shields.io/badge/Platform-Windows_11_%7C_Linux_x86__64-5b8def?style=flat-square&labelColor=242426&logo=windows&logoColor=white)](https://github.com/GeekLuffy/ZeroDrag/releases/latest)
[![Rust](https://img.shields.io/badge/Built_with-Rust-d97757?style=flat-square&labelColor=242426&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-34a87e?style=flat-square&labelColor=242426)](LICENSE)
[![GitHub Stars](https://img.shields.io/github/stars/GeekLuffy/ZeroDrag?style=flat-square&labelColor=242426&color=f5b041)](https://github.com/GeekLuffy/ZeroDrag/stargazers)
[![M8ven Score](https://m8ven.ai/badge/mcp/geekluffy-zerodrag-kywwkn?v=a62c4a87c614051123043d7bc9931a5c)](https://m8ven.ai/mcp/geekluffy-zerodrag-kywwkn?s=readme)

<h1>ZeroDrag — Open-Source OpenAI Skydive Alternative for Windows &amp; Linux</h1>
<p><strong>Talk. It drives Windows &amp; Linux.</strong></p>
<p>A fast, open-source <strong>Windows 11 &amp; Linux x86_64 (X11/Wayland) alternative to OpenAI Skydive</strong> — a voice-and-screen <strong>desktop computer-use agent</strong> compiled to a <strong>single ~5.6 MB pure-Rust Windows executable (~7.1 MB Linux)</strong>.<br />Local &lt;50 ms fast-path, 2-slot Fast/Smart model routing, BYOK &amp; offline Ollama support, pre-JPEG password redaction, and a built-in MCP server for Claude Code, Cursor, Codex, OpenCode &amp; Antigravity.</p>

<p>
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag.exe"><strong>Download Windows (.exe)</strong></a> ·
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag-linux-x86_64"><strong>Download Linux (x86_64)</strong></a> ·
  <a href="https://zerodrag.pro"><strong>Website</strong></a> ·
  <a href="#why-zerodrag">Why ZeroDrag</a> ·
  <a href="#features">Features</a> ·
  <a href="#safety">Safety</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#linux-x86_64">Linux</a> ·
  <a href="#mcp-server-mode">MCP</a>
</p>

<br />

<img src="assets/zerodrag-demo.gif" alt="ZeroDrag v1.4.0 UI walkthrough — Midnight Dark &amp; Porcelain Light themes, local fast-path execution, Usage &amp; Savings Ledger, and 2-slot Fast/Smart model routing" width="840" />

</div>

---

## Why ZeroDrag?

Most desktop agents ship hundreds of megabytes of Python environments, browser containers, or fragile scripts. **ZeroDrag is one portable native binary** (`zerodrag.exe` on Windows 11 / `zerodrag-linux-x86_64` on Linux) built directly on native OS APIs in pure Rust—so common commands run locally in **under 50 ms**, your API keys stay encrypted in your OS keyring (Windows DPAPI / Linux Secret Service), and you stay in complete control.

| | OpenAI Skydive | Typical desktop agents | **ZeroDrag** |
| :--- | :--- | :--- | :--- |
| **Platform** | macOS first (Pro rollout) | Cross-platform wrapper | **Windows 11 & Linux x86_64 native** |
| **Pricing & License** | $100–$500/mo Pro (closed) | Varies | **Free, MIT open source** |
| **Install size** | ChatGPT desktop app | Python + Playwright (500 MB+) | **~5.6 MB Windows `.exe` / ~7.1 MB Linux** |
| **Common commands** | Cloud round-trip | Cloud LLM round-trip | **Local `<50 ms` fast-path** (0 API calls) |
| **Models** | OpenAI only | Usually 1–2 providers | **BYOK + Local (Ollama / LM Studio / vLLM)** |
| **API key storage** | Account-bound | `.env` plaintext files | **OS keyring (Windows DPAPI / Linux libsecret)** |
| **Password safety** | Live video stream | Screenshots sent raw | **Auto-redacted `#000000` before encoding** |
| **MCP server** | — | Rarely included | **Built-in (`--mcp`, 9 stdio tools)** |
| **Emergency stop** | Move mouse / `Esc` | Alt-Tab & kill terminal | **`Esc × 2` kill switch + physical mouse pause** |

---

## Architecture

<p align="center">
  <img src="assets/zerodrag-pipeline.svg" alt="ZeroDrag execution pipeline: Voice/Text to Local Fast-Path to SafetyGate to native Windows and Linux executors with automatic BYOK fallback" width="100%" />
</p>

ZeroDrag is a single native binary organized as a clean **6-crate Cargo workspace** (`zerodrag-app`, `zerodrag-core`, `zerodrag-llm`, `zerodrag-win`, `zerodrag-ui`, `zerodrag-test-fixture`) powered directly by `DXGI Desktop Duplication`, `Windows.Graphics.Capture`, `IUIAutomation` (dedicated STA thread), `WASAPI`, `SendInput`, and `Windows DPAPI` on Windows 11 — plus `X11 MIT-SHM` / `Wayland grim`, `AT-SPI2`, `CPAL` (PipeWire/PulseAudio/ALSA), and `libsecret` on Linux x86_64.

---

## Features

- **Voice Control That Doesn't Hallucinate** — Hold **`Right Ctrl`** for Push-to-Talk or click **Start** for continuous listening. Built-in 20 ms frame slicing, adaptive noise gating, `850 ms` endpointing, decoupled background STT worker, stateful resampling, silence trimming, and transcript-gated barge-in ignore fans, coughs, and filler words so background noise never cuts off or kills running tasks.
- **Instant Local Fast-Path** — Everyday actions execute immediately without burning API quota:
  - Open apps & Windows Settings (`open Spotify`, `bluetooth settings`, `task manager`)
  - Control media & volume natively via Core Audio (`stop spotify`, `pause spotify`, `volume 40%`, `mute`)
  - Jump straight to Gmail sender searches (`open mail from GitHub`) or YouTube searches
  - Solve math, snap windows, take screenshots, and run follow-up commands (`undo`, `redo`, `again`)
- **Three Modes & Local Permissions**
  - **Drive** *(default)*: Acts directly with semantic UI Automation and smooth, visible cursor movement.
  - **Dry-Run**: Previews every planned step and waits for approval before executing.
  - **Guide**: Highlights where to click without ever touching your mouse or keyboard.
  - **Permissions (`Request Review | Auto | Turbo`)**: Choose confirmation level in Settings; approve or deny directly from the **inline Dynamic Island** pill without switching windows.
- **Background Mode, Private Capture & Excluded Apps** — Toggle **Background mode** in Settings to send clicks without hijacking your physical mouse pointer *(mutually exclusive with cursor glide)*, enable **Private capture** to mask everything outside the active window, and add **Excluded apps** to redact sensitive windows on every frame.
- **Saved Routines, Per-App Notes & Aliases** — Manage **Excluded apps**, **Per-app notes**, and **Custom aliases** in **Privacy & Rules**, auto-record successful tasks into `routines.json`, create/preview routines on **`Ctrl+4`**, and launch top 3 pinned routines right from Command.
- **Usage & Savings Ledger (`Ctrl+2`)** — Built-in token, cost, and local fast-path savings dashboard with per-model breakdown, frame-skip counts, and disk log tailing/search (`tail_logs` / `open_log_dir`).
- **Two-Slot Fast / Smart Routing & Live `/models` Picker** — Run a fast model for normal steps with automatic smart-model fallback after repeated failures, fetch live model IDs in **`Ctrl+3`** (including Ollama, LM Studio, and vLLM), cache static system prompts, and abort in-flight LLM calls within **25 ms**.
- **In-App Streaming Auto-Updater & Interactive Onboarding** — Bottom-right update toast with release notes, HTTPS/SHA-256 verified streaming updates (`100 MiB` cap), one-click **Restart Now** (`relaunch_app`), centered frosted-glass Welcome modal + **5-step interactive Spotlight UI Tour** with safe **Dry-Run** default, and `zerodrag --doctor` readiness checks including a 20-token API ping.
- **Midnight Dark & Porcelain Light Themes** — Layered dark surface ladder with ambient mesh gradients, refined Porcelain light mode, Settings sidebar search, true window transparency (`70%–100%`), CSS `zoom` UI scale (`90%–110%`), compact/comfortable density, 5 AA-contrast accents, system tray support, Dynamic Island approval pill, and an always-on-top **`Ctrl+H`** compact capsule HUD.

---

## Safety

ZeroDrag is built around defense-in-depth—it pauses or asks whenever risk appears:

- **Double-`Esc` Kill Switch** — Aborts active runs and releases held modifier keys immediately from anywhere.
- **Physical Takeover** — Moving your mouse or typing in Drive mode pauses automation instantly.
- **Password & Secret Redaction** — Password fields are blacked out in memory *before* screenshot encoding, and values are replaced with `[REDACTED]`.
- **4-Tier Risk Gate** — Shells, installers, deletes, and sensitive actions always require explicit confirmation; email drafts pause before clicking Send.
- **Strict URL & Domain Hygiene** — Blocks unknown bare-domain misfires and malformed URLs before launching your browser.

For deeper technical details, see [ARCHITECTURE.md](ARCHITECTURE.md) and [SECURITY.md](SECURITY.md).

### Data Boundary

| Mode | Data leaving your PC | Destination |
| :--- | :--- | :--- |
| **Local fast-path / `--doctor`** | None *(API ping only if key configured)* | Local machine |
| **Ollama / LM Studio / vLLM** | None | `127.0.0.1` / your LAN |
| **Cloud BYOK (Gemini / OpenAI / Anthropic / OpenRouter)** | Password-redacted frames + prompt text | Your configured API endpoint |
| **Live Voice (WebSocket)** | Mic audio while active | Gemini Live API |

---

## Providers

Bring your own API key (**BYOK**) or run completely offline. Keys are encrypted with **Windows DPAPI** and never leave your machine in plaintext.

| Provider | Notes |
| :--- | :--- |
| **Google Gemini** *(Recommended)* | Fast REST SSE planner (`gemini-3.5-flash-lite`) + persistent Live Voice WebSocket |
| **OpenAI** | Chat models (`gpt-4.1-mini`, `gpt-4.1`) |
| **Anthropic** | Messages API (`claude-haiku-5-5`, `claude-sonnet-5-6`) |
| **OpenRouter** | Unified multi-vendor routing |
| **DeepSeek · Qwen · GLM · Kimi** | Region-matched OpenAI-compatible endpoints |
| **Local (Ollama / LM Studio / vLLM)** | Choose a saved OpenAI-compatible endpoint. Local HTTP is supported on loopback. Remote servers require HTTPS. |

---

## Quick Start

### Option 1: Download the Binary (Recommended)

1. Download the latest [`zerodrag.exe`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag.exe) (Windows 11 x64, `5.6 MB`) or [`zerodrag-linux-x86_64`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag-linux-x86_64) (Linux x64, `7.1 MB`).
2. *(Optional)* Verify integrity against [`SHA256SUMS.txt`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/SHA256SUMS.txt) or inspect the VirusTotal scan reports ([Windows](https://www.virustotal.com/gui/file/f6db28eaa9c4a41db9b4c141de6e2bfc13a67f3e5ad50b960547351821588270) · [Linux](https://www.virustotal.com/gui/file/e94406f14f09a22fa3164b89d5a6e2a1554a42ae20ad0598a081d2ec0f01f50a)):
   ```powershell
   Get-FileHash .\zerodrag.exe -Algorithm SHA256
   ```
3. Launch `zerodrag.exe` — the **3-step zero-key onboarding** starts safely in **Dry-Run** mode. Try **`See it work first`** with no API key, pick a **`Quiet / Normal / Noisy`** Voice preset in **Settings → Voice**, or press **`Ctrl + 3`** to add your key.
4. *(Optional)* Run a quick readiness check (mic, admin/UIPI, Ollama, and 20-token API ping):
   ```powershell
   .\zerodrag.exe --doctor
   ```

> **Note:** ZeroDrag is not code-signed yet, so Windows SmartScreen may show a warning on first launch (*More info → Run anyway*).

### Option 2: Build from Source

Requires **Windows 11 (x64)**, stable **Rust** (`x86_64-pc-windows-msvc`), and Visual Studio C++ Build Tools.

```powershell
cargo build --release -p zerodrag-app
.\target\release\zerodrag.exe
```

---

## Linux x86_64

Linux x86_64 builds are verified on Ubuntu CI (`ubuntu-latest` + Xvfb EWMH/redaction smoke test) and live Xubuntu 24.04.5 LTS desktop. The Tauri desktop, CLI, and MCP server share the same Linux backends. Run as your normal desktop user. The Windows-only GPUI experiment is outside the Linux build.

### Build on Ubuntu

Install a current stable Rust toolchain and the following packages.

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

The first Linux build resolves a separate CPAL 0.15.3 worker manifest and embeds
the worker into the executable. Its transitive dependency versions are separate
from the root lockfile. Microphone input is downmixed and resampled to 16 kHz
mono PCM16. If the worker cannot start, the app tries `pw-record`, `parec` and
`arecord` from pipewire-bin, pulseaudio-utils and alsa-utils. Install `wpctl`
or `pactl` for volume commands. Secret storage requires an unlocked Secret
Service provider such as GNOME Keyring or compatible KWallet on session D-Bus.
There is no plaintext key fallback.

### Desktop requirements

- X11 uses EWMH, Xlib and xdotool. GStreamer ximagesrc uses MIT-SHM when
  available, with Pillow XCB as a fallback. Window selection requires an
  unambiguous match.
- Wayland capture targets Sway with swaymsg or Hyprland with hyprctl.
  Install grim, wl-clipboard, wtype and ydotool 1.x. Pointer input requires
  a running ydotoold with an accessible socket. Other compositors may only
  support a subset of commands. Capture refuses unknown foreground identity
  and unsupported nonzero virtual desktop origins.
- Enable desktop accessibility and AT-SPI in the controlled application.
  Missing accessibility data can yield an empty control list. Capture stops
  when the foreground privacy scan fails. Password masking depends on the
  application exposing accurate roles and bounds.
- Double Esc stops execution and Right Ctrl is push-to-talk. X11 can use
  XCB for these keys. On Wayland the physical keyboard must already be
  readable through evdev. Check `--doctor` before driving. Use Stop in the
  main window if global shortcuts are unavailable.
- Physical F8 confirmation requires access to a nonvirtual keyboard through
  evdev even on X11. The focused app also sees that key. Do not run ZeroDrag
  as root or grant broad input access to bypass this restriction. The Linux
  `run_sh` action uses /bin/sh -c and always requires Tier 3 review.
  Background mode rejects inputs that would affect the foreground.

### Files and integrations

Configuration and routines live in `$XDG_CONFIG_HOME/zerodrag` (normally
`~/.config/zerodrag`). Logs and usage live in `$XDG_DATA_HOME/zerodrag/logs`
(normally `~/.local/share/zerodrag/logs`). Install the binary at a stable
location before running `zerodrag connect <client>`.

| Client | Default Linux configuration |
| --- | --- |
| claude-code | `~/.claude.json` (honors CLAUDE_CONFIG_DIR) |
| codex | `~/.codex/config.toml` (honors CODEX_HOME) |
| cursor | `~/.cursor/mcp.json` |
| opencode | `$XDG_CONFIG_HOME/opencode/opencode.json` |
| antigravity | `~/.gemini/antigravity/mcp_config.json` |

Registration refuses conflicting entries and unsupported JSON with comments.
The Linux release asset is `zerodrag-linux-x86_64`. Verify its entry in
`SHA256SUMS.txt` and set the executable bit before first use. In-place updates
require a writable install directory.

### Linux validation

Run `cargo test --locked -- --skip credential` and
`ZERODRAG_TEST_XVFB=1 xvfb-run -a /usr/bin/python3 -I crates/zerodrag-win/src/linux/test_desktop.py`
with xvfb and xauth installed. Only set that environment variable inside a
disposable Xvfb session. The test sets EWMH properties on the virtual root.
On real X11 and Wayland sessions, check focus, redaction using dummy data,
input cancellation, microphone reconnect, physical confirmation, keyring
persistence and an update/relaunch in a disposable install directory.

## Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Right Ctrl` *(hold)* | **Push-to-Talk** — speak anytime, even while paused |
| `Esc × 2` | **Emergency Stop** — abort immediately & release keys |
| `Ctrl + H` | Toggle **Compact HUD** |
| `Ctrl + 1` | Command Workspace |
| `Ctrl + 2` | **Usage & Savings Ledger** + Execution Logs |
| `Ctrl + 3` | AI Providers & BYOK |
| `Ctrl + 4` | Open Windows, Safety & **Saved Routines** |
| `Ctrl + 5` | Settings (General, Appearance, Voice, Privacy & Rules, Shortcuts) |

---

## MCP Server Mode

Expose ZeroDrag's window enumeration, sanitized UI Automation snapshots, local fast-path actions, CSV reading, and Google Workspace draft/Sheets tools to MCP clients over stdio (shares the live **`Esc × 2`** kill switch and active config mode). See the full **[MCP Client Setup Guide (Claude Desktop, Cursor, VS Code)](docs/mcp.md)** for ready-to-paste configs, tool schemas, and example prompts.

- `zerodrag_list_windows` · `zerodrag_snapshot_uia` · `zerodrag_fast_action` · `office_read_csv`
- `gmail_list_threads` · `gmail_get_message` · `gmail_create_draft` · `sheets_read_range` · `sheets_update_range`

Register ZeroDrag in one command (Windows & Linux):

```sh
zerodrag connect claude-code
zerodrag connect codex
zerodrag connect cursor
zerodrag connect opencode
zerodrag connect antigravity
```

Or add it manually to your MCP client config:

```json
{
  "mcpServers": {
    "zerodrag": {
      "command": "C:\\path\\to\\zerodrag.exe",
      "args": ["--mcp"]
    }
  }
}
```

### MCP mode selection: `ZERODRAG_MCP_MODE` / `mcp_mode`

An explicit MCP execution-mode override is available via the
`ZERODRAG_MCP_MODE` environment variable or the `mcp_mode` key in
`config.json` (env wins): `drive|background|guide`.

By default `run_mcp()` runs in `Background` (when `background_mode` is
set) or the default `Guide` (read-only). On Linux the input injector accepts
pointer/keyboard/window commands **only in Drive mode** (background injection
is Windows-only via SendInput), so without this override a Linux MCP server
can launch apps and read the UI but cannot click, type, or move windows.
Set `ZERODRAG_MCP_MODE=drive` to enable input injection over MCP.

When unset, behavior is unchanged. `SafetyGate`,
permission tiers, and the risk gates are unaffected — Drive mode still routes
everything through the same approval machinery.

### AT-SPI position tolerance (Linux headless)

`zerodrag_snapshot_uia` on Linux scans the foreground application's AT-SPI
subtree through an embedded Python bridge. Some headless/Xvfb setups report
`(0,0)` component extents (the toolkit cannot resolve the on-screen position),
which makes the scan drop every control and return an empty snapshot. The
scan tolerates unknown positions for non-password controls — it is already
scoped to the foreground app's subtree — while password fields keep the
fail-closed bounds rule. Element `bounds` may read `[0,0,w,h]` on
affected setups; prefer coordinate-based `zerodrag_fast_action` commands there.

### Coordinate clicks via `zerodrag_fast_action`

Phrases containing "click" are deferred to the vision planner, which
is not reachable over MCP, so headless deployments can type and manage
windows but never click. Exact coordinate forms —
`click 825 608`, `click at 825 608`, `mouse click 825 608` — resolve to
a local `Click` step (still gated by `SafetyGate`, Tier1Low). Any other
"click ..." phrasing keeps deferring to the planner as before.

---

## Community & Contributing

Contributions are welcome — especially if you want to help make native Windows and Linux desktop agents faster, safer, and rock-solid:

- **Testing & bug reports:** Multi-monitor / mixed-DPI scaling (`125%–200%`) and real-world app automation feedback
- **Provider adapters:** Expanding model presets and realtime support in `crates/zerodrag-llm`
- **Fast-path & safety rules:** Adding deterministic local commands and stricter guards in `crates/zerodrag-core`
- **UI Automation tests:** Tightening targeting and password-redaction coverage in `crates/zerodrag-test-fixture`

Links:
- **Releases & Changelog:** [Releases](https://github.com/GeekLuffy/ZeroDrag/releases) · [CHANGELOG.md](CHANGELOG.md)
- **Bug reports & ideas:** [Open an issue](https://github.com/GeekLuffy/ZeroDrag/issues)
- **Contributing guide:** [CONTRIBUTING.md](CONTRIBUTING.md)
- **Security policy:** [SECURITY.md](SECURITY.md)

## License

MIT License — see [LICENSE](LICENSE).

<div align="center">
  <sub>If ZeroDrag saves you time, consider giving it a ⭐ on GitHub!</sub>
</div>
