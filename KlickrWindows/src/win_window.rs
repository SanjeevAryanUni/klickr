use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use windows_sys::Win32::Foundation::{BOOL, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWCP_ROUND, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, IsWindowVisible, SetForegroundWindow, SetWindowPos, ShowWindow,
    SystemParametersInfoW, HWND_TOPMOST, SPI_GETHIGHCONTRAST, SPI_GETWORKAREA, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW,
};

const TRAY_ICON_ID: u32 = 1;
const DEFAULT_DPI: u32 = 96;

static HIDE_CLOCK_EPOCH: OnceLock<Instant> = OnceLock::new();
static LAST_HIDE_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskbarEdge {
    Bottom,
    Top,
    Left,
    Right,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn monotonic_ms() -> u64 {
    let epoch = HIDE_CLOCK_EPOCH.get_or_init(Instant::now);
    epoch.elapsed().as_millis().min(u64::MAX as u128) as u64
}

/// Applies Windows 11 rounded corners (`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`)
/// and immersive dark-mode border treatment (`DWMWA_USE_IMMERSIVE_DARK_MODE`).
pub fn apply_win11_style(hwnd: isize, dark: bool) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    unsafe {
        let dark_val: BOOL = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            raw_hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_val as *const BOOL).cast::<c_void>(),
            std::mem::size_of::<BOOL>() as u32,
        );

        let corner_pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            raw_hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            std::ptr::addr_of!(corner_pref).cast::<c_void>(),
            std::mem::size_of_val(&corner_pref) as u32,
        );
    }
}

/// Positions `hwnd` near the tray icon using physical pixel dimensions `(width_px, height_px)`
/// without altering visibility or stealing focus.
pub fn position_near_tray(hwnd: isize, tray_hwnd: usize, width_px: i32, height_px: i32) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    let (work, monitor, anchor_rect, cursor) = query_anchor_geometry(tray_hwnd);
    let dpi = window_dpi_or_default(raw_hwnd);
    let gap = scale_px(8.0, dpi);
    let margin = scale_px(8.0, dpi);
    let (x, y) = compute_popover_position(
        work,
        monitor,
        anchor_rect,
        cursor,
        width_px.max(1),
        height_px.max(1),
        gap,
        margin,
    );
    unsafe {
        SetWindowPos(
            raw_hwnd,
            HWND_TOPMOST,
            x,
            y,
            width_px.max(1),
            height_px.max(1),
            SWP_NOACTIVATE,
        );
    }
}

/// Anchors the popover cleanly beside the tray icon on any taskbar edge and mixed-DPI monitor,
/// shows it as `HWND_TOPMOST`, and brings it to the foreground.
pub fn show_popover(hwnd: isize, tray_hwnd: usize, logical_w: f32, logical_h: f32) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    let (work, monitor, anchor_rect, cursor) = query_anchor_geometry(tray_hwnd);

    // Move first to the anchor monitor so GetDpiForWindow reports the target monitor's DPI
    // even across mixed-DPI multi-monitor setups.
    let seed_pt = anchor_rect
        .map(|r| POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        })
        .unwrap_or(cursor);
    unsafe {
        SetWindowPos(
            raw_hwnd,
            HWND_TOPMOST,
            seed_pt.x.clamp(work.left, work.right),
            seed_pt.y.clamp(work.top, work.bottom),
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }

    let dpi = window_dpi_or_default(raw_hwnd);
    let w = scale_px(logical_w, dpi);
    let h = scale_px(logical_h, dpi);
    let gap = scale_px(8.0, dpi);
    let margin = scale_px(8.0, dpi);
    let (x, y) =
        compute_popover_position(work, monitor, anchor_rect, cursor, w, h, gap, margin);

    unsafe {
        SetWindowPos(raw_hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        ShowWindow(raw_hwnd, SW_SHOW);
        SetForegroundWindow(raw_hwnd);
    }
}

/// Asynchronously reveals and positions a hidden `eframe` popover from the tray thread
/// without blocking and without flashing at `(0, 0)`, waking `winit` to process `ShowPopover`.
pub fn prepare_show_async(hwnd: isize, tray_hwnd: usize, logical_w: f32, logical_h: f32) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    let (work, monitor, anchor_rect, cursor) = query_anchor_geometry(tray_hwnd);
    let dpi = if tray_hwnd != 0 {
        window_dpi_or_default(tray_hwnd as HWND)
    } else {
        window_dpi_or_default(raw_hwnd)
    };
    let w = scale_px(logical_w, dpi);
    let h = scale_px(logical_h, dpi);
    let gap = scale_px(8.0, dpi);
    let margin = scale_px(8.0, dpi);
    let (x, y) =
        compute_popover_position(work, monitor, anchor_rect, cursor, w, h, gap, margin);

    unsafe {
        SetWindowPos(
            raw_hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_ASYNCWINDOWPOS | SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
    }
}

pub fn hide_popover(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    LAST_HIDE_MS.store(monotonic_ms().max(1), Ordering::Release);
    unsafe {
        ShowWindow(hwnd as HWND, SW_HIDE);
    }
}

pub fn ms_since_last_hide() -> u64 {
    let last = LAST_HIDE_MS.load(Ordering::Acquire);
    if last == 0 {
        return u64::MAX;
    }
    monotonic_ms().saturating_sub(last)
}

pub fn is_window_visible(hwnd: isize) -> bool {
    hwnd != 0 && unsafe { IsWindowVisible(hwnd as HWND) != 0 }
}

/// Reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.
/// Defaults to `true` (dark mode) when the registry value is absent.
pub fn detect_dark_mode() -> bool {
    let subkey = to_wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value_name = to_wide_null("AppsUseLightTheme");
    let mut value: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;

    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    if status == 0 && size == std::mem::size_of::<u32>() as u32 {
        value == 0
    } else {
        true
    }
}

/// Reads Windows High Contrast state via `SPI_GETHIGHCONTRAST`.
pub fn detect_high_contrast() -> bool {
    unsafe {
        let mut hc: HIGHCONTRASTW = std::mem::zeroed();
        hc.cbSize = std::mem::size_of::<HIGHCONTRASTW>() as u32;
        let ok = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            (&mut hc as *mut HIGHCONTRASTW).cast::<c_void>(),
            0,
        );
        ok != 0 && (hc.dwFlags & HCF_HIGHCONTRASTON) != 0
    }
}

