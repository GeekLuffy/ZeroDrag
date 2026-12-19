<div align="center">

<img src="assets/zerodrag-hero.svg" alt="ZeroDrag — Windows-native voice and screen agent" width="100%" />

<br />

[![Release](https://img.shields.io/badge/Release-v1.2.0-c9956b?style=flat-square&labelColor=242426)](https://github.com/GeekLuffy/ZeroDrag/releases/tag/v1.2.0)
[![Website](https://img.shields.io/badge/Website-zerodrag.pro-6ba8dc?style=flat-square&labelColor=242426)](https://zerodrag.pro)
[![Platform](https://img.shields.io/badge/Platform-Windows_11-5b8def?style=flat-square&labelColor=242426&logo=windows&logoColor=white)](https://www.microsoft.com/windows)
[![Rust](https://img.shields.io/badge/Built_with-Rust-d97757?style=flat-square&labelColor=242426&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-34a87e?style=flat-square&labelColor=242426)](LICENSE)

<h3>Talk. It drives Windows.</h3>
<p>A fast, open-source Windows 11 voice-and-screen desktop agent compiled to a <strong>single ~13 MB native executable</strong>.<br />No Python. No Node.js. No Docker. Zero runtime bloat.</p>

<p>
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag.exe"><strong>Download zerodrag.exe</strong></a> ·
  <a href="https://zerodrag.pro"><strong>Website</strong></a> ·
  <a href="#features">Features</a> ·
  <a href="#safety">Safety</a> ·
  <a href="#providers">Providers</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#shortcuts">Shortcuts</a>
</p>

</div>

---

## Why ZeroDrag?

Most desktop agents ship hundreds of megabytes of Python environments, browser containers, or fragile scripts. **ZeroDrag is one portable `zerodrag.exe`** built directly on native Windows APIs in pure Rust—so common commands run locally in **under 50 ms**, your API keys stay encrypted in Windows Credential Manager, and you stay in complete control.

| | Typical desktop agents | **ZeroDrag** |
| :--- | :--- | :--- |
| **Install size** | Python + venv + Playwright (500 MB+) | **Single ~13 MB `.exe`** |
| **Common commands** | Cloud LLM round-trip every time | **Local `<50 ms` fast-path** (0 API calls) |
| **API key storage** | `.env` plaintext files | **Windows Credential Manager (DPAPI)** |
| **Password safety** | Screenshots sent raw | **Auto-redacted `#000000` before encoding** |
| **Emergency stop** | Alt-Tab and kill terminal | **`Esc × 2` kill switch + physical mouse pause** |

---

## Features

- **Voice Control That Doesn't Hallucinate** — Hold **`Right Ctrl`** for Push-to-Talk or click **Start** for continuous listening. Built-in 20 ms frame slicing, adaptive noise gating, `250 ms` early pause detection, silence trimming, and transcript-gated barge-in ignore fans, coughs, and filler words so background noise never kills running tasks.
- **Instant Local Fast-Path** — Everyday actions execute immediately without burning API quota:
  - Open apps & Windows Settings (`open Spotify`, `bluetooth settings`, `task manager`)
  - Control media & volume from any window (`stop spotify`, `stop music`, `volume 40%`, `mute`)
  - Jump straight to Gmail sender searches (`open mail from GitHub`) or YouTube searches
  - Solve math, snap windows, take screenshots, and run follow-up commands (`undo`, `redo`, `again`)
- **Three Modes for Every Comfort Level**
  - **Drive** *(default)*: Acts directly with semantic UI Automation and smooth, visible cursor movement.
  - **Dry-Run**: Previews every planned step and waits for approval before executing.
  - **Guide**: Highlights where to click without ever touching your mouse or keyboard.
- **Background Mode & Private Capture** — Toggle **Background mode** in Settings to send clicks without hijacking your physical mouse pointer, and enable **Private capture** to mask everything outside the active window before frames ever leave your PC.
- **Per-App Notes & Safe Routine Replay** — Add custom instructions scoped to specific apps and replay repeated UI workflows safely—only when live screen elements match unambiguously.
- **Built-In SHA-256 Auto-Updater** — Check and apply updates directly from the brand menu or Settings with cryptographic hash verification and automatic rollback on failure.
- **Customizable Workspace & Compact HUD** — Clean dark & light themes, surface transparency slider (`70%–100%`), UI scale (`90%–110%`), 5 accent colors, dismissible onboarding, hover tooltips on every control, system tray support, Dynamic Island status pill, and an always-on-top **`Ctrl+H`** compact capsule HUD.

---

## Safety

ZeroDrag is built around defense-in-depth—it pauses or asks whenever risk appears:

- **Double-`Esc` Kill Switch** — Aborts active runs and releases held modifier keys immediately from anywhere.
- **Physical Takeover** — Moving your mouse or typing in Drive mode pauses automation instantly.
- **Password & Secret Redaction** — Password fields are blacked out in memory *before* screenshot encoding, and values are replaced with `[REDACTED]`.
- **4-Tier Risk Gate** — Shells, installers, deletes, and sensitive actions always require explicit confirmation; email drafts pause before clicking Send.
- **Strict URL & Domain Hygiene** — Blocks unknown bare-domain misfires and malformed URLs before launching your browser.

For deeper technical details, see [ARCHITECTURE.md](ARCHITECTURE.md) and [SECURITY.md](SECURITY.md).

---

## Providers

Bring your own API key (**BYOK**) or run completely offline. Keys are encrypted with **Windows DPAPI** and never leave your machine in plaintext.

| Provider | Notes |
| :--- | :--- |
| **Google Gemini** *(Recommended)* | Fast REST SSE planner (`gemini-3.5-flash-lite`) + persistent Live Voice WebSocket |
| **OpenAI** | Modern GPT presets (`gpt-6-luna`, `gpt-4.1`, `gpt-4o-mini`, `o4-mini`) |
| **Anthropic** | Claude Messages API (`claude-haiku-5.5`, `claude-sonnet-4`) |
| **OpenRouter** | Unified multi-vendor routing |
| **DeepSeek · Qwen · GLM · Kimi** | Region-matched OpenAI-compatible endpoints |
| **Local (Ollama / LM Studio / vLLM)** | 100% offline via custom OpenAI-compatible URL |

---

## Quick Start

### Option 1: Download the Binary (Recommended)

1. Download the latest [`zerodrag.exe`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag.exe) (Windows 11 x64).
2. *(Optional)* Verify integrity against [`SHA256SUMS.txt`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/SHA256SUMS.txt):
   ```powershell
   Get-FileHash .\zerodrag.exe -Algorithm SHA256
   ```
3. Launch `zerodrag.exe`, press **`Ctrl + 3`** to add your API key, and press **Start** or hold **`Right Ctrl`** to speak.

> **Note:** ZeroDrag is not code-signed yet, so Windows SmartScreen may show a warning on first launch (*More info → Run anyway*).

### Option 2: Build from Source

Requires **Windows 11 (x64)**, stable **Rust** (`x86_64-pc-windows-msvc`), and Visual Studio C++ Build Tools.

```powershell
cargo build --release -p zerodrag-app
.\target\release\zerodrag.exe
```

---

## Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Right Ctrl` *(hold)* | **Push-to-Talk** — speak anytime, even while paused |
| `Esc × 2` | **Emergency Stop** — abort immediately & release keys |
| `Ctrl + H` | Toggle **Compact HUD** |
| `Ctrl + 1` | Command Workspace |
| `Ctrl + 2` | Execution Logs |
| `Ctrl + 3` | AI Providers & BYOK |
| `Ctrl + 4` | Open Windows & Safety |
| `Ctrl + 5` | Settings (General, Appearance, Voice, Shortcuts) |

---

## MCP Server Mode

Expose ZeroDrag's window enumeration, sanitized UI Automation snapshots, local fast-path actions, CSV reading, and Google Workspace draft/Sheets tools to MCP clients over stdio:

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

---

## Community & Contributing

- **Releases & Changelog:** [Releases](https://github.com/GeekLuffy/ZeroDrag/releases) · [CHANGELOG.md](CHANGELOG.md)
- **Bug reports & ideas:** [Open an issue](https://github.com/GeekLuffy/ZeroDrag/issues)
- **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md)
- **Security:** See [SECURITY.md](SECURITY.md)

## License

MIT License — see [LICENSE](LICENSE).

<div align="center">
  <sub>If ZeroDrag saves you time, consider giving it a ⭐ on GitHub!</sub>
</div>
