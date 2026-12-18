# Contributing to ZeroDrag

Thank you for your interest in contributing to ZeroDrag. We welcome focused bug fixes, safety improvements, provider adapters, and documentation updates.

## Prerequisites

- **OS:** Windows 11 (x64)
- **Toolchain:** Rust stable (Edition 2024) with the `x86_64-pc-windows-msvc` target
- **Native Build Tools:** Visual Studio C++ Build Tools (Desktop development with C++)

## Workspace Map (6 Crates)

| Crate | Responsibility |
| :--- | :--- |
| `crates/zerodrag-app` | Single-binary entrypoint, system tray, channel wiring, `CancellationToken`, and embedded system prompts. |
| `crates/zerodrag-core` | OS-independent action DSL, 4-tier risk classifier, `SafetyGate`, core traits, and the main agent loop. |
| `crates/zerodrag-llm` | Multi-provider LLM and realtime WebSocket adapters (`ModelProvider`), model presets, and credential-stripping error sanitizers. |
| `crates/zerodrag-win` | DXGI/WGC capture, `IsPassword` redactor, Direct2D/DirectComposition HUD, `IUIAutomation` (STA), paced `SendInput`, low-level hooks, WASAPI audio, and Windows DPAPI vault. |
| `crates/zerodrag-ui` | Native UI workspace and compact persistent HUD. |
| `crates/zerodrag-test-fixture` | Deterministic Win32 test application used for UI Automation, `SendInput`, and password-redaction verification. |

Keep changes minimal and scoped to the relevant crate. OS-independent logic belongs in `zerodrag-core` whenever possible so it can be tested cleanly without Win32 side effects.

## Local Build, Lint & Test

Run all commands from the repository root in PowerShell:

```powershell
# Format check
cargo fmt --all -- --check

# Lint (warnings are errors)
cargo clippy --workspace --all-targets -- -D warnings

# Run all unit and integration tests
cargo test --workspace

# Build release binary
cargo build --release -p zerodrag-app
```

## Commit Convention

Use concise [Conventional Commits](https://www.conventionalcommits.org/) subjects:

- `feat(<scope>): ...` — new functionality or provider support
- `fix(<scope>): ...` — bug fixes
- `refactor(<scope>): ...` — structural improvements with no behavior change
- `test(<scope>): ...` — adding or tightening tests
- `docs(<scope>): ...` — documentation and contributor guides
- `chore(<scope>): ...` — tooling, build, or maintenance updates

Examples: `feat(llm): add live model presets`, `fix(win): release modifiers on double-Esc abort`.

## Pull Request Checklist

- [ ] Changes are focused, minimal, and free of unrelated edits.
- [ ] `cargo fmt --all -- --check` passes.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes.
- [ ] `cargo test --workspace` passes (new behavior includes targeted tests).
- [ ] No API keys, tokens, credentials, or personal data appear in code, logs, or fixtures.
- [ ] Any change affecting input injection, capture, or permissions preserves `SafetyGate` and redaction invariants.
- [ ] All documentation and code follow the project's cleanroom policy (MIT-licensed, original work).
