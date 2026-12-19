<div align="center">

<img src="assets/zerodrag-hero.svg" alt="ZeroDrag — Talk. It drives Windows." width="100%" />

<p>
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest"><img src="https://img.shields.io/badge/release-v1.2.0-c9956b?style=flat-square&labelColor=242426" alt="Release v1.2.0" /></a>
  <a href="https://zerodrag.pro"><img src="https://img.shields.io/badge/website-zerodrag.pro-6ba8dc?style=flat-square&labelColor=242426" alt="zerodrag.pro" /></a>
  <img src="https://img.shields.io/badge/Windows-11_x64-5b8def?style=flat-square&labelColor=242426&logo=windows&logoColor=white" alt="Windows 11 x64" />
  <img src="https://img.shields.io/badge/Rust-native-d97757?style=flat-square&labelColor=242426&logo=rust&logoColor=white" alt="Rust" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-34a87e?style=flat-square&labelColor=242426" alt="License: MIT" /></a>
</p>

<p><b>Talk. It drives Windows.</b></p>
<p>Voice and screen desktop agent for Windows 11 in a single ~13 MB native Rust executable.<br />No Python. No Node.js. No Docker.</p>

<p>
  <a href="https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag.exe"><img src="https://img.shields.io/badge/Download-zerodrag.exe_(Windows_11)-2563eb?style=for-the-badge&logo=windows&logoColor=white" alt="Download zerodrag.exe" /></a>
</p>

<p>
  <a href="https://zerodrag.pro">Website</a> ·
  <a href="#features">Features</a> ·
  <a href="#safety">Safety</a> ·
  <a href="#models">Models</a> ·
  <a href="#install">Install</a> ·
  <a href="#shortcuts">Shortcuts</a>
</p>

<p>
  <a href="https://zerodrag.pro"><img src="site/assets/og-image.png" alt="ZeroDrag preview" width="880" /></a>
</p>

<p>
  <img src="site/assets/models/gemini.svg" alt="Gemini" width="22" height="22" />&nbsp;&nbsp;&nbsp;
  <img src="site/assets/models/openai.svg" alt="OpenAI" width="22" height="22" />&nbsp;&nbsp;&nbsp;
  <img src="site/assets/models/anthropic.svg" alt="Anthropic" width="22" height="22" />&nbsp;&nbsp;&nbsp;
  <img src="site/assets/models/deepseek.svg" alt="DeepSeek" width="22" height="22" />&nbsp;&nbsp;&nbsp;
  <img src="site/assets/models/openrouter.svg" alt="OpenRouter" width="22" height="22" />&nbsp;&nbsp;&nbsp;
  <img src="site/assets/models/ollama.svg" alt="Ollama" width="22" height="22" />&nbsp;&nbsp;&nbsp;
  <img src="site/assets/models/lmstudio.svg" alt="LM Studio" width="22" height="22" />&nbsp;&nbsp;&nbsp;
  <img src="site/assets/models/vllm.svg" alt="vLLM" width="22" height="22" />
</p>

</div>

---

## Why ZeroDrag

Most desktop agents ship large Python environments, browser containers, or fragile scripts. **ZeroDrag is one portable `zerodrag.exe`** built directly on native Windows APIs in Rust.

| | Typical desktop agents | **ZeroDrag** |
| :--- | :--- | :--- |
| **Install size** | Python + venv + Playwright (500 MB+) | **Single ~13 MB `.exe`** |
| **Common commands** | Cloud LLM round-trip every time | **Local `<50 ms` fast-path** (0 API calls) |
| **API keys** | Plaintext `.env` files | **Windows Credential Manager (DPAPI)** |
| **Passwords** | Raw screenshots sent to model | **Redacted `#000000` before encoding** |
| **Emergency stop** | Alt-Tab and kill terminal | **`Esc × 2` kill switch + mouse pause** |

---

## Features

- **Voice Control That Doesn't Hallucinate** — Hold **`Right Ctrl`** for Push-to-Talk or click **Start** for continuous listening. Fixed 20 ms frame slicing, adaptive noise gating, `250 ms` early pause detection, silence trimming, and transcript-gated barge-in ignore fans, coughs, and filler words so noise never kills running tasks.
- **Instant Local Fast-Path** — Common commands run locally without API calls:
  - Apps & Windows Settings (`open Spotify`, `bluetooth settings`, `task manager`)
  - Media & volume from any window (`stop spotify`, `stop music`, `volume 40%`, `mute`)
  - Direct Gmail sender search (`open mail from GitHub`) and YouTube search
  - Calculator math, window snapping, screenshots, and follow-ups (`undo`, `redo`, `again`)
