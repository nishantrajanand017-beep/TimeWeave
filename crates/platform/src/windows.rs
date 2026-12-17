//! Windows adapter (Win32 via `windows-sys`).
//!
//! * Foreground window: `GetForegroundWindow` + `GetWindowTextW`.
//! * Owning process: `GetWindowThreadProcessId` + `OpenProcess`
//!   (`PROCESS_QUERY_LIMITED_INFORMATION`, which works for most elevated
//!   processes too) + `QueryFullProcessImageNameW` + `GetProcessTimes`.
//! * UWP apps: the foreground window belongs to `ApplicationFrameHost.exe`;
//!   the real app is found among its child windows.
//! * Display names: `FileDescription` from the executable's version resource,
//!   cached per path.
//! * Idle time: `GetLastInputInfo` (a tick count only, no input content).
//! * Process exit: a `SYNCHRONIZE` handle polled with `WaitForSingleObject(0)`.
//!
//! No hooks are installed: nothing here can observe keystrokes or mouse
//! movement. Every failure degrades to "unknown"/"empty" instead of erroring
//! out, so an inaccessible or crashing process cannot stop capture.

#![allow(
    unsafe_code,
    reason = "Win32 FFI; every unsafe block documents its invariants"
)]

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::sync::Mutex;
use std::time::Duration;

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::time::Timestamp;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, WAIT_TIMEOUT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};

pub mod capture;
pub mod pipe;
pub mod registry;

use crate::{
    ForegroundWindow, OsFamily, PlatformAdapter, ProcessWatch, RawImage, app_id_from_path,
    display_name_from_path,
};

/// Longest window title we read (characters). Longer titles are truncated.
const MAX_TITLE_CHARS: i32 = 1024;
const FRAME_HOST: &str = "applicationframehost.exe";
/// Most top-level windows inspected before a screenshot.
const MAX_WINDOWS: usize = 1024;

#[derive(Debug, Default)]
pub struct WindowsAdapter {
    names: Mutex<HashMap<String, String>>,
}

impl WindowsAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    fn display_name(&self, exe_path: &str) -> String {
        if let Ok(cache) = self.names.lock()
            && let Some(name) = cache.get(exe_path)
        {
            return name.clone();
        }
        let name = file_description(exe_path)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| display_name_from_path(exe_path));
        if let Ok(mut cache) = self.names.lock() {
            if cache.len() > 512 {
                cache.clear();
            }
            cache.insert(exe_path.to_owned(), name.clone());
        }
        name
    }
}

/// Owned process handle, closed on drop.
#[derive(Debug)]
struct OwnedHandle(HANDLE);

// SAFETY: a process HANDLE is a kernel object reference usable from any thread.
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed exactly once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn open_process(pid: u32, access: u32) -> Option<OwnedHandle> {
    if pid == 0 {
        return None;
    }
    // SAFETY: OpenProcess has no pointer arguments; a null result means failure.
    let h = unsafe { OpenProcess(access, 0, pid) };
    (!h.is_null()).then_some(OwnedHandle(h))
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: hwnd may be stale; the call then returns 0 and leaves pid at 0.
    unsafe {
        GetWindowThreadProcessId(hwnd, &raw mut pid);
    }
    pid
}

fn window_title(hwnd: HWND) -> String {
    // SAFETY: valid or stale hwnd; a stale one yields length 0.
    let len = unsafe { GetWindowTextLengthW(hwnd) }.clamp(0, MAX_TITLE_CHARS);
    if len == 0 {
        return String::new();
    }
    let mut buf = vec![0u16; usize::try_from(len).unwrap_or(0) + 1];
    // SAFETY: buf has len+1 u16 slots and we pass that capacity.
    let n = unsafe {
        GetWindowTextW(
            hwnd,
            buf.as_mut_ptr(),
            i32::try_from(buf.len()).unwrap_or(MAX_TITLE_CHARS),
        )
    };
    buf.truncate(usize::try_from(n).unwrap_or(0));
    String::from_utf16_lossy(&buf).trim().to_owned()
}

fn process_path(h: &OwnedHandle) -> Option<String> {
    let mut buf = vec![0u16; 32_768];
    let mut size = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    // SAFETY: buf capacity is passed in `size`; on success `size` is the length written.
    let ok = unsafe {
        QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &raw mut size)
    };
    if ok == 0 {
        return None;
    }
    buf.truncate(size as usize);
    Some(OsString::from_wide(&buf).to_string_lossy().into_owned())
}

