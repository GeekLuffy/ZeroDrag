use thiserror::Error;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("credential not found: {0}")]
    NotFound(String),
    #[cfg_attr(
        not(target_os = "linux"),
        error("secret exceeds Windows Credential Manager limit (2560 bytes)")
    )]
    #[cfg_attr(target_os = "linux", error("secret exceeds 2560 bytes"))]
    TooLarge,
    #[cfg_attr(not(target_os = "linux"), error("windows credential error: {0}"))]
    #[cfg_attr(target_os = "linux", error("Secret Service error: {0}"))]
    Os(String),
}

/// Canonical Windows Credential Manager target name for a provider profile.
pub fn target_name(provider_id: &str, profile_id: &str) -> String {
    format!("ZeroDrag/provider/{provider_id}/{profile_id}")
}

/// Stores a UTF-8 secret in Windows Credential Manager (encrypted by DPAPI).
pub fn write_secret(provider_id: &str, profile_id: &str, secret: &str) -> Result<(), VaultError> {
    if secret.len() > 2560 {
        return Err(VaultError::TooLarge);
    }

    #[cfg(windows)]
    {
        use windows::Win32::Security::Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredWriteW,
        };
        use windows::core::PWSTR;

        let target = target_name(provider_id, profile_id);
        let mut target_wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
        let mut user_wide: Vec<u16> = profile_id
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut blob = secret.as_bytes().to_vec();

        let cred = CREDENTIALW {
            Flags: Default::default(),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target_wide.as_mut_ptr()),
            Comment: PWSTR::null(),
            LastWritten: Default::default(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: PWSTR::null(),
            UserName: PWSTR(user_wide.as_mut_ptr()),
        };

        let res = unsafe { CredWriteW(&cred, 0) };
        // Zero out the temporary secret buffer before returning.
        for byte in &mut blob {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        res.map_err(|e| VaultError::Os(e.to_string()))
    }

    #[cfg(target_os = "linux")]
    {
        linux_impl::request("store", &target_name(provider_id, profile_id), Some(secret))
            .map(|_| ())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (provider_id, profile_id);
        Err(VaultError::Os(
            "Windows Credential Manager requires Windows".into(),
        ))
    }
}

/// Reads a UTF-8 secret from Windows Credential Manager, freeing the OS buffer via RAII.
pub fn read_secret(provider_id: &str, profile_id: &str) -> Result<String, VaultError> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::ERROR_NOT_FOUND;
        use windows::Win32::Security::Credentials::{
            CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW,
        };
        use windows::core::PCWSTR;

        struct CredGuard(*mut CREDENTIALW);
        impl Drop for CredGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe {
                        let cred = &*self.0;
                        if !cred.CredentialBlob.is_null() && cred.CredentialBlobSize > 0 {
                            for i in 0..cred.CredentialBlobSize as usize {
                                std::ptr::write_volatile(cred.CredentialBlob.add(i), 0);
                            }
                        }
                        CredFree(self.0.cast());
                    }
                }
            }
        }

        let target = target_name(provider_id, profile_id);
        let target_wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
        let mut raw_ptr: *mut CREDENTIALW = std::ptr::null_mut();

        unsafe {
            if let Err(err) = CredReadW(
                PCWSTR(target_wide.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &mut raw_ptr,
            ) {
                if err.code() == ERROR_NOT_FOUND.to_hresult() {
                    return Err(VaultError::NotFound(target));
                }
                return Err(VaultError::Os(err.to_string()));
            }
        }

        let _guard = CredGuard(raw_ptr);
        let cred = unsafe { &*raw_ptr };
        if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
            return Ok(String::new());
        }
        let slice = unsafe {
            std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
        };
        let raw = slice.to_vec();
        match String::from_utf8(raw) {
            Ok(s) => Ok(s),
            Err(e) => {
                let msg = format!("invalid UTF-8 in credential blob: {e}");
                let mut bad_bytes = e.into_bytes();
                for byte in &mut bad_bytes {
                    unsafe { std::ptr::write_volatile(byte, 0) };
                }
                Err(VaultError::Os(msg))
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        linux_impl::request("lookup", &target_name(provider_id, profile_id), None)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (provider_id, profile_id);
        Err(VaultError::Os(
            "Windows Credential Manager requires Windows".into(),
        ))
    }
}

/// Deletes a stored secret from Windows Credential Manager.
pub fn delete_secret(provider_id: &str, profile_id: &str) -> Result<(), VaultError> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::ERROR_NOT_FOUND;
        use windows::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
        use windows::core::PCWSTR;

        let target = target_name(provider_id, profile_id);
        let target_wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            if let Err(err) = CredDeleteW(PCWSTR(target_wide.as_ptr()), CRED_TYPE_GENERIC, None) {
                if err.code() == ERROR_NOT_FOUND.to_hresult() {
                    return Err(VaultError::NotFound(target));
                }
                return Err(VaultError::Os(err.to_string()));
            }
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        linux_impl::request("clear", &target_name(provider_id, profile_id), None).map(|_| ())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (provider_id, profile_id);
        Err(VaultError::Os(
            "Windows Credential Manager requires Windows".into(),
        ))
    }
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

    #[test]
    fn rejects_oversized_secret() {
        let big = "x".repeat(2561);
        assert!(matches!(
            write_secret("openai", "test", &big),
            Err(VaultError::TooLarge)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn roundtrips_windows_credential_manager() {
        let profile = "__zerodrag_unit_test__";
        let _ = delete_secret("test", profile);
        write_secret("test", profile, "sk-test-12345").expect("write credential");
        let read_back = read_secret("test", profile).expect("read credential");
        assert_eq!(read_back, "sk-test-12345");
        delete_secret("test", profile).expect("delete credential");
        assert!(matches!(
            read_secret("test", profile),
            Err(VaultError::NotFound(_))
        ));
    }
}

#[cfg(target_os = "linux")]
#[path = "linux/vault.rs"]
mod linux_impl;
