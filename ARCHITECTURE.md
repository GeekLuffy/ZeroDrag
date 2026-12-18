# ZeroDrag Architecture

ZeroDrag is a **100% pure-Rust, single-binary Windows-native** voice-and-screen computer-use agent. Everything runs in one process (`zerodrag.exe`) connected by bounded in-process `tokio::sync::mpsc` channels and guarded by strict trait boundaries—eliminating child-process orchestration, local socket serialization, and multi-runtime packaging overhead.

```mermaid
flowchart LR
    subgraph Win["zerodrag-win (Win32 / WinRT / DirectComposition)"]
        direction TB
        Cap["Capture & Redact\nDXGI / WGC + IsPassword Black-Box"]
        Audio["Audio & VAD\nWASAPI (cpal) + rubato + Silero VAD"]
        Hud["Click-Through HUD\nDirect2D / DirectComposition + WM_NCHITTEST"]
        Exec["Executor\nIUIAutomation (STA) + Paced SendInput"]
        Hooks["Safety Hooks\nWH_KEYBOARD_LL / WH_MOUSE_LL"]
        Vault["ByokVault\nWindows Credential Manager (DPAPI)"]
    end

    subgraph Core["zerodrag-core (OS-Independent)"]
        direction TB
        Loop["Agent Loop\ntokio::select! + CancellationToken"]
        Gate["Safety Gate & Risk Classifier\nTier 0–3 + Confirm Modal"]
    end

    subgraph LLM["zerodrag-llm (Multi-Provider)"]
        direction TB
        Router["ModelProvider Router\nFast Decision + Planner + Realtime"]
    end

    Cap -->|"Arc&lt;Bytes&gt; (zero-copy)"| Loop
    Audio -->|"VAD Utterances / PCM16"| Loop
    Loop --> Gate
    Gate -->|"Tier 2/3 Confirm"| Hud
    Gate -->|"Validated DSL Action"| Exec
    Hooks -->|"Double-Esc / Takeover"| Loop
    Loop <-->|"Streaming SSE / WS"| Router
    Vault -.->|"SecretString"| Router
```

---

## 1. Cargo Workspace Structure

```text
zerodrag/
├── crates/
│   ├── zerodrag-core/          # Protocol/action DSL, Risk Classifier, SafetyGate, core traits, agent loop
│   ├── zerodrag-llm/           # ModelProvider + RealtimeSession adapters, retry/circuit-breaker, log sanitizer
│   ├── zerodrag-win/           # DXGI/WGC, IsPassword redactor, Direct2D HUD, UIA, SendInput, LL hooks, WASAPI, DPAPI
│   ├── zerodrag-app/           # System tray binary wiring channels, CancellationToken, and embedded prompts
│   └── zerodrag-test-fixture/  # Deterministic Win32 app for CI UIA, SendInput, and redaction verification
├── prompts/                    # Plain-text system prompts (embedded via include_str! in release)
├── .github/workflows/          # ci.yml (windows-latest) + release.yml (MSIX / winget)
├── ARCHITECTURE.md
├── CONTRIBUTING.md
├── SECURITY.md
└── LICENSE
```

---

## 2. Windows-Native Layer (`zerodrag-win`)

All Windows bindings pin a single unified `windows` crate version across the workspace to prevent COM/`IUnknown` ABI mismatches, and `main()` calls `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)` before any window, D3D device, or UIA initialization.