fn filetime_to_timestamp(ft: FILETIME) -> Option<Timestamp> {
    // FILETIME: 100 ns intervals since 1601-01-01 UTC.
    const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
    let raw = (i64::from(ft.dwHighDateTime) << 32) | i64::from(ft.dwLowDateTime);
    (raw > EPOCH_DIFF_100NS).then(|| Timestamp((raw - EPOCH_DIFF_100NS) / 10_000))
}

fn process_created(h: &OwnedHandle) -> Option<Timestamp> {
    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: all out-pointers reference live, writable FILETIME values.
    let ok = unsafe {
        GetProcessTimes(
            h.0,
            &raw mut created,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if ok == 0 {
        None
    } else {
        filetime_to_timestamp(created)
    }
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

/// Read `FileDescription` (or `ProductName`) from an executable's version resource.
fn file_description(exe_path: &str) -> Option<String> {
    let path = wide(exe_path);
    let mut handle = 0u32;
    // SAFETY: path is NUL-terminated.
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), &raw mut handle) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: data has exactly `size` bytes.
    let ok = unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) };
    if ok == 0 {
        return None;
    }
    let translation = query_value(&data, "\\VarFileInfo\\Translation")?;
    let mut langs: Vec<(u16, u16)> = translation
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| {
            (
                u16::from_le_bytes([c[0], c[1]]),
                u16::from_le_bytes([c[2], c[3]]),
            )
        })
        .collect();
    langs.push((0x0409, 0x04B0)); // en-US, Unicode fallback
    for key in ["FileDescription", "ProductName"] {
        for (lang, cp) in &langs {
            let sub = format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\{key}");
            if let Some(bytes) = query_value(&data, &sub) {
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .take_while(|&u| u != 0)
                    .collect();
                let s = String::from_utf16_lossy(&units).trim().to_owned();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

/// `VerQueryValueW` wrapper returning the raw bytes of a value.
fn query_value(block: &[u8], sub_block: &str) -> Option<Vec<u8>> {
    let sub = wide(sub_block);
    let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: block is a version-info buffer filled by GetFileVersionInfoW;
    // on success ptr points inside it and `len` describes the value.
    let ok = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            sub.as_ptr(),
            &raw mut ptr,
            &raw mut len,
        )
    };
    if ok == 0 || ptr.is_null() || len == 0 {
        return None;
    }
    // String values report length in characters (u16), binary values in bytes.
    let byte_len = if sub_block.starts_with("\\StringFileInfo") {
        len as usize * 2
    } else {
        len as usize
    };
    let start = block.as_ptr() as usize;
    let p = ptr as usize;
    if p < start || p + byte_len > start + block.len() {
        return None;
    }
    Some(block[p - start..p - start + byte_len].to_vec())
}

/// For UWP apps hosted in `ApplicationFrameHost`, find the pid of the real app.
fn uwp_child_pid(hwnd: HWND, host_pid: u32) -> Option<u32> {
    struct Search {
        host: u32,
        found: u32,
    }
    unsafe extern "system" fn visit(child: HWND, lparam: LPARAM) -> i32 {
        // SAFETY: lparam is the address of the `Search` below, alive for the call.
        let search = unsafe { &mut *(lparam as *mut Search) };
        let pid = window_pid(child);
        if pid != 0 && pid != search.host {
            search.found = pid;
            return 0; // stop
        }
        1
    }
    let mut search = Search {
        host: host_pid,
        found: 0,
    };
    // SAFETY: `visit` only dereferences lparam, which points at `search` for
    // the duration of this synchronous call.
    unsafe {
        EnumChildWindows(hwnd, Some(visit), (&raw mut search) as LPARAM);
    }
    (search.found != 0).then_some(search.found)
}

#[derive(Debug)]
struct WindowsProcessWatch(OwnedHandle);

impl ProcessWatch for WindowsProcessWatch {
    fn has_exited(&self) -> bool {
        // SAFETY: the handle has SYNCHRONIZE access; timeout 0 never blocks.
        let r = unsafe { WaitForSingleObject(self.0.0, 0) };
        r != WAIT_TIMEOUT
    }
}

/// Visible, not minimized, not cloaked (e.g. on another virtual desktop),
/// with a non-empty area.
fn is_on_screen(hwnd: HWND) -> bool {
    // SAFETY: plain queries on a window handle; invalid handles return 0.
    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return false;
        }
        let mut cloaked: u32 = 0;
        let size = u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4);
        if DwmGetWindowAttribute(
            hwnd,
            u32::try_from(DWMWA_CLOAKED).unwrap_or(14),
            (&raw mut cloaked).cast(),
            size,
        ) == 0
            && cloaked != 0
        {
            return false;
        }
        let mut rect = std::mem::zeroed();
        GetWindowRect(hwnd, &raw mut rect) != 0 && rect.right > rect.left && rect.bottom > rect.top
    }
}

