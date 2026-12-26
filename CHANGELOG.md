# Changelog

All notable changes to ZeroDrag are documented in this file.

## [1.5.1] - 2026-12-27

### Dynamic Island & Push-to-Talk Fixes
- **Stuck "Listening..." Recovery**: Added `SafetyHookState::ptt_seen_by_audio` handshake between the `zerodrag-ptt-watch` thread and the audio loop so brief first-time `Right Ctrl` taps (or cold audio starts) immediately clear the Dynamic Island back to `Ready` / `Listening...` on release.
- **Stale Hook Key Recovery**: Reconciled `ptt_held` against `GetAsyncKeyState(VK_RCONTROL)` after 4 consecutive 25 ms polls (`100 ms`) to recover automatically if a `WM_KEYUP` is ever dropped during window close/hide/focus shifts.
- **Ultra-Small Mini & Tighter Compact Sizes**: Added a **Mini** (`212 × 34` window, `25px` pill) Dynamic Island size option with micro wave bars (`waveBarMini`) and tightened **Compact** (`296 × 42` window, `32px` pill).

### Onboarding, BYOK & Command Center UX
- **Fixed Onboarding API Key Saving**: Fixed parameter mismatch in `ui/app.js` where onboarding passed `apiKey` instead of `key` to `save_provider_key`.
- **Expanded Onboarding Setup & Help Entry**: Added `Help` button (`#commandHelpBtn`) right in the Command Center top bar to reopen setup, API keys, and the 30s tour anytime; expanded onboarding provider list to include DeepSeek, Qwen, GLM, Kimi, LM Studio, and vLLM; added clear error/success status styling and explicit first-run visibility handling in `restorePrefs()`.
- **HTTPS-Allowlisted "Get API Key" Links**: Added `provider_key_url` and `open_provider_url` backed by a strict static HTTPS allowlist, exposing one-click **Get API key ↗** / local download links directly in both **Onboarding** and **BYOK (`Ctrl+3`)**.

## [1.5.0] - 2026-12-26

### Speed, Streaming & Execution Engine
- **Adaptive Text-First UIA Planning & On-Demand `look`**: Planner starts with a compact, sanitized foreground UIA tree (`[SCREEN_MODE: TEXT-FIRST]`) instead of attaching a full JPEG screenshot on every step, surfacing newly appeared same-window controls first with `[NEW]` and capturing a frame only when the model emits `look`.
- **Mid-Stream SSE Line-by-Line Execution & Live UI Streaming**: `PlannerBackend::start_plan_stream` executes safe action lines as SSE newlines arrive instead of waiting for full-response completion, while `runtime.rs` streams `Status`, `PlannedAction`, `ExecutedAction`, `Error`, and `Aborted` events live to the UI mid-step (`AgentEvent` channel raised to `128`).
- **Zero-LLM Local Verification Predicates**: Added `expect_window`, `expect_text`, `expect_gone`, and ROI-diff/UIA-diff `expect_change` so multi-step plans verify outcomes locally without an extra LLM round-trip (with excluded-app and password-oracle protection).
- **Zero-Alloc DXGI & Single-RPC UIA Bounds**: Added reusable `bgra_buf`, `scaled_buf`, and `bgr_buf` scratch buffers on `DxgiState` (eliminating ~6.5 MB/frame heap allocations), replaced uncached `FindAll` + per-match live RPCs with single-RPC `FindAllBuildCache` (`ControlType` + `BoundingRectangle`), filtered offscreen elements (`UIA_IsOffscreenPropertyId`), skipped stale STA bounds requests, distinguished cursor-only `CaptureOutcome::PointerOnly` frames from stalls, and used single-window `foreground_window_info()` for fast-path exclusion checks.
- **Job-Object-Supervised UIA Subprocess**: Isolated Windows UIA snapshots in `zerodrag.exe --uia-worker` attached to a Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) with a `1100 ms` timeout and automatic restart so unresponsive third-party COM trees never deadlock the main loop.

### Local LLMs, Slow Rigs & Token Accounting
- **Configurable Idle-Resetting LLM Timeout**: Replaced hardcoded `10 s` planner and `60 s` total HTTP timeouts with `llm_timeout_secs` in **Settings → General** (`0` = auto: `30 s` cloud / `180 s` local/loopback; custom `10..=3600 s`, takes effect immediately). Both `reqwest::Client::read_timeout` and stream loops reset on every incoming `ContentDelta` or `ReasoningDelta`, and local timeouts no longer pile duplicate retry prompts onto a busy GPU.
- **Exact Usage Accounting & Resilience**: Added per-stream usage capture for Anthropic (`input_tokens`, `cache_read_input_tokens`, `output_tokens`), OpenAI-compatible providers (`stream_options.include_usage` gated to supported providers), and Gemini (per-stream handles); terminated SSE immediately on inline error frames, bypassed proxies on loopback endpoints, raised recovery `max_tokens` (`256 → 1024`), and added `GUIDE_BROWSER` hints.

