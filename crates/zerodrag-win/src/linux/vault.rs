//! libsecret CLI bridge. Secrets only travel through private pipes.
use super::VaultError;
use std::io::Write;
use std::process::{Command, Stdio};

pub(super) fn request(
    action: &str,
    target: &str,
    secret: Option<&str>,
) -> Result<String, VaultError> {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none_or(|v| v.is_empty()) {
        return Err(VaultError::Os(
            "No session D-Bus. Start a desktop session with an unlocked Secret Service keyring."
                .into(),
        ));
    }
    let mut cmd = Command::new("/usr/bin/timeout");
    cmd.args(["-k", "1s", "8s", "/usr/bin/secret-tool", action]);
    if secret.is_some() {
        cmd.arg("--label=ZeroDrag provider key");
    }
    let mut child = cmd
        .args(["application", "ZeroDrag", "target", target])
        .stdin(if secret.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| VaultError::Os(format!("Install coreutils and libsecret-tools: {e}")))?;
    if let Some(value) = secret
        && let Err(err) = child.stdin.take().unwrap().write_all(value.as_bytes())
    {
        let _ = child.wait();
        return Err(VaultError::Os(format!("Keyring input unavailable: {err}")));
    }
    let output = child
        .wait_with_output()
        .map_err(|e| VaultError::Os(e.to_string()))?;
    if !output.status.success() {
        return Err(match output.status.code() {
            Some(1) if action != "store" && output.stderr.is_empty() => VaultError::NotFound(target.into()),
            Some(126 | 127) => VaultError::Os("Install libsecret-tools (secret-tool)".into()),
            _ => VaultError::Os("Secret Service unavailable or locked. Check GNOME Keyring or KWallet and session D-Bus.".into()),
        });
    }
    String::from_utf8(output.stdout)
        .map_err(|_| VaultError::Os("Invalid UTF-8 in stored credential".into()))
}