fn window_dpi_or_default(hwnd: HWND) -> u32 {
    if hwnd.is_null() {
        return DEFAULT_DPI;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        DEFAULT_DPI
    } else {
        dpi
    }
}

fn scale_px(logical: f32, dpi: u32) -> i32 {
    (logical * (dpi as f32 / DEFAULT_DPI as f32))
        .round()
        .max(1.0) as i32
}

fn query_anchor_geometry(tray_hwnd: usize) -> (RECT, RECT, Option<RECT>, POINT) {
    let mut cursor = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut cursor);
    }

    let anchor_rect = query_tray_icon_rect(tray_hwnd);
    let anchor_pt = anchor_rect
        .map(|r| POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        })
        .unwrap_or(cursor);

    let hmonitor = unsafe { MonitorFromPoint(anchor_pt, MONITOR_DEFAULTTONEAREST) };
    if !hmonitor.is_null() {
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmonitor, &mut mi) } != 0 {
            return (mi.rcWork, mi.rcMonitor, anchor_rect, cursor);
        }
    }

    let mut work: RECT = unsafe { std::mem::zeroed() };
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            (&mut work as *mut RECT).cast::<c_void>(),
            0,
        );
    }
    (work, work, anchor_rect, cursor)
}

fn query_tray_icon_rect(tray_hwnd: usize) -> Option<RECT> {
    if tray_hwnd == 0 {
        return None;
    }
    unsafe {
        let mut nii: NOTIFYICONIDENTIFIER = std::mem::zeroed();
        nii.cbSize = std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32;
        nii.hWnd = tray_hwnd as HWND;
        nii.uID = TRAY_ICON_ID;

        let mut rect: RECT = std::mem::zeroed();
        let hr = Shell_NotifyIconGetRect(&nii, &mut rect);
        if hr == 0 && rect.right > rect.left && rect.bottom > rect.top {
            Some(rect)
        } else {
            None
        }
    }
}

fn detect_taskbar_edge(work: RECT, monitor: RECT) -> TaskbarEdge {
    if work.bottom < monitor.bottom {
        TaskbarEdge::Bottom
    } else if work.top > monitor.top {
        TaskbarEdge::Top
    } else if work.left > monitor.left {
        TaskbarEdge::Left
    } else if work.right < monitor.right {
        TaskbarEdge::Right
    } else {
        TaskbarEdge::Bottom
    }
}

