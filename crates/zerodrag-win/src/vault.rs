use thiserror::Error;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("credential not found: {0}")]
    NotFound(String),
    #[error("windows credential error: {0}")]
    Os(String),
}

/// Formats the canonical Windows Credential Manager target name for a provider profile.
pub fn target_name(provider_id: &str, profile_id: &str) -> String {
    format!("ZeroDrag/provider/{provider_id}/{profile_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_canonical_target_name() {
        assert_eq!(
            target_name("anthropic", "default"),
            "ZeroDrag/provider/anthropic/default"
        );
    }
}
