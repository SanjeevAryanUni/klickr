use std::cell::RefCell;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    SetWindowLongPtrW, TrackPopupMenu, TranslateMessage, GWLP_USERDATA, HICON, HMENU, ICONINFO,
    MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, SW_SHOWNORMAL, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY,
    WM_LBUTTONDBLCLK, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use klickr::config::{config_file_path, custom_packs_dir};
use klickr::dsp::PcmBuffer;
use klickr::keygroup::{vk, KeyGroup, KeyPhase};
use klickr::pack::{load_all_packs, SoundPack};
use klickr::velocity::{VelocityMode, VelocityTier};

use crate::{autostart, hook, hotkey, AppState, AppStatus};

pub const WM_TRAYICON: u32 = WM_APP + 1;
pub const WM_STATUS_CHANGED: u32 = WM_APP + 2;

const TRAY_ICON_ID: u32 = 1;
const WINDOW_CLASS: &str = "KlickrTrayWindowClass";

const CMD_TOGGLE_MUTE: usize = 1001;
const CMD_TOGGLE_RELEASE: usize = 1002;
const CMD_TOGGLE_SPATIAL: usize = 1003;
const CMD_TOGGLE_PITCH: usize = 1004;
const CMD_TOGGLE_MIC_MUTE: usize = 1005;
const CMD_TOGGLE_AUTOSTART: usize = 1006;
const CMD_TOGGLE_MODIFIERS: usize = 1007;
const CMD_TOGGLE_REPEAT: usize = 1008;
const CMD_TEST_SOUND: usize = 1010;
const CMD_OPEN_PACKS: usize = 1011;
const CMD_OPEN_CONFIG: usize = 1012;
const CMD_QUIT: usize = 1013;

const CMD_VOLUME_BASE: usize = 1100;
const VOLUME_PRESETS: [f64; 5] = [0.0, 0.25, 0.50, 0.75, 1.0];

const CMD_TONE_BASE: usize = 1200;
const TONE_PRESETS: [(&str, f64); 3] = [("Thock (Warm)", -0.6), ("Neutral", 0.0), ("Clack (Crisp)", 0.6)];

const CMD_VELOCITY_BASE: usize = 1300;
const CMD_PACK_BASE: usize = 2000;

