//! Strings of the Windows registry: read under the user's keys or HKEY_CLASSES_ROOT, written under the user's keys
//! (HKCU needs no rights of an administrator).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root {
    User,
    Classes,
    /// HKEY_LOCAL_MACHINE, read only (App Paths of programs installed for all users)
    Machine,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The string `value` of `key` ("" for the default value), None when it is not there.
#[cfg(windows)]
pub fn get(root: Root, key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let hkey = match root {
        Root::User => HKEY_CURRENT_USER,
        Root::Classes => HKEY_CLASSES_ROOT,
        Root::Machine => HKEY_LOCAL_MACHINE,
    };
    let (key, value) = (wide(key), wide(value));
    let mut len = 0u32;
    // SAFETY: the first call asks the size only, the second writes into a buffer of that size
    unsafe {
        if RegGetValueW(hkey, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut len) != 0 {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        if RegGetValueW(hkey, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

/// Writes the string `value` of `key` under HKEY_CURRENT_USER ("" for the default value), the key made when missing.
#[cfg(windows)]
pub fn set_user(key: &str, value: &str, data: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let (k, v, d) = (wide(key), wide(value), wide(data));
    // SAFETY: the strings end in 0 and live through the call, the size counts the bytes with the 0
    let status = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr(), REG_SZ, d.as_ptr().cast(), (d.len() * 2) as u32) };
    if status == 0 { Ok(()) } else { Err(format!("HKCU\\{key}: status {status}")) }
}

#[cfg(not(windows))]
pub fn get(_root: Root, _key: &str, _value: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn set_user(_key: &str, _value: &str, _data: &str) -> Result<(), String> {
    Err("not available".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// A key of its own under HKCU is written and read back, then removed.
    #[test]
    fn a_user_string_is_written_and_read_back() {
        let key = format!("Software\\DaimoTest-{}", std::process::id());
        set_user(&key, "", "C:\\x\\host.json").unwrap();
        assert_eq!(get(Root::User, &key, "").as_deref(), Some("C:\\x\\host.json"));
        assert_eq!(get(Root::User, &key, "absent"), None);
        let wide_key = wide(&key);
        // SAFETY: a key of this test only
        unsafe { windows_sys::Win32::System::Registry::RegDeleteKeyW(windows_sys::Win32::System::Registry::HKEY_CURRENT_USER, wide_key.as_ptr()) };
        assert_eq!(get(Root::User, &key, ""), None);
    }
}
