use std::cell::{Cell, RefCell};
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, EndMenu, FindWindowW, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, IsWindow, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenu,
    TranslateMessage, GWLP_USERDATA, HICON, HMENU, HWND_BROADCAST, ICONINFO, MF_CHECKED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
    SM_CXSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_CONTEXTMENU, WM_DESTROY, WM_DPICHANGED, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_NULL, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETTINGCHANGE,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use klickr::pack::SoundPack;

use crate::state::{AppState, AppStatus, UiCommand};
use crate::{hook, hotkey, win_window};

pub const MSG_SHOW_POPOVER_NAME: &str = "KlickrShowPopover";

pub const WM_TRAYICON: u32 = WM_APP + 1;
pub const WM_STATUS_CHANGED: u32 = WM_APP + 2;
pub const WM_HOTKEY_SETTING_CHANGED: u32 = WM_APP + 10;

const TRAY_ICON_ID: u32 = 1;
const WINDOW_CLASS: &str = "KlickrTrayWindowClass";
const BRAND_ICON_64_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

const CMD_OPEN_POPOVER: usize = 1000;
const CMD_TOGGLE_MUTE: usize = 1001;
const CMD_TEST_SOUND: usize = 1010;
const CMD_STOP_DEMO: usize = 1012;
const CMD_QUIT: usize = 1013;
const CMD_PACK_BASE: usize = 2000;

