# ZeroDrag

**Open-source, Windows-native voice-and-screen computer-use agent built in Pure Rust.**

ZeroDrag is a lightweight, single-binary desktop agent for Windows 11. Speak naturally or type commands—ZeroDrag perceives your live screen and UI Automation tree, guides you with non-blocking overlays, or drives mouse and keyboard actions safely across Windows applications and browsers.

## Highlights

- **Pure Rust & Windows-Native:** Built directly on `DXGI Desktop Duplication`, `Windows.Graphics.Capture`, `DirectComposition` / `Direct2D`, `IUIAutomation`, `SendInput`, and `WASAPI`—no Python, WSL, or Docker required.
- **Guide, Dry-Run & Drive Modes:** Preview planned actions in Dry-Run, highlight targets in Guide mode, or execute via semantic UIA element targeting and paced `SendInput` in Drive mode.
- **Compact Persistent HUD (`Ctrl+H`):** Pin ZeroDrag as an always-on-top mini command & voice bar while working in other apps.
- **Defense-in-Depth Safety:** Dedicated-thread `WH_KEYBOARD_LL` double-`Esc` emergency kill switch, physical user-takeover pause, `IsPassword` pixel redaction, UAC Secure Desktop pause, and a 4-tier Risk Gate.
- **Bring Your Own Key (BYOK) & Multi-Provider Router:**
  - Encrypted key storage via **Windows Credential Manager (DPAPI)**—never plaintext on disk.
  - Supports **Google Gemini** (recommended, with native live voice transcription), **OpenAI**, **Anthropic**, **DeepSeek**, **Qwen**, **GLM**, **Kimi**, **OpenRouter**, and local **Ollama / LM Studio / vLLM / llama.cpp** endpoints.

## Build & Run

```powershell
cargo build --release -p zerodrag-app
.\target\release\zerodrag.exe
```

Run the workspace test suite and lints:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Documentation

- [Architecture & Engineering Plan](ARCHITECTURE.md)

## License

MIT License — see [LICENSE](LICENSE).