impl WindowsAdapter {
    /// Owning application and title of a top-level window.
    fn describe_window(&self, hwnd: HWND) -> Option<ForegroundWindow> {
        let title = window_title(hwnd);
        let mut pid = window_pid(hwnd);
        if pid == 0 {
            return None;
        }
        let mut handle = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION);
        let mut exe_path = handle.as_ref().and_then(process_path);
        if exe_path
            .as_deref()
            .is_some_and(|p| app_id_from_path(p) == FRAME_HOST)
            && let Some(child) = uwp_child_pid(hwnd, pid)
        {
            pid = child;
            handle = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION);
            exe_path = handle.as_ref().and_then(process_path).or(exe_path);
        }
        let (app_id, app_name) = match exe_path.as_deref() {
            Some(path) => (app_id_from_path(path), self.display_name(path)),
            None => ("unknown".to_owned(), "Unknown application".to_owned()),
        };
        Some(ForegroundWindow {
            pid,
            app_id,
            app_name,
            exe_path,
            title,
            process_started_at: handle.as_ref().and_then(process_created),
        })
    }
}

impl PlatformAdapter for WindowsAdapter {
    fn os(&self) -> OsFamily {
        OsFamily::Windows
    }

    fn foreground_window(&self) -> CoreResult<Option<ForegroundWindow>> {
        // SAFETY: no arguments; may return null.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() {
            return Ok(None);
        }
        Ok(self.describe_window(hwnd))
    }

    fn visible_windows(&self) -> CoreResult<Vec<ForegroundWindow>> {
        unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> i32 {
            // SAFETY: lparam is the address of the Vec below, alive for the call.
            let found = unsafe { &mut *(lparam as *mut Vec<HWND>) };
            found.push(hwnd);
            i32::from(found.len() < MAX_WINDOWS)
        }
        let mut handles: Vec<HWND> = Vec::new();
        // SAFETY: `visit` only dereferences lparam, which points at `handles`
        // for the duration of this synchronous call.
        unsafe {
            EnumWindows(Some(visit), (&raw mut handles) as LPARAM);
        }
        Ok(handles
            .into_iter()
            .filter(|&h| is_on_screen(h))
            .filter_map(|h| self.describe_window(h))
            .collect())
    }

    fn idle_duration(&self) -> CoreResult<Duration> {
        let mut info = LASTINPUTINFO {
            cbSize: u32::try_from(std::mem::size_of::<LASTINPUTINFO>()).unwrap_or(8),
            dwTime: 0,
        };
        // SAFETY: info is a properly sized, writable LASTINPUTINFO.
        let ok = unsafe { GetLastInputInfo(&raw mut info) };
        if ok == 0 {
            return Err(CoreError::Internal("GetLastInputInfo failed".into()));
        }
        // SAFETY: no arguments. Both values are 32-bit tick counts that wrap
        // every ~49.7 days; wrapping subtraction handles the wrap.
        let now = unsafe { GetTickCount() };
        Ok(Duration::from_millis(u64::from(
            now.wrapping_sub(info.dwTime),
        )))
    }

    fn watch_process(&self, pid: u32) -> Option<Box<dyn ProcessWatch>> {
        open_process(pid, PROCESS_SYNCHRONIZE)
            .map(|h| Box::new(WindowsProcessWatch(h)) as Box<dyn ProcessWatch>)
    }

    fn capture_screen(&self, point: Option<(i32, i32)>) -> CoreResult<RawImage> {
        capture::capture_monitor(point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_conversion() {
        // 2020-01-01T00:00:00Z = 132_223_104_000_000_000 in FILETIME units.
        let raw: u64 = 132_223_104_000_000_000;
        let ft = FILETIME {
            dwLowDateTime: (raw & 0xFFFF_FFFF) as u32,
            dwHighDateTime: (raw >> 32) as u32,
        };
        assert_eq!(
            filetime_to_timestamp(ft),
            Some(Timestamp(1_577_836_800_000))
        );
        assert_eq!(filetime_to_timestamp(FILETIME::default()), None);
    }
}