struct TrayContext {
    state: Arc<AppState>,
    hwnd: HWND,
    icon_active: HICON,
    icon_muted: HICON,
    menu_packs: RefCell<Vec<SoundPack>>,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn copy_tip(dest: &mut [u16; 128], text: &str) {
    dest.fill(0);
    let wide: Vec<u16> = OsStr::new(text).encode_wide().take(127).collect();
    dest[..wide.len()].copy_from_slice(&wide);
}

/// Runs the hidden tray message-only window loop until Quit.
pub fn run_tray_loop(state: Arc<AppState>) {
    let class_name = to_wide_null(WINDOW_CLASS);
    let title = to_wide_null("Klickr");

    unsafe {
        let hinstance = GetModuleHandleW(ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class_name.as_ptr();
        RegisterClassW(&wc);

        // Invisible zero-size top-level tool window (avoids Alt+Tab/taskbar entries and
        // ensures SetForegroundWindow + TrackPopupMenu outside-click dismissal work reliably).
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
            return;
        }

        let icon_active = create_keyboard_icon(true);
        let icon_muted = create_keyboard_icon(false);
        let initial_packs = state.packs_snapshot();

        let ctx = Box::into_raw(Box::new(TrayContext {
            state: Arc::clone(&state),
            hwnd,
            icon_active,
            icon_muted,
            menu_packs: RefCell::new(initial_packs),
        }));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx as isize);
        state.set_tray_hwnd(hwnd as usize);

        add_tray_icon(&*ctx);
        if state.config_snapshot().hotkey_enabled {
            hotkey::register_mute_hotkey(hwnd);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Teardown strictly after the message loop exits.
        hotkey::unregister_mute_hotkey(hwnd);
        state.set_tray_hwnd(0);
        remove_tray_icon(hwnd);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let owned = Box::from_raw(ctx);
        if !owned.icon_active.is_null() {
            DestroyIcon(owned.icon_active);
        }
        if !owned.icon_muted.is_null() {
            DestroyIcon(owned.icon_muted);
        }
        DestroyWindow(hwnd);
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

    match msg {
        WM_TRAYICON => {
            let event = (lparam as u32) & 0xFFFF;
            if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                show_context_menu(ctx);
            } else if event == WM_LBUTTONDBLCLK {
                toggle_mute(ctx);
            }
            0
        }
        WM_STATUS_CHANGED => {
            modify_tray_icon(ctx);
            0
        }
        WM_HOTKEY => {
            if wparam as i32 == hotkey::HOTKEY_MUTE_ID && ctx.state.config_snapshot().hotkey_enabled {
                toggle_mute(ctx);
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            handle_command(ctx, cmd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn status_label(status: AppStatus) -> &'static str {
    match status {
        AppStatus::Active => "Active",
        AppStatus::Muted => "Muted",
        AppStatus::MicActive => "Paused (Mic Active)",
        AppStatus::ExcludedApp => "Paused (Excluded App)",
    }
}

unsafe fn add_tray_icon(ctx: &TrayContext) {
    let status = ctx.state.current_status();
    let cfg = ctx.state.config_snapshot();
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = if status == AppStatus::Active {
        ctx.icon_active
    } else {
        ctx.icon_muted
    };
    let tip = format!("Klickr — {} ({}%)", status_label(status), (cfg.volume * 100.0).round() as i32);
    copy_tip(&mut nid.szTip, &tip);
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn modify_tray_icon(ctx: &TrayContext) {
    let status = ctx.state.current_status();
    let cfg = ctx.state.config_snapshot();
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_ICON | NIF_TIP;
    nid.hIcon = if status == AppStatus::Active {
        ctx.icon_active
    } else {
        ctx.icon_muted
    };
    let tip = format!("Klickr — {} ({}%)", status_label(status), (cfg.volume * 100.0).round() as i32);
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

unsafe fn append_text_item(menu: HMENU, id: usize, label: &str, checked: bool, disabled: bool) {
    let mut flags = MF_STRING;
    if checked {
        flags |= MF_CHECKED;
    }
    if disabled {
        flags |= MF_GRAYED;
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
    let cfg = ctx.state.config_snapshot();
    let status = ctx.state.current_status();

    // Refresh packs snapshot so newly added custom packs appear right away.
    let packs = load_all_packs();
    ctx.state.replace_packs(packs.clone());
    *ctx.menu_packs.borrow_mut() = packs;

    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }

    // Status header
    let header = format!("Klickr: {}", status_label(status));
    append_text_item(menu, 0, &header, false, true);
    let mute_label = if cfg.is_enabled {
        "Mute\tCtrl+Shift+M"
    } else {
        "Resume\tCtrl+Shift+M"
    };
    append_text_item(menu, CMD_TOGGLE_MUTE, mute_label, false, false);
    append_separator(menu);

    // Sound Pack submenu (Ref borrow is scoped so it drops strictly before TrackPopupMenu).
    let pack_menu = CreatePopupMenu();
    if !pack_menu.is_null() {
        {
            let menu_packs = ctx.menu_packs.borrow();
            if menu_packs.is_empty() {
                append_text_item(pack_menu, 0, "No sound packs found", false, true);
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
                        &label,
                        pack.id == cfg.selected_pack_id,
                        false,
                    );
                }
            }
        }
        append_submenu(menu, "Sound Pack", pack_menu);
    }

    // Volume submenu
    let vol_menu = CreatePopupMenu();
    if !vol_menu.is_null() {
        for (idx, preset) in VOLUME_PRESETS.iter().enumerate() {
            let label = format!("{}%", (preset * 100.0).round() as i32);
            let checked = (cfg.volume - preset).abs() < 0.03;
            append_text_item(vol_menu, CMD_VOLUME_BASE + idx, &label, checked, false);
        }
        append_submenu(menu, "Volume", vol_menu);
    }

    // Tone submenu
    let tone_menu = CreatePopupMenu();
    if !tone_menu.is_null() {
        for (idx, (label, preset)) in TONE_PRESETS.iter().enumerate() {
            let checked = (cfg.tone_balance - preset).abs() < 0.25;
            append_text_item(tone_menu, CMD_TONE_BASE + idx, label, checked, false);
        }
        append_submenu(menu, "Tone", tone_menu);
    }

    // Velocity submenu
    let vel_menu = CreatePopupMenu();
    if !vel_menu.is_null() {
        append_text_item(
            vel_menu,
            CMD_VELOCITY_BASE,
            "Adaptive Cadence (Default)",
            cfg.velocity_mode == VelocityMode::Cadence,
            false,
        );
        append_text_item(
            vel_menu,
            CMD_VELOCITY_BASE + 1,
            "Fixed Medium",
            cfg.velocity_mode == VelocityMode::Fixed,
            false,
        );
        append_submenu(menu, "Velocity Mode", vel_menu);
    }

    append_separator(menu);

    append_text_item(menu, CMD_TOGGLE_RELEASE, "Upstroke Release Sounds", cfg.release_enabled, false);
    append_text_item(menu, CMD_TOGGLE_SPATIAL, "Spatial Stereo Panning", cfg.spatial_audio, false);
    append_text_item(menu, CMD_TOGGLE_PITCH, "Natural Pitch Variation", cfg.pitch_variation, false);
    append_text_item(menu, CMD_TOGGLE_MODIFIERS, "Play Modifier Keys", cfg.play_modifier_keys, false);
    append_text_item(menu, CMD_TOGGLE_REPEAT, "Play Held-Key Repeat", cfg.play_key_repeat, false);
    append_text_item(menu, CMD_TOGGLE_MIC_MUTE, "Auto-Mute on Mic Active", cfg.auto_mute_on_mic, false);
    append_text_item(menu, CMD_TOGGLE_AUTOSTART, "Launch at Login", autostart::is_enabled(), false);

    append_separator(menu);

    append_text_item(menu, CMD_TEST_SOUND, "Test Sound", false, false);
    append_text_item(menu, CMD_OPEN_PACKS, "Open Custom Packs Folder", false, false);
    append_text_item(menu, CMD_OPEN_CONFIG, "Open Config File", false, false);

    append_separator(menu);

    append_text_item(menu, CMD_QUIT, "Quit", false, false);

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
    ctx.state.update_config(cfg.clone());
    if !cfg.is_enabled {
        hook::reset_tracker();
        ctx.state.set_status(AppStatus::Muted);
    } else if cfg.auto_mute_on_mic && ctx.state.is_mic_active() {
        ctx.state.set_status(AppStatus::MicActive);
    } else {
        ctx.state.set_status(AppStatus::Active);
    }
    unsafe {
        modify_tray_icon(ctx);
    }
}

fn handle_command(ctx: &TrayContext, cmd: usize) {
    match cmd {
        CMD_TOGGLE_MUTE => toggle_mute(ctx),
        CMD_TOGGLE_RELEASE => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.release_enabled = !cfg.release_enabled;
            ctx.state.update_config(cfg);
        }
        CMD_TOGGLE_SPATIAL => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.spatial_audio = !cfg.spatial_audio;
            ctx.state.update_config(cfg);
        }
        CMD_TOGGLE_PITCH => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.pitch_variation = !cfg.pitch_variation;
            ctx.state.update_config(cfg);
        }
        CMD_TOGGLE_MODIFIERS => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.play_modifier_keys = !cfg.play_modifier_keys;
            ctx.state.update_config(cfg);
        }
        CMD_TOGGLE_REPEAT => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.play_key_repeat = !cfg.play_key_repeat;
            ctx.state.update_config(cfg);
        }
        CMD_TOGGLE_MIC_MUTE => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.auto_mute_on_mic = !cfg.auto_mute_on_mic;
            ctx.state.update_config(cfg.clone());
            if cfg.is_enabled {
                if cfg.auto_mute_on_mic && ctx.state.is_mic_active() {
                    hook::reset_tracker();
                    ctx.state.set_status(AppStatus::MicActive);
                } else {
                    ctx.state.set_status(AppStatus::Active);
                }
            }
            unsafe {
                modify_tray_icon(ctx);
            }
        }
        CMD_TOGGLE_AUTOSTART => {
            let current = autostart::is_enabled();
            let _ = autostart::set_enabled(!current);
        }
        CMD_TEST_SOUND => {
            let cfg = ctx.state.config_snapshot();
            ctx.state.mixer.trigger_key(
                KeyGroup::Alpha,
                KeyPhase::Press,
                VelocityTier::Hard,
                vk::G,
                1.0,
                &cfg,
                true,
            );
        }
        CMD_OPEN_PACKS => {
            let dir = custom_packs_dir();
            let _ = std::fs::create_dir_all(&dir);
            open_shell_target(&dir.to_string_lossy());
        }
        CMD_OPEN_CONFIG => {
            let path = config_file_path();
            if !path.exists() {
                let _ = ctx.state.config_snapshot().save_to_path(&path);
            }
            open_shell_target(&path.to_string_lossy());
        }
        CMD_QUIT => {
            unsafe {
                PostQuitMessage(0);
            }
        }
        c if (CMD_VOLUME_BASE..CMD_VOLUME_BASE + VOLUME_PRESETS.len()).contains(&c) => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.volume = VOLUME_PRESETS[c - CMD_VOLUME_BASE];
            ctx.state.update_config(cfg);
            unsafe {
                modify_tray_icon(ctx);
            }
        }
        c if (CMD_TONE_BASE..CMD_TONE_BASE + TONE_PRESETS.len()).contains(&c) => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.tone_balance = TONE_PRESETS[c - CMD_TONE_BASE].1;
            ctx.state.mixer.set_tone_balance(cfg.tone_balance);
            ctx.state.update_config(cfg);
        }
        CMD_VELOCITY_BASE => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.velocity_mode = VelocityMode::Cadence;
            ctx.state.update_config(cfg);
        }
        c if c == CMD_VELOCITY_BASE + 1 => {
            let mut cfg = ctx.state.config_snapshot();
            cfg.velocity_mode = VelocityMode::Fixed;
            ctx.state.update_config(cfg);
        }
        c if c >= CMD_PACK_BASE => {
            let selected = ctx.menu_packs.borrow().get(c - CMD_PACK_BASE).cloned();
            let Some(pack) = selected else {
                return;
            };
            let mut cfg = ctx.state.config_snapshot();
            cfg.selected_pack_id = pack.id.clone();
            ctx.state.update_config(cfg.clone());
            ctx.state.load_pack_async(pack.clone());

            // Isolated preview lets the user hear the newly selected switch immediately.
            if cfg.volume > 0.001 {
                if let Some(preview_path) = pack.preview_path() {
                    let state = Arc::clone(&ctx.state);
                    let gen = state.next_preview_generation();
                    let vol = cfg.volume;
                    std::thread::spawn(move || {
                        if let Some(pcm) = PcmBuffer::load_wav(&preview_path) {
                            if state.current_preview_generation() == gen {
                                state.mixer.trigger_preview(Arc::new(pcm), vol);
                            }
                        }
                    });
                }
            }
        }
        _ => {}
    }
}

