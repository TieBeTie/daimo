//! The Credential Manager of Windows: the keys of the own models (app/secret.rs) and the token of the releases
//! (web.rs), never in a config file.

/// The text of a blob: UTF-16 when it has a zero byte (`cmdkey` writes so), else UTF-8 (Daimo writes so).
pub fn text(blob: &[u8]) -> Option<String> {
    if blob.contains(&0) {
        let wide: Vec<u16> = blob.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16(&wide).ok()
    } else {
        String::from_utf8(blob.to_vec()).ok()
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::FALSE;
    use windows_sys::Win32::Security::Credentials::{
        CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A blob with a zero byte is UTF-16 (as `cmdkey` writes it): a token or a key in UTF-8 has none.
    pub fn read(target: &str) -> Option<String> {
        let t = wide(target);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            if CredReadW(t.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == FALSE {
                return None;
            }
            let c = &*cred;
            let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let out = super::text(blob);
            CredFree(cred as *const _);
            out
        }
    }

    pub fn write(target: &str, user: &str, secret: &str) -> bool {
        let (mut t, mut u) = (wide(target), wide(user));
        let mut blob = secret.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: t.as_mut_ptr(),
            Comment: std::ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: u.as_mut_ptr(),
        };
        unsafe { CredWriteW(&cred, 0) != FALSE }
    }
}

#[cfg(windows)]
pub use imp::{read, write};

#[cfg(not(windows))]
pub fn read(_: &str) -> Option<String> {
    None
}
#[cfg(not(windows))]
pub fn write(_: &str, _: &str, _: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_secret_written_by_cmdkey_or_by_daimo_reads_the_same() {
        let wide: Vec<u8> = "ghp_x1".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(super::text(&wide).as_deref(), Some("ghp_x1"));
        assert_eq!(super::text(b"ghp_x1").as_deref(), Some("ghp_x1"));
    }
}
