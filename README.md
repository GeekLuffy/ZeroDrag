# ZeroDrag

**Open-source, Windows-native voice-and-screen computer-use agent.**

ZeroDrag is a Windows-first, frictionless voice-and-screen desktop AI agent. Speak naturally or type commands—ZeroDrag watches your screen in real time, guides you with click-through visual overlays, or drives your mouse and keyboard safely across Windows applications.

## Planned Highlights

- **Windows-Native Core (No WSL Required):** Built with Rust + WinUI 3 (`Windows.Graphics.Capture`, DXGI Desktop Duplication, `IUIAutomation`, `SendInput`, WASAPI, and `WS_EX_TRANSPARENT` overlays).
- **Guide & Drive Modes:** Draw non-blocking visual pointers/annotations over apps in Guide mode, or execute actions with semantic UIA targeting and paced `SendInput` in Drive mode.
- **Safety First:** Global `WH_KEYBOARD_LL` double-`Esc` emergency kill switch, dry-run preview mode, `IsPassword` redaction, and explicit confirmation prompts for sensitive actions.
- **Bring Your Own Key (BYOK) & Multi-Model:**
  - Encrypted local key storage via **Windows Credential Manager (DPAPI)**.
  - Support for **OpenAI**, **Anthropic (Claude)**, **Google Gemini**, **DeepSeek**, **Qwen (DashScope)**, **GLM (Zhipu)**, **Kimi (Moonshot)**, **OpenRouter**, and local models (**Ollama**, **LM Studio**, **vLLM**).
  - Official CLI/OAuth bridges (such as `codex login` for ChatGPT plans) where supported.

## Documentation

- [Architecture & Windows Implementation Plan](ARCHITECTURE.md)

## License

MIT License — see [LICENSE](LICENSE).
