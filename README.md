# ZeroDrag

**Open-source, Windows-native voice-and-screen computer-use agent.**

ZeroDrag is a single-binary Rust desktop agent for Windows. Speak naturally or type commands—ZeroDrag watches your screen in real time, guides you with non-blocking click-through overlays, or drives your mouse and keyboard safely across Windows applications.

## Core Capabilities

- **100% Pure Rust & Windows-Native:** Single-binary architecture (`DXGI Desktop Duplication`, `Windows.Graphics.Capture`, `DirectComposition` / `Direct2D`, `IUIAutomation`, `SendInput`, `WASAPI`, and `Silero VAD`) with zero WSL, Docker, or Python runtime dependencies.
- **Guide, Dry-Run & Drive Modes:** Draw click-through visual pointers and answer cards in Guide mode, preview planned steps in Dry-Run mode, or execute actions via semantic UIA targeting and paced `SendInput` in Drive mode.
- **Defense-in-Depth Safety:** Dedicated-thread `WH_KEYBOARD_LL` double-`Esc` emergency kill switch, automatic user-takeover pause, `IsPassword` black-box pixel redaction, UAC Secure Desktop pause, and a 4-tier Risk Gate for destructive or external actions.
- **Bring Your Own Key (BYOK) & Multi-Model:**
  - Encrypted local key storage via **Windows Credential Manager (DPAPI)**—never plaintext on disk.
  - Unified router for **OpenAI**, **Anthropic**, **Google Gemini**, **DeepSeek**, **Qwen**, **GLM**, **Kimi**, **OpenRouter**, and local **Ollama / LM Studio / vLLM / llama.cpp** servers, plus official CLI/OAuth bridges where supported.

## Documentation

- [Architecture & Engineering Plan](ARCHITECTURE.md)

## License

MIT License — see [LICENSE](LICENSE).
