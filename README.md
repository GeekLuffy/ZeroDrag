<div align="center">

<img src="assets/zerodrag-hero.svg" alt="ZeroDrag — Windows-native voice and screen agent" width="100%" />

<br />

[![Version](https://img.shields.io/badge/Version-v1.1.0-c9956b?style=flat-square&labelColor=242426)](https://github.com/GeekLuffy/ZeroDrag/releases/tag/v1.1.0)
[![Website](https://img.shields.io/badge/Website-zerodrag.pro-6ba8dc?style=flat-square&labelColor=242426)](https://zerodrag.pro)
[![Rust](https://img.shields.io/badge/Rust-2024_Edition-d97757?style=flat-square&labelColor=242426&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows_11-5b8def?style=flat-square&labelColor=242426&logo=windows&logoColor=white)](https://www.microsoft.com/windows)
[![License: MIT](https://img.shields.io/badge/License-MIT-34a87e?style=flat-square&labelColor=242426)](LICENSE)
[![Runtime Deps](https://img.shields.io/badge/Runtime_Deps-Zero-2d9b8f?style=flat-square&labelColor=242426)](#why-zerodrag)

[Download](https://github.com/GeekLuffy/ZeroDrag/releases/latest) · [Website](https://zerodrag.pro) · [Why ZeroDrag](#why-zerodrag) · [Architecture](#architecture) · [Providers & BYOK](#supported-model-providers--byok-vault) · [Quick Start](#quick-start) · [MCP Server](#mcp-server-mode---mcp) · [Shortcuts](#keyboard-shortcuts) · [Community](#community--contributing)

</div>

---

## Why ZeroDrag

Most desktop agents bundle heavy Python runtimes, browser containers, or multi-process IPC wrappers. **ZeroDrag compiles to a single native Windows executable (`zerodrag.exe`)** powered by bounded in-process `tokio::sync::mpsc` channels and direct Win32/WinRT bindings—no Python, WSL, Node.js, or Docker required.

### Core Capabilities

- **Pure Rust, Windows-Native Stack** — Built directly on `DXGI Desktop Duplication`, `Windows.Graphics.Capture`, `DirectComposition` / `Direct2D`, `IUIAutomation` (dedicated STA thread), `SendInput`, `WASAPI`, and `Windows Credential Manager (DPAPI)`.
- **Drive, Dry-Run & Guide Modes**
  - **Drive** *(default at launch)*: Executes actions via semantic UIA patterns (`InvokePattern`, `ValuePattern`) and Tier 2 `PostMessageW` before falling back to paced `SendInput`, with automatic abort on double-`Esc` or physical user takeover.
  - **Dry-Run**: Plans each step, highlights the exact UIA/screen target and Risk Tier, and waits for your approval.
  - **Guide**: `InputInjector` is a no-op; highlights targets and explains next steps via non-blocking overlays.
- **Dynamic Island Floating Pill & System Tray** — Closing the main window (`✕` or `Alt+F4`) hides ZeroDrag to the Windows system tray with a **Start / Stop ZeroDrag** toggle. When hidden or unfocused, a subtle top-center **Dynamic Island pill** pops in during listening/acting and auto-hides when idle. Press **`Ctrl+H`** anytime to toggle the compact capsule HUD, or click the titlebar logo for quick access to **Settings**, **Compact HUD**, **Version**, and **Check for Updates**.
- **Dedicated Settings Page (`Ctrl+5`) & Themes** — Grouped sidebar layout (**General**, **Appearance**, **Voice**, **Shortcuts**) with instant auto-save to `%APPDATA%\ZeroDrag\config.json`, auto-startup (`HKCU\...\Run`), optional smooth cursor movement, Vesper dark (steel-blue secondary accent) and frosted Light themes, and built-in **GitHub Releases** update checks.
- **Push-to-Talk (`Right Ctrl`) & Persistent Live Voice** — Starts paused by default so background audio never triggers unintended API calls. Hold **`Right Ctrl`** anytime to speak directly (even while paused), or toggle **Start** for continuous VAD listening with a persistent **`GeminiLiveSession`** WebSocket (auto-reconnect + REST fallback) and a silent Bluetooth HFP `RenderSidecar` so wireless headsets wake automatically on launch.
- **Defense-in-Depth Safety**
  - **Double-`Esc` Kill Switch**: Dedicated `WH_KEYBOARD_LL` hook thread aborts execution and releases held modifiers if `Esc` is pressed twice within 400 ms.
  - **Physical User-Takeover Pause**: `WH_MOUSE_LL` / `WH_KEYBOARD_LL` immediately pauses Drive mode when you touch the mouse or keyboard.
  - **Password Redaction**: `UIA_IsPasswordPropertyId` and `ES_PASSWORD` rects are black-boxed (`#000000`) in the staging buffer *before* JPEG encoding, and value properties are replaced with `"[REDACTED]"`.
  - **UAC & Lock Screen Awareness**: `DXGI_ERROR_ACCESS_LOST` cleanly pauses capture on Secure Desktop boundaries.
  - **4-Tier Risk Gate (Tier 0–3)**: Evaluates every planned action in `zerodrag-core` before any input is injected; Tier 2/3 actions (shells, installers, file deletes, credential paths, messaging/payments) require explicit out-of-band confirmation.

---

## Architecture

<p align="center">
  <img src="assets/zerodrag-pipeline.svg" alt="ZeroDrag execution pipeline: Voice/Text to Local Fast-Path to SafetyGate to Windows Native executor with automatic Gemini/BYOK fallback" width="100%" />
</p>

ZeroDrag runs as a single process (`zerodrag.exe`) organized into a clean, 6-crate Cargo workspace:

```mermaid
flowchart TB
    App["zerodrag-app\nSystem Tray, Shell, Channels & Embedded Prompts"]

    subgraph UI["zerodrag-ui"]
        Shell["GPUI / Direct2D Workspace & Compact HUD"]
    end

    subgraph Core["zerodrag-core (OS-Independent)"]
        Loop["Agent Loop (tokio::select! + CancellationToken)"]
        Gate["4-Tier Risk Classifier & SafetyGate"]
    end

    subgraph LLM["zerodrag-llm"]
        Router["Multi-Provider Router & Realtime Sessions"]
    end

    subgraph Win["zerodrag-win (Win32 / WinRT / DirectComposition)"]
        Cap["DXGI / WGC Capture + IsPassword Redactor"]
        Audio["WASAPI + rubato + Silero VAD"]
        Exec["IUIAutomation (STA) + Paced SendInput"]
        Hooks["WH_KEYBOARD_LL / WH_MOUSE_LL Kill Switch"]
        Vault["ByokVault (Windows DPAPI)"]
    end

    Test["zerodrag-test-fixture\nDeterministic Win32 App for CI"]

    App --> UI
    App --> Core
    App --> LLM
    App --> Win
    Cap -->|"Arc<Bytes> (zero-copy)"| Loop
    Audio -->|"VAD Utterances / PCM16"| Loop
    Loop --> Gate
    Gate -->|"Tier 2/3 Confirm"| Shell
    Gate -->|"Validated DSL Action"| Exec
    Hooks -->|"Double-Esc / Takeover"| Loop
    Loop <-->|"Streaming SSE / WS"| Router
    Vault -.->|"SecretString"| Router
    Test -.->|"CI UIA & Redaction Tests"| Win
```

| Crate | Responsibility |
| :--- | :--- |
| [`zerodrag-app`](crates/zerodrag-app) | Single-binary entrypoint, system tray, channel wiring, `CancellationToken`, and embedded system prompts. |
| [`zerodrag-core`](crates/zerodrag-core) | OS-independent action DSL, 4-tier Risk Classifier, `SafetyGate`, core traits, and the main agent loop. |
| [`zerodrag-llm`](crates/zerodrag-llm) | `ModelProvider` and `RealtimeSession` adapters, retry/circuit-breaker logic, and auth-stripping log sanitizer. |
| [`zerodrag-win`](crates/zerodrag-win) | DXGI/WGC capture, `IsPassword` redactor, Direct2D/DirectComposition HUD, UIA, `SendInput`, LL hooks, WASAPI, and DPAPI vault. |
| [`zerodrag-ui`](crates/zerodrag-ui) | Native UI layer (`gpui` + Windows Direct2D/DirectComposition integration). |
| [`zerodrag-test-fixture`](crates/zerodrag-test-fixture) | Deterministic Win32 test application for CI verification of UIA targeting, `SendInput`, and password redaction. |

For a deep dive into the engineering decisions, see [ARCHITECTURE.md](ARCHITECTURE.md).

---

## Supported Model Providers & BYOK Vault

API keys are stored exclusively in **Windows Credential Manager (DPAPI)** using `secrecy` and `zeroize`—never written in plaintext to disk, never logged, and never sent back to the UI after saving.

| Provider | Adapter | Capabilities & Notes |
| :--- | :--- | :--- |
| **Google Gemini** *(Recommended)* | Gemini SSE + Live WS | `streamGenerateContent?alt=sse` and `BidiGenerateContent` Multimodal Live WebSocket with native voice transcription. |
| **OpenAI** | OpenAI-Compatible | Responses API and Realtime WebSocket. |
| **Anthropic** | Anthropic Messages | Messages API with Computer Use support. |
| **DeepSeek** | OpenAI-Compatible | Preserves `reasoning_content` across multi-turn history for `deepseek-reasoner`. |
| **Qwen** | OpenAI-Compatible | Supports DashScope Mainland (`dashscope.aliyuncs.com`) and International (`dashscope-intl.aliyuncs.com`) endpoints. |
| **GLM** | OpenAI-Compatible | Supports Zhipu endpoints (`open.bigmodel.cn` / `api.z.ai`). |
| **Kimi** | OpenAI-Compatible | Supports Moonshot endpoints (`api.moonshot.ai` / `api.moonshot.cn`). |
| **OpenRouter** | OpenAI-Compatible | Unified gateway for multi-model routing. |
| **Local Models** | OpenAI-Compatible | Works with **Ollama**, **LM Studio**, **vLLM**, and **llama.cpp** custom base URLs. |

### Recommended Gemini Models

| Model | Role | Capabilities & Notes |
| :--- | :--- | :--- |
| **`gemini-3.5-flash-lite`** *(Default)* | REST Planner | Low-latency default model for screen/UIA planning over `streamGenerateContent?alt=sse`. |
| **`gemini-4-live`** | Live Voice + Video | Flagship Multimodal Live (`BidiGenerateContent`) model for real-time audio and screen streaming. |
| **`gemini-live-duplex-1`** | Full-Duplex Dialogue | Conversational full-duplex Live model for natural, interruptible voice interaction. |

---

## Quick Start

### Prerequisites

- **OS:** Windows 11 (x64)
- **Toolchain:** [Rust](https://rustup.rs/) (stable, Edition 2024) with the `x86_64-pc-windows-msvc` target and Visual Studio C++ Build Tools

### Build & Run

```powershell
cargo build --release -p zerodrag-app
.\target\release\zerodrag.exe
```

### Test & Lint

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## MCP Server Mode (`--mcp`)

Run ZeroDrag as a headless stdio [Model Context Protocol](https://modelcontextprotocol.io/) server using newline-delimited JSON-RPC 2.0 (`protocolVersion: "2024-11-05"`):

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

### Exposed Tools (9)

| Tool | Description | Required Args |
| :--- | :--- | :--- |
| `zerodrag_list_windows` | Enumerate visible top-level Windows HWNDs with titles, process names, and bounds. | *(none)* |
| `zerodrag_snapshot_uia` | Capture sanitized UI Automation elements from the foreground window. | *(none)* |
| `zerodrag_fast_action` | Execute a deterministic local command (e.g., `copy`, `scroll down`, `snap left`, `mute`) via fast-path and `SafetyGate` without LLM calls. | `command` |
| `office_read_csv` | Read a local CSV file headlessly (returns headers, up to 200 rows, and `truncated` flag; optional `max_rows`). | `path` |
| `gmail_list_threads` | List Gmail threads for the authenticated Google Workspace account (read-only; optional `max_results`, 1–100). | *(none)* |
| `gmail_get_message` | Get metadata for a Gmail message by ID (read-only). | `message_id` |
| `gmail_create_draft` | Create a Gmail draft (draft-only; never sends email automatically). | `to`, `subject`, `body` |
| `sheets_read_range` | Read cell values from a Google Sheets A1 range. | `spreadsheet_id`, `range` |
| `sheets_update_range` | Update cell values in a Google Sheets A1 range (`USER_ENTERED`). | `spreadsheet_id`, `range`, `values` |

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + 1` | Switch to **Command & Live Perception** workspace |
| `Ctrl + 2` | Switch to **Execution Trace & Logs** |
| `Ctrl + 3` | Switch to **BYOK & Model Router** |
| `Ctrl + 4` | Switch to **Windows & Safety** |
| `Ctrl + 5` | Switch to **Settings** (General, Appearance, Voice, Shortcuts) |
| `Ctrl + H` | Toggle **Compact Persistent HUD** (always-on-top mini bar) |
| `Right Ctrl` *(hold)* | **Push-to-Talk** — record voice directly even when paused |
| `Esc × 2` | **Emergency Kill Switch** — abort active run and release held modifiers |

---

## Configuration

ZeroDrag runs with sensible defaults out of the box and auto-saves changes from the **Settings (`Ctrl+5`)** page to `%APPDATA%\ZeroDrag\config.json` (no rebuild required):

```json
{
  "fast_path_enabled": true,
  "vad_rms_threshold": 0.025,
  "barge_in_speech_ms": 450,
  "post_action_cooldown_ms": 650,
  "max_agent_steps": 20,
  "step_delay_ms": 180,
  "custom_aliases": {
    "my mail": "open Gmail"
  },
  "live_voice_enabled": false,
  "live_model": "gemini-live-duplex-1",
  "auto_startup": false,
  "show_cursor_movement": true
}
```

---

## Community & Contributing

- **Changelog:** See [CHANGELOG.md](CHANGELOG.md) for version history and release highlights.
- **Contributing:** Pull requests, bug reports, and feature proposals are welcome—see [CONTRIBUTING.md](CONTRIBUTING.md) for Windows setup, verification checks, and the cleanroom originality policy.
- **Security:** To report a vulnerability privately or review ZeroDrag's security boundaries, see [SECURITY.md](SECURITY.md).

## License

MIT License — see [LICENSE](LICENSE).
