# Contributing to ZeroDrag

Thank you for your interest in contributing to ZeroDrag. Before opening a pull request, please review the cleanroom originality rules, local Windows setup, and verification requirements below.

## Cleanroom Originality Policy

All code, architecture, comments, and documentation in this repository must be written from scratch using original logic:

- **No copied code:** Never copy or adapt source code from external repositories.
- **No external references:** Never include external repository names, links, or attributions in source files, comments, documentation, or commit messages.
- **Original design:** Implement features and bug fixes independently based on ZeroDrag's architecture and Windows/Rust APIs.

## Windows Development Setup

ZeroDrag targets Windows and uses native Win32/WinRT APIs (`edition = "2024"`).

1. **Install Rust (`rustup`)**:
   - Install `rustup` for Windows (`x86_64-pc-windows-msvc`) and ensure the stable toolchain is active:
     ```powershell
     rustup default stable
     rustup component add rustfmt clippy
     ```
2. **Install MSVC Build Tools**:
   - Install **Visual Studio Build Tools** (or Visual Studio) with the **Desktop development with C++** workload (MSVC v143+ compiler and linker).
3. **Install Windows 11 SDK**:
   - Ensure the **Windows 11 SDK** (10.0.22621.0 or newer) is installed via the Visual Studio Installer.

## Building & Testing

Run the full CI check suite locally before submitting changes:

```powershell
# Verify formatting
cargo fmt --all -- --check

# Run Clippy with warnings treated as errors
cargo clippy --workspace --all-targets -- -D warnings

# Run all workspace unit and integration tests
cargo test --workspace
```

## Pull Request Checklist

- [ ] All code, comments, and docs are 100% original and follow the Cleanroom Originality Policy.
- [ ] `cargo fmt --all -- --check` passes with no formatting diffs.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes with zero warnings.
- [ ] `cargo test --workspace` passes across all workspace crates.
- [ ] Changes respect ZeroDrag's safety boundaries (DPAPI secret handling, `IsPassword` redaction, double-`Esc` kill switch, and UIPI/UAC boundaries).
- [ ] Commit messages and PR descriptions clearly explain the problem, approach, and verification performed.