fn cursor_near_taskbar(cursor: POINT, work: RECT, monitor: RECT, threshold: i32) -> bool {
    match detect_taskbar_edge(work, monitor) {
        TaskbarEdge::Bottom => cursor.y >= work.bottom - threshold,
        TaskbarEdge::Top => cursor.y <= work.top + threshold,
        TaskbarEdge::Left => cursor.x <= work.left + threshold,
        TaskbarEdge::Right => cursor.x >= work.right - threshold,
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_popover_position(
    work: RECT,
    monitor: RECT,
    anchor_rect: Option<RECT>,
    cursor: POINT,
    width: i32,
    height: i32,
    gap: i32,
    margin: i32,
) -> (i32, i32) {
    let edge = detect_taskbar_edge(work, monitor);
    let (raw_x, raw_y) = if let Some(rect) = anchor_rect {
        let cx = (rect.left + rect.right) / 2;
        let cy = (rect.top + rect.bottom) / 2;
        match edge {
            TaskbarEdge::Bottom => (cx - width / 2, work.bottom - height - gap),
            TaskbarEdge::Top => (cx - width / 2, work.top + gap),
            TaskbarEdge::Left => (work.left + gap, cy - height / 2),
            TaskbarEdge::Right => (work.right - width - gap, cy - height / 2),
        }
    } else if cursor_near_taskbar(cursor, work, monitor, 96) {
        match edge {
            TaskbarEdge::Bottom => (cursor.x - width / 2, work.bottom - height - gap),
            TaskbarEdge::Top => (cursor.x - width / 2, work.top + gap),
            TaskbarEdge::Left => (work.left + gap, cursor.y - height / 2),
            TaskbarEdge::Right => (work.right - width - gap, cursor.y - height / 2),
        }
    } else {
        // Fallback when triggered via second-instance launch or Start Menu without tray rect.
        match edge {
            TaskbarEdge::Bottom => (work.right - width - margin, work.bottom - height - margin),
            TaskbarEdge::Top => (work.right - width - margin, work.top + margin),
            TaskbarEdge::Left => (work.left + margin, work.bottom - height - margin),
            TaskbarEdge::Right => (work.right - width - margin, work.bottom - height - margin),
        }
    };

    let min_x = work.left + margin;
    let max_x = (work.right - margin - width).max(min_x);
    let min_y = work.top + margin;
    let max_y = (work.bottom - margin - height).max(min_y);

    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popover_anchors_and_clamps_for_all_taskbar_edges() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let cursor = POINT { x: 1800, y: 1060 };

        // Bottom taskbar
        let work_bottom = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let anchor_bottom = RECT {
            left: 1790,
            top: 1040,
            right: 1814,
            bottom: 1064,
        };
        let (x, y) = compute_popover_position(
            work_bottom,
            mon,
            Some(anchor_bottom),
            cursor,
            368,
            616,
            8,
            8,
        );
        assert!(x >= 8 && x + 368 <= 1920 - 8);
        assert_eq!(y, 1032 - 616 - 8);

        // Top taskbar
        let work_top = RECT {
            left: 0,
            top: 48,
            right: 1920,
            bottom: 1080,
        };
        let anchor_top = RECT {
            left: 1700,
            top: 12,
            right: 1724,
            bottom: 36,
        };
        let (x_top, y_top) =
            compute_popover_position(work_top, mon, Some(anchor_top), cursor, 368, 616, 8, 8);
        assert!(x_top >= 8 && x_top + 368 <= 1920 - 8);
        assert_eq!(y_top, 48 + 8);

        // Left taskbar
        let work_left = RECT {
            left: 64,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let anchor_left = RECT {
            left: 20,
            top: 980,
            right: 44,
            bottom: 1004,
        };
        let (x_left, y_left) = compute_popover_position(
            work_left,
            mon,
            Some(anchor_left),
            cursor,
            368,
            616,
            8,
            8,
        );
        assert_eq!(x_left, 64 + 8);
        assert!(y_left >= 8 && y_left + 616 <= 1080 - 8);

        // Right taskbar
        let work_right = RECT {
            left: 0,
            top: 0,
            right: 1856,
            bottom: 1080,
        };
        let anchor_right = RECT {
            left: 1876,
            top: 980,
            right: 1900,
            bottom: 1004,
        };
        let (x_right, y_right) = compute_popover_position(
            work_right,
            mon,
            Some(anchor_right),
            cursor,
            368,
            616,
            8,
            8,
        );
        assert_eq!(x_right, 1856 - 368 - 8);
        assert!(y_right >= 8 && y_right + 616 <= 1080 - 8);
    }

    #[test]
    fn popover_clamps_on_negative_secondary_monitor_coords() {
        let mon = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1032,
        };
        let anchor = RECT {
            left: -40,
            top: 1040,
            right: -16,
            bottom: 1064,
        };
        let (x, y) = compute_popover_position(
            work,
            mon,
            Some(anchor),
            POINT { x: -28, y: 1052 },
            368,
            616,
            8,
            8,
        );
        assert!(x >= -1920 + 8 && x + 368 <= -8);
        assert_eq!(y, 1032 - 616 - 8);
    }
}