### Security & Safety Hardening
- **Expanded Guards & Abort Recovery**: Added release-where-pressed recovery for aborted mouse presses/drags, `WDA_EXCLUDEFROMCAPTURE` read-back verification (`GetWindowDisplayAffinity`) auto-hiding Dynamic Island on virtual/RDP adapters, fail-closed `verify_foreground_not_changed()` (including between `Click` and `Type` in `TypeElement`), trusted install-path checks (`is_trusted_install_path`) for `Tier1Low` `safe_apps`, refined `is_irreversible_control` matching, order-independent `Press` combos, `wait` clamped to `30 s`, abort-aware `step_delay_ms`, and strict fail-closed `password_rects` redaction.

### Theme Studio, Dynamic Island 2.0 & Docs
- **6 Themes + System, 8 Accents + Custom Hex Picker & Surface Controls**: Added `System` (live OS sync), `Midnight`, `Porcelain`, `OLED Black`, `Slate`, and `Warm Paper`; 8 AA-tuned accent swatches (`Default`, `Blue`, `Amber`, `Emerald`, `Violet`, `Rose`, `Cyan`, `Teal`) + custom `#hex` color picker with automatic contrast ink; `System` / `Clean Sans` / `Mono` fonts; `Rounded` / `Sharp` / `Soft` corner radius; and `Floating` / `Compact Pill` / `Hidden` dock styles.
- **Dynamic Island 2.0**: Syncs live with active theme, accent, font, radius, and reduced motion; adds animated accent thinking shimmer, configurable position (`Top Center`, `Top Right`, `Bottom`, `Off`), and `Standard` / `Compact` sizing.
- **MCP Setup Guide & Reorganized README**: Added `docs/mcp.md` for Claude Desktop, Cursor, and VS Code (closes #17) and reorganized `README.md`.

## [1.4.1] - 2026-12-25

### Security & Safety Hardening
- **Shared Abort & Post-Plan TOCTOU Guards**: Wired `SafetyHookState::aborted` directly into `AgentLoop::abort_flag`, halted immediately on physical takeover, guarded post-plan foreground/excluded-rect changes, and enforced live excluded-window masks on coordinate clicks, element clicks, `FocusWindow`/`CloseWindow`, `InvokeElement`, local fast-paths, and MCP `zerodrag_fast_action`.
- **Stricter Escalation & Irreversible Action Protection**: Escalated irreversible controls (`Send`, `Pay`, `Buy`, `Checkout`, `Purchase`, `Delete`, `Transfer`) on both `ClickElement` and raw coordinate clicks, plus `win+r`, `win+x`, `ctrl+shift+esc`, `win+v`, multiline/`{enter}` typing, shell/LOLBin typed payloads (`cmd /c`, `pwsh`, `powershell`, `certutil`, `bitsadmin`, `bash -c`, `sh -c`), destructive `ClipboardWrite`, and Linux `.desktop`/terminal launchers.
- **Privacy & Disk Hygiene**: Enumerated titleless visible windows by `process_name` so excluded popups stay masked, skipped password fields and substring-matched irreversible controls in `invoke_foreground_element_by_name`, scrubbed secrets in disk logs (`redact_for_log`) with `0o600` permissions on Linux, and required `succeeded &&` before honoring trailing `quit_after`.

### Speed, Latency & Expanded Local Fast-Paths
- **Faster Execution**: Batched Unicode `SendInput` (32 UTF-16 units/call), tuned WIC JPEG `ImageQuality = 0.68`, tightened smooth cursor (`6×8ms`) and `LaunchApp` foreground polling (`40ms`), and lowered default VAD `endpoint_silence_ms` (`850ms` → `550ms`).
- **Broadened Local 0-API Fast-Paths**: Added browser zoom (`zoom in/out`, `reset zoom`), browser navigation (`new incognito`, `new window`, `browser history`, `browser downloads`, `bookmark this page`, `show bookmarks`, `tab 1`–`tab 8`), window/utility shortcuts (`close window`, `previous app`, `new/close virtual desktop`, `print page`, `save as`, `rename`, `emoji picker`), user folders (`open downloads/documents/desktop/pictures/videos/music` via `SHGetKnownFolderPath` for OneDrive/Known Folder Move support), Gmail views/compose (`open sent mail`, `open drafts`, `open starred emails`, `open unread emails`, `compose email to <addr>`), and an instant `<1 ms` local math & percentage evaluator (`what is 15% of 240?`, `24 * 18`).

### Coding Agents, Gmail, Dynamic Island & Onboarding
- **Coding Agents & Gmail Workflows**: Added `antigravity` and `codex` app resolver paths + `Tier1Low` whitelisting for GUI coding IDEs (`antigravity`, `cursor`, `windsurf`, `claude`, `codex`), upgraded `GUIDE_CODING_IDES` for slight prompt refinement and reliable `clipboard_write` + paste submission (including `"prompt this..."`), and upgraded `GUIDE_GMAIL` for thread search, scrolling to `Reply`/`Reply all`/`Forward`, `Message Body` paste, and always stopping before clicking `Send`.
- **Dynamic Island, PTT & Onboarding Fixes**: Fixed Dynamic Island to appear while the main window is open, stay hidden on startup, animate smoothly with spring transitions, and trigger reliably via instant `zerodrag-ptt-watch` + `GetAsyncKeyState(VK_RCONTROL)` fallback; added inline Provider/API key setup in the Welcome modal, fixed `760×480` onboarding clipping and Spotlight tour clamping, fixed Windows `zerodrag connect antigravity` config path and UTF-8 BOM preservation, and added Linux `capture.rs` stall progress fallback.

### Packaging & SEO
- **Linux Headless MCP Improvements (#24, @jaykannan)**: Added `ZERODRAG_MCP_MODE` env var and `mcp_mode` config option (`drive`/`background`/`guide`), `(0, 0)` AT-SPI extent tolerance for non-password controls in headless/Xvfb sessions (preserving fail-closed password bounds), and coordinate-click fast-path phrases (`click X Y`, `click at X Y`, `mouse click X Y`).
- **Expanded Linux Release Artifacts**: Added native Linux `aarch64` builds alongside `x86_64`, `.deb` packages (`amd64` and `arm64`) with desktop entry + icon + runtime dependencies, ARM64 Linux auto-updater support (`zerodrag-linux-aarch64`), and combined `SHA256SUMS.txt`.
- **Website & Repo SEO**: Added `site/robots.txt`, `site/sitemap.xml`, `site/llms.txt`, canonical/OG/Twitter metadata, `SoftwareApplication` + `FAQPage` JSON-LD, and updated `README.md` and `site/index.html` for Windows 11 + Linux (X11/Wayland).

## [1.4.0] - 2026-12-23

### Linux x86_64 Support
- **Full Linux Desktop, CLI & MCP Backends**: Added native Linux x86_64 support across screen capture (X11 MIT-SHM + Pillow fallback + Wayland `grim` for Sway/Hyprland with pre-JPEG password redaction), input automation (`xdotool`, `ydotool`, `wtype`, media/volume), `.desktop` app resolution, AT-SPI2 accessibility & password detection, global `Esc × 2` / `Right Ctrl` / physical `F8` safety hooks, CPAL audio with PipeWire/PulseAudio/ALSA fallbacks, Secret Service (`libsecret`) vault, XDG persistence/autostart, Linux MCP `zerodrag connect` for all 5 clients, and Linux auto-updater asset selection.
- **Ubuntu CI & Dual-Platform Release**: Added `ubuntu-latest` CI (formatting, Clippy, tests, release build, and virtual X11 `xvfb-run` EWMH/capture/redaction smoke test) and dual-platform release packaging (`zerodrag.exe` + `zerodrag-linux-x86_64` + combined `SHA256SUMS.txt`).

### Performance, LLM & Intelligence
- **Smaller Release Binary**: Enabled `opt-level = "s"`, shrinking `zerodrag.exe` from `~7.4 MB` to `~5.5 MB` (`~7.1 MB` on Linux x86_64).
- **Faster Agent & Screen Loop**: Replaced full UIA sorting with priority-based top-K selection (up to 108× faster on dense trees), overlapped foreground UIA + screen capture, enabled bounded multi-action batching (up to 3 actions per planner call), and added instant mid-flight LLM abort (`25 ms` cancellation poll).
- **Smarter Model Routing & Caching**: Added two-slot Fast/Smart model routing with automatic failure escalation, live `/models` picker (`Ctrl+3`) including Ollama/LM Studio/vLLM, Gemini thinking-budget controls (`fast_thinking` + `recovery_thinking`), static `SYSTEM_PROMPT` with Anthropic prompt caching (`cache_control: ephemeral`), 16-slot HTTP client pooling, cached-token cost discounts, and local HTTP 500/415/422/mmproj vision-to-text fallback with 300 s backoff.
- **Expanded Fast-Paths & Coding IDE Control**: Added 30+ Windows 11 Settings & system tool fast-paths, Spotify Quick Search UIA readiness & cold-start polling, coding IDE aliases (`cursor`, `windsurf`, `claude`, `codex`) with `GUIDE_CODING_IDES`, `failed_attempts` memory, and `zerodrag connect` one-command MCP registration (`claude-code`, `codex`, `cursor`, `opencode`, `antigravity`).

### Security, Reliability & Auto-Updater
- **Hardened Security & Input Provenance**: Separated `password_rects` from `excluded_rects` before JPEG encoding, enforced `excluded_apps` text/title privacy, promoted shell execution (`run_ps` / `run_sh`) to `Tier3Critical`, enforced physical `F8` confirmation with 3-way `InputOrigin` provenance, and canonicalized CSV root allowlists for Windows & POSIX paths.
- **Auto-Updater Fix**: Added `release-assets.githubusercontent.com` to `ALLOWED_DOWNLOAD_HOSTS`, stripped UTF-8 BOM in `SHA256SUMS.txt` parsing, and fixed `.old` path handling on relaunch.

### UI & Onboarding
- **Porcelain Light & Midnight Dark Themes**: Refined dark surface ladder with ambient mesh gradients, softened Porcelain light typography and contrast, balanced 40-event Usage timeline colors, added Settings sidebar search, 3-column Local Permissions cards, 2×2 Safety Guards grid, Logs `Overview | Raw Logs` sub-tabs, and a centered frosted-glass Welcome onboarding + 5-step interactive Spotlight UI Tour.

## [1.3.1] - 2026-12-22

### Performance & Fast-Path
- **Spotify Play/Search Fast-Path**: Added deterministic `"play <query> in/on spotify"` and `"search spotify for <query>"` sequence (`launch "Spotify"` -> `focus "Spotify"` -> `press "ctrl+k"` -> `type "<query>{ENTER}"`), cutting Spotify searches from ~43 s / 9 LLM calls to ~1 s local with zero API cost.
- **Broadened Local Fast-Paths & Typo Fixes**: Added Google/web search fast-paths (`google <q>`, `search google for <q>`, `search web for <q>`, `search for <q>`), app typo normalization (`spofity`/`spotfy`/`calc`/`vs code`/`edge`), and stopword guards blocking bogus `launch "and"` / `launch "it"` calls.
- **Lower Latency**: Tightened `PLANNER_TIMEOUT` (`15 s` -> `10 s`), `max_output_tokens` (`256` -> `96`), retry backoff (`200 ms` -> `100 ms`), `TYPE_PACING_MS` (`15 ms` -> `4 ms`), `LaunchApp` focus settle (`300 ms` -> `150 ms`), and added a `1200 ms` wall-clock cap on `uia.snapshot_foreground()`.

### Fixes & UI
- **Spotify Quick Search Playback**: Waits `350 ms` after typing into Spotify Quick Search and presses `shift+enter` (Spotify's play shortcut) instead of immediate `enter`.
- **Voice Queue & Exact Usage Telemetry**: Raises STT queue capacity (`2` -> `4`) and skips non-barge-in continuous speech while driving so stale utterances don't drop or warn; parses real Gemini `usageMetadata` (`promptTokenCount`, `candidatesTokenCount`, `cachedContentTokenCount`) for accurate Usage Ledger totals.
- **Voice Presets, Report Issue & Security Tests**: Adds `Quiet / Normal / Noisy` Voice presets with a collapsible `Advanced timing & sensitivity` accordion, privacy-safe **Report an Issue** buttons (menu, Logs, Settings), and expands UIA password redaction fixture & E2E tests (fixes #16).
- **Normalized Lone `type "{ENTER}"`**: Converts standalone `type "{ENTER}"` into `press "enter"` so it never becomes a silent no-op.
- **Demo Mode & Local Clock**: Fixed `#tryDemoBtn` so it respects the active mode (`Drive` stays `Drive`), and resolved `"what time is it"` / `"what date is it"` locally via Win32 `GetLocalTime`.

## [1.3.0] - 2026-12-22

### Grounding, Performance & Vision
- **Stateless Element Grounding & Fail-Closed Bounds**: Always sends ranked `<foreground_elements>` on every planner step (including when `next_frame` returns `None`), fixes `"Link"` to `"Hyperlink"` interactive ranking in `agent.rs` and `SYSTEM_PROMPT`, adds a downscaled-frame coordinate note when `width > 1280`, matches `control_type` (case-insensitive) in `verify_element_bounds`, and fails closed in `resolve_verified_center` instead of clicking stale coordinates.
- **OpenAI-Compatible Vision & Jitter-Resistant Frame Signatures**: Added `OpenAiCompatClient::complete_line_with_image` using multimodal `image_url` payloads with automatic text-only fallback on HTTP 400 rejection for non-vision local models; switched `AgentLoop` frame-change signatures to HWND + UIA hash + quantized JPEG byte-size buckets so blinking cursors and clock ticks do not bypass loop/done checks.
- **Lower Latency & Pooled Clients**: Runs screen capture concurrently with UIA via `tokio::join!`, pools `AnthropicClient` and `OpenAiCompatClient` instances across steps, splits app-specific guides out of the unconditional `SYSTEM_PROMPT`, routes `invoke_element_by_name` onto a shared persistent UIA STA thread, and logs per-step `TIMING` (`capture_ms`, `uia_ms`, `llm_ms`, `exec_ms`).

### Voice & Audio
- **Live WS Protocol Fixes**: Switched default Live WS `response_modalities` to `["TEXT"]`, added `audioStreamEnd: true` after final PCM16 chunks, preserved sibling `interrupted`/`modelTurn` events alongside `inputTranscription`, avoided silent drops of critical events on full channels, drained stale queued events before each turn, and added overlap-safe `merge_transcript_chunk`.
- **Input Quality & Hot-Reload**: Added ~160 ms listening pre-roll ring buffer, full `reset()` on barge-in `SpeechEnd`, 24-bit PCM WASAPI mix-format decoding, punctuation-trimmed custom alias matching before the noise filter, hot-reloaded `live_voice_enabled` / `live_model`, UI status reset on rejected speech, 30s mic buffer cap, and configurable `endpoint_silence_ms` (`300..=2500`).

### Security & Reliability
- **Hardened Updater**: Enforced strict HTTPS + GitHub host allowlist (`github.com`, `objects.githubusercontent.com`, `github-releases.githubusercontent.com`) including redirects, fail-closed `SHA256SUMS.txt` validation, and a `100 MiB` streaming download cap.
- **Safety Gate, DSL & Approval Pinning**: Raised `CloseWindow` to `Tier2High`, fixed shadowed basename extraction in `LaunchApp`, added word-boundary PowerShell checks for LOLBins and encoded/download-exec patterns (`-enc`, `-encodedcommand`, `iex`, `invoke-expression`, `downloadstring`, `downloadfile`, `frombase64string`) without false positives, unescaped `\"`/`\\` in `dsl::unquote`, and verified `ConfirmTarget` (`hwnd`, `name`, `control_type`, `bounds`) on `approve_pending_action`.
- **Abort Generation & MCP Safety**: Added monotonic `abort_gen` in `SafetyHookState` so queued goals cannot swallow mid-flight aborts; introduced `McpContext` with shared `SafetyHookState`, `HookHandle` in `run_mcp()`, active mode from config, and MCP audit logs.

### Added, UI & Release Automation
- **Routines & Doctor**: Wired `RoutineRecorder` + `config::save_routine` into successful runs, exposed `save_routine`, added an inline "New Routine" form and expandable step preview on `Ctrl+4`, and added a 20-token `stream_generate` API ping (`gemini_ping_status`) to `--doctor`.
- **Logs, Onboarding & Settings**: Added `tail_logs` / `open_log_dir`, race-free `clear_disk_log()`, ms-epoch timestamps, `info`/`abort` filter chips, substring search, Refresh/Open Folder buttons, `app_version` in `BootstrapStateDto`, `voiceEnabled: false` init fix, dynamic onboarding API key checkmark, real `DryRun` `#tryDemoBtn`, Voice Advanced timing controls (`endpoint_silence_ms`, `barge_in_speech_ms`, `post_action_cooldown_ms`, `step_delay_ms`), and Privacy & Rules malformed-line warnings.
- **Packaging & CI**: Enabled NSIS bundling (`bundle.active: true`, `downloadBootstrapper`) in `tauri.conf.json`, added `node --check ui/app.js ui/island.js` to `ci.yml`, and added tag-triggered `.github/workflows/release.yml` to build and publish `zerodrag.exe` + `SHA256SUMS.txt`.

## [1.2.3] - 2026-12-21

### Performance & Build
- **Faster Screen Capture & Redaction**: Cached `IWICImagingFactory` per thread, reused DXGI metadata scratch buffers (`move_buf`, `dirty_buf`, `dirty_rects_raw`), switched `downscale_bgra_bilinear` to 8-bit fixed-point integer math, and replaced per-pixel loops in `redact_password_rects` and `mask_outside_rect` with contiguous row slice fills (`capture.rs`).
- **Leaner Default Workspace Builds**: Added `default-members` in `Cargo.toml` to skip unused `crates/zerodrag-ui` (`gpui`) during default builds without deleting files.
- **Cached Log Writer**: Replaced per-line `LOCALAPPDATA` lookup, `create_dir_all`, and file open in `append_log` with a cached `BufWriter` flushed on each write (`runtime.rs`).

### Added
- **Expanded Local Fast-Path Commands** *(thanks to [@vidde7](https://github.com/vidde7) in [#18](https://github.com/GeekLuffy/ZeroDrag/pull/18))*: Added 9 Windows Settings deep links (`storagesense`, `notifications`, `privacy`, `dateandtime`, `personalization`, `defaultapps`, `network-vpn`, `printers`, `about`), browser & Windows shortcuts (`ctrl+shift+t`, `ctrl+shift+r`, `f11`, `pageup`/`pagedown`, `win+tab`, `win+a`), media/snap phrasing variants, and unit tests.

### Fixes & Security
- **Action-ID Pinned Approvals**: Replaced raw `Option<String>` `pending_action` with `PendingAction { id, line }` and `next_action_id` across Rust, main UI, and Dynamic Island so stale Allow/Deny clicks never execute a newer action; tray Stop now clears pending actions and emits `"Action cancelled."`.
- **MCP & Workspace Hardening**: Wrapped blocking `enumerate_visible_windows` and `office_read_csv` calls in `spawn_blocking`, logged MCP stdio read errors, switched `sheets_update_range` from `USER_ENTERED` to `RAW` (preventing formula injection), added RFC 4180 multi-line quoted CSV parsing, and RFC 2047 Base64-encoded non-ASCII Gmail draft subjects.
- **LLM SSE & Live WS Fixes**: Surfaced in-stream HTTP 200 SSE `error` objects in `gemini.rs` and `openai_compat.rs`, and preserved `turnComplete` when paired with `inputTranscription` / `interimInputTranscription` in `parse_live_server_event`.

## [1.2.2] - 2026-12-20

### Performance & Reliability
- **Duplicate-Download & Repeat Guard**: Hardened `AgentLoop` consecutive-repeat cap so non-exempt commands (`press`, `click`, `invoke`, `open_url`) cannot spam even when animations change frame bytes; added browser-download completion rule in `SYSTEM_PROMPT`; lowered default `step_delay_ms` (`180 ms` -> `80 ms`).
- **UIA Targeting Fix**: Fixed `verify_element_bounds` duplicate-name mismatch (e.g., multiple Spotify `"Play"` buttons) using `FindAll` + closest-bounds matching and corrected returned rects to `[left, top, right, bottom]`.
- **Voice Pipeline Hardening**: Raised `endpoint_silence_ms` (`550 ms` -> `850 ms`), stopped premature commits on `EarlySignal::StartEarly`, decoupled STT into a dedicated bounded background worker, added stateful fractional-phase audio resampling, safe default-device reopening (open new before stopping old), `LIVE_SETUP_TIMEOUT` error + `disconnect()` on `LIVE_TRANSCRIPT_TIMEOUT`, incremental `InputTranscription` accumulation, unpaired `*` fix, and trailing-punctuation `"no_speech"` handling.
- **Task Execution & Safety Fixes**: Checked `is_foreground` before `CloseWindow` `Alt+F4`, verified `SendInput` for trailing Enter, switched background clicks to `ScreenToClient`, fixed COM ref leak in `set_system_volume_percent`, moved `"pause spotify"` to `PlayPause`, guarded fast-paths against `" and "` multi-step clauses, tracked `last_fg_hwnd` for window deltas, preserved password redaction on UIA snapshot errors, gated oscillation on unchanged frame, and added `250 ms` sleep on `secure_desktop_active`.
- **LLM, Workspace & Vault Hardening**: Added `10s` connect / `60s` request / `15s` WebSocket timeouts across all 3 LLM clients, `.no_proxy()` for loopback providers, raw-byte UTF-8 SSE line buffering, Anthropic EOF tail error forwarding, non-blocking `in_tx.try_send` in `GeminiLiveSession`, `.csv` extension + `2 MiB` cap + BOM stripping in `office_read_csv`, shared `OnceLock<reqwest::Client>`, `spawn_blocking` + spawn-error handling in `doctor.rs`, `write_volatile` secret zeroing in `vault.rs`, atomic `config.json` / `routines.json` writes, persist-before-mutate `save_user_config`, async `open_release_url`, exact `SHA256SUMS.txt` filename match, explicit updater rollback errors, pre-release skip in `parse_semver`, and basename shell matching.
- **Build & Binary Optimization**: Narrowed `tokio` workspace features (dropping `"full"`), removed unused `tracing` dep from `zerodrag-app`, enabled `lto = true` and `panic = "abort"` in `[profile.release]`, and expanded `ui_regression.rs` coverage.

### UI & Appearance Fixes
- **Cursor / Background Mutual Exclusion**: Made `Show cursor movement` and `Background mode` mutually exclusive in UI and config normalization, short-circuited cursor glide within `2 px`, and aborted glide on `SendInput == 0`.
- **UI Scale, Transparency & Density**: Switched UI Scale to CSS `zoom`, enabled true window transparency (`"transparent": true`) with `color-mix` surface alpha instead of fading text, and added full `[data-density="compact"]` overrides across all pages including Settings.
- **Theme, Contrast & Polish**: Fixed Start button blackish hover, replaced hardcoded peach/blue overrides with `--accent-primary` / `--accent-primary-ink` tokens and AA-contrast swatches, moved dock and `#updateToast` outside `.os-shell` zoom, hid `#updateToast` in Compact HUD mode, hid `#approvalCard` on `error`/`aborted`, fixed `copyLogsBtn` rapid-click timer, replaced toast tag regex with `currentUpdateTag`, wrapped bare `invoke()` calls in `try/catch`, exited HUD on `Ctrl+1..5`, raised dark `--text-muted` to `#8b8b90`, added light-mode `.badge` / `.provider-item:hover` / `.settings-nav-item.active` overrides, fixed dark `.pill-voice.active .voice-dot`, and made `island.js` `Allow` retry-safe.

## [1.2.1] - 2026-12-20

### Added
- **Local Permissions Selector (`Request Review | Auto | Turbo`)**: Added atomic `PermissionMode` policy in `SafetyGate` and a radio selector in Settings → General (`Guide` always blocks, `Dry-Run` always previews/confirms, `Turbo` bypasses confirmations while keeping kill switch, privacy masking, user takeover, and loop guards active).
- **Inline Dynamic Island Approvals**: Added **Allow / Deny** pill buttons to the always-on-top Dynamic Island (`420px` wide) with a 500 ms accidental-click settle guard on **Allow**, hover tooltip with risk tier and reason, and two-way sync with the main window approval card.
- **Bottom-Right Update Toast & Changelog**: Added a floating `#updateToast` popup above the dock displaying GitHub release notes, **Update now** (SHA-256 verified in-place install), **Changelog** link, per-tag dismiss, and post-update restart notice.
- **Wave 1 Quick Wins**: Wired `routines.json` persistence with `list_routines` / `delete_routine` / `run_routine` and a Saved Routines list (`Ctrl+4`); added native Core Audio `IAudioEndpointVolume` volume control and direct STA `FindFirst` UIA bounds lookup; added hot-reload settings per goal; added streaming in-process `sha2` updater (removing PowerShell `Get-FileHash`); added `--doctor` readiness CLI (`readiness.json`); added zero-key onboarding preview (`See it work first`, clickable `Ctrl+3`, reopenable in Settings); and added a **Privacy & Rules** settings tab (`excluded_apps`, `app_notes`, `custom_aliases`).

### Fixes
- **Accurate Abort Attribution & Esc Repeat Guard**: Added `AbortReason` (`DoubleEsc | StopRequested | BargeIn`) so UI Stop, tray Stop, and voice barge-in no longer falsely log `"double-Esc kill switch"`, and ignored Windows `Esc` key auto-repeat until `WM_KEYUP` / `WM_SYSKEYUP`.
- **Approval Bounds Center Math**: Fixed `approve_pending_action` to compute `[left, top, right, bottom]` midpoint instead of `left + right / 2`, preventing off-target clicks when approving `#ID` actions.
- **Excluded-App & Password Redaction Merging**: Updated `AgentLoop::set_excluded_rects` unconditionally every step and merged `pw_rects + excluded_rects` so closing an excluded app clears stale masks and password rects are never overwritten.
- **Expanded Shell Risk Tiers**: Classified `pwsh`, `wt` / `wt.exe`, `wscript`, `cscript`, and `mshta` as `Tier3Critical` in `LaunchApp`.
- **Core Bug Fixes**: Added Anthropic vision support (`complete_with_image`) with `PLANNER_TIMEOUT`, fixed `Background` mode `effective_mode` routing, synced `abort_flag` before each step, added UI IPC `try/catch` and `aria-label` / `aria-live` accessibility, and defaulted `ui/island.html` to `"Paused"`.

## [1.2.0] - 2026-12-19

### Added
- **Audio & Voice Hardening**: Fixed 20 ms `FrameSlicer`, raised `AutoGain` floor (`0.002 -> 0.004`), steady-noise escape with silence-dip reset, 300 ms `BargeIn` pre-roll buffer, asymmetric `EarlyPauseDetector` (`250 ms` quiet pause, frozen post-speech noise floor EMA), transcript-gated `BargeIn`, `550 ms` hands-free endpointing, `-55 dBFS` silence trimming, and removed the blind `pcm_rx` buffer drain.
- **STT & Live WS Reliability**: `NO_SPEECH` sentinel, non-speech tag stripping, 2-word filler filtering, proper-name spelling guidance, `inputTranscription.finished` defaulting to `false`, `thought: true` filtering in Live `modelTurn`, malformed `toolCall` guards, SSE trailing-line error forwarding, and WS close-code logging.
- **Agent Loop Verification & Fast-Paths**: Frame-hash change tracking (`last_frame_hash`), cross-turn `<feedback>`, recoverable error retries, frame-gated repeat detection, one-shot `done` sanity guard, exact `@cx,cy` UIA click centers, Gmail sender/org search deep-link, idempotent `MediaAction::Stop` (`VK_MEDIA_STOP`), bare-domain URL allowlist + numeric `localhost:<port>` validation, `validate_open_url()`, deictic-only `[Previous action]` gating with 15 s TTL, secret-free routine replay (`routines.rs`), per-app notes, and local follow-up commands.
- **Privacy, Controls & Auto-Update**: Private Capture foreground-window masking, Background mode click routing via `PostMessageW`, visible smooth cursor glide (`18x12 ms`, live config reload), volume/media keys, `ms-settings:` allowlist, and SHA-256 verified in-place self-updates with atomic rollback.
- **Desktop UI Redesign**: Simplified titlebar (`Guide | Dry-Run | Drive`), prominent Command Control Bar (`Start` voice button + `Stop Task`), dismissible 3-step onboarding strip, hover tooltips, Surface Transparency slider (`70%-100%`), UI Scale (`90%`/`100%`/`110%`), 5 Accent Color swatches, polished single-source Light theme, refined Compact HUD alignment, log `Copy` button, and updated model presets.

## [1.1.0] - 2026-12-19

### Added
- **Push-to-Talk (`Right Ctrl`)**: Global low-level hook (`VK_RCONTROL`) records raw PCM16 directly even when continuous listening is paused (`voice_enabled = false`), bypassing VAD background-noise triggers without swallowing keys or tripping user-takeover detection. Releasing after >=100 ms sends the utterance straight to transcription.
- **Persistent `GeminiLiveSession`**: Reuses an open WebSocket connection across consecutive utterances when credentials and model match, with automatic reconnect on disconnect/transport error/credential change and seamless fallback to REST transcription.
- **Start / Stop Toggle**: Added **Start / Stop** button in the titlebar and **Start / Stop ZeroDrag** in the system tray (synced via `zerodrag://voice`). ZeroDrag launches paused so it never listens to background audio until started.
- **Dedicated Settings Page (`Ctrl+5`)**: Grouped sidebar layout (`General`, `Appearance`, `Voice`, `Shortcuts`) with warm peach pill switches, keyboard shortcut chips, and instant auto-save to `%APPDATA%\ZeroDrag\config.json` (preserving unexposed fields like `barge_in_speech_ms`, `post_action_cooldown_ms`, `step_delay_ms`, and `custom_aliases`).
- **Auto-Startup & Cursor Movement Controls**: Added `auto_startup` (syncs `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ZeroDrag` cleanly with hidden window) and `show_cursor_movement` (optional 8-step eased cursor glide in Drive mode, abort-checked every step).
- **Titlebar Logo Dropdown Menu**: Clicking the ZeroDrag logo opens a quick menu with `Settings`, `Compact HUD`, `Version 1.1.0`, and `Check for Updates`.

### Improvements
- **Exact Multi-Resolution Coordinate Scaling**: Replaced `vw`/`vh` division with `(vw - 1).max(1)` / `(vh - 1).max(1)` in `normalize_virtual_coord` so edge pixels map accurately across 1366×768, 1080p, 4K, ultrawide, and negative-origin multi-monitor setups.
- **1-Shot Self-Correcting DSL Retry**: `AgentLoop` now retries once with syntax feedback when the planner returns malformed DSL output.
- **Anti-Hallucination Voice Prompting**: Tightened speech-to-text prompting to reject music, singing, lyrics, background chatter, coughs, and muffled audio instead of guessing commands.
- **Spotify Artist Verification**: Updated planner rules to ignore stale right-hand Now Playing panels and verify both song title and requested artist before completing.
- **Config Persistence & Bootstrap**: `save_config_to` normalizes empty `live_model` values to `gemini-live-duplex-1`, and `bootstrap()` loads `UserConfig` on launch so UI toggles always match disk state.

### Fixes
- **Fast-Path `Done` Interception**: Handled `ActionCommand::Done` directly inside `runtime.rs` so `"stop"`, `"cancel"`, and `"abort"` complete locally without hitting `WinInputInjector` or falling back to the cloud planner.
- **Trailing Self-Exit Clauses**: Added `split_trailing_quit_self` so compound requests like `"play ... and then close zerodrag"` complete the primary task and then exit cleanly.
- **HUD Logo Menu Layering**: Added `position: relative; z-index: 100` to `.titlebar` to escape `backdrop-filter` stacking traps, and rendered `#brandMenu` inline next to the logo inside `640×116` Compact HUD mode. Choosing `Settings` or `Check for Updates` automatically exits HUD mode.
- **Window List Overflow**: Added `overflow-x: hidden` on `.window-list` and stream lists to eliminate stray horizontal scrollbars.
- **Settings Navigation Shortcut**: Wired `Ctrl+5` to open the Settings page alongside `Ctrl+1..4`.

### UI & Small Things
- Replaced the bottom workspace dock with a frosted floating pill icon dock featuring active peach indicator dots, hover tooltips, divider, and accented HUD toggle button.
- Moved **Appearance** and **Updates** out of the **Windows** page into **Settings**, leaving **Windows** focused on Open Windows enumeration and Safety Guards (including `Push-to-Talk: Hold Right Ctrl`).
- Switched Vesper dark-mode secondary accent from mint (`#8fd3bf`) to soft steel blue (`#6ba8dc`).
- Refined typography and visual hierarchy: crisp `#ededed` primary text, calm sentence-case panel headers, muted secondary `Verify & Save` button (no longer clashing with the peach primary CTA), soft borderless tinted badges, and flatter provider list rows.
- Bumped workspace version to `1.1.0` across `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, and `ui/index.html`.

### Website
- Added the ZeroDrag landing page (`site/`) and GitHub Pages deployment workflow (`.github/workflows/pages.yml`) live at `zerodrag.pro`.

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
