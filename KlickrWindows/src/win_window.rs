use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_CLOAKED,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW,
    GWL_EXSTYLE, HTCAPTION, HWND_NOTOPMOST, HWND_TOPMOST, SPI_GETHIGHCONTRAST, SPI_GETWORKAREA,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, WM_NCLBUTTONDOWN, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

const TRAY_ICON_ID: u32 = 1;
const DEFAULT_DPI: u32 = 96;

static HIDE_CLOCK_EPOCH: OnceLock<Instant> = OnceLock::new();
static LAST_FOCUS_HIDE_MS: AtomicU64 = AtomicU64::new(0);
static POPOVER_CLOAKED: AtomicBool = AtomicBool::new(false);
static PREV_FOREGROUND_HWND: AtomicIsize = AtomicIsize::new(0);
static LAST_DRAGGED_POS: OnceLock<Mutex<Option<(i32, i32)>>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskbarEdge {
    Bottom,
    Top,
    Left,
    Right,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn monotonic_ms() -> u64 {
    let epoch = HIDE_CLOCK_EPOCH.get_or_init(Instant::now);
    epoch.elapsed().as_millis().min(u64::MAX as u128) as u64
}

/// Applies Windows 11 rounded corners (`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`),
/// immersive dark-mode chrome (`DWMWA_USE_IMMERSIVE_DARK_MODE`), and a subtle matching
/// outer border color (`DWMWA_BORDER_COLOR`) so the app renders a single crisp hairline.
pub fn apply_win11_style(hwnd: isize, dark: bool) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    // SAFETY: `raw_hwnd` is a non-zero Win32 window handle and pointers reference initialized stack values of matching byte size.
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

        // DWMWA_BORDER_COLOR = 34 (COLORREF is 0x00BBGGRR); ignored cleanly on Windows 10.
        const DWMWA_BORDER_COLOR_ATTR: u32 = 34;
        let border_colorref: u32 = if detect_high_contrast() {
            0x00FF_FFFF
        } else if dark {
            0x0034_2F2F
        } else {
            0x00DC_D6D6
        };
        let _ = DwmSetWindowAttribute(
            raw_hwnd,
            DWMWA_BORDER_COLOR_ATTR,
            (&border_colorref as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Immediately hides and removes taskbar/Alt+Tab presence on startup before
/// `eframe 0.31.1`'s first-frame `window.set_visible(true)` executes.
pub fn apply_startup_hidden(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    if set_dwm_cloak(raw_hwnd, true) {
        set_popover_hidden_ex_style(raw_hwnd, true);
        POPOVER_CLOAKED.store(true, Ordering::Release);
    } else {
        POPOVER_CLOAKED.store(false, Ordering::Release);
        unsafe {
            ShowWindow(raw_hwnd, SW_HIDE);
        }
    }
}

/// Anchors (or restores the user-dragged position on a valid monitor), applies
/// `HWND_TOPMOST` / `HWND_NOTOPMOST`, shows the window with taskbar presence so
/// Minimize works cleanly, and returns whether `SetForegroundWindow` succeeded.
pub fn show_popover(
    hwnd: isize,
    tray_hwnd: usize,
    logical_w: f32,
    logical_h: f32,
    always_on_top: bool,
    use_saved_pos: bool,
) -> bool {
    if hwnd == 0 {
        return false;
    }
    let raw_hwnd = hwnd as HWND;

    // Remember the previously focused window so Close-to-tray/Escape can restore it.
    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_null() && fg != raw_hwnd {
        PREV_FOREGROUND_HWND.store(fg as isize, Ordering::Release);
    }

    let (work, monitor, anchor_rect, cursor, dpi) = if use_saved_pos {
        if let Some((sx, sy)) = saved_dragged_pos() {
            let pt = POINT { x: sx, y: sy };
            let (w, m, d) = query_monitor_for_point(pt);
            (w, m, None, pt, d)
        } else {
            query_anchor_geometry(tray_hwnd)
        }
    } else {
        query_anchor_geometry(tray_hwnd)
    };

    let margin = scale_px(8.0, dpi);
    let gap = scale_px(8.0, dpi);
    let max_w = (work.right - work.left - 2 * margin).max(1);
    let max_h = (work.bottom - work.top - 2 * margin).max(1);
    let w = scale_px(logical_w, dpi).min(max_w);
    let h = scale_px(logical_h, dpi).min(max_h);
    let (x, y) = if use_saved_pos {
        if let Some((sx, sy)) = saved_dragged_pos() {
            let min_x = work.left + margin;
            let max_x = (work.right - margin - w).max(min_x);
            let min_y = work.top + margin;
            let max_y = (work.bottom - margin - h).max(min_y);
            (sx.clamp(min_x, max_x), sy.clamp(min_y, max_y))
        } else {
            compute_popover_position(
                work,
                monitor,
                anchor_rect,
                cursor,
                w,
                h,
                gap,
                margin,
                scale_px(96.0, dpi),
            )
        }
    } else {
        compute_popover_position(
            work,
            monitor,
            anchor_rect,
            cursor,
            w,
            h,
            gap,
            margin,
            scale_px(96.0, dpi),
        )
    };

    // SAFETY: `raw_hwnd` is the active `eframe` popover HWND on the UI thread.
    set_popover_hidden_ex_style(raw_hwnd, false);
    if set_dwm_cloak(raw_hwnd, false) {
        POPOVER_CLOAKED.store(false, Ordering::Release);
    } else {
        POPOVER_CLOAKED.store(query_dwm_cloaked(raw_hwnd), Ordering::Release);
    }
    unsafe {
        if IsIconic(raw_hwnd) != 0 {
            ShowWindow(raw_hwnd, SW_RESTORE);
        }
        // Pulse HWND_TOPMOST -> HWND_NOTOPMOST when unpinned so the window reliably
        // surfaces above existing apps even under Windows foreground-activation lock.
        if always_on_top {
            SetWindowPos(raw_hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        } else {
            SetWindowPos(raw_hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
            SetWindowPos(
                raw_hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        ShowWindow(raw_hwnd, SW_SHOW);
        SetForegroundWindow(raw_hwnd) != 0
    }
}

/// Updates z-order dynamically when toggling the Pin (Always on Top) button.
pub fn set_always_on_top(hwnd: isize, always_on_top: bool) {
    if hwnd == 0 {
        return;
    }
    let z_insert = if always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        SetWindowPos(
            hwnd as HWND,
            z_insert,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Minimizes the window cleanly to the Windows taskbar (uncloaked + `WS_EX_APPWINDOW`).
pub fn minimize_popover(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    set_popover_hidden_ex_style(raw_hwnd, false);
    if set_dwm_cloak(raw_hwnd, false) {
        POPOVER_CLOAKED.store(false, Ordering::Release);
    }
    unsafe {
        ShowWindow(raw_hwnd, SW_MINIMIZE);
    }
}

/// Records the window's current top-left screen position after a user title-bar drag.
pub fn remember_current_position(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetWindowRect(hwnd as HWND, &mut rect) } != 0 {
        let store = LAST_DRAGGED_POS.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = store.lock() {
            *guard = Some((rect.left, rect.top));
        }
    }
}

pub fn clear_saved_position() {
    let store = LAST_DRAGGED_POS.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = store.lock() {
        *guard = None;
    }
}

fn saved_dragged_pos() -> Option<(i32, i32)> {
    let store = LAST_DRAGGED_POS.get_or_init(|| Mutex::new(None));
    store.lock().ok().and_then(|g| *g)
}

/// Starts a native Win32 caption drag synchronously (avoids `winit 0.30.13`'s async
/// stack-pointer `PostMessageW` bug in `drag_window()`).
pub fn start_window_drag(hwnd: isize, save_pos: bool) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        if GetCursorPos(&mut pt) == 0 {
            return;
        }
        ReleaseCapture();
        let lparam: LPARAM = ((pt.y as i16 as u16 as isize) << 16) | (pt.x as i16 as u16 as isize);
        SendMessageW(raw_hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, lparam);
    }
    if save_pos {
        remember_current_position(hwnd);
    }
}

/// Grants foreground activation permission to the owner process of `hwnd`.
pub fn allow_foreground_for_hwnd(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd as HWND, &mut pid);
        if pid != 0 {
            AllowSetForegroundWindow(pid);
        }
    }
}

/// Ensures a cloaked or `SW_HIDE` window can process `WM_CLOSE` during Quit without hanging.
pub fn wake_for_quit(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    let _ = set_dwm_cloak(raw_hwnd, true);
    unsafe {
        if IsWindowVisible(raw_hwnd) == 0 {
            ShowWindow(raw_hwnd, SW_SHOW);
        }
    }
}

pub fn hide_popover(hwnd: isize, from_focus_loss: bool) {
    if hwnd == 0 {
        return;
    }
    let raw_hwnd = hwnd as HWND;
    let now = monotonic_ms().max(1);
    if from_focus_loss {
        LAST_FOCUS_HIDE_MS.store(now, Ordering::Release);
    }

    // Release focus back to the previous window so hidden popover never captures typing.
    if !from_focus_loss {
        let fg = unsafe { GetForegroundWindow() };
        if fg == raw_hwnd {
            let prev = PREV_FOREGROUND_HWND.load(Ordering::Acquire) as HWND;
            if !prev.is_null() && prev != raw_hwnd && unsafe { IsWindow(prev) != 0 } {
                unsafe {
                    SetForegroundWindow(prev);
                }
            }
        }
    }

    // Prefer DWM cloaking + toolwindow/layered click-through ex-styles over `ShowWindow(SW_HIDE)`.
    // On Windows, clearing `WS_VISIBLE` prevents `WM_PAINT` from firing for pending
    // `winit`/`eframe` redraws, leaving the event loop stuck in `ControlFlow::Poll`
    // at ~100% single-core CPU until the popover is reopened.
    if set_dwm_cloak(raw_hwnd, true) {
        set_popover_hidden_ex_style(raw_hwnd, true);
        POPOVER_CLOAKED.store(true, Ordering::Release);
    } else {
        POPOVER_CLOAKED.store(false, Ordering::Release);
        // SAFETY: `raw_hwnd` is a non-zero Win32 window handle owned by this process.
        unsafe {
            ShowWindow(raw_hwnd, SW_HIDE);
        }
    }
}

pub fn ms_since_last_focus_hide() -> u64 {
    let last = LAST_FOCUS_HIDE_MS.load(Ordering::Acquire);
    if last == 0 {
        return u64::MAX;
    }
    monotonic_ms().saturating_sub(last)
}

pub fn is_minimized(hwnd: isize) -> bool {
    hwnd != 0 && unsafe { IsIconic(hwnd as HWND) != 0 }
}

pub fn needs_hidden_ex_style(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let required =
        (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED) as isize;
    let forbidden = WS_EX_APPWINDOW as isize;
    let current = unsafe { GetWindowLongPtrW(hwnd as HWND, GWL_EXSTYLE) };
    (current & required) != required || (current & forbidden) != 0
}

pub fn is_window_visible(hwnd: isize) -> bool {
    if hwnd == 0 || POPOVER_CLOAKED.load(Ordering::Acquire) {
        return false;
    }
    let raw_hwnd = hwnd as HWND;
    unsafe {
        IsWindowVisible(raw_hwnd) != 0 && IsIconic(raw_hwnd) == 0 && !query_dwm_cloaked(raw_hwnd)
    }
}

fn query_dwm_cloaked(raw_hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            raw_hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    hr == 0 && cloaked != 0
}

fn set_dwm_cloak(raw_hwnd: HWND, cloak: bool) -> bool {
    let val: BOOL = if cloak { 1 } else { 0 };
    // SAFETY: `raw_hwnd` is non-null and `val` is a live stack `BOOL`.
    let hr = unsafe {
        DwmSetWindowAttribute(
            raw_hwnd,
            DWMWA_CLOAK as u32,
            (&val as *const BOOL).cast::<c_void>(),
            std::mem::size_of::<BOOL>() as u32,
        )
    };
    hr == 0
}

fn set_popover_hidden_ex_style(raw_hwnd: HWND, hidden: bool) {
    let hidden_bits =
        (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED) as isize;
    let visible_bits = WS_EX_APPWINDOW as isize;
    // SAFETY: Updates only window chrome/hit-test/activation ex-style bits on our own popover HWND.
    unsafe {
        let current = GetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE);
        let next = if hidden {
            (current | hidden_bits) & !visible_bits
        } else {
            (current & !hidden_bits) | visible_bits
        };
        if next != current {
            SetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE, next);
            SetWindowPos(
                raw_hwnd,
                ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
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

fn monitor_dpi_or_default(hmonitor: HMONITOR) -> u32 {
    if hmonitor.is_null() {
        return DEFAULT_DPI;
    }
    let mut dpi_x: u32 = 0;
    let mut dpi_y: u32 = 0;
    let hr = unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    if hr == 0 && dpi_x > 0 {
        dpi_x
    } else {
        DEFAULT_DPI
    }
}

fn query_monitor_for_point(pt: POINT) -> (RECT, RECT, u32) {
    let hmonitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    if !hmonitor.is_null() {
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmonitor, &mut mi) } != 0 {
            let dpi = monitor_dpi_or_default(hmonitor);
            return (mi.rcWork, mi.rcMonitor, dpi);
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
    (work, work, DEFAULT_DPI)
}

fn query_anchor_geometry(tray_hwnd: usize) -> (RECT, RECT, Option<RECT>, POINT, u32) {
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

    let (work, monitor, mon_dpi) = query_monitor_for_point(anchor_pt);
    let dpi = if mon_dpi > 0 {
        mon_dpi
    } else {
        window_dpi_or_default(tray_hwnd as HWND)
    };
    (work, monitor, anchor_rect, cursor, dpi)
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
    near_threshold: i32,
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
    } else if cursor_near_taskbar(cursor, work, monitor, near_threshold) {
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
            396,
            640,
            8,
            8,
            96,
        );
        assert!(x >= 8 && x + 396 <= 1920 - 8);
        assert_eq!(y, 1032 - 640 - 8);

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
            compute_popover_position(work_top, mon, Some(anchor_top), cursor, 396, 640, 8, 8, 96);
        assert!(x_top >= 8 && x_top + 396 <= 1920 - 8);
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
            396,
            640,
            8,
            8,
            96,
        );
        assert_eq!(x_left, 64 + 8);
        assert!(y_left >= 8 && y_left + 640 <= 1080 - 8);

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
            396,
            640,
            8,
            8,
            96,
        );
        assert_eq!(x_right, 1856 - 396 - 8);
        assert!(y_right >= 8 && y_right + 640 <= 1080 - 8);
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
            396,
            640,
            8,
            8,
            96,
        );
        assert!(x >= -1920 + 8 && x + 396 <= -8);
        assert_eq!(y, 1032 - 640 - 8);
    }
}
