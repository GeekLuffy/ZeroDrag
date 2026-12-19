# Changelog

All notable changes to ZeroDrag are documented in this file.

## [1.1.0] - 2026-12-19

### Voice & Control
- Added **Start / Stop** toggle in the titlebar and **Start / Stop ZeroDrag** in the system tray (synced via `zerodrag://voice`). ZeroDrag now starts paused (`voice_enabled = false`) so it never listens to background audio until started.
- Tightened speech-to-text prompt to reject music, singing, lyrics, background chatter, coughs, and unclear/muffled audio instead of guessing words.
- Added opt-in `live_voice_enabled` / `live_model` settings with `inputAudioTranscription` support in `GeminiLiveSession` and automatic REST fallback.

### Reliability & Planner
- Fixed fast-path `ActionCommand::Done` handling inside `runtime.rs` so `"stop"` / `"cancel"` / `"abort"` complete locally instead of hitting `WinInputInjector` and falling back to the cloud planner.
- Added trailing self-exit clause splitting (`split_trailing_quit_self`) so compound goals like `"play ... and then close zerodrag"` finish the primary task and then exit cleanly.
- Updated Spotify planner rules to ignore stale Now Playing tracks and verify both song title and requested artist before completing.
- Added 1-shot self-correcting DSL parse retry with syntax feedback on malformed planner output.

### UI & Design
- Replaced the bottom workspace dock with a sleek frosted pill icon dock featuring active peach indicator dots, hover tooltips, divider, and accented HUD toggle button.

## [1.0.2] - 2026-12-19

### Bluetooth Audio & Voice
- Added a silent `eRender` communications sidecar (`RenderSidecar` with `AudioCategory_Communications` and `AUDCLNT_BUFFERFLAGS_SILENT`) inside `WasapiCapture` so Windows Bluetooth Hands-Free (HFP/SCO) headsets activate their bidirectional mic link immediately on launch without needing another voice app open.
- Set `IAudioClient2::SetClientProperties(AudioCategory_Communications)` on capture streams, added `1s` default-device hot-swap polling (`IMMDevice::GetId()`), and added bounded pure-Rust `AutoGain` so quiet headsets at low Windows input gain still trigger VAD reliably without boosting idle noise.

### Reliability, Safety & UI
- Stripped stray trailing markup tags (e.g. `[/command]`) in `dsl::parse_action_line` so malformed element IDs like `#20[/command]` parse cleanly.
- Added `"stop"` / `"cancel"` / `"abort"` 0-API fast-path (`Done { summary: "Stopped." }`) to halt the current task without closing windows, and added clean self-exit (`is_quit_self_command` → `UiEvent::Quit` → `app.exit(0)`) for `"stop zero drag"`, `"close zero drag"`, `"quit zero drag"`, and `"exit zero drag"` so the window, tray icon, and background process shut down completely.
- Expanded `safe_apps` in `SafetyGate` (`task manager`, `settings`, `control panel`, `brave`, `whatsapp`, `steam`, `snipping tool`, Office apps) so common desktop apps launch directly in `Drive` mode without confirmation popups (privileged shells like `powershell`/`cmd`/`regedit`/`diskpart` remain gated).
- Fixed `.pill-status` overflow into the mode toggle (`min-width: 0; flex-shrink: 1; max-width: 220px`).
- Kept the Dynamic Island hidden whenever the main ZeroDrag window is visible and not minimized so it never overlaps the titlebar.

## [1.0.1] - 2026-12-19

### Voice & Reliability
- Switched WASAPI capture endpoint selection to prefer `eCommunications` (falling back to `eConsole`) so Bluetooth headsets wake their Hands-Free (HFP) mic profile on launch, and added automatic capture stream reconnection on device errors/invalidation.
- Raised VAD `endpoint_silence_ms` from `400ms` to `900ms` and `barge_in_speech_ms` from `380ms` to `450ms` so natural mid-sentence pauses do not fragment voice commands.
- Stopped retrying Gemini HTTP `429` rate-limit errors immediately to avoid burning quota and added user-friendly rate-limit error messages.
- Tightened fast-path `open`/`launch` false-positive guards and added `"open mail app"` routing directly to Gmail.

### Agent Context
- Added 60-second cross-turn previous-action context memory in the runtime with a follow-up grounding rule in the planner so consecutive voice commands can refer to the screen opened by the previous turn.

## [1.0.0] - 2026-12-19