| Subsystem | Primary Windows APIs & Crates | Key Engineering Decisions |
| :--- | :--- | :--- |
| **Screen Capture** | `DXGI Desktop Duplication` (`IDXGIOutputDuplication`), `Windows.Graphics.Capture` (window-scoped fallback), `IWICBitmapEncoder` / `turbojpeg` | Zero-copy GPU texture acquisition with `GetFrameDirtyRects` change-gating; `DXGI_ERROR_ACCESS_LOST` triggers clean pause on UAC Secure Desktop / lock screen. |
| **Password Redaction** | `IUIAutomation` (`UIA_IsPasswordPropertyId`) + `ES_PASSWORD` | Matching rects (inflated 4px) are filled with `#000000` in the staging buffer **before** JPEG encoding; `Value` properties are replaced with `"[REDACTED]"`. |
| **Click-Through HUD** | Native Win32 `WS_POPUP` + `DirectComposition` + `Direct2D` (`DXGI_ALPHA_MODE_PREMULTIPLIED`) | Uses `WS_EX_LAYERED \| WS_EX_TOPMOST \| WS_EX_TOOLWINDOW \| WS_EX_NOACTIVATE \| WS_EX_NOREDIRECTIONBITMAP` and `WDA_EXCLUDEFROMCAPTURE`. `WM_NCHITTEST` returns `HTCLIENT` only over Stop/Confirm buttons and `HTTRANSPARENT` everywhere else. |
| **Input & UIA** | `IUIAutomation` (dedicated STA thread, `IUIAutomationCacheRequest`) + `SendInput` (`KEYEVENTF_UNICODE`, `VkKeyScanExW`) | Prefers semantic UIA patterns (`InvokePattern`, `ValuePattern`) before coordinate clicks; paces `SendInput` batches and stamps `dwExtraInfo = 0x5A445247`. Detects UIPI elevation boundaries cleanly. |
| **Safety Hooks** | `WH_KEYBOARD_LL` & `WH_MOUSE_LL` on a dedicated hook thread | Lock-free channel push only (respecting `LowLevelHooksTimeout`). Two physical `VK_ESCAPE` presses within 400 ms trip `ABORT_FLAG: AtomicBool` and release all held modifiers; physical user input triggers immediate takeover pause. |
| **Audio & VAD** | `WASAPI` (`cpal`) + `rubato` (16 kHz mono) + `ort` (Silero VAD) + `whisper-rs` / cloud STT | Lock-free ring buffer from audio callback; Silero VAD gates silence so only active speech is transcribed or streamed. |
| **Credential Vault** | `CredWriteW` / `CredReadW` / `CryptProtectData` (DPAPI) + `secrecy` / `zeroize` | Zero plaintext keys on disk; RAII `Drop` guard around `CredFree`; tracing sanitizer strips all auth headers and `?key=` params. |

---

## 3. Multi-Provider Router (`zerodrag-llm`)

Three adapter families cover all target providers behind one `ModelProvider` trait:

1. **OpenAI-Compatible Adapter:** OpenAI (Responses & Realtime WS), DeepSeek (preserving `reasoning_content` across multi-turn history for `deepseek-reasoner`), Qwen (DashScope Mainland `dashscope.aliyuncs.com` & Intl `dashscope-intl.aliyuncs.com`), GLM (Zhipu `open.bigmodel.cn` / `api.z.ai`), Kimi (Moonshot `api.moonshot.ai` / `.cn`), OpenRouter, and local Ollama / LM Studio / vLLM / `llama.cpp`.
2. **Anthropic Adapter:** Messages API + Computer Use beta headers (`x-api-key`, `anthropic-version`).
3. **Google Gemini Adapter:** `streamGenerateContent?alt=sse` (`x-goog-api-key` header) + `BidiGenerateContent` Multimodal Live WebSocket.
4. **Official CLI / OAuth Bridges:** Supports official local CLI/OAuth flows (such as `codex` app-server or Google OAuth/ADC) without scraping consumer web sessions.

---

## 4. Safety Architecture & Execution Modes

- **Modes:** **Guide Mode** (default at launch; `InputInjector` is a no-op, overlays only) → **Dry-Run Mode** (plans and highlights exact target + Risk Tier, awaits step approval) → **Drive Mode** (requires explicit consent and auto-reverts on double-`Esc`, user takeover, or 60s idle).
- **4-Tier Risk Gate:** Evaluated independently in `zerodrag-core` before any `SendInput`:
  - **Tier 0 (Read-Only):** Capture, UIA read, HUD draw.
  - **Tier 1 (Reversible UI):** Focus, scroll, non-destructive clicks/typing.
  - **Tier 2 (State-Changing):** Terminal shells (`powershell`, `cmd`), `winget`/`msiexec`, system settings, file moves → confirm on first occurrence/scope change.
  - **Tier 3 (Critical / Irreversible):** `Shift+Delete`, recursive delete, registry delete, financial/payment actions, sending messages/emails, accessing `.ssh`/`.env`/Credential Manager → always requires out-of-band `Confirm` modal click.
- **Prompt Injection Defense:** Screen text and UIA trees are delimited as untrusted data; the planner emits only a constrained 1-command-per-line DSL (never arbitrary code execution).

---

## 5. Phased Milestones & Verification

1. **`v0.1` — Safe Guide & Basic Drive:** Cargo workspace, `ByokVault` DPAPI, DXGI/WGC capture + `IsPassword` redaction, `DirectComposition` click-through HUD, Push-to-Talk (`WASAPI` + Silero VAD), `IUIAutomation` + `SendInput` Drive mode, double-`Esc` hook, and `windows-latest` CI with `zerodrag-test-fixture`.
2. **`v0.2` — Multi-Monitor, Full-Duplex Voice & Local Presets:** Per-monitor DPI coordinate mapping, Realtime/Live barge-in, app capture exclusion list, and local JSONL redacted session replay.
3. **`v1.0` — Production Release:** Signed MSIX installer, `winget` manifest, interactive desktop release smoke suite, and user-approved workflow pinboard.