/// Owns the dedicated Win32 tray window thread and tears down the notification icon cleanly.
pub struct TrayHandle {
    state: Arc<AppState>,
    stopping_from_main: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl TrayHandle {
    pub fn stop(&mut self) {
        self.stopping_from_main.store(true, Ordering::Release);
        let hwnd = self.state.tray_hwnd();
        if hwnd != 0 {
            // SAFETY: Verify `hwnd` is still a valid Win32 window before ending menus and posting `WM_CLOSE`.
            unsafe {
                if IsWindow(hwnd as HWND) != 0 {
                    EndMenu();
                    PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
                }
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

struct IconSet {
    active: HICON,
    muted: HICON,
    mic_active: HICON,
    excluded_app: HICON,
    error: HICON,
}

impl IconSet {
    unsafe fn create(size: i32, high_contrast: bool) -> Self {
        Self {
            active: create_status_icon(AppStatus::Active, size, high_contrast),
            muted: create_status_icon(AppStatus::Muted, size, high_contrast),
            mic_active: create_status_icon(AppStatus::MicActive, size, high_contrast),
            excluded_app: create_status_icon(AppStatus::ExcludedApp, size, high_contrast),
            error: create_status_icon(AppStatus::Error, size, high_contrast),
        }
    }

    fn icon_for(&self, status: AppStatus) -> HICON {
        match status {
            AppStatus::Active => self.active,
            AppStatus::Muted => self.muted,
            AppStatus::MicActive => self.mic_active,
            AppStatus::ExcludedApp => self.excluded_app,
            AppStatus::Error => self.error,
        }
    }

    unsafe fn destroy(&mut self) {
        for icon in [
            &mut self.active,
            &mut self.muted,
            &mut self.mic_active,
            &mut self.excluded_app,
            &mut self.error,
        ] {
            if !icon.is_null() {
                DestroyIcon(*icon);
                *icon = ptr::null_mut();
            }
        }
    }
}

struct TrayContext {
    state: Arc<AppState>,
    hwnd: HWND,
    stopping_from_main: Arc<AtomicBool>,
    cleaned_up: Cell<bool>,
    icons: RefCell<IconSet>,
    icon_size: Cell<i32>,
    high_contrast: Cell<bool>,
    menu_packs: RefCell<Vec<SoundPack>>,
    show_popover_msg: u32,
    taskbar_created_msg: u32,
    was_visible_on_lbuttondown: Cell<bool>,
    suppress_next_lbuttonup: Cell<bool>,
}

fn escape_menu_ampersands(s: &str) -> String {
    s.replace('&', "&&")
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn copy_tip(dest: &mut [u16; 128], text: &str) {
    dest.fill(0);
    let mut len = 0usize;
    for ch in text.chars() {
        let mut buf = [0u16; 2];
        let units = ch.encode_utf16(&mut buf);
        if len + units.len() > 127 {
            break;
        }
        dest[len..len + units.len()].copy_from_slice(units);
        len += units.len();
    }
}

/// Signals an already-running Klickr instance to reveal its popover cleanly.
pub fn signal_existing_instance() {
    let msg_name = to_wide_null(MSG_SHOW_POPOVER_NAME);
    let class_name = to_wide_null(WINDOW_CLASS);
    unsafe {
        let msg = RegisterWindowMessageW(msg_name.as_ptr());
        if msg == 0 {
            return;
        }
        let existing = FindWindowW(class_name.as_ptr(), ptr::null());
        if !existing.is_null() {
            win_window::allow_foreground_for_hwnd(existing as isize);
            PostMessageW(existing, msg, 0, 0);
        } else {
            PostMessageW(HWND_BROADCAST, msg, 0, 0);
        }
    }
}

/// Spawns the hidden Win32 tray window message loop on a dedicated thread.
pub fn run_tray_thread(state: Arc<AppState>) -> TrayHandle {
    let thread_state = Arc::clone(&state);
    let stopping_from_main = Arc::new(AtomicBool::new(false));
    let thread_stopping = Arc::clone(&stopping_from_main);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<()>(1);

    let handle = thread::Builder::new()
        .name("klickr-tray".to_string())
        .spawn(move || run_tray_loop(thread_state, thread_stopping, ready_tx))
        .ok();

    let _ = ready_rx.recv();

    TrayHandle {
        state,
        stopping_from_main,
        handle,
    }
}

fn run_tray_loop(
    state: Arc<AppState>,
    stopping_from_main: Arc<AtomicBool>,
    ready_tx: mpsc::SyncSender<()>,
) {
    let class_name = to_wide_null(WINDOW_CLASS);
    let title = to_wide_null("Klickr");
    let show_msg_name = to_wide_null(MSG_SHOW_POPOVER_NAME);

    unsafe {
        let hinstance = GetModuleHandleW(ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class_name.as_ptr();
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            ptr::null(),
        );
        if hwnd.is_null() {
            let _ = ready_tx.send(());
            return;
        }

        let show_popover_msg = RegisterWindowMessageW(show_msg_name.as_ptr());
        let taskbar_created_name = to_wide_null("TaskbarCreated");
        let taskbar_created_msg = RegisterWindowMessageW(taskbar_created_name.as_ptr());
        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d == 0 {
                96
            } else {
                d
            }
        };
        let icon_size = small_icon_size_for_dpi(dpi);
        let high_contrast = win_window::detect_high_contrast();
        let icons = IconSet::create(icon_size, high_contrast);
        let initial_packs = state.packs_snapshot();

        let ctx = Box::into_raw(Box::new(TrayContext {
            state: Arc::clone(&state),
            hwnd,
            stopping_from_main,
            cleaned_up: Cell::new(false),
            icons: RefCell::new(icons),
            icon_size: Cell::new(icon_size),
            high_contrast: Cell::new(high_contrast),
            menu_packs: RefCell::new(initial_packs),
            show_popover_msg,
            taskbar_created_msg,
            was_visible_on_lbuttondown: Cell::new(false),
            suppress_next_lbuttonup: Cell::new(false),
        }));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx as isize);
        state.set_tray_hwnd(hwnd as usize);

        add_tray_icon(&*ctx);
        apply_hotkey_registration(&*ctx, state.config_snapshot().hotkey_enabled);
        let _ = ready_tx.send(());

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Teardown strictly after the message loop exits, guarding against double-destroy
        // if `WM_DESTROY` already ran before the loop terminated.
        // SAFETY: `ctx` was allocated via `Box::into_raw` on this thread and is freed once below.
        let ctx_ref = &*ctx;
        if !ctx_ref.cleaned_up.replace(true) {
            hotkey::unregister_mute_hotkey(hwnd);
            remove_tray_icon(hwnd);
        }
        state.set_tray_hwnd(0);
        if IsWindow(hwnd) != 0 {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        let mut owned = Box::from_raw(ctx);
        owned.icons.get_mut().destroy();
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TrayContext;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    // Shared reference avoids &mut aliasing UB during TrackPopupMenu's nested modal message pump.
    let ctx = &*ptr;

    if ctx.show_popover_msg != 0 && msg == ctx.show_popover_msg {
        reveal_popover_from_tray(ctx);
        return 0;
    }
    if ctx.taskbar_created_msg != 0 && msg == ctx.taskbar_created_msg {
        add_tray_icon(ctx);
        return 0;
    }

    match msg {
        WM_TRAYICON => {
            let event = (lparam as u32) & 0xFFFF;
            match event {
                WM_LBUTTONDOWN => {
                    ctx.suppress_next_lbuttonup.set(false);
                    let pop_hwnd = ctx.state.popover_hwnd();
                    ctx.was_visible_on_lbuttondown
                        .set(win_window::is_window_visible(pop_hwnd));
                }
                WM_LBUTTONUP => {
                    if ctx.suppress_next_lbuttonup.replace(false) {
                        ctx.was_visible_on_lbuttondown.set(false);
                    } else {
                        handle_left_click_toggle(ctx);
                    }
                }
                WM_LBUTTONDBLCLK => {
                    ctx.was_visible_on_lbuttondown.set(false);
                    ctx.suppress_next_lbuttonup.set(true);
                    toggle_mute(ctx);
                }
                WM_MBUTTONUP => {
                    toggle_mute(ctx);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    ctx.was_visible_on_lbuttondown.set(false);
                    ctx.suppress_next_lbuttonup.set(false);
                    show_context_menu(ctx);
                }
                _ => {}
            }
            0
        }
        WM_STATUS_CHANGED => {
            modify_tray_icon(ctx);
            0
        }
        WM_HOTKEY_SETTING_CHANGED => {
            let enabled = ctx.state.config_snapshot().hotkey_enabled;
            apply_hotkey_registration(ctx, enabled);
            0
        }
        WM_HOTKEY => {
            if wparam as i32 == hotkey::HOTKEY_MUTE_ID && ctx.state.config_snapshot().hotkey_enabled
            {
                toggle_mute(ctx);
            }
            0
        }
        WM_POWERBROADCAST => {
            if wparam == PBT_APMSUSPEND as usize {
                hook::reset_tracker();
            } else if wparam == PBT_APMRESUMESUSPEND as usize
                || wparam == PBT_APMRESUMEAUTOMATIC as usize
            {
                hook::reset_tracker();
                ctx.state.trigger_audio_rebuild();
            }
            0
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            let dpi = if new_dpi == 0 { 96 } else { new_dpi };
            let next_size = small_icon_size_for_dpi(dpi);
            if next_size != ctx.icon_size.get() {
                ctx.icon_size.set(next_size);
                rebuild_tray_icons(ctx);
                modify_tray_icon(ctx);
            }
            0
        }
        WM_SETTINGCHANGE => {
            let hc = win_window::detect_high_contrast();
            let dpi = {
                let d = GetDpiForWindow(hwnd);
                if d == 0 {
                    96
                } else {
                    d
                }
            };
            let next_size = small_icon_size_for_dpi(dpi);
            if hc != ctx.high_contrast.get() || next_size != ctx.icon_size.get() {
                ctx.high_contrast.set(hc);
                ctx.icon_size.set(next_size);
                rebuild_tray_icons(ctx);
                modify_tray_icon(ctx);
            }
            ctx.state.request_repaint_if_visible();
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            handle_command(ctx, cmd);
            0
        }
        WM_CLOSE => {
            ctx.state.set_tray_hwnd(0);
            if !ctx.stopping_from_main.load(Ordering::Acquire) {
                ctx.state.stop_demo();
                ctx.state.send_ui_command(UiCommand::Quit);
                let pop_hwnd = ctx.state.popover_hwnd();
                if pop_hwnd != 0 {
                    win_window::wake_for_quit(pop_hwnd);
                    // SAFETY: `pop_hwnd` is the active `eframe` popover window handle.
                    PostMessageW(pop_hwnd as HWND, WM_CLOSE, 0, 0);
                }
            }
            // Exit the loop so `run_tray_loop` removes the icon/hotkey and destroys `hwnd` once.
            PostQuitMessage(0);
            0
        }
        WM_DESTROY => {
            ctx.state.set_tray_hwnd(0);
            if !ctx.cleaned_up.replace(true) {
                hotkey::unregister_mute_hotkey(hwnd);
                remove_tray_icon(hwnd);
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn handle_left_click_toggle(ctx: &TrayContext) {
    let pop_hwnd = ctx.state.popover_hwnd();
    let was_visible_on_down = ctx.was_visible_on_lbuttondown.replace(false);
    let is_visible_now = win_window::is_window_visible(pop_hwnd);
    let just_hid_from_focus = win_window::ms_since_last_focus_hide() < 220;

    if was_visible_on_down || is_visible_now || just_hid_from_focus {
        ctx.state.send_ui_command(UiCommand::HidePopover);
    } else {
        reveal_popover_from_tray(ctx);
    }
}

fn reveal_popover_from_tray(ctx: &TrayContext) {
    // Perform all Win32 style/cloak/position updates on the UI thread to avoid
    // cross-thread synchronous `SetWindowPos` deadlocks with `rfd`/WGL loops.
    ctx.state.send_ui_command(UiCommand::ShowPopover);
}

unsafe fn apply_hotkey_registration(ctx: &TrayContext, enabled: bool) {
    if enabled {
        match hotkey::register_mute_hotkey(ctx.hwnd) {
            Ok(()) => ctx.state.set_hotkey_error(None),
            Err(err) => ctx.state.set_hotkey_error(Some(err)),
        }
    } else {
        hotkey::unregister_mute_hotkey(ctx.hwnd);
        ctx.state.set_hotkey_error(None);
    }
}

unsafe fn rebuild_tray_icons(ctx: &TrayContext) {
    let new_set = IconSet::create(ctx.icon_size.get(), ctx.high_contrast.get());
    let mut old_set = std::mem::replace(&mut *ctx.icons.borrow_mut(), new_set);
    old_set.destroy();
}

unsafe fn small_icon_size_for_dpi(dpi: u32) -> i32 {
    let sm = GetSystemMetricsForDpi(SM_CXSMICON, dpi);
    sm.clamp(16, 64)
}

fn format_tooltip(status: AppStatus, detail: &str, volume: f64) -> String {
    let detail_trimmed = detail.trim();
    match status {
        AppStatus::Active => format!("Klickr — Active ({}%)", (volume * 100.0).round() as i32),
        AppStatus::Muted => "Klickr — Muted".to_string(),
        AppStatus::MicActive => {
            if detail_trimmed.is_empty() {
                "Klickr — Paused (Mic Active)".to_string()
            } else {
                format!("Klickr — Mic Active ({})", detail_trimmed)
            }
        }
        AppStatus::ExcludedApp => {
            if detail_trimmed.is_empty() {
                "Klickr — Paused (Excluded App)".to_string()
            } else {
                format!("Klickr — Paused ({})", detail_trimmed)
            }
        }
        AppStatus::Error => {
            if detail_trimmed.is_empty() {
                "Klickr — Error".to_string()
            } else {
                format!("Klickr — Error: {}", detail_trimmed)
            }
        }
    }
}

unsafe fn add_tray_icon(ctx: &TrayContext) {
    let status = ctx.state.current_status();
    let detail = ctx.state.status_detail();
    let cfg = ctx.state.config_snapshot();

    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = ctx.icons.borrow().icon_for(status);
    let tip = format_tooltip(status, &detail, cfg.volume);
    copy_tip(&mut nid.szTip, &tip);
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn modify_tray_icon(ctx: &TrayContext) {
    let status = ctx.state.current_status();
    let detail = ctx.state.status_detail();
    let cfg = ctx.state.config_snapshot();

    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_ICON | NIF_TIP;
    nid.hIcon = ctx.icons.borrow().icon_for(status);
    let tip = format_tooltip(status, &detail, cfg.volume);
    copy_tip(&mut nid.szTip, &tip);
    Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn append_text_item(menu: HMENU, id: usize, label: &str, checked: bool) {
    let mut flags = MF_STRING;
    if checked {
        flags |= MF_CHECKED;
    }
    let wide = to_wide_null(label);
    AppendMenuW(menu, flags, id, wide.as_ptr());
}

unsafe fn append_submenu(menu: HMENU, label: &str, submenu: HMENU) {
    if submenu.is_null() {
        return;
    }
    let wide = to_wide_null(label);
    AppendMenuW(menu, MF_POPUP, submenu as usize, wide.as_ptr());
}

unsafe fn append_separator(menu: HMENU) {
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
}

unsafe fn show_context_menu(ctx: &TrayContext) {
    if ctx.state.is_in_modal_dialog() {
        return;
    }
    let cfg = ctx.state.config_snapshot();
    let status = ctx.state.current_status();
    let detail = ctx.state.status_detail();

    let packs = ctx.state.packs_snapshot();
    *ctx.menu_packs.borrow_mut() = packs;

    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }

    let header = match status {
        AppStatus::ExcludedApp if !detail.trim().is_empty() => {
            format!("Klickr — Paused ({})", detail.trim())
        }
        AppStatus::MicActive if !detail.trim().is_empty() => {
            format!("Klickr — Mic Active ({})", detail.trim())
        }
        _ => format!("Klickr — {}", status.label()),
    };
    append_text_item(
        menu,
        CMD_OPEN_POPOVER,
        &escape_menu_ampersands(&header),
        false,
    );
    append_text_item(menu, CMD_OPEN_POPOVER, "&Open Klickr…", false);
    let mute_label = if cfg.is_enabled {
        "&Mute\tCtrl+Shift+M"
    } else {
        "&Resume\tCtrl+Shift+M"
    };
    append_text_item(menu, CMD_TOGGLE_MUTE, mute_label, false);
    append_separator(menu);

    let pack_menu = CreatePopupMenu();
    if !pack_menu.is_null() {
        {
            let menu_packs = ctx.menu_packs.borrow();
            if menu_packs.is_empty() {
                append_text_item(pack_menu, CMD_OPEN_POPOVER, "No sound packs found", false);
            } else {
                for (idx, pack) in menu_packs.iter().enumerate() {
                    let label = if pack.is_custom {
                        format!("{} [Custom] — {}", pack.name, pack.pack_type)
                    } else {
                        format!("{} — {}", pack.name, pack.pack_type)
                    };
                    append_text_item(
                        pack_menu,
                        CMD_PACK_BASE + idx,
                        &escape_menu_ampersands(&label),
                        pack.id == cfg.selected_pack_id,
                    );
                }
            }
        }
        append_submenu(menu, "&Sound Pack", pack_menu);
    }

    append_text_item(menu, CMD_TEST_SOUND, "&Test Sound", false);
    if ctx.state.demo_snapshot().map(|s| s.active).unwrap_or(false) {
        append_text_item(menu, CMD_STOP_DEMO, "S&top Demo", false);
    }
    append_separator(menu);
    append_text_item(menu, CMD_QUIT, "&Quit", false);

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    // Microsoft KB135788: focus hidden owner window so clicking outside dismisses the menu.
    SetForegroundWindow(ctx.hwnd);
    TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        ctx.hwnd,
        ptr::null(),
    );
    PostMessageW(ctx.hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
}

fn toggle_mute(ctx: &TrayContext) {
    let mut cfg = ctx.state.config_snapshot();
    cfg.is_enabled = !cfg.is_enabled;
    if !cfg.is_enabled {
        hook::reset_tracker();
    }
    ctx.state.update_config(cfg);
    unsafe {
        modify_tray_icon(ctx);
    }
    ctx.state.request_repaint_if_visible();
}

fn handle_command(ctx: &TrayContext, cmd: usize) {
    match cmd {
        CMD_OPEN_POPOVER => reveal_popover_from_tray(ctx),
        CMD_TOGGLE_MUTE => toggle_mute(ctx),
        CMD_TEST_SOUND => ctx.state.trigger_test_sound(),
        CMD_STOP_DEMO => ctx.state.stop_demo(),
        CMD_QUIT => {
            ctx.state.stop_demo();
            ctx.state.send_ui_command(UiCommand::Quit);
            let pop_hwnd = ctx.state.popover_hwnd();
            if pop_hwnd != 0 {
                win_window::wake_for_quit(pop_hwnd);
                unsafe {
                    PostMessageW(pop_hwnd as HWND, WM_CLOSE, 0, 0);
                }
            }
            unsafe {
                PostQuitMessage(0);
            }
        }
        c if c >= CMD_PACK_BASE => {
            let selected = ctx.menu_packs.borrow().get(c - CMD_PACK_BASE).cloned();
            if let Some(pack) = selected {
                ctx.state.select_pack(&pack.id);
                ctx.state.request_repaint_if_visible();
            }
        }
        _ => {}
    }
}

pub fn notify_status_changed(state: &AppState) {
    let raw_hwnd = state.tray_hwnd();
    if raw_hwnd != 0 {
        unsafe {
            PostMessageW(raw_hwnd as HWND, WM_STATUS_CHANGED, 0, 0);
        }
    }
}

pub fn notify_hotkey_setting_changed(state: &AppState) {
    let raw_hwnd = state.tray_hwnd();
    if raw_hwnd != 0 {
        unsafe {
            PostMessageW(raw_hwnd as HWND, WM_HOTKEY_SETTING_CHANGED, 0, 0);
        }
    }
}

/// Creates a crisp DPI-scaled HICON from `assets/icon_64.rgba` with status badge compositing.
unsafe fn create_status_icon(status: AppStatus, size: i32, high_contrast: bool) -> HICON {
    let size = size.clamp(16, 64);
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size; // top-down DIB
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let screen_dc = GetDC(ptr::null_mut());
    let mut bits_ptr: *mut c_void = ptr::null_mut();
    let hbm_color = CreateDIBSection(
        screen_dc,
        &bmi,
        DIB_RGB_COLORS,
        &mut bits_ptr,
        ptr::null_mut(),
        0,
    );
    ReleaseDC(ptr::null_mut(), screen_dc);
    if hbm_color.is_null() || bits_ptr.is_null() {
        if !hbm_color.is_null() {
            DeleteObject(hbm_color.cast());
        }
        return ptr::null_mut();
    }

    let bgra_pixels = composite_tray_icon_pixels(status, size, high_contrast);
    let dst = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (size * size) as usize);
    dst.copy_from_slice(&bgra_pixels);

    // 1bpp AND mask rows MUST be WORD-aligned (2-byte aligned) for CreateBitmap.
    let mask_row_bytes = (((size + 15) / 16) * 2) as usize;
    let mask_bytes = vec![0u8; mask_row_bytes * size as usize];
    let hbm_mask = CreateBitmap(size, size, 1, 1, mask_bytes.as_ptr().cast());
    if hbm_mask.is_null() {
        DeleteObject(hbm_color.cast());
        return ptr::null_mut();
    }

    let info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = CreateIconIndirect(&info);

    DeleteObject(hbm_color.cast());
    DeleteObject(hbm_mask.cast());
    hicon
}

fn composite_tray_icon_pixels(status: AppStatus, size: i32, high_contrast: bool) -> Vec<u32> {
    let mut rgba = resample_brand_rgba_64(size);
    let dim_muted = status == AppStatus::Muted;

    if dim_muted {
        for px in &mut rgba {
            let luma = ((px[0] as u16 * 77 + px[1] as u16 * 150 + px[2] as u16 * 29) >> 8) as u8;
            px[0] = ((px[0] as u16 + luma as u16 * 2) / 3) as u8;
            px[1] = ((px[1] as u16 + luma as u16 * 2) / 3) as u8;
            px[2] = ((px[2] as u16 + luma as u16 * 2) / 3) as u8;
            px[3] = ((px[3] as u16 * 185) / 255) as u8;
        }
    }

    let s = size as f32;
    let mut out = Vec::with_capacity((size * size) as usize);

    for y in 0..size {
        for x in 0..size {
            let mut dst = rgba[(y * size + x) as usize];
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            match status {
                AppStatus::Active => {}
                AppStatus::Muted => {
                    // Crisp anti-aliased diagonal slash from top-left to bottom-right.
                    let margin = s * 0.14;
                    if fx >= margin && fx <= s - margin && fy >= margin && fy <= s - margin {
                        let dist = ((fx - fy).abs()) / std::f32::consts::SQRT_2;
                        let half_w = (s * 0.068).max(1.0);
                        let border_w = half_w + 1.05;
                        if dist <= border_w {
                            let slash_cov = (half_w + 0.65 - dist).clamp(0.0, 1.0);
                            let halo_cov = (border_w + 0.35 - dist).clamp(0.0, 1.0);
                            if halo_cov > 0.0 {
                                blend_over(&mut dst, [16, 18, 24, 245], halo_cov);
                            }
                            if slash_cov > 0.0 {
                                let col = if high_contrast {
                                    [255, 255, 255, 255]
                                } else {
                                    [239, 100, 97, 255]
                                };
                                blend_over(&mut dst, col, slash_cov);
                            }
                        }
                    }
                }
                AppStatus::MicActive | AppStatus::ExcludedApp | AppStatus::Error => {
                    let dot_r = (s * 0.21).max(3.1);
                    let ring_r = dot_r + (s * 0.055).max(1.0);
                    let cx = s - ring_r - (s * 0.02);
                    let cy = s - ring_r - (s * 0.02);
                    let dx = fx - cx;
                    let dy = fy - cy;
                    let d = (dx * dx + dy * dy).sqrt();

                    if d <= ring_r + 0.6 {
                        let ring_cov = (ring_r + 0.5 - d).clamp(0.0, 1.0);
                        blend_over(&mut dst, [14, 16, 22, 255], ring_cov);

                        let dot_cov = (dot_r + 0.5 - d).clamp(0.0, 1.0);
                        if dot_cov > 0.0 {
                            let dot_color = match status {
                                AppStatus::MicActive => {
                                    if high_contrast {
                                        [255, 232, 102, 255]
                                    } else {
                                        [228, 168, 98, 255]
                                    }
                                }
                                AppStatus::ExcludedApp => {
                                    if high_contrast {
                                        [196, 204, 255, 255]
                                    } else {
                                        [123, 136, 232, 255]
                                    }
                                }
                                AppStatus::Error => {
                                    if high_contrast {
                                        [255, 107, 107, 255]
                                    } else {
                                        [239, 83, 80, 255]
                                    }
                                }
                                _ => [255, 255, 255, 255],
                            };
                            blend_over(&mut dst, dot_color, dot_cov);

                            // Subtle twin pause bars inside ExcludedApp dot when large enough.
                            if status == AppStatus::ExcludedApp && size >= 20 {
                                let bar_h = dot_r * 0.50;
                                let bar_x_off = (dot_r * 0.30).max(1.0);
                                let bar_half_w = (dot_r * 0.14).max(0.55);
                                if dy.abs() <= bar_h
                                    && ((dx - bar_x_off).abs() <= bar_half_w
                                        || (dx + bar_x_off).abs() <= bar_half_w)
                                {
                                    blend_over(&mut dst, [18, 20, 28, 240], 0.9);
                                }
                            }
                        }
                    }
                }
            }

            out.push(pack_premultiplied_bgra(dst));
        }
    }

    out
}

/// Packs straight-alpha `[r, g, b, a]` into a Win32 premultiplied-alpha BGRA DIB pixel (`0xAARRGGBB`).
fn pack_premultiplied_bgra(rgba: [u8; 4]) -> u32 {
    let a = rgba[3] as u32;
    let r = (rgba[0] as u32 * a + 127) / 255;
    let g = (rgba[1] as u32 * a + 127) / 255;
    let b = (rgba[2] as u32 * a + 127) / 255;
    (a << 24) | (r << 16) | (g << 8) | b
}

fn blend_over(dst: &mut [u8; 4], src: [u8; 4], coverage: f32) {
    let sa = (src[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if sa <= 0.001 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.001 {
        *dst = [0, 0, 0, 0];
        return;
    }
    for ch in 0..3 {
        let sc = src[ch] as f32;
        let dc = dst[ch] as f32;
        let blended = (sc * sa + dc * da * (1.0 - sa)) / out_a;
        dst[ch] = blended.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn resample_brand_rgba_64(dst_size: i32) -> Vec<[u8; 4]> {
    const SRC_W: usize = 64;
    const SRC_H: usize = 64;
    let n = dst_size.max(1) as usize;
    let mut out = Vec::with_capacity(n * n);

    let sample = |sx: usize, sy: usize| -> [f32; 4] {
        let idx = (sy.min(SRC_H - 1) * SRC_W + sx.min(SRC_W - 1)) * 4;
        if idx + 3 >= BRAND_ICON_64_RGBA.len() {
            return [0.0; 4];
        }
        [
            BRAND_ICON_64_RGBA[idx] as f32,
            BRAND_ICON_64_RGBA[idx + 1] as f32,
            BRAND_ICON_64_RGBA[idx + 2] as f32,
            BRAND_ICON_64_RGBA[idx + 3] as f32,
        ]
    };

    for y in 0..n {
        let fy = ((y as f32 + 0.5) * (SRC_H as f32 / n as f32)) - 0.5;
        let y0 = fy.floor().clamp(0.0, (SRC_H - 1) as f32) as usize;
        let y1 = (y0 + 1).min(SRC_H - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);

        for x in 0..n {
            let fx = ((x as f32 + 0.5) * (SRC_W as f32 / n as f32)) - 0.5;
            let x0 = fx.floor().clamp(0.0, (SRC_W - 1) as f32) as usize;
            let x1 = (x0 + 1).min(SRC_W - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);

            let p00 = sample(x0, y0);
            let p10 = sample(x1, y0);
            let p01 = sample(x0, y1);
            let p11 = sample(x1, y1);

            let mut px = [0u8; 4];
            for ch in 0..4 {
                let top = p00[ch] * (1.0 - wx) + p10[ch] * wx;
                let bot = p01[ch] * (1.0 - wx) + p11[ch] * wx;
                px[ch] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
            out.push(px);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_and_composites_all_status_icons_at_multiple_dpis() {
        assert_eq!(BRAND_ICON_64_RGBA.len(), 64 * 64 * 4);
        for size in [16, 20, 24, 32] {
            let active = composite_tray_icon_pixels(AppStatus::Active, size, false);
            let muted = composite_tray_icon_pixels(AppStatus::Muted, size, false);
            let mic = composite_tray_icon_pixels(AppStatus::MicActive, size, false);
            let excluded = composite_tray_icon_pixels(AppStatus::ExcludedApp, size, false);
            let err = composite_tray_icon_pixels(AppStatus::Error, size, false);

            assert_eq!(active.len(), (size * size) as usize);
            assert!(active.iter().any(|&p| (p >> 24) > 0));
            assert_ne!(active, muted);
            assert_ne!(active, mic);
            assert_ne!(mic, excluded);
            assert_ne!(excluded, err);
        }
    }

    #[test]
    fn tooltip_formats_status_detail_cleanly() {
        assert_eq!(
            format_tooltip(AppStatus::Active, "", 0.8),
            "Klickr — Active (80%)"
        );
        assert_eq!(
            format_tooltip(AppStatus::MicActive, "Zoom.exe", 0.8),
            "Klickr — Mic Active (Zoom.exe)"
        );
        assert_eq!(
            format_tooltip(AppStatus::ExcludedApp, "discord.exe", 0.8),
            "Klickr — Paused (discord.exe)"
        );
    }

    #[test]
    fn premultiplied_alpha_helper_scales_rgb_and_zeroes_transparent() {
        assert_eq!(pack_premultiplied_bgra([255, 128, 64, 0]), 0x0000_0000);
        assert_eq!(pack_premultiplied_bgra([255, 128, 64, 255]), 0xFFFF_8040);

        let semi = pack_premultiplied_bgra([200, 100, 50, 128]);
        assert_eq!((semi >> 24) & 0xFF, 128);
        assert_eq!((semi >> 16) & 0xFF, 100);
        assert_eq!((semi >> 8) & 0xFF, 50);
        assert_eq!(semi & 0xFF, 25);

        let muted = composite_tray_icon_pixels(AppStatus::Muted, 32, false);
        for px in muted {
            let a = (px >> 24) & 0xFF;
            let r = (px >> 16) & 0xFF;
            let g = (px >> 8) & 0xFF;
            let b = px & 0xFF;
            assert!(r <= a && g <= a && b <= a, "pixel 0x{px:08X} exceeds alpha");
        }
    }
}
