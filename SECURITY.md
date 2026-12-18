# Security Policy

## Supported Versions

The following versions of ZeroDrag are currently supported with security updates:

| Version | Supported          |
| ------- | ------------------ |
| `0.1.x` | :white_check_mark: |
| `< 0.1` | :x:                |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues, discussions, or pull requests.**

If you discover a security issue in ZeroDrag, please report it privately:

1. Use GitHub's **Private Vulnerability Reporting** ("Report a vulnerability" under the repository's **Security** tab) to submit an advisory directly to the maintainers.
2. Include as much detail as possible to help us reproduce and assess the issue:
   - Affected ZeroDrag version and Windows version/build.
   - Component or crate involved (e.g., `zerodrag-win`, `zerodrag-llm`, `zerodrag-core`, `zerodrag-ui`).
   - Step-by-step reproduction instructions or a minimal proof of concept.
   - Potential impact and any suggested remediation.

We will acknowledge receipt of your report, investigate and validate the issue, and coordinate a fix and disclosure timeline with you.

## Security Boundaries & Design Guarantees

ZeroDrag operates with screen capture, audio capture, and input synthesis capabilities on Windows. Its architecture enforces the following security boundaries:

### 1. DPAPI Key Storage
- API keys and credentials (BYOK) are stored using **Windows Credential Manager / Data Protection API (DPAPI)** scoped to the current Windows user account.
- Secrets are never written in plaintext to configuration files, logs, or telemetry.

### 2. `IsPassword` Pixel & UIA Redaction
- Before captured frames or UI Automation (UIA) trees are sent to any model provider, elements flagged with `IsPassword` (and sensitive credential fields) are masked with black-box pixel redaction and have their values suppressed in UIA snapshots.
- Redaction runs locally on-device prior to network transmission.

### 3. Double-`Esc` Emergency Kill Switch
- A dedicated-thread low-level keyboard hook (`WH_KEYBOARD_LL`) monitors for a rapid double-`Esc` press independently of the main UI and agent loops.
- Triggering the kill switch immediately halts active `SendInput` automation and transitions the agent out of Drive mode.

### 4. UIPI & Elevation Boundaries
- ZeroDrag is designed to run at standard user privilege and respects **User Interface Privilege Isolation (UIPI)**.
- Standard-privilege ZeroDrag processes cannot—and must not attempt to—inject input into elevated (Administrator) windows or interact with the **UAC Secure Desktop**.
- Entering the UAC Secure Desktop automatically pauses screen capture and automation.
