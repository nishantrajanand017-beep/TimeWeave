//! Chrome native-messaging host registration (per user, `HKCU`).
//!
//! `HKCU\Software\Google\Chrome\NativeMessagingHosts\<name>` (default value)
//! = path of the host manifest JSON. Nothing is written under `HKLM`.

use std::io;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
};

use super::wide;

fn key_path(host: &str) -> String {
    format!(r"Software\Google\Chrome\NativeMessagingHosts\{host}")
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.cast_signed()))
    }
}

/// Register `manifest` as the native-messaging host `host`.
pub fn register_chrome_host(host: &str, manifest: &Path) -> io::Result<()> {
    let key = wide(&key_path(host));
    let mut hkey: HKEY = std::ptr::null_mut();
    // SAFETY: key is NUL-terminated; hkey receives an open key handle.
    check(unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &raw mut hkey,
            std::ptr::null_mut(),
        )
    })?;
    let value = wide(&manifest.to_string_lossy());
    let bytes = u32::try_from(value.len() * 2).unwrap_or(0);
    // SAFETY: value is a NUL-terminated UTF-16 buffer of `bytes` bytes.
    let set = check(unsafe {
        RegSetValueExW(
            hkey,
            std::ptr::null(),
            0,
            REG_SZ,
            value.as_ptr().cast(),
            bytes,
        )
    });
    // SAFETY: hkey was opened above.
    unsafe { RegCloseKey(hkey) };
    set
}

/// Remove the registration. Missing keys are not an error.
pub fn unregister_chrome_host(host: &str) -> io::Result<()> {
    let key = wide(&key_path(host));
    // SAFETY: key is NUL-terminated.
    let code = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(code)
}

/// The manifest path currently registered for `host`, if any.
pub fn chrome_host_manifest(host: &str) -> Option<PathBuf> {
    let key = wide(&key_path(host));
    let mut buf = vec![0_u16; 1024];
    let mut size = u32::try_from(buf.len() * 2).unwrap_or(0);
    // SAFETY: buf capacity in bytes is passed in `size`.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    if code != ERROR_SUCCESS {
        return None;
    }
    buf.truncate((size as usize / 2).saturating_sub(1));
    Some(PathBuf::from(String::from_utf16_lossy(&buf)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_read_and_remove_a_test_host() {
        let host = format!("app.digitaltimemachine.test{}", std::process::id());
        let manifest = PathBuf::from(r"C:\example\host.json");
        register_chrome_host(&host, &manifest).unwrap();
        assert_eq!(chrome_host_manifest(&host), Some(manifest));
        unregister_chrome_host(&host).unwrap();
        assert_eq!(chrome_host_manifest(&host), None);
        unregister_chrome_host(&host).unwrap();
    }
}
