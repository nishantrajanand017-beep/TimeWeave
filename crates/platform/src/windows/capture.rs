//! Screen capture with GDI (`BitBlt` from the screen DC).
//!
//! Called only from the user-initiated screenshot command. Captures one
//! monitor; nothing here runs on a timer.

use dtm_core::error::{CoreError, CoreResult};
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
    HGDIOBJ, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, ReleaseDC, SRCCOPY,
    SelectObject,
};

use crate::RawImage;

fn failed(what: &str) -> CoreError {
    CoreError::Internal(format!(
        "screen capture failed ({what}); the screen may be locked or protected"
    ))
}

/// Bounds (left, top, width, height) of the monitor containing `point`, or
/// of the primary monitor.
fn monitor_rect(point: Option<(i32, i32)>) -> CoreResult<RECT> {
    let (x, y) = point.unwrap_or((0, 0));
    // SAFETY: MonitorFromPoint takes a POINT by value.
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: info.cbSize is set; monitor came from MonitorFromPoint.
    if unsafe { GetMonitorInfoW(monitor, &raw mut info) } == 0 {
        return Err(failed("monitor info"));
    }
    Ok(info.rcMonitor)
}

/// Capture the monitor containing `point` (physical pixels).
pub fn capture_monitor(point: Option<(i32, i32)>) -> CoreResult<RawImage> {
    let r = monitor_rect(point)?;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return Err(failed("empty monitor"));
    }
    // SAFETY: GDI calls on handles created here and released on every path
    // below; buffers are sized from w*h*4.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err(failed("screen DC"));
        }
        let mem = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        if mem.is_null() || bitmap.is_null() {
            if !bitmap.is_null() {
                DeleteObject(bitmap as HGDIOBJ);
            }
            if !mem.is_null() {
                DeleteDC(mem);
            }
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err(failed("bitmap"));
        }
        let old = SelectObject(mem, bitmap as HGDIOBJ);
        let copied = BitBlt(mem, 0, 0, w, h, screen, r.left, r.top, SRCCOPY | CAPTUREBLT);
        SelectObject(mem, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).unwrap_or(0),
                biWidth: w,
                biHeight: -h, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let len = usize::try_from(w).unwrap_or(0) * usize::try_from(h).unwrap_or(0) * 4;
        let mut pixels = vec![0_u8; len];
        let lines = if copied == 0 {
            0
        } else {
            GetDIBits(
                mem,
                bitmap,
                0,
                u32::try_from(h).unwrap_or(0),
                pixels.as_mut_ptr().cast(),
                &raw mut info,
                DIB_RGB_COLORS,
            )
        };
        DeleteObject(bitmap as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        if lines != h {
            return Err(failed("copy"));
        }
        // BGRA → RGBA, opaque.
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        Ok(RawImage {
            width: u32::try_from(w).unwrap_or(0),
            height: u32::try_from(h).unwrap_or(0),
            rgba: pixels,
        })
    }
}