### Core Architecture
- Pure Rust 6-crate Windows 11 workspace (`zerodrag-app`, `zerodrag-core`, `zerodrag-llm`, `zerodrag-win`, `zerodrag-ui`, `zerodrag-test-fixture`) compiling to a single native executable (`zerodrag.exe`) with zero Python, WSL, or Docker dependencies.
- Multi-stage `AgentLoop` with concurrent UIA snapshot + window enumeration (`tokio::join!`), step/foreground-process history (`<recent_steps>` capped to the last 12 entries), compact `+`/`-`/`~` UIA delta snapshots (`<foreground_elements_delta>`), and 2-step oscillation detection.
- Customizable pure-JSON `UserConfig` loaded from `%APPDATA%\ZeroDrag\config.json` with safe defaults (`fast_path_enabled`, `vad_rms_threshold`, `barge_in_speech_ms`, `post_action_cooldown_ms`, `max_agent_steps`, `step_delay_ms`, `custom_aliases`).

### Speed & Local Fast-Path
- Deterministic 0-API local fast-path router (`zerodrag-core::fast_path`) handling app launches, URLs, YouTube searches, Calculator sequences, browser tabs, editing shortcuts, clipboard actions, and compound multi-action sequences (`then`, `, and then `, `, and `, `, `) with automatic seamless fallback to the cloud planner on runtime failure or ambiguity.
- Pooled `GeminiClient` caching with TLS/HTTP reuse, `temperature: 0.0`, `max_output_tokens` caps, 15s timeout, transient-error retry, and automatic `create_interaction` fallback on empty output.
- 1280px bilinear frame downscaling prior to WIC JPEG encoding to cut vision upload payload and visual token latency.
- Post-launch auto-focus and immediate UI event draining before step delays.

### Voice & Safety
- `WASAPI` microphone capture with adaptive `NoiseGateVad`, tuned RMS threshold (`0.025`), sustained barge-in gating (`380ms`), post-action mic cooldown (`650ms`), stale VAD state resets on voice toggle/cooldown, barge-in command capture, and stale PCM frame draining after transcription.
- Deterministic English voice transcription with wrapping quote/fence cleanup (`normalize_transcript`) and short 2-letter command preservation (`"go"`, `"ok"`, `"up"`, `"no"`).
- Defense-in-depth safety: `WH_KEYBOARD_LL` double-`Esc` emergency kill switch, physical user-takeover pause, `IsPassword` black-box pixel redaction before JPEG encoding, Windows Credential Manager (DPAPI) encrypted secret storage, and 4-tier `SafetyGate` risk evaluation.

### Windows Capabilities & Productivity
- Native Windows action verbs: `CloseWindow`, `SetVolume`, `ToggleMute`, `MediaKey`, `WindowSnap`, and risk-gated `RunPowershellSafe`.
- Cursorless background `IUIAutomationInvokePattern::Invoke()` execution for `InvokeElement` plus Tier 2 `PostMessageW` click helper (`pack_lparam`, `post_click_at_screen_point`).
- Reliable foreground activation using exact/largest window matching and `AttachThreadInput` + `BringWindowToTop` + `SetForegroundWindow`.
- 0-API routes for Google Workspace (`Gmail`, `Meet`, `Sheets`, `Docs`, `Slides`, `Drive`), Microsoft Office (`Excel`, `Word`, `PowerPoint`), and subject-aware Gmail compose (`"write email about <topic>"`).

### MCP Server & Model Support
- Stdio JSON-RPC 2.0 MCP server mode (`zerodrag.exe --mcp`) exposing 9 tools: `zerodrag_list_windows`, `zerodrag_snapshot_uia`, `zerodrag_fast_action`, `office_read_csv`, `gmail_list_threads`, `gmail_get_message`, `gmail_create_draft`, `sheets_read_range`, and `sheets_update_range`.
- Draft-only Gmail REST helpers (header-injection guarded, never auto-sending) and Google Sheets read/update REST helpers backed by DPAPI-stored OAuth2 tokens.
- Multi-provider router supporting Google Gemini (including `gemini-3.5-flash-lite`, `gemini-4-live`, and `gemini-live-duplex-1` presets plus full-duplex `GeminiLiveSession` WebSocket client), OpenAI, Anthropic, DeepSeek, Qwen, GLM, Kimi, OpenRouter, and local Ollama/LM Studio/vLLM/`llama.cpp` servers.

### UI, Branding & Community
- Compact centered startup window (`~55%` of monitor, `maximized: false`) with native Tauri minimize/maximize/restore/close controls and default `Drive` mode.
- Sleek compact always-on-top mini HUD (`Ctrl+H`).
- Upgraded Quick Actions (`Gmail`, `Meet`, `Sheets`, `Calculator`, `YouTube`, `Describe Screen`), highlighted latest execution step, thin scrollbars, and refined Dark/Light themes.
- Minimalist geometric vector ZeroDrag logo (`assets/zerodrag-logo.svg`, `assets/zerodrag-mark.svg`, `ui/logo.svg`) with multi-size `icon.ico` (`16`–`256px`) and `build.rs` rerun directives.
- Automated UI regression test suite (`crates/zerodrag-app/tests/ui_regression.rs`).
- Community documentation: `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, and `.github/ISSUE_TEMPLATE/` forms.
