# Security Policy

ZeroDrag is a Windows-native desktop agent that perceives your screen and can inject mouse and keyboard input. Security and user control are enforced deterministically in client-side Rust code rather than delegated solely to model prompts.

## Security Model Summary

### 1. DPAPI Secret Vault & Key Handling
- API keys are stored exclusively in **Windows Credential Manager (DPAPI)** using `secrecy` and `zeroize`.
- Secrets are never written in plaintext to disk, never returned to the UI after saving, and never included in URL query parameters (header-only auth such as `x-goog-api-key`, `x-api-key`, or `Authorization: Bearer`).
- Transport and HTTP errors pass through per-provider sanitizers that redact raw keys, auth headers, and query fragments before surfacing or logging.

### 2. Double-`Esc` Kill Switch & User Takeover
- A dedicated low-level keyboard hook thread (`WH_KEYBOARD_LL`) listens for two `Esc` presses within 400 ms and immediately triggers cancellation and releases any held modifier keys.
- Physical user input (`WH_MOUSE_LL` / `WH_KEYBOARD_LL`) pauses Drive mode so the user always retains priority over the desktop.
- Drive mode also respects idle revert timeouts and pauses cleanly on Secure Desktop / UAC boundaries (`DXGI_ERROR_ACCESS_LOST`).

### 3. `IsPassword` Screen & Value Redaction
- Regions identified by `UIA_IsPasswordPropertyId` or `ES_PASSWORD` are black-boxed (`#000000`) in the staging frame buffer **before** JPEG encoding.
- Password element values exposed through UI Automation are replaced with `"[REDACTED]"` before entering prompts or logs.

### 4. 4-Tier `SafetyGate`
Every planned action is evaluated by the deterministic `SafetyGate` in `zerodrag-core` before any OS input is injected:

| Tier | Description | Drive Mode Behavior |
| :--- | :--- | :--- |
| **Tier 0** (`Tier0ReadOnly`) | Read-only inspection, clipboard read, wait, ask user, done | Allowed |
| **Tier 1** (`Tier1Low`) | Reversible UI clicks/typing, window focus/close, safe apps, media controls, HTTP(S) URLs | Allowed |
| **Tier 2** (`Tier2High`) | State-changing actions (terminal focus, shell/installer invocations, closing windows via `Alt+F4`, unlisted app launches, safe PowerShell scripts) | Explicit confirmation required |
| **Tier 3** (`Tier3Critical`) | Irreversible or high-impact actions (`Shift+Delete`, destructive shell commands, privileged executables, non-HTTP URL schemes, networked/destructive PowerShell) | Explicit confirmation required |

Operating modes add a further boundary:
- **Guide** *(default at launch)*: blocks all OS input injection; overlays only.
- **Dry-Run**: previews every step and requires confirmation for all tiers.
- **Drive**: allows Tier 0/1 automatically and gates Tier 2/3 behind explicit user confirmation.

### 5. Draft-Only Gmail REST Tools
- Email integrations using Gmail REST tools are restricted to **draft-only** operations; sending emails directly is not enabled without explicit user action outside the agent.

## Reporting a Vulnerability

If you discover a security vulnerability—such as a `SafetyGate` bypass, redaction leak, credential exposure, or kill-switch failure—**please do not open a public issue**.

Instead, report it privately through the repository's **Security Advisories** feature (or contact the maintainers directly via the project's private security channel) and include:

1. A clear description of the issue and potential impact.
2. Steps to reproduce (minimal repro or unit test if possible).
3. Affected crate(s), OS version, and ZeroDrag version/commit.
4. Any suggested mitigation or patch.

We aim to acknowledge reports within 48 hours and coordinate a fix before public disclosure.
