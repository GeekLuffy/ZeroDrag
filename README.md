<div align="center">

<img src="assets/zerodrag-hero.svg" alt="ZeroDrag — Windows-native voice and screen agent" width="100%" />

<br />

[![Release](https://img.shields.io/badge/Release-v1.2.2-c9956b?style=flat-square&labelColor=242426)](https://github.com/GeekLuffy/ZeroDrag/releases/tag/v1.2.2)
[![Website](https://img.shields.io/badge/Website-zerodrag.pro-6ba8dc?style=flat-square&labelColor=242426)](https://zerodrag.pro)
[![Platform](https://img.shields.io/badge/Platform-Windows_11-5b8def?style=flat-square&labelColor=242426&logo=windows&logoColor=white)](https://www.microsoft.com/windows)
[![Rust](https://img.shields.io/badge/Built_with-Rust-d97757?style=flat-square&labelColor=242426&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-34a87e?style=flat-square&labelColor=242426)](LICENSE)

<h3>Talk. It drives Windows.</h3>
<p>A fast, open-source Windows 11 voice-and-screen desktop agent compiled to a <strong>single ~7.1 MB native executable</strong>.<br />No Python. No Node.js. No Docker. Zero runtime bloat.</p>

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
| **Install size** | Python + venv + Playwright (500 MB+) | **Single ~7.1 MB `.exe`** |
| **Common commands** | Cloud LLM round-trip every time | **Local `<50 ms` fast-path** (0 API calls) |
| **API key storage** | `.env` plaintext files | **Windows Credential Manager (DPAPI)** |
| **Password safety** | Screenshots sent raw | **Auto-redacted `#000000` before encoding** |
| **Emergency stop** | Alt-Tab and kill terminal | **`Esc × 2` kill switch + physical mouse pause** |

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
- **Saved Routines, Per-App Notes & Aliases** — Manage **Excluded apps**, **Per-app notes**, and **Custom aliases** in **Privacy & Rules**, and replay secret-free saved routines from **`Ctrl+4`** when live screen elements match unambiguously.
- **In-App Streaming Auto-Updater & `--doctor` CLI** — Bottom-right update toast with release notes and changelog link, in-process SHA-256 streaming self-updates with rollback, zero-key onboarding dry-run preview (**See it work first**), and `zerodrag.exe --doctor` readiness checks (`readiness.json`).
- **Customizable Workspace & Compact HUD** — Dark & light themes with true window transparency (`70%–100%`), CSS `zoom` UI scale (`90%–110%`), compact/comfortable density, 5 AA-contrast accent colors, system tray support, Dynamic Island status/approval pill, and an always-on-top **`Ctrl+H`** compact capsule HUD.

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
| `Ctrl + 5` | Settings (General, Appearance, Voice, Privacy & Rules, Shortcuts) |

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