- **Three Modes**
  - **Drive** *(default)*: Acts directly with UI Automation and smooth visible cursor movement.
  - **Dry-Run**: Previews every action and waits for approval before executing.
  - **Guide**: Highlights targets on screen without moving your mouse or keyboard.
- **Background Mode & Private Capture** — Send clicks without moving your physical cursor, and mask everything outside the active window before frames are encoded.
- **Per-App Notes & Safe Routine Replay** — Scoped instructions per app and safe replay of repeated UI flows only when live elements match unambiguously.
- **SHA-256 Auto-Updater** — Checks and installs updates in place with checksum verification and rollback on failure.
- **Custom UI & Compact HUD** — Dark and light themes, transparency slider (`70%–100%`), UI scale (`90%–110%`), 5 accent colors, onboarding strip, hover tooltips, system tray, Dynamic Island pill, and **`Ctrl+H`** compact HUD.

---

## Safety

- **Double-`Esc` Kill Switch** — Aborts immediately and releases held modifier keys.
- **Physical Takeover** — Moving your mouse or typing in Drive mode pauses execution.
- **Password Redaction** — Password rects are blacked out before JPEG encoding; values return `[REDACTED]`.
- **4-Tier Risk Gate** — Shells, installers, deletes, and sensitive actions require confirmation; email drafts pause before Send.
- **URL & Domain Guard** — Blocks unknown bare-domain misfires and malformed URLs.

See [ARCHITECTURE.md](ARCHITECTURE.md) and [SECURITY.md](SECURITY.md) for details.

---

## Models

Bring your own API key (**BYOK**) or run offline. Keys are encrypted with **Windows DPAPI** and never written in plaintext.

| Provider | Notes |
| :--- | :--- |
| **Google Gemini** *(Recommended)* | Fast SSE planner (`gemini-3.5-flash-lite`) + persistent Live Voice WebSocket |
| **OpenAI** | `gpt-6-luna`, `gpt-4.1`, `gpt-4o-mini`, `o4-mini` |
| **Anthropic** | `claude-haiku-5.5`, `claude-sonnet-4` |
| **OpenRouter** | Multi-vendor gateway |
| **DeepSeek · Qwen · GLM · Kimi** | OpenAI-compatible endpoints |
| **Ollama · LM Studio · vLLM** | 100% local / offline |

---

## Install

### Download (Recommended)

1. Download [`zerodrag.exe`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/zerodrag.exe) (Windows 11 x64).
2. *(Optional)* Verify against [`SHA256SUMS.txt`](https://github.com/GeekLuffy/ZeroDrag/releases/latest/download/SHA256SUMS.txt):
   ```powershell
   Get-FileHash .\zerodrag.exe -Algorithm SHA256
   ```
3. Run `zerodrag.exe`, press **`Ctrl + 3`** to add your API key, then click **Start** or hold **`Right Ctrl`**.

> ZeroDrag is not code-signed yet, so Windows SmartScreen may warn on first run (*More info → Run anyway*).

### Build from source

Requires Windows 11 (x64), stable Rust (`x86_64-pc-windows-msvc`), and Visual Studio C++ Build Tools.

```powershell
cargo build --release -p zerodrag-app
.\target\release\zerodrag.exe
```

---

## Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Right Ctrl` *(hold)* | Push-to-Talk (works even while paused) |
| `Esc × 2` | Emergency Stop |
| `Ctrl + H` | Toggle Compact HUD |
| `Ctrl + 1` | Command Workspace |
| `Ctrl + 2` | Execution Logs |
| `Ctrl + 3` | AI Providers & BYOK |
| `Ctrl + 4` | Open Windows & Safety |
| `Ctrl + 5` | Settings |

---

## MCP Mode

Run ZeroDrag as a headless stdio MCP server:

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

## Links

- [Releases](https://github.com/GeekLuffy/ZeroDrag/releases) · [CHANGELOG.md](CHANGELOG.md) · [Issues](https://github.com/GeekLuffy/ZeroDrag/issues) · [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md)

## License

MIT — see [LICENSE](LICENSE).