fn open_shell_target(path: &str) {
    let op = to_wide_null("open");
    let target = to_wide_null(path);
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn notify_status_changed(state: &AppState) {
    let raw_hwnd = state.tray_hwnd.load(Ordering::Acquire);
    if raw_hwnd != 0 {
        unsafe {
            PostMessageW(raw_hwnd as HWND, WM_STATUS_CHANGED, 0, 0);
        }
    }
}

/// Renders a crisp 32x32 mechanical-keycap tray icon programmatically (no `.ico` required).
unsafe fn create_keyboard_icon(active: bool) -> HICON {
    const SIZE: i32 = 32;
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = SIZE;
    bmi.bmiHeader.biHeight = -SIZE; // top-down DIB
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

    let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (SIZE * SIZE) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let color = sample_keycap_pixel(x, y, SIZE, active);
            pixels[(y * SIZE + x) as usize] = color;
        }
    }

    // All-zero 1bpp AND mask so alpha channel drives transparency cleanly.
    let mask_bytes = vec![0u8; ((SIZE * SIZE) / 8) as usize];
    let hbm_mask = CreateBitmap(SIZE, SIZE, 1, 1, mask_bytes.as_ptr().cast());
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

fn sample_keycap_pixel(x: i32, y: i32, size: i32, active: bool) -> u32 {
    let pack = |r: u8, g: u8, b: u8, a: u8| -> u32 {
        ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    };

    // Rounded outer square (housing): margin 2..30, radius 6.
    if !inside_rounded_rect(x, y, 2, 2, size - 2, size - 2, 6) {
        return 0;
    }

    // Diagonal slash when muted/paused.
    if !active && (x - y).abs() <= 1 && x >= 4 && x <= size - 4 {
        return pack(220, 90, 90, 255);
    }

    // Inner raised keycap top: margin 6..26 (shifted up slightly for 3D keycap bevel).
    if inside_rounded_rect(x, y, 6, 4, size - 6, size - 10, 4) {
        // Subtle tactile legend / horizontal wave bar inside the keycap.
        if y >= 11 && y <= 14 && x >= 10 && x <= 21 {
            return if active {
                pack(255, 255, 255, 255)
            } else {
                pack(190, 195, 205, 255)
            };
        }
        return if active {
            pack(56, 130, 246, 255) // Crisp mechanical blue cap
        } else {
            pack(108, 114, 125, 255) // Subdued slate when muted
        };
    }

    // Lower skirt / bezel
    if active {
        pack(30, 74, 160, 255)
    } else {
        pack(65, 70, 78, 255)
    }
}

fn inside_rounded_rect(x: i32, y: i32, left: i32, top: i32, right: i32, bottom: i32, r: i32) -> bool {
    if x < left || x >= right || y < top || y >= bottom {
        return false;
    }
    let rx = if x < left + r {
        left + r - x
    } else if x >= right - r {
        x - (right - r - 1)
    } else {
        0
    };
    let ry = if y < top + r {
        top + r - y
    } else if y >= bottom - r {
        y - (bottom - r - 1)
    } else {
        0
    };
    rx * rx + ry * ry <= r * r
}
