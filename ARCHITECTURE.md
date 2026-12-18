# ZeroDrag Architecture & Windows Implementation Plan

ZeroDrag uses a decoupled **Client–Brain** architecture communicating over a local loopback WebSocket (`ws://127.0.0.1:8765/v1/session`), isolating Windows OS privileges from LLM networking and provider orchestration.

```mermaid
flowchart LR
    subgraph Client["ZeroDrag Windows Client (Rust + WinUI 3)"]
        direction TB
        Cap["Capture & Audio\nWGC / DXGI + WASAPI"]
        Hud["Overlay & Consent UI\nWS_EX_TRANSPARENT + WinUI 3"]
        Exec["Executor & Hooks\nUIA + SendInput + WH_KEYBOARD_LL"]
        Vault["Tray & Key Vault\nWindows Credential Manager"]
    end

    subgraph Bridge["Loopback WebSocket (v1 Protocol)"]
        WS["JSON Envelopes {type, id, session, ts, data}\n+ 13-byte Binary Media Frames"]
    end

    subgraph Brain["ZeroDrag Brain (Python Orchestrator)"]
        direction TB
        Dec["Fast Decision Model\nIntent / Risk / Done?"]
        Plan["Planner Model\n1 Command per Line"]
        Gate["Windows Safety Gate\nShell Rules + confirm.request"]
        Router["Provider Router\nBYOK / Local / CLI OAuth Bridges"]
    end

    Cap -->|Screen + Mic| WS
    WS -->|Commands + Draw| Hud
    WS -->|Validated Actions| Exec
    Exec -->|Input Nack / Takeover| WS
    WS <-->|Session Stream| Dec
    Dec --> Plan --> Gate --> WS
    Plan <--> Router
    Vault -.->|DPAPI / CredRead| Router
```

## 1. Windows Client Layer (Rust + WinUI 3)

| Module | Responsibility | Windows APIs |
| :--- | :--- | :--- |
| **Screen Capture** | Low-latency full-screen & Private per-app capture | `DXGI Desktop Duplication`, `Windows.Graphics.Capture`, D3D11, WIC JPEG |
| **Voice Input** | Full-duplex microphone streaming & PTT | `WASAPI` |
| **Guide Overlay** | Click-through visual annotations & answer card | `DirectComposition` / `WinUI 3` (`WS_EX_LAYERED \| WS_EX_TRANSPARENT`) |
| **Executor** | Semantic UI control & hardware-level input | `IUIAutomation` (with `IsPassword` redaction) + `SendInput` |
| **Safety Hooks** | Instant double-`Esc` halt & user takeover detection | `WH_KEYBOARD_LL` + `WH_MOUSE_LL` on a dedicated thread |
| **Key Vault & Tray** | System tray, onboarding, encrypted API keys | `Windows Credential Manager` (`CredWriteW` / DPAPI) |

## 2. Multi-Provider Auth & Model Routing

- **BYOK (Primary):** API keys stored in Windows Credential Manager; unified adapters for OpenAI, Anthropic, Google Gemini, DeepSeek, Qwen (DashScope), GLM (Zhipu), Kimi (Moonshot), OpenRouter, and local Ollama / LM Studio / vLLM.
- **Native Subscription Bridges:** Support official locked-down CLI/OAuth bridges where available (such as `codex login` for ChatGPT plans or official Google OAuth), without scraping consumer web sessions.

## 3. Milestones

1. **Phase 1 — Core Shell & Bridge:** System tray app, consent modal (unlocking Drive mode safely), and loopback WebSocket client.
2. **Phase 2 — Click-Through Overlay:** Implement Guide mode (`WS_EX_TRANSPARENT`) with `IsPassword` exclusion.
3. **Phase 3 — Auth & Distribution:** Windows Credential Manager vault, Chinese + Western model presets, and signed MSIX / `winget` packaging.
