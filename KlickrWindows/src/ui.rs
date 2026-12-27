use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, ComboBox, CornerRadius, CursorIcon, FontData,
    FontDefinitions, FontFamily, FontId, Frame, Layout, Margin, OpenUrl, Pos2, Rect, RichText,
    ScrollArea, Sense, Shadow, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
    ViewportCommand, Visuals,
};
use raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, Win32WindowHandle,
    WindowsDisplayHandle,
};

use klickr::config::{config_file_path, custom_packs_dir, AppConfig};
use klickr::demo::{self, DEMO_PRESETS, MAX_DEMO_CHARS};
use klickr::keygroup::{KeyGroup, KeyPhase};
use klickr::pack::{delete_custom_pack, import_custom_pack, SoundPack};
use klickr::velocity::{VelocityMode, VelocityTier};

use crate::apps::{self, RunningApp};
use crate::state::{AppState, AppStatus, DemoMode, DemoSnapshot, UiCommand};
use crate::win_window;

pub const POPOVER_WIDTH: f32 = 396.0;
pub const POPOVER_HEIGHT: f32 = 640.0;
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

const BRAND_ICON_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");
const FOCUS_HIDE_GRACE_MS: u64 = 350;
const PULSE_WINDOW_SEC: f64 = 0.72;
const REPAINT_INTERVAL_MS: u64 = 33;
const REPO_URL: &str = "https://github.com/SanjeevAryanUni/klickr";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play,
    Feel,
    Rules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PackFilter {
    All,
    Clicky,
    Tactile,
    Linear,
    Vintage,
    Custom,
}

impl PackFilter {
    const ALL: [PackFilter; 6] = [
        PackFilter::All,
        PackFilter::Clicky,
        PackFilter::Tactile,
        PackFilter::Linear,
        PackFilter::Vintage,
        PackFilter::Custom,
    ];

    fn label(self) -> &'static str {
        match self {
            PackFilter::All => "All",
            PackFilter::Clicky => "Clicky",
            PackFilter::Tactile => "Tactile",
            PackFilter::Linear => "Linear",
            PackFilter::Vintage => "Vintage",
            PackFilter::Custom => "Custom",
        }
    }

    fn matches(self, pack: &SoundPack) -> bool {
        match self {
            PackFilter::All => true,
            PackFilter::Custom => pack.is_custom,
            PackFilter::Clicky => pack.pack_type.eq_ignore_ascii_case("clicky"),
            PackFilter::Tactile => {
                let t = pack.pack_type.to_ascii_lowercase();
                t.contains("tactile") || t.contains("electrostatic") || t.contains("topre")
            }
            PackFilter::Linear => pack.pack_type.eq_ignore_ascii_case("linear"),
            PackFilter::Vintage => {
                let t = pack.pack_type.to_ascii_lowercase();
                if t.contains("vintage")
                    || t.contains("ibm")
                    || t.contains("spring")
                    || t.contains("buckling")
                    || t.contains("typewriter")
                {
                    return true;
                }
                let id_l = pack.id.to_ascii_lowercase();
                let name_l = pack.name.to_ascii_lowercase();
                let desc_l = pack.description.to_ascii_lowercase();
                id_l.contains("alps")
                    || name_l.contains("alps")
                    || desc_l.contains("alps")
                    || desc_l.contains("vintage")
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ImportFeedback {
    is_error: bool,
    message: String,
    created_at: Instant,
}

#[derive(Debug, Clone, Copy)]
struct Theme {
    is_dark: bool,
    is_high_contrast: bool,
    bg_base: Color32,
    bg_card: Color32,
    bg_elevated: Color32,
    bg_input: Color32,
    bg_hover: Color32,
    border: Color32,
    border_strong: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    text_muted: Color32,
    amber: Color32,
    blue: Color32,
    emerald: Color32,
    crimson: Color32,
    indigo: Color32,
    purple: Color32,
    teal: Color32,
    brown: Color32,
    slate: Color32,
    scrim: Color32,
}

impl Theme {
    fn from_system() -> Self {
        if win_window::detect_high_contrast() {
            Self::high_contrast()
        } else if win_window::detect_dark_mode() {
            Self::obsidian()
        } else {
            Self::light()
        }
    }

    fn obsidian() -> Self {
        Self {
            is_dark: true,
            is_high_contrast: false,
            bg_base: Color32::from_rgb(0x16, 0x16, 0x18),
            bg_card: Color32::from_rgb(0x20, 0x20, 0x24),
            bg_elevated: Color32::from_rgb(0x2B, 0x2B, 0x30),
            bg_input: Color32::from_rgb(0x13, 0x13, 0x16),
            bg_hover: Color32::from_rgb(0x35, 0x35, 0x3C),
            border: Color32::from_rgb(0x2D, 0x2D, 0x33),
            border_strong: Color32::from_rgb(0x3D, 0x3D, 0x45),
            text_primary: Color32::from_rgb(0xF5, 0xF5, 0xF7),
            text_secondary: Color32::from_rgb(0xB4, 0xB4, 0xBC),
            text_muted: Color32::from_rgb(0xA2, 0xA2, 0xAC),
            amber: Color32::from_rgb(0xFF, 0xB3, 0x40),
            blue: Color32::from_rgb(0x4D, 0xA3, 0xFF),
            emerald: Color32::from_rgb(0x34, 0xC7, 0x59),
            crimson: Color32::from_rgb(0xFF, 0x64, 0x60),
            indigo: Color32::from_rgb(0x9B, 0xA6, 0xFF),
            purple: Color32::from_rgb(0xC0, 0x8C, 0xFF),
            teal: Color32::from_rgb(0x3C, 0xD0, 0xC9),
            brown: Color32::from_rgb(0xD4, 0xA1, 0x76),
            slate: Color32::from_rgb(0x9A, 0x9A, 0xA4),
            scrim: Color32::from_rgba_unmultiplied(0, 0, 0, 175),
        }
    }

    fn light() -> Self {
        Self {
            is_dark: false,
            is_high_contrast: false,
            bg_base: Color32::from_rgb(0xF2, 0xF2, 0xF5),
            bg_card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_elevated: Color32::from_rgb(0xE6, 0xE6, 0xEB),
            bg_input: Color32::from_rgb(0xEC, 0xEC, 0xF1),
            bg_hover: Color32::from_rgb(0xDB, 0xDB, 0xE1),
            border: Color32::from_rgb(0xDD, 0xDD, 0xE3),
            border_strong: Color32::from_rgb(0xC6, 0xC6, 0xCF),
            text_primary: Color32::from_rgb(0x14, 0x14, 0x18),
            text_secondary: Color32::from_rgb(0x46, 0x46, 0x50),
            text_muted: Color32::from_rgb(0x57, 0x57, 0x62),
            amber: Color32::from_rgb(0x9A, 0x4A, 0x00),
            blue: Color32::from_rgb(0x0A, 0x58, 0xCA),
            emerald: Color32::from_rgb(0x0B, 0x6B, 0x2E),
            crimson: Color32::from_rgb(0xB5, 0x23, 0x23),
            indigo: Color32::from_rgb(0x43, 0x4C, 0xC9),
            purple: Color32::from_rgb(0x6E, 0x32, 0xB8),
            teal: Color32::from_rgb(0x0E, 0x6B, 0x6B),
            brown: Color32::from_rgb(0x7A, 0x4B, 0x24),
            slate: Color32::from_rgb(0x55, 0x55, 0x60),
            scrim: Color32::from_rgba_unmultiplied(15, 23, 42, 120),
        }
    }

    fn high_contrast() -> Self {
        Self {
            is_dark: true,
            is_high_contrast: true,
            bg_base: Color32::BLACK,
            bg_card: Color32::from_rgb(0x0A, 0x0A, 0x0A),
            bg_elevated: Color32::from_rgb(0x18, 0x18, 0x18),
            bg_input: Color32::BLACK,
            bg_hover: Color32::from_rgb(0x28, 0x28, 0x28),
            border: Color32::WHITE,
            border_strong: Color32::WHITE,
            text_primary: Color32::WHITE,
            text_secondary: Color32::from_rgb(0xE8, 0xE8, 0xE8),
            text_muted: Color32::from_rgb(0xC8, 0xC8, 0xC8),
            amber: Color32::from_rgb(0xFF, 0xE8, 0x66),
            blue: Color32::from_rgb(0x5C, 0xC8, 0xFF),
            emerald: Color32::from_rgb(0x52, 0xFF, 0xA8),
            crimson: Color32::from_rgb(0xFF, 0x6B, 0x6B),
            indigo: Color32::from_rgb(0xC4, 0xCC, 0xFF),
            purple: Color32::from_rgb(0xE0, 0xB8, 0xFF),
            teal: Color32::from_rgb(0x70, 0xFF, 0xF5),
            brown: Color32::from_rgb(0xFF, 0xCE, 0x99),
            slate: Color32::from_rgb(0xD0, 0xD0, 0xD0),
            scrim: Color32::from_rgba_unmultiplied(0, 0, 0, 210),
        }
    }

    fn pack_type_color(self, pack_type: &str) -> Color32 {
        let lower = pack_type.to_ascii_lowercase();
        if lower.contains("clicky") {
            self.blue
        } else if lower.contains("tactile") {
            self.amber
        } else if lower.contains("linear") {
            self.crimson
        } else if lower.contains("ibm") || lower.contains("spring") || lower.contains("buckling") {
            self.purple
        } else if lower.contains("electrostatic") || lower.contains("topre") {
            self.teal
        } else if lower.contains("typewriter") {
            self.brown
        } else {
            self.indigo
        }
    }

    fn apply_to_ctx(self, ctx: &egui::Context) {
        let mut visuals = if self.is_dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        visuals.override_text_color = Some(self.text_primary);
        visuals.panel_fill = self.bg_base;
        visuals.window_fill = self.bg_card;
        visuals.window_stroke = Stroke::new(1.0_f32, self.border_strong);
        visuals.window_corner_radius = CornerRadius::same(12);
        visuals.window_shadow = Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if self.is_dark { 150 } else { 40 }),
        };
        visuals.popup_shadow = Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if self.is_dark { 130 } else { 36 }),
        };
        visuals.extreme_bg_color = self.bg_input;
        visuals.faint_bg_color = self.bg_elevated;
        visuals.selection.bg_fill = mix_color(
            self.bg_input,
            self.blue,
            if self.is_dark { 0.42 } else { 0.28 },
        );
        visuals.selection.stroke = Stroke::new(1.0_f32, self.blue);
        visuals.hyperlink_color = self.blue;
        visuals.slider_trailing_fill = true;

        let default_stroke = if self.is_high_contrast {
            Stroke::new(1.0_f32, self.border)
        } else {
            Stroke::NONE
        };

        visuals.widgets.noninteractive.bg_fill = self.bg_card;
        visuals.widgets.noninteractive.weak_bg_fill = self.bg_elevated;
        visuals.widgets.noninteractive.bg_stroke = default_stroke;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_secondary);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

        visuals.widgets.inactive.bg_fill = self.bg_elevated;
        visuals.widgets.inactive.weak_bg_fill = self.bg_elevated;
        visuals.widgets.inactive.bg_stroke = default_stroke;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

        visuals.widgets.hovered.bg_fill = self.bg_hover;
        visuals.widgets.hovered.weak_bg_fill = self.bg_hover;
        visuals.widgets.hovered.bg_stroke = if self.is_high_contrast {
            Stroke::new(1.0_f32, self.border_strong)
        } else {
            Stroke::NONE
        };
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

        visuals.widgets.active.bg_fill = mix_color(
            self.bg_card,
            self.blue,
            if self.is_dark { 0.24 } else { 0.16 },
        );
        visuals.widgets.active.weak_bg_fill = mix_color(
            self.bg_card,
            self.blue,
            if self.is_dark { 0.24 } else { 0.16 },
        );
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.blue);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.active.corner_radius = CornerRadius::same(8);

        visuals.widgets.open.bg_fill = self.bg_hover;
        visuals.widgets.open.weak_bg_fill = self.bg_hover;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, self.border_strong);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.open.corner_radius = CornerRadius::same(8);

        ctx.set_visuals(visuals);

        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(9.0, 5.0);
        style.spacing.slider_width = 160.0;
        style.spacing.slider_rail_height = 4.0;
        let mut scroll = egui::style::ScrollStyle::solid();
        scroll.bar_width = 5.0;
        scroll.bar_inner_margin = 4.0;
        scroll.bar_outer_margin = 1.0;
        style.spacing.scroll = scroll;
        ctx.set_style(style);
    }
}

struct ModalGuard<'a> {
    state: &'a AppState,
}

impl<'a> ModalGuard<'a> {
    fn enter(state: &'a AppState) -> Self {
        state.set_in_modal_dialog(true);
        Self { state }
    }
}

impl Drop for ModalGuard<'_> {
    fn drop(&mut self) {
        self.state.set_in_modal_dialog(false);
    }
}

pub struct KlickrApp {
    state: Arc<AppState>,
    theme: Theme,
    brand_tex: TextureHandle,
    hwnd: isize,
    visible: bool,
    minimized: bool,
    was_focused: bool,
    quitting: bool,
    shown_at: Option<Instant>,
    pending_initial_show: bool,
    show_welcome_tip: bool,
    tab: Tab,
    reset_tab_scroll: bool,
    expand_status_detail: bool,
    pack_search: String,
    pack_filter: PackFilter,
    confirm_delete_pack_id: Option<String>,
    import_feedback: Option<ImportFeedback>,
    import_rx: Option<std::sync::mpsc::Receiver<Result<SoundPack, String>>>,
    demo_phrase: String,
    preview_flash: Option<(String, Instant)>,
    confirm_reset_defaults: bool,
    last_nonzero_volume: f64,
    cached_running_apps: Vec<RunningApp>,
    apps_refreshed_this_open: bool,
    autostart_enabled: bool,
    autostart_error: Option<String>,
    credits_open: bool,
    last_theme_check: Instant,
}

impl KlickrApp {
    pub fn new(cc: &eframe::CreationContext<'_>, state: Arc<AppState>) -> Self {
        configure_fonts(&cc.egui_ctx);

        let theme = Theme::from_system();
        theme.apply_to_ctx(&cc.egui_ctx);

        let brand_image = ColorImage::from_rgba_unmultiplied([64, 64], BRAND_ICON_RGBA);
        let brand_tex =
            cc.egui_ctx
                .load_texture("klickr_brand", brand_image, TextureOptions::LINEAR);

        state.set_egui_ctx(cc.egui_ctx.clone());

        let mut cfg = state.config_snapshot();
        let last_nonzero_volume = if cfg.volume > 0.01 { cfg.volume } else { 0.80 };

        let first_launch = !cfg.has_shown_welcome;
        if first_launch {
            cfg.has_shown_welcome = true;
            state.update_config(cfg);
        }

        let hwnd = extract_hwnd_from_handle(cc.window_handle().ok());
        if hwnd != 0 {
            state.set_popover_hwnd(hwnd);
            win_window::apply_win11_style(hwnd, theme.is_dark);
            // Cloak BEFORE eframe 0.31.1's `post_rendering` forces `window.set_visible(true)` on frame 1.
            win_window::apply_startup_hidden(hwnd);
        }

        let autostart_enabled = state.is_autostart_enabled();

        Self {
            state,
            theme,
            brand_tex,
            hwnd,
            visible: false,
            minimized: false,
            was_focused: false,
            quitting: false,
            shown_at: None,
            pending_initial_show: first_launch,
            show_welcome_tip: first_launch,
            tab: Tab::Play,
            reset_tab_scroll: false,
            expand_status_detail: false,
            pack_search: String::new(),
            pack_filter: PackFilter::All,
            confirm_delete_pack_id: None,
            import_feedback: None,
            import_rx: None,
            demo_phrase: "hello".to_string(),
            preview_flash: None,
            confirm_reset_defaults: false,
            last_nonzero_volume,
            cached_running_apps: Vec::new(),
            apps_refreshed_this_open: false,
            autostart_enabled,
            autostart_error: None,
            credits_open: false,
            last_theme_check: Instant::now(),
        }
    }

    fn show_now(&mut self, ctx: &egui::Context) {
        self.theme = Theme::from_system();
        self.theme.apply_to_ctx(ctx);
        let cfg = self.state.config_snapshot();
        let mut got_focus = false;
        if self.hwnd != 0 {
            win_window::apply_win11_style(self.hwnd, self.theme.is_dark);
            got_focus = win_window::show_popover(
                self.hwnd,
                self.state.tray_hwnd(),
                POPOVER_WIDTH,
                POPOVER_HEIGHT,
                cfg.always_on_top,
                cfg.always_on_top,
            );
        }
        self.visible = true;
        self.minimized = false;
        self.was_focused = got_focus;
        self.shown_at = Some(Instant::now());
        self.autostart_enabled = self.state.is_autostart_enabled();
        self.autostart_error = None;
        self.apps_refreshed_this_open = false;
        self.confirm_delete_pack_id = None;
        self.expand_status_detail = false;
        self.last_theme_check = Instant::now();
        if let Some(fb) = &self.import_feedback {
            if !fb.is_error && fb.created_at.elapsed() > Duration::from_secs(6) {
                self.import_feedback = None;
            }
        }
        ctx.request_repaint();
    }

    fn hide_now(&mut self, from_focus_loss: bool) {
        if self.hwnd != 0 {
            win_window::hide_popover(self.hwnd, from_focus_loss);
        }
        self.visible = false;
        self.minimized = false;
        self.was_focused = false;
        self.shown_at = None;
        self.credits_open = false;
        self.confirm_delete_pack_id = None;
        self.confirm_reset_defaults = false;
        self.expand_status_detail = false;
        // Do NOT call `ctx.request_repaint()` after hiding the popover;
        // `win_window::hide_popover` also keeps `WS_VISIBLE` intact via DWM cloaking
        // so any already-pending redraws settle back to `ControlFlow::Wait`.
    }

    fn minimize_now(&mut self) {
        if self.hwnd != 0 {
            win_window::minimize_popover(self.hwnd);
        }
        self.visible = false;
        self.minimized = true;
        self.was_focused = false;
        self.shown_at = None;
        self.confirm_delete_pack_id = None;
    }

    fn process_commands(&mut self, ctx: &egui::Context) {
        let cmds = self.state.drain_ui_commands();
        let mut quit = false;
        let mut final_vis: Option<bool> = None;
        for cmd in cmds {
            match cmd {
                UiCommand::ShowPopover => final_vis = Some(true),
                UiCommand::HidePopover => final_vis = Some(false),
                UiCommand::Quit => quit = true,
            }
        }
        if quit {
            self.quitting = true;
            if self.hwnd != 0 {
                win_window::wake_for_quit(self.hwnd);
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        match final_vis {
            Some(true) => self.show_now(ctx),
            Some(false) => self.hide_now(false),
            None => {}
        }
    }

    fn handle_lifecycle(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.hwnd == 0 {
            let hwnd = extract_hwnd_from_handle(frame.window_handle().ok());
            if hwnd != 0 {
                self.hwnd = hwnd;
                self.state.set_popover_hwnd(hwnd);
                win_window::apply_win11_style(hwnd, self.theme.is_dark);
                if !self.visible {
                    win_window::apply_startup_hidden(hwnd);
                }
            }
        }

        if self.pending_initial_show && self.hwnd != 0 {
            // Brief wait so the tray icon HWND exists before anchoring on first launch.
            if self.state.tray_hwnd() != 0 || self.state.uptime_seconds() > 0.20 {
                self.pending_initial_show = false;
                self.show_now(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }

        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_now(false);
            return;
        }

        // Guard against eframe/winit re-showing the HWND or re-adding WS_EX_APPWINDOW while closed to tray.
        // Leave minimized windows untouched so their taskbar button stays visible, and transition back to
        // visible when the user restores the window directly from the taskbar or Alt+Tab.
        if !self.visible {
            if self.minimized {
                if self.hwnd != 0 && !win_window::is_minimized(self.hwnd) {
                    self.minimized = false;
                    self.visible = true;
                    self.was_focused = ctx.input(|i| i.focused);
                    self.shown_at = Some(Instant::now());
                    self.autostart_enabled = self.state.is_autostart_enabled();
                    self.autostart_error = None;
                    self.apps_refreshed_this_open = false;
                    self.last_theme_check = Instant::now();
                    ctx.request_repaint();
                } else {
                    return;
                }
            } else {
                if self.hwnd != 0
                    && !win_window::is_minimized(self.hwnd)
                    && (win_window::is_window_visible(self.hwnd)
                        || win_window::needs_hidden_ex_style(self.hwnd))
                {
                    win_window::apply_startup_hidden(self.hwnd);
                }
                return;
            }
        }

        // Periodically refresh system theme when visible/pinned.
        if self.last_theme_check.elapsed() > Duration::from_secs(2) {
            self.last_theme_check = Instant::now();
            let next_theme = Theme::from_system();
            if next_theme.is_dark != self.theme.is_dark || next_theme.bg_base != self.theme.bg_base
            {
                self.theme = next_theme;
                self.theme.apply_to_ctx(ctx);
                if self.hwnd != 0 {
                    win_window::apply_win11_style(self.hwnd, self.theme.is_dark);
                }
            }
        }

        let popup_open = ctx.memory(|m| m.any_popup_open());
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            let focused_id = ctx.memory(|m| m.focused());
            if self.credits_open {
                self.credits_open = false;
            } else if self.confirm_reset_defaults {
                self.confirm_reset_defaults = false;
            } else if popup_open {
                // Let egui close the active ComboBox popup instead of dismissing the whole window.
            } else if self.confirm_delete_pack_id.is_some() {
                self.confirm_delete_pack_id = None;
            } else if ctx.wants_keyboard_input() && focused_id.is_some() {
                if let Some(id) = focused_id {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
            } else if self.state.demo_snapshot().is_some() {
                self.state.stop_demo();
            } else if self.tab == Tab::Play && !self.pack_search.is_empty() {
                self.pack_search.clear();
            } else {
                self.hide_now(false);
                return;
            }
        }

        let focused = ctx.input(|i| i.focused);
        if focused {
            self.was_focused = true;
        }
        let cfg = self.state.config_snapshot_arc();
        let past_grace = self
            .shown_at
            .map(|t| t.elapsed() > Duration::from_millis(FOCUS_HIDE_GRACE_MS))
            .unwrap_or(false);
        if !cfg.always_on_top
            && self.was_focused
            && past_grace
            && !focused
            && !self.state.is_in_modal_dialog()
            && !popup_open
        {
            self.hide_now(true);
        }
    }

    fn render_top_chrome(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig, dirty: &mut bool) {
        let t = self.theme;

        // Clean native-feel frameless title bar: [Icon] Klickr + version  <drag>  [Pin] [—] [×]
        let bar_h = 26.0;
        let controls_w = 78.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            ui.add(
                egui::Image::new(&self.brand_tex)
                    .max_size(Vec2::splat(24.0))
                    .corner_radius(CornerRadius::same(6)),
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(
                        RichText::new("Klickr")
                            .font(font_bold(14.5))
                            .color(t.text_primary),
                    );
                    pill_badge(
                        ui,
                        &format!("v{}", APP_VERSION),
                        t.text_secondary,
                        t.bg_elevated,
                        if t.is_high_contrast {
                            t.border
                        } else {
                            Color32::TRANSPARENT
                        },
                        true,
                    );
                });
                ui.label(
                    RichText::new("Mechanical Keyboard Audio")
                        .size(9.5)
                        .color(t.text_muted),
                );
            });

            // Middle empty space is a dedicated caption drag handle (double-click resets to tray anchor).
            let rem_w = (ui.available_width() - controls_w - 6.0).max(8.0);
            let (_drag_rect, drag_resp) =
                ui.allocate_exact_size(Vec2::new(rem_w, bar_h), Sense::click_and_drag());
            let drag_resp =
                drag_resp.on_hover_text("Drag window (double-click to re-anchor to tray)");
            if drag_resp.double_clicked() {
                win_window::clear_saved_position();
                if self.hwnd != 0 {
                    win_window::show_popover(
                        self.hwnd,
                        self.state.tray_hwnd(),
                        POPOVER_WIDTH,
                        POPOVER_HEIGHT,
                        cfg.always_on_top,
                        false,
                    );
                }
            } else if drag_resp.drag_started_by(egui::PointerButton::Primary) && self.hwnd != 0 {
                win_window::start_window_drag(self.hwnd, cfg.always_on_top);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if titlebar_close_button(ui, t) {
                    self.hide_now(false);
                }
                if titlebar_minimize_button(ui, t) {
                    self.minimize_now();
                }
                if titlebar_pin_button(ui, cfg.always_on_top, t) {
                    cfg.always_on_top = !cfg.always_on_top;
                    *dirty = true;
                    win_window::set_always_on_top(self.hwnd, cfg.always_on_top);
                }
            });
        });

        ui.add_space(7.0);

        // Compact control row: soft status pill + Test + Master Enable Switch
        let status_w = (ui.available_width() - 108.0).max(130.0);
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(status_w, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    self.render_status_banner(ui, cfg);
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let mut enabled = cfg.is_enabled;
                if pill_switch(ui, &mut enabled, t, t.emerald, "Toggle Klickr sound") {
                    cfg.is_enabled = enabled;
                    *dirty = true;
                }

                let test_btn = egui::Button::new(
                    RichText::new("Test")
                        .font(font_semibold(11.5))
                        .color(t.text_primary),
                )
                .fill(t.bg_elevated)
                .stroke(if t.is_high_contrast {
                    Stroke::new(1.0_f32, t.border)
                } else {
                    Stroke::NONE
                })
                .corner_radius(CornerRadius::same(7))
                .min_size(Vec2::new(50.0, 24.0));
                let test_tip = if cfg.volume <= 0.001 {
                    "Volume is 0% — raise Volume to hear the test keystroke"
                } else {
                    "Play a key press + 90 ms release sample"
                };
                if ui
                    .add(test_btn)
                    .on_hover_text(test_tip)
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.state.trigger_test_sound();
                }
            });
        });

        // Expandable status detail (reachable by click/keyboard, not hover-only)
        if self.expand_status_detail {
            if let Some(detail) = self.current_status_error_detail() {
                ui.add_space(4.0);
                Frame::new()
                    .fill(if t.is_high_contrast {
                        Color32::BLACK
                    } else {
                        mix_color(t.bg_base, t.crimson, if t.is_dark { 0.14 } else { 0.10 })
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if t.is_high_contrast {
                            t.crimson
                        } else {
                            mix_color(t.bg_base, t.crimson, 0.42)
                        },
                    ))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(9, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.add(
                            egui::Label::new(RichText::new(detail).size(10.5).color(t.crimson))
                                .wrap(),
                        );
                    });
            }
        }

        // Optional inline warnings (config save/read failure; hotkey conflict only on Play/Feel to avoid duplicate on Rules)
        if self.tab != Tab::Rules {
            if let Some(err) = self.state.hotkey_error() {
                ui.add_space(4.0);
                inline_notice(ui, t, t.amber, false, &err);
            }
        }
        if let Some(err) = self.state.save_error() {
            ui.add_space(4.0);
            inline_notice(ui, t, t.crimson, false, &err);
        }

        // First-launch subtle welcome tip
        if self.show_welcome_tip {
            ui.add_space(4.0);
            Frame::new()
                .fill(if t.is_high_contrast {
                    Color32::BLACK
                } else {
                    mix_color(t.bg_base, t.blue, if t.is_dark { 0.15 } else { 0.10 })
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if t.is_high_contrast {
                        t.blue
                    } else {
                        mix_color(t.bg_base, t.blue, 0.42)
                    },
                ))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    let row_w = ui.available_width();
                    let text_w = (row_w - 24.0).max(80.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(text_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(
                                            "Klickr plays key presses locally. Password fields can make sounds too. Mute with Ctrl+Shift+M or exclude apps in Rules. Close to hide in the tray.",
                                        )
                                        .size(11.0)
                                        .color(t.text_primary),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if icon_close_button(ui, t, t.text_secondary, "Dismiss tip") {
                                self.show_welcome_tip = false;
                            }
                        });
                    });
                });
        }

        ui.add_space(7.0);

        // Smooth sliding macOS-style segmented tab bar
        let active_idx = match self.tab {
            Tab::Play => 0,
            Tab::Feel => 1,
            Tab::Rules => 2,
        };
        if let Some(next_idx) = segmented_control(
            ui,
            "main_tabs_seg",
            &["Play", "Feel", "Rules"],
            active_idx,
            27.0,
            t,
        ) {
            let target = match next_idx {
                0 => Tab::Play,
                1 => Tab::Feel,
                _ => Tab::Rules,
            };
            if self.tab != target {
                self.tab = target;
                self.reset_tab_scroll = true;
                if target == Tab::Rules {
                    self.refresh_running_apps();
                    self.autostart_enabled = self.state.is_autostart_enabled();
                }
            }
        }
    }

    fn current_status_error_detail(&self) -> Option<String> {
        self.state
            .hook_error()
            .or_else(|| self.state.audio_error())
            .or_else(|| self.state.pack_error())
    }

    fn render_status_banner(&mut self, ui: &mut egui::Ui, cfg: &AppConfig) {
        let t = self.theme;
        let hook_err = self.state.hook_error();
        let audio_err = self.state.audio_error();
        let pack_err = self.state.pack_error();
        let status = self.state.current_status();
        let detail = self.state.status_detail();
        let device = self.state.audio_device_name();

        let has_error = hook_err.is_some() || audio_err.is_some() || pack_err.is_some();
        let (dot_color, primary, right_note, tooltip): (
            Color32,
            String,
            Option<String>,
            Option<String>,
        ) = if let Some(err) = hook_err {
            (
                t.crimson,
                "Hook unavailable".to_string(),
                Some(
                    if self.expand_status_detail {
                        "Hide"
                    } else {
                        "Details"
                    }
                    .to_string(),
                ),
                Some(err),
            )
        } else if let Some(err) = audio_err {
            (
                t.crimson,
                "Audio error".to_string(),
                Some(
                    if self.expand_status_detail {
                        "Hide"
                    } else {
                        "Details"
                    }
                    .to_string(),
                ),
                Some(err),
            )
        } else if let Some(err) = pack_err {
            (
                t.crimson,
                "No sound packs".to_string(),
                Some(
                    if self.expand_status_detail {
                        "Hide"
                    } else {
                        "Details"
                    }
                    .to_string(),
                ),
                Some(err),
            )
        } else {
            match status {
                AppStatus::MicActive => {
                    let app = non_empty_trimmed(&detail);
                    let label = if let Some(name) = app {
                        format!("Mic ({name})")
                    } else {
                        "Mic active".to_string()
                    };
                    (
                        t.amber,
                        label,
                        None,
                        app.map(|s| format!("Auto-muted: microphone in use by {}", s)),
                    )
                }
                AppStatus::ExcludedApp => {
                    let app = non_empty_trimmed(&detail);
                    let label = if let Some(name) = app {
                        format!("Paused · {name}")
                    } else {
                        "Paused".to_string()
                    };
                    (
                        t.indigo,
                        label,
                        None,
                        app.map(|s| format!("Paused because {} is in Excluded Apps", s)),
                    )
                }
                AppStatus::Muted => {
                    let note = if cfg.hotkey_enabled {
                        Some("Ctrl+Shift+M".to_string())
                    } else {
                        None
                    };
                    (t.slate, "Muted".to_string(), note, None)
                }
                AppStatus::Error => {
                    let msg = non_empty_trimmed(&detail).unwrap_or("Error");
                    (t.crimson, msg.to_string(), None, Some(msg.to_string()))
                }
                AppStatus::Active if cfg.volume <= 0.001 => (
                    t.amber,
                    "Active · 0%".to_string(),
                    Some("Silent".to_string()),
                    Some("Output volume is 0% — raise the Volume slider".to_string()),
                ),
                AppStatus::Active => (t.emerald, "Active".to_string(), device.clone(), device),
            }
        };

        let sense = if has_error {
            Sense::click()
        } else {
            Sense::hover()
        };
        let status_bg = if t.is_high_contrast {
            Color32::BLACK
        } else {
            mix_color(t.bg_base, dot_color, if t.is_dark { 0.13 } else { 0.10 })
        };
        let status_border = if t.is_high_contrast {
            dot_color
        } else {
            mix_color(t.bg_base, dot_color, if t.is_dark { 0.28 } else { 0.26 })
        };
        let frame_out = Frame::new()
            .fill(status_bg)
            .stroke(Stroke::new(1.0_f32, status_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(9, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(
                        dot_rect.center(),
                        5.0,
                        mix_color(status_bg, dot_color, 0.30),
                    );
                    ui.painter()
                        .circle_filled(dot_rect.center(), 3.3, dot_color);
                    let primary_reserve = if right_note.is_some() { 82.0 } else { 4.0 };
                    let primary_max = (ui.available_width() - primary_reserve).max(40.0);
                    elided_label(
                        ui,
                        &primary,
                        font_semibold(11.0),
                        t.text_primary,
                        primary_max,
                    );
                    if let Some(right) = right_note {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            elided_label(
                                ui,
                                &right,
                                FontId::monospace(10.0),
                                if has_error {
                                    dot_color
                                } else {
                                    t.text_secondary
                                },
                                ui.available_width().max(24.0),
                            );
                        });
                    }
                });
            });
        let resp = ui.interact(
            frame_out.response.rect,
            ui.id().with("status_banner_click"),
            sense,
        );
        if has_error && resp.has_focus() {
            ui.painter().rect_stroke(
                frame_out.response.rect,
                CornerRadius::same(8),
                Stroke::new(1.5_f32, t.blue),
                StrokeKind::Inside,
            );
        }
        let resp = if has_error {
            resp.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            resp
        };
        if has_error {
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    ui.is_enabled(),
                    if self.expand_status_detail {
                        "Hide error details"
                    } else {
                        "Show error details"
                    },
                )
            });
        }
        let activated = has_error
            && ui.is_enabled()
            && (resp.clicked()
                || (resp.has_focus()
                    && ui.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                    })));
        if activated {
            self.expand_status_detail = !self.expand_status_detail;
        }
        if let Some(tip) = tooltip {
            resp.on_hover_text(tip);
        }
    }

    fn filtered_packs(&self) -> (usize, Vec<SoundPack>) {
        let packs = self.state.packs_snapshot();
        let total = packs.len();
        let query = self.pack_search.trim().to_ascii_lowercase();
        let filtered = packs
            .into_iter()
            .filter(|p| self.pack_filter.matches(p))
            .filter(|p| {
                if query.is_empty() {
                    return true;
                }
                p.name.to_ascii_lowercase().contains(&query)
                    || p.pack_type.to_ascii_lowercase().contains(&query)
                    || p.description.to_ascii_lowercase().contains(&query)
                    || p.author.to_ascii_lowercase().contains(&query)
                    || p.id.to_ascii_lowercase().contains(&query)
            })
            .collect();
        (total, filtered)
    }

    fn render_play_tab(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        dirty: &mut bool,
    ) {
        let (total_count, filtered) = self.filtered_packs();
        let demo_snap = self.state.demo_snapshot();

        self.render_telemetry_card(ctx, ui);
        ui.add_space(10.0);
        self.render_master_sound_card(ui, cfg, dirty);
        ui.add_space(10.0);
        self.render_demo_studio_card(ctx, ui, cfg, total_count, &filtered, demo_snap.as_ref());
        ui.add_space(10.0);
        self.render_pack_picker_card(ctx, ui, cfg, total_count, filtered, demo_snap.as_ref());
    }

    fn render_telemetry_card(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let t = self.theme;
        let snap = self.state.mixer.telemetry();
        let now_sec = self.state.uptime_seconds();

        let (pulse_intensity, pulse_active, voices) = if let Some(s) = snap {
            let age = (now_sec - s.timestamp_sec).max(0.0);
            let intensity = if age < PULSE_WINDOW_SEC {
                (1.0 - age / PULSE_WINDOW_SEC).powf(1.6) as f32
            } else {
                0.0
            };
            let active = age < PULSE_WINDOW_SEC || s.active_voices > 0;
            if self.visible && active {
                ctx.request_repaint_after(Duration::from_millis(REPAINT_INTERVAL_MS));
            }
            (intensity, active, s.active_voices)
        } else {
            (0.0, false, 0)
        };

        let tier_color = match snap.map(|s| s.tier) {
            Some(VelocityTier::Soft) => t.blue,
            Some(VelocityTier::Medium) => t.emerald,
            Some(VelocityTier::Hard) => t.amber,
            Some(VelocityTier::Slam) => t.crimson,
            None => t.blue,
        };
        let border_override = if pulse_active && snap.is_some() {
            Some(mix_color(
                t.bg_card,
                tier_color,
                (0.24 + 0.36 * pulse_intensity).clamp(0.0, 1.0),
            ))
        } else {
            None
        };

        card_frame_tinted(ui, t, border_override, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 11.0;

                // Left: 38x38 tactile pulsing keycap box
                let is_press = snap.map(|s| s.phase == KeyPhase::Press).unwrap_or(false);
                let box_scale = if pulse_active && is_press {
                    1.0 + 0.07 * pulse_intensity
                } else if pulse_active {
                    1.0 + 0.03 * pulse_intensity
                } else {
                    1.0
                };
                let (slot_rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                let cap_rect =
                    Rect::from_center_size(slot_rect.center(), Vec2::splat(36.0 * box_scale));
                let box_frac = if pulse_active && is_press {
                    0.12 + 0.12 * pulse_intensity
                } else if pulse_active {
                    0.10 + 0.08 * pulse_intensity
                } else {
                    0.09
                };
                let cap_fill = if t.is_high_contrast {
                    Color32::BLACK
                } else {
                    mix_color(t.bg_card, tier_color, box_frac)
                };
                ui.painter()
                    .rect_filled(cap_rect, CornerRadius::same(9), cap_fill);
                ui.painter().rect_stroke(
                    cap_rect,
                    CornerRadius::same(9),
                    Stroke::new(
                        0.9_f32,
                        if t.is_high_contrast {
                            tier_color
                        } else {
                            mix_color(
                                t.bg_card,
                                tier_color,
                                if pulse_active { 0.52 } else { 0.28 },
                            )
                        },
                    ),
                    StrokeKind::Inside,
                );
                let press_y = if pulse_active && is_press { 1.0 } else { 0.0 };
                let label_glyph = snap.map(|s| key_group_glyph(s.group)).unwrap_or("⌨");
                ui.painter().text(
                    Pos2::new(cap_rect.center().x, cap_rect.center().y + press_y),
                    Align2::CENTER_CENTER,
                    label_glyph,
                    font_bold(if snap.is_some() { 11.0 } else { 15.0 }),
                    if snap.is_some() {
                        accent_fg_on(t, tier_color)
                    } else {
                        t.text_secondary
                    },
                );

                // Middle: vertically centered Group title + DOWN/UP + Tier capsule + subtitle
                let mid_w = (ui.available_width() - 62.0).max(120.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(mid_w, 38.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            if let Some(s) = snap {
                                let is_down = s.phase == KeyPhase::Press;
                                let phase_label = if is_down { "DOWN" } else { "UP" };
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.label(
                                        RichText::new(key_group_label(s.group))
                                            .font(font_bold(12.5))
                                            .color(t.text_primary),
                                    );
                                    let (p_fg, p_bg, p_bd) = if is_down {
                                        tinted_pill_colors(t, t.bg_card, tier_color)
                                    } else {
                                        (
                                            t.text_secondary,
                                            Color32::TRANSPARENT,
                                            if t.is_high_contrast {
                                                t.border
                                            } else {
                                                mix_color(t.bg_card, t.text_secondary, 0.36)
                                            },
                                        )
                                    };
                                    paint_badge_inline(ui, phase_label, p_fg, p_bg, p_bd, true);
                                    let (tier_fg, tier_bg, tier_bd) =
                                        tinted_pill_colors(t, t.bg_card, tier_color);
                                    paint_badge_inline(
                                        ui,
                                        &s.tier.display_name().to_ascii_uppercase(),
                                        tier_fg,
                                        tier_bg,
                                        tier_bd,
                                        false,
                                    );
                                });
                                ui.label(
                                    RichText::new(format!(
                                        "{:.2}× gain · {}/16 voices",
                                        s.velocity_multiplier,
                                        voices.min(16)
                                    ))
                                    .size(10.0)
                                    .monospace()
                                    .color(t.text_muted),
                                );
                            } else {
                                ui.label(
                                    RichText::new("Ready")
                                        .font(font_bold(12.5))
                                        .color(t.text_primary),
                                );
                                ui.label(
                                    RichText::new("Type anywhere to hear switches")
                                        .size(10.5)
                                        .color(t.text_secondary),
                                );
                            }
                        });
                    },
                );

                // Right: macOS-style stepped 4-bar velocity meter + VELOCITY/IDLE label
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(42.0, 32.0),
                        Layout::top_down(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            let tier_level = match snap.map(|s| s.tier) {
                                Some(VelocityTier::Soft) => 1,
                                Some(VelocityTier::Medium) => 2,
                                Some(VelocityTier::Hard) => 3,
                                Some(VelocityTier::Slam) => 4,
                                None => 0,
                            };
                            let release_dim =
                                snap.map(|s| s.phase == KeyPhase::Release).unwrap_or(false);
                            paint_velocity_bars(
                                ui,
                                tier_level,
                                if release_dim {
                                    pulse_intensity * 0.65
                                } else {
                                    pulse_intensity
                                },
                                tier_color,
                                t.bg_elevated,
                                if t.is_high_contrast {
                                    t.border
                                } else {
                                    Color32::TRANSPARENT
                                },
                            );
                            ui.label(
                                RichText::new(if pulse_active { "VELOCITY" } else { "IDLE" })
                                    .font(font_bold(8.5))
                                    .color(t.text_muted),
                            );
                        },
                    );
                });
            });
        });
    }

    fn render_master_sound_card(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        dirty: &mut bool,
    ) {
        let t = self.theme;
        card_frame(ui, t, |ui| {
            let mut vol_pct = (cfg.volume * 100.0).clamp(0.0, 100.0);
            let muted_vol = cfg.volume <= 0.001;
            ui.horizontal(|ui| {
                if speaker_toggle_button(ui, muted_vol, t) {
                    if muted_vol {
                        cfg.volume = self.last_nonzero_volume.clamp(0.10, 1.0);
                    } else {
                        self.last_nonzero_volume = cfg.volume;
                        cfg.volume = 0.0;
                    }
                    vol_pct = cfg.volume * 100.0;
                    *dirty = true;
                }
                section_label(ui, "MASTER VOLUME", t);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let vol_str = if muted_vol {
                        "Muted".to_string()
                    } else if vol_pct < 1.0 {
                        "<1%".to_string()
                    } else {
                        format!("{:.0}%", vol_pct)
                    };
                    ui.label(
                        RichText::new(vol_str)
                            .font(font_semibold(10.5))
                            .monospace()
                            .color(if muted_vol { t.amber } else { t.text_secondary }),
                    );
                });
            });
            if styled_slider(
                ui,
                "master_vol_slider",
                &mut vol_pct,
                0.0..=100.0,
                t.blue,
                t,
                "Master volume",
            )
            .changed()
            {
                cfg.volume = (vol_pct / 100.0).clamp(0.0, 1.0);
                if cfg.volume > 0.01 {
                    self.last_nonzero_volume = cfg.volume;
                }
                *dirty = true;
            }
            if muted_vol {
                ui.label(
                    RichText::new("Output muted — raise Master Volume to hear playback.")
                        .size(10.5)
                        .color(t.amber),
                );
            }

            ui.add_space(6.0);

            // Inline Tone balance (Thock — [slider] — Clack + conditional Reset)
            let mut tone = cfg.tone_balance.clamp(-1.0, 1.0);
            let can_reset = tone.abs() > 0.04;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                ui.label(
                    RichText::new("Thock")
                        .font(if tone < -0.15 {
                            font_semibold(10.5)
                        } else {
                            FontId::proportional(10.5)
                        })
                        .color(if tone < -0.15 {
                            t.text_primary
                        } else {
                            t.text_secondary
                        }),
                );
                let slider_w =
                    (ui.available_width() - if can_reset { 62.0 } else { 38.0 }).max(90.0);
                let tone_resp = ui
                    .allocate_ui_with_layout(
                        Vec2::new(slider_w, 20.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            bipolar_slider(
                                ui,
                                "tone_slider",
                                &mut tone,
                                -1.0..=1.0,
                                t.blue,
                                t,
                                "Tone balance (Thock to Clack)",
                            )
                        },
                    )
                    .inner
                    .on_hover_text("Double-click to reset to Neutral");
                if tone_resp.hovered()
                    && ui.input(|i| {
                        i.pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    })
                {
                    cfg.tone_balance = 0.0;
                    *dirty = true;
                } else if tone_resp.changed() {
                    cfg.tone_balance = tone.clamp(-1.0, 1.0);
                    *dirty = true;
                }
                ui.label(
                    RichText::new("Clack")
                        .font(if tone > 0.15 {
                            font_semibold(10.5)
                        } else {
                            FontId::proportional(10.5)
                        })
                        .color(if tone > 0.15 {
                            t.text_primary
                        } else {
                            t.text_secondary
                        }),
                );
                if can_reset && mini_reset_icon_button(ui, t, "Reset tone to Neutral") {
                    cfg.tone_balance = 0.0;
                    *dirty = true;
                }
            });

            divider(ui, t);

            // Compact inline Upstroke switch + release volume slider
            let mut rel_pct = (cfg.release_volume * 100.0).clamp(0.0, 100.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                if pill_switch(
                    ui,
                    &mut cfg.release_enabled,
                    t,
                    t.blue,
                    "Play key-up release sound when pack includes one",
                ) {
                    *dirty = true;
                }
                ui.label(
                    RichText::new("Upstroke")
                        .font(font_semibold(11.0))
                        .color(t.text_primary),
                );
                ui.add_enabled_ui(cfg.release_enabled, |ui| {
                    let s_w = (ui.available_width() - 40.0).max(70.0);
                    let resp = ui
                        .allocate_ui_with_layout(
                            Vec2::new(s_w, 20.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                styled_slider(
                                    ui,
                                    "rel_vol_slider",
                                    &mut rel_pct,
                                    0.0..=100.0,
                                    t.blue,
                                    t,
                                    "Upstroke release volume",
                                )
                            },
                        )
                        .inner;
                    if resp.changed() {
                        cfg.release_volume = (rel_pct / 100.0).clamp(0.0, 1.0);
                        *dirty = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.0}%", rel_pct))
                                .size(10.0)
                                .monospace()
                                .color(if cfg.release_enabled {
                                    t.text_secondary
                                } else {
                                    t.text_muted
                                }),
                        );
                    });
                });
            });
        });
    }

    fn render_demo_studio_card(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        cfg: &AppConfig,
        total_count: usize,
        filtered: &[SoundPack],
        demo_snap: Option<&DemoSnapshot>,
    ) {
        let t = self.theme;
        let is_active = demo_snap.map(|s| s.active).unwrap_or(false);
        if self.visible && is_active {
            ctx.request_repaint_after(Duration::from_millis(REPAINT_INTERVAL_MS));
        }
        let demo_accent = demo_snap
            .map(|s| t.pack_type_color(&s.pack_type))
            .unwrap_or(t.blue);
        let tour_packs: Vec<SoundPack> = filtered.to_vec();
        let is_filtered = filtered.len() < total_count;
        let has_phrase = !self.demo_phrase.trim().is_empty();
        let demo_notice = self.state.demo_notice();

        let mut start_single = false;
        let mut start_all = false;
        let mut do_prev = false;
        let mut do_next = false;
        let mut do_stop = false;
        let mut dismiss_notice = false;
        let mut apply_pack_id: Option<String> = None;

        card_frame_tinted(
            ui,
            t,
            if is_active {
                Some(if t.is_high_contrast {
                    demo_accent
                } else {
                    mix_color(t.bg_card, demo_accent, 0.38)
                })
            } else {
                None
            },
            |ui| {
                ui.horizontal(|ui| {
                    section_label(ui, "TYPING DEMO", t);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Hear any phrase across packs")
                                .size(9.5)
                                .color(t.text_muted),
                        );
                    });
                });
                ui.add_space(5.0);

                let edit_resp = ui.add_sized(
                    [ui.available_width(), 27.0],
                    egui::TextEdit::singleline(&mut self.demo_phrase)
                        .char_limit(MAX_DEMO_CHARS)
                        .hint_text("Type a phrase like \"hello\"…")
                        .margin(Margin::symmetric(9, 5)),
                );
                if edit_resp.changed() && demo_notice.is_some() {
                    dismiss_notice = true;
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (label, phrase) in DEMO_PRESETS {
                        let chosen = self.demo_phrase.trim().eq_ignore_ascii_case(phrase);
                        let (chip_fg, chip_fill, chip_stroke) = if chosen {
                            let (fg, bg, bd) = tinted_pill_colors(t, t.bg_card, t.blue);
                            (fg, bg, Stroke::new(0.8_f32, bd))
                        } else {
                            (t.text_secondary, t.bg_elevated, Stroke::NONE)
                        };
                        let chip = egui::Button::new(
                            RichText::new(*label)
                                .font(if chosen {
                                    font_semibold(10.0)
                                } else {
                                    FontId::proportional(10.0)
                                })
                                .color(chip_fg),
                        )
                        .fill(chip_fill)
                        .stroke(chip_stroke)
                        .corner_radius(CornerRadius::same(10))
                        .min_size(Vec2::new(0.0, 19.0));
                        if ui
                            .add(chip)
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.demo_phrase = (*phrase).to_string();
                            if demo_notice.is_some() {
                                dismiss_notice = true;
                            }
                        }
                    }
                });
                ui.add_space(6.0);

                let btn_w = ((ui.available_width() - 6.0) * 0.5).max(110.0);
                let has_any_packs = total_count > 0;
                let has_tour_packs = !tour_packs.is_empty();
                let can_play_single = has_any_packs && has_phrase;
                let can_compare = has_tour_packs && has_phrase;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let play_btn = egui::Button::new(
                        RichText::new("▶  Play Current").font(font_semibold(11.5)).color(
                            if can_play_single {
                                t.text_primary
                            } else {
                                t.text_muted
                            },
                        ),
                    )
                    .fill(t.bg_elevated)
                    .stroke(if t.is_high_contrast {
                        Stroke::new(1.0_f32, t.border)
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(7))
                    .min_size(Vec2::new(btn_w, 27.0));
                    let play_tip = if !has_phrase {
                        "Type a phrase (e.g. \"hello\") first"
                    } else {
                        "Play this phrase using the currently selected sound pack"
                    };
                    if ui
                        .add_enabled(can_play_single, play_btn)
                        .on_hover_text(play_tip)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        start_single = true;
                    }

                    let compare_label = if is_filtered {
                        format!("♫  Compare ({})", tour_packs.len())
                    } else {
                        format!("♫  Compare All ({})", tour_packs.len())
                    };
                    let cmp_fg = if !can_compare {
                        t.text_muted
                    } else if t.is_dark {
                        Color32::BLACK
                    } else {
                        Color32::WHITE
                    };
                    let cmp_btn = egui::Button::new(
                        RichText::new(compare_label)
                            .font(font_semibold(11.5))
                            .color(cmp_fg),
                    )
                    .fill(if can_compare { t.blue } else { t.bg_elevated })
                    .stroke(if t.is_high_contrast && !can_compare {
                        Stroke::new(1.0_f32, t.border)
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(7))
                    .min_size(Vec2::new(btn_w, 27.0));
                    let cmp_tip = if !has_phrase {
                        "Type a phrase (e.g. \"hello\") first"
                    } else if !has_tour_packs && has_any_packs {
                        "No packs match the current filter — clear filters to compare"
                    } else {
                        "Tour every matching pack playing your phrase — click Use Pack to keep your favorite"
                    };
                    if ui
                        .add_enabled(can_compare, cmp_btn)
                        .on_hover_text(cmp_tip)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        start_all = true;
                    }
                });

                if !has_phrase {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Type a phrase (e.g. \"hello\") to enable demo playback.")
                            .size(10.0)
                            .color(t.text_muted),
                    );
                }

                if let Some(notice) = &demo_notice {
                    ui.add_space(5.0);
                    let notice_bg = if t.is_high_contrast {
                        Color32::BLACK
                    } else {
                        mix_color(t.bg_card, t.amber, if t.is_dark { 0.10 } else { 0.08 })
                    };
                    let notice_bd = if t.is_high_contrast {
                        t.amber
                    } else {
                        mix_color(t.bg_card, t.amber, 0.36)
                    };
                    Frame::new()
                        .fill(notice_bg)
                        .stroke(Stroke::new(1.0_f32, notice_bd))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            let text_w = (ui.available_width() - 24.0).max(80.0);
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(text_w, 0.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(notice)
                                                    .size(10.5)
                                                    .color(accent_fg_on(t, t.amber)),
                                            )
                                            .wrap(),
                                        );
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                    if icon_close_button(
                                        ui,
                                        t,
                                        t.text_secondary,
                                        "Dismiss demo notice",
                                    ) {
                                        dismiss_notice = true;
                                    }
                                });
                            });
                        });
                }

                if cfg.volume <= 0.001 {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Raise Master Volume above 0% to hear demo playback.")
                            .size(10.0)
                            .color(t.amber),
                    );
                }

                if let Some(snap) = demo_snap.filter(|s| s.active) {
                    ui.add_space(8.0);
                    Frame::new()
                        .fill(mix_color(
                            t.bg_card,
                            demo_accent,
                            if t.is_dark { 0.11 } else { 0.08 },
                        ))
                        .stroke(Stroke::new(
                            1.0_f32,
                            if t.is_high_contrast {
                                demo_accent
                            } else {
                                mix_color(t.bg_card, demo_accent, 0.36)
                            },
                        ))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(9, 8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let well_bg = if t.is_high_contrast {
                                    Color32::BLACK
                                } else {
                                    mix_color(
                                        t.bg_card,
                                        demo_accent,
                                        if t.is_dark { 0.09 } else { 0.06 },
                                    )
                                };
                                let (dp_fg, dp_bg, dp_bd) =
                                    tinted_pill_colors(t, well_bg, demo_accent);
                                let badge_galley = elided_galley(
                                    ui.painter(),
                                    &snap.pack_type,
                                    font_bold(8.5),
                                    dp_fg,
                                    76.0,
                                );
                                let badge_w = badge_galley.size().x + 9.0;
                                let right_reserve = if snap.mode == DemoMode::TourAll {
                                    108.0
                                } else {
                                    28.0
                                };
                                let name_max_w =
                                    (ui.available_width() - right_reserve - badge_w - 10.0)
                                        .max(50.0);
                                elided_label(
                                    ui,
                                    &snap.pack_name,
                                    font_semibold(11.5),
                                    t.text_primary,
                                    name_max_w,
                                )
                                .on_hover_text(&snap.pack_name);
                                paint_badge_inline(ui, &snap.pack_type, dp_fg, dp_bg, dp_bd, false);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    if demo_ctrl_button(ui, "■", "Stop demo", t.crimson, t) {
                                        do_stop = true;
                                    }
                                    if snap.mode == DemoMode::TourAll {
                                        if demo_ctrl_button(ui, "⏭", "Next pack", t.text_primary, t)
                                        {
                                            do_next = true;
                                        }
                                        if demo_ctrl_button(
                                            ui,
                                            "⏮",
                                            "Previous pack",
                                            t.text_primary,
                                            t,
                                        ) {
                                            do_prev = true;
                                        }
                                        ui.label(
                                            RichText::new(format!(
                                                "{}/{}",
                                                snap.pack_index + 1,
                                                snap.pack_total
                                            ))
                                            .size(10.0)
                                            .monospace()
                                            .color(t.text_secondary),
                                        );
                                    }
                                });
                            });

                            ui.add_space(5.0);

                            // Interactive Keycap Phrase Tape (sliding 32-char window for long phrases)
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                                let well_bg = mix_color(
                                    t.bg_card,
                                    demo_accent,
                                    if t.is_dark { 0.11 } else { 0.08 },
                                );
                                let chars: Vec<char> = snap.phrase.chars().collect();
                                let cur = snap.char_index;
                                let window = 32usize;
                                let start_idx = if chars.len() <= window {
                                    0
                                } else {
                                    let focus = cur.unwrap_or(0);
                                    focus.saturating_sub(window / 2).min(chars.len() - window)
                                };
                                let end_idx = (start_idx + window).min(chars.len());
                                if start_idx > 0 {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(26.0, 20.0),
                                        Layout::centered_and_justified(
                                            egui::Direction::LeftToRight,
                                        ),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!("+{start_idx}"))
                                                    .size(9.5)
                                                    .monospace()
                                                    .color(t.text_muted),
                                            );
                                        },
                                    );
                                } else if chars.len() > window {
                                    ui.allocate_exact_size(Vec2::new(26.0, 20.0), Sense::hover());
                                }
                                for (i, ch) in chars[start_idx..end_idx].iter().enumerate() {
                                    let abs_i = start_idx + i;
                                    let is_now = cur == Some(abs_i) && !snap.paused_between_packs;
                                    let is_done = snap.paused_between_packs
                                        || cur.map(|c| abs_i < c).unwrap_or(false);
                                    let cap_fill = if is_now {
                                        demo_accent
                                    } else if is_done {
                                        mix_color(
                                            well_bg,
                                            demo_accent,
                                            if t.is_dark { 0.24 } else { 0.18 },
                                        )
                                    } else {
                                        t.bg_elevated
                                    };
                                    let cap_fg = if is_now {
                                        if t.is_dark {
                                            Color32::BLACK
                                        } else {
                                            Color32::WHITE
                                        }
                                    } else if is_done {
                                        t.text_primary
                                    } else {
                                        t.text_secondary
                                    };
                                    let label = demo::demo_keycap_label(*ch);
                                    let g = ui.painter().layout_no_wrap(
                                        label,
                                        font_semibold(10.5),
                                        cap_fg,
                                    );
                                    let w = (g.size().x + 9.0).max(18.0);
                                    let h = 20.0;
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
                                    let y_off = if is_now { 1.0 } else { 0.0 };
                                    let draw_r = Rect::from_min_size(
                                        Pos2::new(r.left(), r.top() + y_off),
                                        Vec2::new(r.width(), r.height() - y_off),
                                    );
                                    ui.painter().rect_filled(
                                        draw_r,
                                        CornerRadius::same(4),
                                        cap_fill,
                                    );
                                    if !is_now && !t.is_high_contrast {
                                        ui.painter().line_segment(
                                            [
                                                Pos2::new(draw_r.left() + 2.0, draw_r.bottom()),
                                                Pos2::new(draw_r.right() - 2.0, draw_r.bottom()),
                                            ],
                                            Stroke::new(
                                                1.0_f32,
                                                with_alpha(
                                                    Color32::BLACK,
                                                    if t.is_dark { 90 } else { 35 },
                                                ),
                                            ),
                                        );
                                    }
                                    ui.painter().galley(
                                        draw_r.center() - g.size() * 0.5,
                                        g,
                                        cap_fg,
                                    );
                                }
                                if end_idx < chars.len() {
                                    ui.label(
                                        RichText::new(format!("+{}", chars.len() - end_idx))
                                            .size(9.5)
                                            .monospace()
                                            .color(t.text_muted),
                                    );
                                }
                            });

                            if snap.mode == DemoMode::TourAll {
                                ui.add_space(6.0);
                                let progress = ((snap.pack_index as f32)
                                    + if snap.paused_between_packs {
                                        1.0
                                    } else {
                                        snap.char_index
                                            .map(|c| {
                                                (c as f32 + 1.0)
                                                    / snap.phrase.chars().count().max(1) as f32
                                            })
                                            .unwrap_or(0.0)
                                    })
                                    / snap.pack_total.max(1) as f32;
                                let bar_w = (ui.available_width() - 86.0).max(80.0);
                                ui.horizontal(|ui| {
                                    let (bar_r, _) = ui
                                        .allocate_exact_size(Vec2::new(bar_w, 4.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        bar_r,
                                        CornerRadius::same(2),
                                        if t.is_high_contrast {
                                            t.bg_elevated
                                        } else if t.is_dark {
                                            Color32::from_rgb(0x36, 0x36, 0x3E)
                                        } else {
                                            Color32::from_rgb(0xD8, 0xD8, 0xE0)
                                        },
                                    );
                                    let fill_r = Rect::from_min_size(
                                        bar_r.min,
                                        Vec2::new(
                                            (bar_r.width() * progress.clamp(0.0, 1.0)).max(4.0),
                                            bar_r.height(),
                                        ),
                                    );
                                    ui.painter().rect_filled(
                                        fill_r,
                                        CornerRadius::same(2),
                                        demo_accent,
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if snap.pack_id == cfg.selected_pack_id {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 3.0;
                                                ui.label(
                                                    RichText::new("Active")
                                                        .font(font_semibold(10.0))
                                                        .color(t.emerald),
                                                );
                                                let (ck_r, _) = ui.allocate_exact_size(
                                                    Vec2::splat(10.0),
                                                    Sense::hover(),
                                                );
                                                paint_checkmark(
                                                    ui.painter(),
                                                    ck_r.center(),
                                                    9.0,
                                                    t.emerald,
                                                );
                                            });
                                        } else {
                                            let well_bg = if t.is_high_contrast {
                                                Color32::BLACK
                                            } else {
                                                mix_color(
                                                    t.bg_card,
                                                    demo_accent,
                                                    if t.is_dark { 0.09 } else { 0.06 },
                                                )
                                            };
                                            let (u_fg, u_bg, u_bd) =
                                                tinted_pill_colors(t, well_bg, demo_accent);
                                            let use_btn = egui::Button::new(
                                                RichText::new("Use Pack")
                                                    .font(font_semibold(10.0))
                                                    .color(u_fg),
                                            )
                                            .fill(u_bg)
                                            .stroke(Stroke::new(
                                                if t.is_high_contrast { 1.0_f32 } else { 0.8_f32 },
                                                u_bd,
                                            ))
                                            .corner_radius(CornerRadius::same(6))
                                            .min_size(Vec2::new(64.0, 20.0));
                                            if ui
                                                .add(use_btn)
                                                .on_hover_text(
                                                    "Apply this pack as your active keyboard sound",
                                                )
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                apply_pack_id = Some(snap.pack_id.clone());
                                            }
                                        }
                                    });
                                });
                            }
                        });
                }
            },
        );

        if dismiss_notice {
            self.state.clear_demo_notice();
        }
        if start_single {
            self.state
                .start_demo_single(&cfg.selected_pack_id, self.demo_phrase.trim());
        } else if start_all {
            self.state
                .start_demo_all(tour_packs, self.demo_phrase.trim());
        }
        if do_prev {
            self.state.demo_prev();
        }
        if do_next {
            self.state.demo_next();
        }
        if do_stop {
            self.state.stop_demo();
        }
        if let Some(id) = apply_pack_id {
            self.state.select_pack_quiet(&id);
        }
    }

    fn render_pack_picker_card(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        cfg: &AppConfig,
        total_count: usize,
        filtered: Vec<SoundPack>,
        demo_snap: Option<&DemoSnapshot>,
    ) {
        let t = self.theme;
        let query = self.pack_search.trim().to_ascii_lowercase();
        let all_packs = self.state.packs_snapshot();
        let has_custom_packs = all_packs.iter().any(|p| p.is_custom);
        let filtered_count = filtered.len();
        let active_tour_pack_id = demo_snap
            .filter(|s| s.active && s.mode == DemoMode::TourAll)
            .map(|s| s.pack_id.as_str());

        if let Some((_, flashed_at)) = &self.preview_flash {
            if flashed_at.elapsed() >= Duration::from_millis(350) {
                self.preview_flash = None;
            } else if self.visible {
                ctx.request_repaint_after(Duration::from_millis(REPAINT_INTERVAL_MS));
            }
        }

        let mut do_import = false;
        let mut do_open_folder = false;
        let mut select_id: Option<String> = None;
        let mut preview_pack: Option<SoundPack> = None;
        let mut delete_id: Option<String> = None;

        card_frame(ui, t, |ui| {
            ui.horizontal(|ui| {
                section_label(ui, "SWITCH SOUND PACK", t);
                let count_text = if filtered_count == total_count {
                    format!("{}", total_count)
                } else {
                    format!("{}/{}", filtered_count, total_count)
                };
                pill_badge(
                    ui,
                    &count_text,
                    t.text_secondary,
                    t.bg_elevated,
                    Color32::TRANSPARENT,
                    true,
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let importing = self.import_rx.is_some();
                    let import_btn = egui::Button::new(
                        RichText::new(if importing {
                            "Importing…"
                        } else {
                            "+ Import…"
                        })
                        .font(font_semibold(10.5))
                        .color(if importing {
                            t.text_muted
                        } else {
                            t.text_primary
                        }),
                    )
                    .fill(t.bg_elevated)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(74.0, 21.0));
                    if ui
                        .add_enabled(!importing, import_btn)
                        .on_hover_text("Import a custom Schema v2 sound pack folder")
                        .on_disabled_hover_text("Importing sound pack…")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        do_import = true;
                    }

                    if folder_icon_button(ui, t) {
                        do_open_folder = true;
                    }
                });
            });

            if let Some(fb) = self.import_feedback.clone() {
                ui.add_space(4.0);
                let accent = if fb.is_error { t.crimson } else { t.emerald };
                Frame::new()
                    .fill(if t.is_high_contrast {
                        Color32::BLACK
                    } else {
                        mix_color(t.bg_card, accent, if t.is_dark { 0.14 } else { 0.10 })
                    })
                    .stroke(if t.is_high_contrast {
                        Stroke::new(1.0_f32, accent)
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        let text_w = (ui.available_width() - 24.0).max(80.0);
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(text_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&fb.message).size(11.0).color(
                                                if fb.is_error { accent } else { t.text_primary },
                                            ),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                if icon_close_button(ui, t, t.text_secondary, "Dismiss message") {
                                    self.import_feedback = None;
                                }
                            });
                        });
                    });
            }

            ui.add_space(6.0);

            ui.horizontal(|ui| {
                let clear_reserve = if self.pack_search.is_empty() {
                    0.0
                } else {
                    24.0
                };
                let edit_w = (ui.available_width() - clear_reserve).max(80.0);
                ui.add_sized(
                    [edit_w, 26.0],
                    egui::TextEdit::singleline(&mut self.pack_search)
                        .hint_text("Search switches…")
                        .margin(Margin::symmetric(9, 5)),
                );
                if !self.pack_search.is_empty()
                    && icon_close_button(ui, t, t.text_secondary, "Clear search")
                {
                    self.pack_search.clear();
                }
            });

            ui.add_space(6.0);

            // Borderless capsule category filter chips with live counts
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for filter in PackFilter::ALL {
                    let active = self.pack_filter == filter;
                    if filter == PackFilter::Custom && !has_custom_packs && !active {
                        continue;
                    }
                    let count = if filter == PackFilter::All {
                        0
                    } else {
                        all_packs.iter().filter(|p| filter.matches(p)).count()
                    };
                    let label = if count > 0 {
                        format!("{} {}", filter.label(), count)
                    } else {
                        filter.label().to_string()
                    };
                    let fg = if active {
                        if t.is_dark {
                            Color32::BLACK
                        } else {
                            Color32::WHITE
                        }
                    } else {
                        t.text_secondary
                    };
                    let fill = if active { t.blue } else { t.bg_elevated };
                    let chip_btn = egui::Button::new(
                        RichText::new(label)
                            .font(if active {
                                font_semibold(10.5)
                            } else {
                                FontId::proportional(10.5)
                            })
                            .color(fg),
                    )
                    .fill(fill)
                    .stroke(if t.is_high_contrast && active {
                        Stroke::new(1.0_f32, Color32::WHITE)
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(12))
                    .min_size(Vec2::new(0.0, 21.0));
                    let chip_resp = ui.add(chip_btn).on_hover_cursor(CursorIcon::PointingHand);
                    let chip_resp = if filter == PackFilter::Vintage {
                        chip_resp.on_hover_text(
                            "Vintage & classic switches (some classic packs also match Clicky)",
                        )
                    } else {
                        chip_resp
                    };
                    if chip_resp.clicked() {
                        self.pack_filter = filter;
                    }
                }
            });

            ui.add_space(7.0);

            if filtered.is_empty() {
                Frame::new()
                    .fill(t.bg_input)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(10, 18))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let msg = empty_packs_message(total_count, self.pack_filter, &query);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(msg).size(11.5).color(t.text_secondary),
                                )
                                .wrap(),
                            );
                            if total_count > 0
                                && (!self.pack_search.is_empty()
                                    || self.pack_filter != PackFilter::All)
                            {
                                ui.add_space(5.0);
                                if ui
                                    .link(RichText::new("Clear Filters").size(11.0).color(t.blue))
                                    .clicked()
                                {
                                    self.pack_search.clear();
                                    self.pack_filter = PackFilter::All;
                                }
                            }
                        });
                    });
            } else {
                for pack in &filtered {
                    let is_selected = pack.id == cfg.selected_pack_id;
                    let is_touring = active_tour_pack_id == Some(pack.id.as_str());
                    let is_flashing = self
                        .preview_flash
                        .as_ref()
                        .map(|(id, _)| id == &pack.id)
                        .unwrap_or(false);
                    let is_confirming_delete =
                        self.confirm_delete_pack_id.as_deref() == Some(pack.id.as_str());
                    let badge_color = t.pack_type_color(&pack.pack_type);

                    let row_fill = if t.is_high_contrast {
                        Color32::BLACK
                    } else if is_touring {
                        mix_color(t.bg_card, badge_color, if t.is_dark { 0.10 } else { 0.07 })
                    } else if is_selected {
                        mix_color(t.bg_card, t.blue, if t.is_dark { 0.09 } else { 0.06 })
                    } else if t.is_dark {
                        Color32::from_rgb(0x1B, 0x1B, 0x1F)
                    } else {
                        Color32::from_rgb(0xF6, 0xF6, 0xF9)
                    };
                    let row_stroke = if is_touring {
                        Stroke::new(
                            1.2_f32,
                            if t.is_high_contrast {
                                badge_color
                            } else {
                                mix_color(t.bg_card, badge_color, 0.65)
                            },
                        )
                    } else if is_selected {
                        Stroke::new(
                            1.1_f32,
                            if t.is_high_contrast {
                                t.blue
                            } else {
                                mix_color(t.bg_card, t.blue, 0.60)
                            },
                        )
                    } else {
                        Stroke::new(
                            1.0_f32,
                            if t.is_high_contrast {
                                t.border
                            } else {
                                t.border_strong
                            },
                        )
                    };

                    Frame::new()
                        .fill(row_fill)
                        .stroke(row_stroke)
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(8, 7))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            let row_inner_w = ui.available_width();
                            ui.horizontal(|ui| {
                                let reserve_right = if pack.is_custom {
                                    if is_confirming_delete {
                                        118.0
                                    } else {
                                        62.0
                                    }
                                } else {
                                    34.0
                                };
                                let info_w = (row_inner_w - reserve_right).max(120.0);
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::new(info_w, 36.0), Sense::click());
                                if resp.hovered() && ui.is_enabled() && !is_selected && !is_touring
                                {
                                    let bg_rect = Rect::from_min_size(
                                        rect.min - Vec2::new(4.0, 3.0),
                                        Vec2::new(row_inner_w + 8.0, rect.height() + 6.0),
                                    );
                                    ui.painter().rect_filled(
                                        bg_rect,
                                        CornerRadius::same(7),
                                        mix_color(
                                            row_fill,
                                            t.text_primary,
                                            if t.is_dark { 0.06 } else { 0.04 },
                                        ),
                                    );
                                }
                                if resp.has_focus() {
                                    ui.painter().rect_stroke(
                                        rect.expand(1.0),
                                        CornerRadius::same(6),
                                        Stroke::new(1.5_f32, t.blue),
                                        StrokeKind::Inside,
                                    );
                                }

                                let clip_painter = ui.painter().with_clip_rect(rect);

                                // Left: 24x24 circular selection/waveform badge (matches macOS!)
                                let circle_center = Pos2::new(rect.left() + 13.0, rect.center().y);
                                if is_touring {
                                    clip_painter.circle_filled(circle_center, 12.0, badge_color);
                                    paint_mini_waveform(
                                        &clip_painter,
                                        circle_center,
                                        if t.is_dark {
                                            Color32::BLACK
                                        } else {
                                            Color32::WHITE
                                        },
                                        true,
                                        ctx.input(|i| i.time),
                                    );
                                } else if is_selected {
                                    clip_painter.circle_filled(circle_center, 12.0, t.blue);
                                    paint_checkmark(
                                        &clip_painter,
                                        circle_center,
                                        11.0,
                                        if t.is_dark {
                                            Color32::BLACK
                                        } else {
                                            Color32::WHITE
                                        },
                                    );
                                } else {
                                    clip_painter.circle_filled(circle_center, 12.0, t.bg_elevated);
                                    paint_mini_waveform(
                                        &clip_painter,
                                        circle_center,
                                        t.text_secondary,
                                        false,
                                        0.0,
                                    );
                                }

                                // Top line: semibold pack name + borderless type pill + release glyph + custom pill
                                let text_x = rect.left() + 33.0;
                                let top_y = rect.top() + 10.0;
                                let text_max_w = (rect.right() - text_x - 2.0).max(20.0);
                                let (tp_fg, tp_bg, tp_bd) =
                                    tinted_pill_colors(t, row_fill, badge_color);
                                let type_text_g = elided_galley(
                                    &clip_painter,
                                    &pack.pack_type,
                                    font_bold(9.0),
                                    tp_fg,
                                    76.0,
                                );
                                let type_pill_w = type_text_g.size().x + 9.0;
                                let tail_reserve = type_pill_w
                                    + 6.0
                                    + if pack.has_release_sounds() { 15.0 } else { 0.0 }
                                    + if pack.is_custom { 44.0 } else { 0.0 };
                                let name_max_w = (text_max_w - tail_reserve).max(40.0);
                                let name_galley = elided_galley(
                                    &clip_painter,
                                    &pack.name,
                                    font_semibold(12.0),
                                    t.text_primary,
                                    name_max_w,
                                );
                                let name_w = name_galley.size().x;
                                clip_painter.galley(
                                    Pos2::new(text_x, top_y - name_galley.size().y * 0.5),
                                    name_galley,
                                    t.text_primary,
                                );

                                let mut cx = text_x + name_w + 6.0;
                                let badge_w = paint_mini_pill(
                                    &clip_painter,
                                    Pos2::new(cx, top_y),
                                    &pack.pack_type,
                                    tp_fg,
                                    tp_bg,
                                    tp_bd,
                                    76.0,
                                );
                                cx += badge_w + 4.0;

                                if pack.has_release_sounds() && cx + 14.0 < rect.right() {
                                    paint_up_down_arrows(
                                        &clip_painter,
                                        Pos2::new(cx + 6.0, top_y),
                                        t.text_secondary,
                                    );
                                    cx += 15.0;
                                }
                                if pack.is_custom && cx + 38.0 < rect.right() {
                                    let (cp_fg, cp_bg, cp_bd) =
                                        tinted_pill_colors(t, row_fill, t.indigo);
                                    paint_mini_pill(
                                        &clip_painter,
                                        Pos2::new(cx, top_y),
                                        "Custom",
                                        cp_fg,
                                        cp_bg,
                                        cp_bd,
                                        56.0,
                                    );
                                }

                                // Bottom line: crisp 1-line pixel-elided description (matching macOS SoundPackRow)
                                let desc_y = rect.top() + 26.0;
                                let desc_str = if is_touring {
                                    "Playing in demo tour…"
                                } else {
                                    pack.description.as_str()
                                };
                                let desc_color = if is_touring {
                                    accent_fg_on(t, badge_color)
                                } else {
                                    t.text_muted
                                };
                                let desc_galley = elided_galley(
                                    &clip_painter,
                                    desc_str,
                                    FontId::proportional(10.0),
                                    desc_color,
                                    text_max_w,
                                );
                                clip_painter.galley(
                                    Pos2::new(text_x, desc_y - desc_galley.size().y * 0.5),
                                    desc_galley,
                                    desc_color,
                                );

                                resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::SelectableLabel,
                                        ui.is_enabled(),
                                        is_selected,
                                        &pack.name,
                                    )
                                });
                                let tip = if pack.has_release_sounds() {
                                    format!(
                                        "{} ({})\n{}\nIncludes press & upstroke release samples",
                                        pack.name, pack.pack_type, pack.description
                                    )
                                } else {
                                    format!(
                                        "{} ({})\n{}\nPress-only pack (silent key-up)",
                                        pack.name, pack.pack_type, pack.description
                                    )
                                };
                                let has_focus = resp.has_focus();
                                let row_activated = ui.is_enabled()
                                    && (resp
                                        .on_hover_text(tip)
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                        || (has_focus
                                            && ui.input_mut(|i| {
                                                i.consume_key(
                                                    egui::Modifiers::NONE,
                                                    egui::Key::Enter,
                                                ) || i.consume_key(
                                                    egui::Modifiers::NONE,
                                                    egui::Key::Space,
                                                )
                                            })));
                                if row_activated {
                                    select_id = Some(pack.id.clone());
                                }

                                // Right action buttons
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;

                                    if pack.is_custom {
                                        if is_confirming_delete {
                                            let del_fg = if t.is_dark {
                                                Color32::BLACK
                                            } else {
                                                Color32::WHITE
                                            };
                                            let old_pad = ui.spacing().button_padding;
                                            ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);
                                            let yes_btn = egui::Button::new(
                                                RichText::new("Delete")
                                                    .font(font_semibold(10.5))
                                                    .color(del_fg),
                                            )
                                            .fill(t.crimson)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(6))
                                            .min_size(Vec2::new(40.0, 22.0));
                                            if ui
                                                .add(yes_btn)
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                delete_id = Some(pack.id.clone());
                                            }
                                            ui.spacing_mut().button_padding = old_pad;
                                            if icon_close_button(
                                                ui,
                                                t,
                                                t.text_secondary,
                                                "Cancel delete",
                                            ) {
                                                self.confirm_delete_pack_id = None;
                                            }
                                        } else if trash_icon_button(ui, t) {
                                            self.confirm_delete_pack_id = Some(pack.id.clone());
                                        }
                                    }

                                    if preview_icon_button(ui, t, cfg.volume <= 0.001, is_flashing)
                                    {
                                        preview_pack = Some(pack.clone());
                                    }
                                });
                            });
                        });
                    ui.add_space(5.0);
                }
            }
        });

        if do_import {
            self.import_pack_dialog();
        }
        if do_open_folder {
            open_custom_packs_folder();
        }
        if let Some(id) = select_id {
            self.confirm_delete_pack_id = None;
            self.preview_flash = Some((id.clone(), Instant::now()));
            self.state.select_pack(&id);
        }
        if let Some(pack) = preview_pack {
            self.preview_flash = Some((pack.id.clone(), Instant::now()));
            self.state.preview_pack(&pack);
        }
        if let Some(id) = delete_id {
            self.delete_pack_and_reload(&id, &cfg.selected_pack_id);
        }
    }

    fn render_feel_tab(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig, dirty: &mut bool) {
        let t = self.theme;

        // Velocity detection card
        card_frame(ui, t, |ui| {
            section_label(ui, "VELOCITY DETECTION", t);
            ui.add_space(6.0);

            let active_mode_idx = match cfg.velocity_mode {
                VelocityMode::Cadence => 0,
                VelocityMode::Fixed => 1,
            };
            if let Some(next_idx) = segmented_control(
                ui,
                "velocity_mode_seg",
                &["Adaptive Cadence", "Fixed Medium"],
                active_mode_idx,
                27.0,
                t,
            ) {
                cfg.velocity_mode = if next_idx == 0 {
                    VelocityMode::Cadence
                } else {
                    VelocityMode::Fixed
                };
                *dirty = true;
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Windows laptops rarely expose an ~800 Hz chassis accelerometer to apps (unlike Apple Silicon MacBooks), so Adaptive Cadence estimates strike force from typing rhythm and key mass.",
                )
                .size(10.5)
                .color(t.text_secondary),
            );
        });

        ui.add_space(10.0);

        // Dynamics & Space card
        card_frame(ui, t, |ui| {
            section_label(ui, "DYNAMICS & SPACE", t);
            ui.add_space(6.0);

            let cadence_on = cfg.velocity_mode == VelocityMode::Cadence;
            ui.add_enabled_ui(cadence_on, |ui| {
                let mut sens = cfg.sensitivity.clamp(0.4, 2.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Impact Sensitivity")
                            .font(font_semibold(11.5))
                            .color(if cadence_on {
                                t.text_primary
                            } else {
                                t.text_muted
                            }),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.2}×", sens))
                                .size(11.0)
                                .monospace()
                                .color(if cadence_on {
                                    t.text_secondary
                                } else {
                                    t.text_muted
                                }),
                        );
                    });
                });
                if styled_slider(
                    ui,
                    "sensitivity_slider",
                    &mut sens,
                    0.4..=2.0,
                    t.blue,
                    t,
                    "Impact sensitivity",
                )
                .changed()
                {
                    cfg.sensitivity = sens.clamp(0.4, 2.0);
                    *dirty = true;
                }
            });
            if !cadence_on {
                ui.label(
                    RichText::new("Switch to Adaptive Cadence to tune sensitivity.")
                        .size(10.0)
                        .color(t.text_muted),
                );
            }

            divider(ui, t);

            toggle_row(
                ui,
                &mut cfg.spatial_audio,
                "Spatial Stereo Keyboard",
                Some("Left keys pan left, right keys pan right"),
                t,
                t.blue,
                dirty,
            );
            if cfg.spatial_audio {
                ui.add_space(4.0);
                let mut width_pct = (cfg.spatial_width * 100.0).clamp(0.0, 100.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Stereo Width")
                            .size(11.0)
                            .color(t.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.0}%", width_pct))
                                .size(10.5)
                                .monospace()
                                .color(t.text_secondary),
                        );
                    });
                });
                if styled_slider(
                    ui,
                    "stereo_width_slider",
                    &mut width_pct,
                    0.0..=100.0,
                    t.blue,
                    t,
                    "Stereo width",
                )
                .changed()
                {
                    cfg.spatial_width = (width_pct / 100.0).clamp(0.0, 1.0);
                    *dirty = true;
                }
            }

            divider(ui, t);

            toggle_row(
                ui,
                &mut cfg.pitch_variation,
                "Natural Pitch Variation",
                Some("Subtle ±1.5% varispeed keeps strokes organic"),
                t,
                t.blue,
                dirty,
            );

            divider(ui, t);

            let mut reverb_pct = (cfg.reverb_mix * 100.0).clamp(0.0, 25.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Subtle Room Reverb")
                        .font(font_semibold(11.5))
                        .color(t.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(if reverb_pct < 0.5 {
                            "Dry".to_string()
                        } else {
                            format!("{:.0}%", reverb_pct)
                        })
                        .size(11.0)
                        .monospace()
                        .color(t.text_secondary),
                    );
                });
            });
            ui.label(
                RichText::new("Subtle stereo desk ambience tail (0% = dry)")
                    .size(10.0)
                    .color(t.text_muted),
            );
            if styled_slider(
                ui,
                "reverb_slider",
                &mut reverb_pct,
                0.0..=25.0,
                t.blue,
                t,
                "Subtle room reverb",
            )
            .changed()
            {
                cfg.reverb_mix = (reverb_pct / 100.0).clamp(0.0, 0.25);
                *dirty = true;
            }
        });

        ui.add_space(10.0);

        // Key Behavior card (matching macOS FeelSettingsView organization)
        card_frame(ui, t, |ui| {
            section_label(ui, "KEY BEHAVIOR", t);
            ui.add_space(6.0);
            toggle_row(
                ui,
                &mut cfg.play_modifier_keys,
                "Play Modifier Keys",
                Some("Shift, Ctrl, Alt, Win, Caps Lock"),
                t,
                t.blue,
                dirty,
            );
            divider(ui, t);
            toggle_row(
                ui,
                &mut cfg.play_key_repeat,
                "Play Held-Key Repeat",
                Some("Emit sound while holding a key down"),
                t,
                t.blue,
                dirty,
            );
        });
    }

    fn render_rules_tab(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        dirty: &mut bool,
        hotkey_changed: &mut Option<bool>,
    ) {
        let t = self.theme;

        if !self.apps_refreshed_this_open {
            self.refresh_running_apps();
            self.apps_refreshed_this_open = true;
        }

        // Auto-Mute & Hotkey card
        card_frame(ui, t, |ui| {
            section_label(ui, "AUTO-MUTE & HOTKEY", t);
            ui.add_space(6.0);

            toggle_row(
                ui,
                &mut cfg.auto_mute_on_mic,
                "Auto-Mute When Mic Active",
                Some("Read-only Windows mic flag — never records audio"),
                t,
                t.amber,
                dirty,
            );
            if self.state.is_mic_active() {
                ui.add_space(4.0);
                Frame::new()
                    .fill(if t.is_high_contrast {
                        Color32::BLACK
                    } else {
                        mix_color(t.bg_card, t.amber, if t.is_dark { 0.18 } else { 0.12 })
                    })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("●  Mic in use right now")
                                .font(font_semibold(10.0))
                                .color(t.amber),
                        );
                    });
            }

            divider(ui, t);

            let mut hotkey_on = cfg.hotkey_enabled;
            let text_w = (ui.available_width() - 48.0).max(80.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(text_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new("Global Mute Hotkey")
                                    .size(12.5)
                                    .strong()
                                    .color(t.text_primary),
                            )
                            .wrap(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new("Ctrl+Shift+M toggles sound anywhere")
                                    .size(10.5)
                                    .color(t.text_muted),
                            )
                            .wrap(),
                        );
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if pill_switch(ui, &mut hotkey_on, t, t.blue, "Toggle global mute hotkey") {
                        cfg.hotkey_enabled = hotkey_on;
                        *dirty = true;
                        *hotkey_changed = Some(hotkey_on);
                    }
                });
            });

            if let Some(err) = self.state.hotkey_error() {
                ui.add_space(4.0);
                inline_notice(ui, t, t.amber, true, &err);
            }
        });

        ui.add_space(10.0);

        // Excluded Apps card
        let mut do_refresh_apps = false;
        let mut do_browse_exe = false;
        card_frame(ui, t, |ui| {
            section_label(ui, "EXCLUDED APPS", t);
            ui.add_space(2.0);
            ui.label(
                RichText::new("Pause Klickr automatically while any listed app is focused.")
                    .size(11.0)
                    .color(t.text_secondary),
            );
            ui.add_space(6.0);

            let mut add_exe: Option<String> = None;
            ui.horizontal(|ui| {
                let combo_w = (ui.available_width() - 96.0).max(140.0);
                let combo_resp = ComboBox::from_id_salt("running_apps_picker")
                    .selected_text(RichText::new("+ Add App").size(11.5).color(t.text_primary))
                    .width(combo_w)
                    .show_ui(ui, |ui| {
                        if ui
                            .button(RichText::new("↻ Refresh running apps").size(11.0))
                            .clicked()
                        {
                            do_refresh_apps = true;
                        }
                        ui.separator();
                        if self.cached_running_apps.is_empty() {
                            ui.label(
                                RichText::new("No windowed apps detected")
                                    .size(11.0)
                                    .color(t.text_muted),
                            );
                        } else {
                            for app in &self.cached_running_apps {
                                let already = cfg.is_excluded_exe(&app.exe_name);
                                let display = if already {
                                    format!("✓ {} (Added)", app.exe_name)
                                } else if app.title.trim().is_empty() {
                                    app.exe_name.clone()
                                } else {
                                    format!("{} — {}", app.exe_name, app.title)
                                };
                                let resp = ui
                                    .add_enabled(
                                        !already,
                                        egui::Button::new(elide_job(
                                            &display,
                                            FontId::proportional(11.0),
                                            t.text_primary,
                                            combo_w.max(180.0),
                                        ))
                                        .frame(false),
                                    )
                                    .on_hover_text(&display);
                                if resp.clicked() {
                                    add_exe = Some(app.exe_name.clone());
                                }
                            }
                        }
                    });
                if combo_resp
                    .response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    do_refresh_apps = true;
                }

                let browse_btn = egui::Button::new(
                    RichText::new("Browse .exe…")
                        .font(font_semibold(11.0))
                        .color(t.text_primary),
                )
                .fill(t.bg_elevated)
                .stroke(if t.is_high_contrast {
                    Stroke::new(1.0_f32, t.border)
                } else {
                    Stroke::NONE
                })
                .corner_radius(CornerRadius::same(7))
                .min_size(Vec2::new(88.0, 24.0));
                if ui
                    .add(browse_btn)
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    do_browse_exe = true;
                }
            });

            if let Some(exe) = add_exe {
                if !cfg.is_excluded_exe(&exe) {
                    cfg.excluded_exes.push(exe);
                    *dirty = true;
                }
            }

            ui.add_space(6.0);

            if cfg.excluded_exes.is_empty() {
                ui.label(
                    RichText::new(
                        "No excluded apps yet. Add DAWs, call apps, or games to mute automatically when focused.",
                    )
                    .size(10.5)
                    .color(t.text_muted),
                );
            } else {
                let mut remove_idx: Option<usize> = None;
                for (idx, exe) in cfg.excluded_exes.iter().enumerate() {
                    let friendly = exe
                        .strip_suffix(".exe")
                        .or_else(|| exe.strip_suffix(".EXE"))
                        .unwrap_or(exe);
                    Frame::new()
                        .fill(if t.is_high_contrast {
                            t.bg_elevated
                        } else {
                            mix_color(
                                t.bg_card,
                                t.text_primary,
                                if t.is_dark { 0.05 } else { 0.04 },
                            )
                        })
                        .stroke(if t.is_high_contrast {
                            Stroke::new(1.0_f32, t.border)
                        } else {
                            Stroke::NONE
                        })
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (icon_r, _) =
                                    ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                                let row_surface = if t.is_high_contrast {
                                    Color32::BLACK
                                } else {
                                    mix_color(
                                        t.bg_card,
                                        t.text_primary,
                                        if t.is_dark { 0.05 } else { 0.04 },
                                    )
                                };
                                let (av_fg, av_bg, av_bd) =
                                    tinted_pill_colors(t, row_surface, t.indigo);
                                ui.painter()
                                    .rect_filled(icon_r, CornerRadius::same(5), av_bg);
                                ui.painter().rect_stroke(
                                    icon_r,
                                    CornerRadius::same(5),
                                    Stroke::new(0.8_f32, av_bd),
                                    StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    icon_r.center(),
                                    Align2::CENTER_CENTER,
                                    friendly
                                        .chars()
                                        .next()
                                        .map(|c| c.to_ascii_uppercase().to_string())
                                        .unwrap_or_else(|| "?".to_string()),
                                    font_bold(10.5),
                                    av_fg,
                                );
                                let text_max_w = (ui.available_width() - 30.0).max(60.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    elided_label(
                                        ui,
                                        friendly,
                                        font_semibold(11.0),
                                        t.text_primary,
                                        text_max_w,
                                    );
                                    elided_label(
                                        ui,
                                        exe,
                                        FontId::monospace(9.5),
                                        t.text_muted,
                                        text_max_w,
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon_close_button(
                                        ui,
                                        t,
                                        t.text_secondary,
                                        &format!("Remove {} from exclusions", exe),
                                    ) {
                                        remove_idx = Some(idx);
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
                if let Some(idx) = remove_idx {
                    cfg.excluded_exes.remove(idx);
                    *dirty = true;
                }
            }
        });

        if do_refresh_apps {
            self.refresh_running_apps();
        }
        if do_browse_exe {
            if let Some(exe) = self.browse_exe_dialog() {
                if !cfg.is_excluded_exe(&exe) {
                    cfg.excluded_exes.push(exe);
                    *dirty = true;
                }
            }
        }

        ui.add_space(10.0);

        // System card
        card_frame(ui, t, |ui| {
            section_label(ui, "SYSTEM", t);
            ui.add_space(6.0);

            let mut autostart = self.autostart_enabled;
            let text_w = (ui.available_width() - 48.0).max(80.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(text_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new("Launch at Login")
                                    .size(12.5)
                                    .strong()
                                    .color(t.text_primary),
                            )
                            .wrap(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new("Start silently in the system tray on sign-in")
                                    .size(10.5)
                                    .color(t.text_muted),
                            )
                            .wrap(),
                        );
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if pill_switch(ui, &mut autostart, t, t.emerald, "Toggle launch at login") {
                        match self.state.set_autostart_enabled(autostart) {
                            Ok(()) => {
                                self.autostart_enabled = autostart;
                                self.autostart_error = None;
                            }
                            Err(err) => {
                                self.autostart_enabled = self.state.is_autostart_enabled();
                                self.autostart_error = Some(err);
                            }
                        }
                    }
                });
            });
            if let Some(err) = &self.autostart_error {
                ui.add_space(4.0);
                inline_notice(ui, t, t.crimson, true, err);
            }
            divider(ui, t);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Restore factory preferences")
                        .size(11.0)
                        .color(t.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Reset Defaults…")
                                    .font(font_semibold(10.5))
                                    .color(t.text_primary),
                            )
                            .fill(t.bg_elevated)
                            .stroke(if t.is_high_contrast {
                                Stroke::new(1.0_f32, t.border)
                            } else {
                                Stroke::NONE
                            })
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(92.0, 22.0)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.confirm_reset_defaults = true;
                    }
                });
            });
        });

        ui.add_space(10.0);

        // Privacy & Credits card
        card_frame(ui, t, |ui| {
            let text_w = (ui.available_width() - 28.0).max(80.0);
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    let (shield_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    paint_shield(ui.painter(), shield_rect.center(), 8.5, t.emerald, t);
                });
                ui.allocate_ui_with_layout(
                    Vec2::new(text_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new("Zero Keystroke Logging")
                                    .font(font_semibold(12.0))
                                    .color(t.emerald),
                            )
                            .wrap(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "Typing sounds stay on this PC. Password fields can still make sounds. Mute or exclude sensitive apps.",
                                )
                                .size(10.5)
                                .color(t.text_secondary),
                            )
                            .wrap(),
                        );
                    },
                );
            });

            divider(ui, t);

            ui.horizontal(|ui| {
                pill_badge(
                    ui,
                    &format!("Klickr v{}", APP_VERSION),
                    t.text_secondary,
                    t.bg_elevated,
                    if t.is_high_contrast {
                        t.border
                    } else {
                        Color32::TRANSPARENT
                    },
                    true,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Licenses & Credits…")
                                    .font(font_semibold(11.0))
                                    .color(t.blue),
                            )
                            .frame(false),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.credits_open = true;
                    }
                });
            });
        });

        ui.add_space(8.0);

        // Standalone macOS-inspired bottom footer
        let btn_w = ((ui.available_width() - 12.0) / 3.0).max(72.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui
                .add(
                    egui::Button::new(RichText::new("Open Config").size(11.0))
                        .fill(t.bg_elevated)
                        .stroke(if t.is_high_contrast {
                            Stroke::new(1.0_f32, t.border)
                        } else {
                            Stroke::NONE
                        })
                        .corner_radius(CornerRadius::same(7))
                        .min_size(Vec2::new(btn_w, 26.0)),
                )
                .on_hover_text("Reveal config.json in File Explorer")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                open_config_file();
            }

            if ui
                .add(
                    egui::Button::new(RichText::new("Open Packs").size(11.0))
                        .fill(t.bg_elevated)
                        .stroke(if t.is_high_contrast {
                            Stroke::new(1.0_f32, t.border)
                        } else {
                            Stroke::NONE
                        })
                        .corner_radius(CornerRadius::same(7))
                        .min_size(Vec2::new(btn_w, 26.0)),
                )
                .on_hover_text("Open custom SoundPacks folder in File Explorer")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                open_custom_packs_folder();
            }

            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Quit Klickr")
                            .font(font_semibold(11.0))
                            .color(t.crimson),
                    )
                    .fill(if t.is_high_contrast {
                        t.bg_elevated
                    } else {
                        mix_color(t.bg_base, t.crimson, if t.is_dark { 0.16 } else { 0.11 })
                    })
                    .stroke(if t.is_high_contrast {
                        Stroke::new(1.0_f32, t.crimson)
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(7))
                    .min_size(Vec2::new(btn_w, 26.0)),
                )
                .on_hover_text("Exit Klickr completely and stop keyboard sounds")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.quitting = true;
                self.state.stop_demo();
                if self.hwnd != 0 {
                    win_window::wake_for_quit(self.hwnd);
                }
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }

    fn render_reset_defaults_modal(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        dirty: &mut bool,
    ) {
        let t = self.theme;
        let screen = ctx.screen_rect();
        let mut scrim_clicked = false;
        egui::Area::new(egui::Id::new("reset_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(screen, CornerRadius::same(0), t.scrim);
                if resp.clicked() {
                    scrim_clicked = true;
                }
            });
        if scrim_clicked {
            self.confirm_reset_defaults = false;
        }
        let mut do_reset = false;
        let mut do_cancel = false;
        egui::Window::new("reset_confirm_modal")
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .min_width(310.0)
            .max_width(310.0)
            .frame(
                Frame::new()
                    .fill(t.bg_card)
                    .stroke(Stroke::new(1.0_f32, t.border_strong))
                    .shadow(Shadow {
                        offset: [0, 10],
                        blur: 28,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(
                            0,
                            0,
                            0,
                            if t.is_dark { 150 } else { 42 },
                        ),
                    })
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Reset All Settings?")
                        .font(font_bold(14.0))
                        .color(t.text_primary),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Restores volume, tone, velocity mode, auto-mute, and excluded apps to defaults. Custom sound packs and Launch at Login are kept.",
                        )
                        .size(11.0)
                        .color(t.text_secondary),
                    )
                    .wrap(),
                );
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let fg = if t.is_dark {
                        Color32::BLACK
                    } else {
                        Color32::WHITE
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Reset")
                                    .font(font_semibold(11.5))
                                    .color(fg),
                            )
                            .fill(t.crimson)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(68.0, 26.0)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        do_reset = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Cancel")
                                    .font(font_semibold(11.5))
                                    .color(t.text_primary),
                            )
                            .fill(t.bg_elevated)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(68.0, 26.0)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        do_cancel = true;
                    }
                });
            });
        if do_reset {
            *cfg = AppConfig {
                has_shown_welcome: true,
                ..AppConfig::default()
            };
            *dirty = true;
            self.confirm_reset_defaults = false;
        } else if do_cancel {
            self.confirm_reset_defaults = false;
        }
    }

    fn render_credits_modal(&mut self, ctx: &egui::Context) {
        let t = self.theme;
        let packs = self.state.packs_snapshot();
        let screen = ctx.screen_rect();
        let mut keep_open = self.credits_open;
        let mut scrim_clicked = false;
        egui::Area::new(egui::Id::new("credits_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(screen, CornerRadius::same(0), t.scrim);
                if resp.clicked() {
                    scrim_clicked = true;
                }
            });
        if scrim_clicked {
            keep_open = false;
        }
        let mut close_clicked = false;
        egui::Window::new("credits_modal_window")
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(344.0, 440.0))
            .frame(
                Frame::new()
                    .fill(t.bg_card)
                    .stroke(Stroke::new(1.0_f32, t.border_strong))
                    .shadow(Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(
                            0,
                            0,
                            0,
                            if t.is_dark { 165 } else { 48 },
                        ),
                    })
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(
                            RichText::new("Licenses & Sound Pack Credits")
                                .font(font_bold(13.5))
                                .color(t.text_primary),
                        );
                        ui.label(
                            RichText::new(format!("{} installed sound packs", packs.len()))
                                .size(10.0)
                                .color(t.text_muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_close_button(ui, t, t.text_secondary, "Close credits") {
                            close_clicked = true;
                        }
                    });
                });

                ui.add_space(6.0);

                ScrollArea::vertical()
                    .id_salt("credits_scroll")
                    .max_height(344.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Klickr app card (opaque graphite so gamma blending matches main UI)
                        let modal_row_bg = if t.is_high_contrast {
                            t.bg_elevated
                        } else if t.is_dark {
                            Color32::from_rgb(0x28, 0x28, 0x2D)
                        } else {
                            Color32::from_rgb(0xF3, 0xF3, 0xF6)
                        };
                        Frame::new()
                            .fill(modal_row_bg)
                            .stroke(if t.is_high_contrast {
                                Stroke::new(1.0_f32, t.border)
                            } else {
                                Stroke::NONE
                            })
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(9))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new(format!("Klickr v{}", APP_VERSION))
                                        .font(font_semibold(11.5))
                                        .color(t.text_primary),
                                );
                                ui.label(
                                    RichText::new(
                                        "MIT License — Velocity-sensitive mechanical keyboard acoustics with zero keystroke logging.",
                                    )
                                    .size(10.0)
                                    .color(t.text_secondary),
                                );
                                if ui
                                    .link(
                                        RichText::new("github.com/SanjeevAryanUni/klickr")
                                            .size(10.0),
                                    )
                                    .clicked()
                                {
                                    ctx.open_url(OpenUrl::new_tab(REPO_URL));
                                }
                            });

                        ui.add_space(6.0);

                        // Dynamic card per installed sound pack (matching macOS!)
                        for pack in &packs {
                            Frame::new()
                                .fill(modal_row_bg)
                                .stroke(if t.is_high_contrast {
                                    Stroke::new(1.0_f32, t.border)
                                } else {
                                    Stroke::NONE
                                })
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 2.0);
                                        ui.label(
                                            RichText::new(&pack.name)
                                                .font(font_semibold(11.0))
                                                .color(t.text_primary),
                                        );
                                        if let Some(lic) = pack.license.as_deref() {
                                            if !lic.trim().is_empty() {
                                                let (l_fg, l_bg, l_bd) =
                                                    tinted_pill_colors(t, modal_row_bg, t.blue);
                                                pill_badge(ui, lic, l_fg, l_bg, l_bd, true);
                                            }
                                        }
                                        if pack.is_custom {
                                            let (c_fg, c_bg, c_bd) =
                                                tinted_pill_colors(t, modal_row_bg, t.indigo);
                                            pill_badge(ui, "Custom", c_fg, c_bg, c_bd, false);
                                        }
                                    });
                                    let author_txt = if pack.author.trim().is_empty() {
                                        "Unknown author".to_string()
                                    } else {
                                        format!("By {}", pack.author.trim())
                                    };
                                    ui.label(
                                        RichText::new(author_txt)
                                            .size(9.5)
                                            .color(t.text_secondary),
                                    );
                                    if let Some(url) = pack.source_url.as_deref() {
                                        let trimmed = url.trim();
                                        if (trimmed.starts_with("https://")
                                            || trimmed.starts_with("http://"))
                                            && ui
                                                .link(elide_job(
                                                    trimmed,
                                                    FontId::proportional(9.5),
                                                    ui.visuals().hyperlink_color,
                                                    ui.available_width(),
                                                ))
                                                .on_hover_text(trimmed)
                                                .clicked()
                                        {
                                            ctx.open_url(OpenUrl::new_tab(trimmed));
                                        }
                                    }
                                });
                            ui.add_space(5.0);
                        }

                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(
                                "Built with eframe/egui, cpal, hound, rfd, serde, windows-sys & raw-window-handle.",
                            )
                            .size(9.5)
                            .color(t.text_muted),
                        );
                    });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(credits_path) = find_credits_md() {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Open CREDITS.md")
                                        .font(font_semibold(11.0))
                                        .color(t.text_secondary),
                                )
                                .fill(t.bg_elevated)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(108.0, 26.0)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            let _ = std::process::Command::new("explorer.exe")
                                .arg(&credits_path)
                                .spawn();
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let done_fg = if t.is_dark {
                            Color32::BLACK
                        } else {
                            Color32::WHITE
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Done")
                                        .font(font_semibold(11.5))
                                        .color(done_fg),
                                )
                                .fill(t.blue)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(68.0, 26.0)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });
            });

        if close_clicked {
            keep_open = false;
        }
        self.credits_open = keep_open;
    }

    fn import_pack_dialog(&mut self) {
        if self.import_rx.is_some() {
            return;
        }
        let _guard = ModalGuard::enter(&self.state);
        let mut dialog = rfd::FileDialog::new().set_title("Select Schema v2 Sound Pack Folder");
        if let Some(parent) = RawHwndParent::from_hwnd(self.hwnd) {
            dialog = dialog.set_parent(&parent);
        }
        let picked = dialog.pick_folder();
        drop(_guard);
        self.shown_at = Some(Instant::now());
        self.was_focused = false;

        let Some(folder) = picked else {
            return;
        };

        let (tx, rx) = std::sync::mpsc::channel();
        let state = Arc::clone(&self.state);
        match std::thread::Builder::new()
            .name("klickr-pack-import".to_string())
            .spawn(move || {
                let result = import_custom_pack(&folder);
                if let Ok(ref pack) = result {
                    state.reload_packs();
                    state.select_pack(&pack.id);
                }
                let _ = tx.send(result);
                state.request_repaint_if_visible();
            }) {
            Ok(_) => {
                self.import_rx = Some(rx);
            }
            Err(err) => {
                self.import_feedback = Some(ImportFeedback {
                    is_error: true,
                    message: format!("Import failed: could not start worker ({err})"),
                    created_at: Instant::now(),
                });
            }
        }
    }

    fn poll_import_result(&mut self) {
        let Some(outcome) = poll_import_channel(&mut self.import_rx) else {
            return;
        };
        match outcome {
            Ok(pack) => {
                self.pack_search.clear();
                if !self.pack_filter.matches(&pack) {
                    self.pack_filter = PackFilter::All;
                }
                self.import_feedback = Some(ImportFeedback {
                    is_error: false,
                    message: format!("Imported \"{}\".", pack.name),
                    created_at: Instant::now(),
                });
            }
            Err(msg) => {
                self.import_feedback = Some(ImportFeedback {
                    is_error: true,
                    message: msg,
                    created_at: Instant::now(),
                });
            }
        }
    }

    fn delete_pack_and_reload(&mut self, pack_id: &str, selected_id: &str) {
        self.confirm_delete_pack_id = None;
        if let Some(demo) = self.state.demo_snapshot() {
            if demo.pack_id == pack_id || demo.mode == DemoMode::TourAll {
                self.state.stop_demo();
            }
        }
        let display_name = self
            .state
            .packs_snapshot()
            .into_iter()
            .find(|p| p.id == pack_id)
            .map(|p| p.name)
            .unwrap_or_else(|| pack_id.to_string());
        match delete_custom_pack(pack_id) {
            Ok(()) => {
                let remaining = self.state.reload_packs();
                if remaining.is_empty() {
                    self.state.cancel_pending_pack_load();
                    self.state.mixer.clear_pack();
                    self.state.set_pack_error(Some(
                        "No sound packs found. Place the SoundPacks folder next to klickr.exe or import a custom pack."
                            .to_string(),
                    ));
                } else if selected_id == pack_id {
                    if let Some(first) = remaining.first() {
                        self.state.select_pack_quiet(&first.id);
                    }
                }
                self.import_feedback = Some(ImportFeedback {
                    is_error: false,
                    message: format!("Removed custom pack \"{}\".", display_name),
                    created_at: Instant::now(),
                });
            }
            Err(err) => {
                self.import_feedback = Some(ImportFeedback {
                    is_error: true,
                    message: format!("Remove failed: {}", err),
                    created_at: Instant::now(),
                });
            }
        }
    }

    fn browse_exe_dialog(&mut self) -> Option<String> {
        let _guard = ModalGuard::enter(&self.state);
        let mut dialog = rfd::FileDialog::new()
            .set_title("Exclude Application Executable")
            .add_filter("Executables", &["exe"]);
        if let Some(parent) = RawHwndParent::from_hwnd(self.hwnd) {
            dialog = dialog.set_parent(&parent);
        }
        let picked = dialog.pick_file();
        drop(_guard);
        self.shown_at = Some(Instant::now());
        self.was_focused = false;

        let path = picked?;
        path.file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
    }

    fn refresh_running_apps(&mut self) {
        self.cached_running_apps = apps::running_apps();
    }
}

impl eframe::App for KlickrApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.process_commands(ctx);
        self.poll_import_result();
        self.handle_lifecycle(ctx, frame);
        if !self.visible {
            return;
        }

        let t = self.theme;
        let mut cfg = self.state.config_snapshot();
        let mut dirty = false;
        let mut hotkey_changed: Option<bool> = None;

        let modal_open = self.credits_open || self.confirm_reset_defaults;
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(t.bg_base)
                    .stroke(if t.is_high_contrast {
                        Stroke::new(1.0_f32, t.border)
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(13)),
            )
            .show(ctx, |ui| {
                ui.add_enabled_ui(!modal_open, |ui| {
                    self.render_top_chrome(ui, &mut cfg, &mut dirty);
                    ui.add_space(9.0);

                    let mut scroll = ScrollArea::vertical()
                        .id_salt("popover_tab_scroll")
                        .auto_shrink([false, false]);
                    if self.reset_tab_scroll {
                        scroll = scroll.vertical_scroll_offset(0.0);
                        self.reset_tab_scroll = false;
                    }
                    scroll.show(ui, |ui| match self.tab {
                        Tab::Play => self.render_play_tab(ctx, ui, &mut cfg, &mut dirty),
                        Tab::Feel => self.render_feel_tab(ui, &mut cfg, &mut dirty),
                        Tab::Rules => self.render_rules_tab(
                            ctx,
                            ui,
                            &mut cfg,
                            &mut dirty,
                            &mut hotkey_changed,
                        ),
                    });
                });
            });

        if dirty {
            self.state.update_config(cfg.clone());
        }
        if hotkey_changed.is_some() {
            self.state.notify_hotkey_setting_changed();
        }

        if self.confirm_reset_defaults {
            self.render_reset_defaults_modal(ctx, &mut cfg, &mut dirty);
            if dirty {
                let packs = self.state.packs_snapshot();
                let default_id = cfg.selected_pack_id.clone();
                let resolved_pack = packs
                    .iter()
                    .find(|p| p.id == default_id)
                    .or_else(|| packs.first())
                    .cloned();
                if let Some(ref pack) = resolved_pack {
                    cfg.selected_pack_id = pack.id.clone();
                }
                self.state.update_config(cfg);
                self.state.stop_demo();
                self.state.notify_hotkey_setting_changed();
                win_window::set_always_on_top(self.hwnd, false);
                win_window::clear_saved_position();
                self.import_feedback = None;
                self.expand_status_detail = false;
                if let Some(pack) = resolved_pack {
                    self.state.set_pack_error(None);
                    if self.state.mixer.active_pack_id().as_deref() != Some(pack.id.as_str()) {
                        self.state.load_pack_async(pack);
                    }
                }
            }
        }
        if self.credits_open {
            self.render_credits_modal(ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.state.stop_demo();
        if self.hwnd != 0 {
            win_window::hide_popover(self.hwnd, false);
        }
    }
}

struct RawHwndParent(isize);

impl RawHwndParent {
    fn from_hwnd(hwnd: isize) -> Option<Self> {
        if hwnd == 0 {
            None
        } else {
            Some(Self(hwnd))
        }
    }
}

impl HasWindowHandle for RawHwndParent {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let non_zero = std::num::NonZeroIsize::new(self.0)
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        let handle = Win32WindowHandle::new(non_zero);
        // SAFETY: `self.0` is the live popover HWND owned by the UI thread for the duration of the modal dialog.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl HasDisplayHandle for RawHwndParent {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(unsafe {
            raw_window_handle::DisplayHandle::borrow_raw(RawDisplayHandle::Windows(
                WindowsDisplayHandle::new(),
            ))
        })
    }
}

fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

fn font_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    let fonts_dir = windir.join("Fonts");

    let has_regular = if let Ok(bytes) = std::fs::read(fonts_dir.join("segoeui.ttf")) {
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), Arc::new(FontData::from_owned(bytes)));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "segoe_ui".to_owned());
        }
        true
    } else {
        false
    };

    let mut sb_chain = Vec::new();
    if let Ok(bytes) = std::fs::read(fonts_dir.join("seguisb.ttf")) {
        fonts
            .font_data
            .insert("segoe_sb".to_owned(), Arc::new(FontData::from_owned(bytes)));
        sb_chain.push("segoe_sb".to_owned());
    }
    if has_regular {
        sb_chain.push("segoe_ui".to_owned());
    }
    if let Some(fallback) = fonts.families.get(&FontFamily::Proportional) {
        for name in fallback {
            if !sb_chain.contains(name) {
                sb_chain.push(name.clone());
            }
        }
    }
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), sb_chain);

    let mut b_chain = Vec::new();
    if let Ok(bytes) = std::fs::read(fonts_dir.join("segoeuib.ttf")) {
        fonts
            .font_data
            .insert("segoe_b".to_owned(), Arc::new(FontData::from_owned(bytes)));
        b_chain.push("segoe_b".to_owned());
    }
    if has_regular {
        b_chain.push("segoe_ui".to_owned());
    }
    if let Some(fallback) = fonts.families.get(&FontFamily::Proportional) {
        for name in fallback {
            if !b_chain.contains(name) {
                b_chain.push(name.clone());
            }
        }
    }
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), b_chain);

    if let Ok(consolas_bytes) = std::fs::read(fonts_dir.join("consola.ttf")) {
        fonts.font_data.insert(
            "consolas".to_owned(),
            Arc::new(FontData::from_owned(consolas_bytes)),
        );
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.insert(0, "consolas".to_owned());
        }
    }

    // Load Segoe UI Symbol right after Windows primary fonts (ahead of egui's bundled
    // fallbacks) so keycap glyphs (`␣`, `⌫`, `✓`, `↵`, `⇥`, `⇧`) use crisp native metrics.
    if let Ok(sym_bytes) = std::fs::read(fonts_dir.join("seguisym.ttf")) {
        fonts.font_data.insert(
            "segoe_sym".to_owned(),
            Arc::new(FontData::from_owned(sym_bytes)),
        );
        for (fam, insert_at) in [
            (FontFamily::Proportional, 1usize),
            (FontFamily::Monospace, 1usize),
            (FontFamily::Name("semibold".into()), 2usize),
            (FontFamily::Name("bold".into()), 2usize),
        ] {
            if let Some(chain) = fonts.families.get_mut(&fam) {
                chain.retain(|n| n != "segoe_sym");
                let pos = insert_at.min(chain.len());
                chain.insert(pos, "segoe_sym".to_owned());
            }
        }
    }

    ctx.set_fonts(fonts);
}

fn find_credits_md() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in [
                dir.join("CREDITS.md"),
                dir.join("..").join("CREDITS.md"),
                dir.join("..").join("..").join("CREDITS.md"),
            ] {
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    let cwd_cand = PathBuf::from("CREDITS.md");
    cwd_cand.is_file().then_some(cwd_cand)
}

fn extract_hwnd_from_handle(handle: Option<raw_window_handle::WindowHandle<'_>>) -> isize {
    let Some(wh) = handle else {
        return 0;
    };
    match wh.as_raw() {
        RawWindowHandle::Win32(win32) => win32.hwnd.get(),
        _ => 0,
    }
}

fn open_config_file() {
    let path: PathBuf = config_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if path.exists() {
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    } else if let Some(parent) = path.parent() {
        let _ = std::process::Command::new("explorer.exe")
            .arg(parent)
            .spawn();
    }
}

fn open_custom_packs_folder() {
    let dir = custom_packs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
}

fn card_frame(ui: &mut egui::Ui, theme: Theme, add_contents: impl FnOnce(&mut egui::Ui)) {
    card_frame_tinted(ui, theme, None, add_contents);
}

fn card_frame_tinted(
    ui: &mut egui::Ui,
    theme: Theme,
    border_override: Option<Color32>,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let stroke = if let Some(c) = border_override {
        Stroke::new(1.0_f32, c)
    } else {
        Stroke::new(1.0_f32, theme.border)
    };
    let shadow = if theme.is_high_contrast {
        Shadow::NONE
    } else {
        Shadow {
            offset: [0, 2],
            blur: 8,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if theme.is_dark { 46 } else { 12 }),
        }
    };
    Frame::new()
        .fill(theme.bg_card)
        .stroke(stroke)
        .shadow(shadow)
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(11))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
}

fn section_label(ui: &mut egui::Ui, label: &str, theme: Theme) {
    ui.label(
        RichText::new(label)
            .font(font_bold(9.5))
            .color(theme.text_muted),
    );
}

fn divider(ui: &mut egui::Ui, theme: Theme) {
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0_f32, theme.border),
    );
    ui.add_space(6.0);
}

fn pill_badge(
    ui: &mut egui::Ui,
    text: &str,
    fg: Color32,
    bg: Color32,
    border: Color32,
    mono: bool,
) {
    let stroke = if border.a() > 0 {
        Stroke::new(0.75_f32, border)
    } else {
        Stroke::NONE
    };
    Frame::new()
        .fill(bg)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            let mut rt = RichText::new(text).font(font_semibold(9.5)).color(fg);
            if mono {
                rt = rt.monospace();
            }
            ui.label(rt);
        });
}

fn segmented_control(
    ui: &mut egui::Ui,
    id_salt: &str,
    labels: &[&str],
    active_idx: usize,
    height: f32,
    theme: Theme,
) -> Option<usize> {
    let count = labels.len().max(1);
    let total_w = ui.available_width();
    let pad = 3.0_f32;
    let gap = 2.0_f32;
    let (track_rect, _) =
        ui.allocate_exact_size(Vec2::new(total_w, height + pad * 2.0), Sense::hover());
    let track_fill = if theme.is_dark {
        with_alpha(Color32::BLACK, 90)
    } else {
        theme.bg_elevated
    };
    ui.painter()
        .rect_filled(track_rect, CornerRadius::same(9), track_fill);
    if theme.is_high_contrast {
        ui.painter().rect_stroke(
            track_rect,
            CornerRadius::same(9),
            Stroke::new(1.0_f32, theme.border),
            StrokeKind::Inside,
        );
    }

    let inner_w = (track_rect.width() - pad * 2.0).max(0.0);
    let seg_w = ((inner_w - gap * (count as f32 - 1.0)) / count as f32).max(40.0);

    // Smoothly animate the raised sliding pill to active_idx.
    let anim_idx = ui
        .ctx()
        .animate_value_with_time(ui.id().with(id_salt), active_idx as f32, 0.16);
    let pill_x = track_rect.left() + pad + anim_idx * (seg_w + gap);
    let pill_rect = Rect::from_min_size(
        Pos2::new(pill_x, track_rect.top() + pad),
        Vec2::new(seg_w, height),
    );
    let pill_fill = if theme.is_dark {
        theme.bg_elevated
    } else {
        theme.bg_card
    };
    if !theme.is_high_contrast {
        let shadow_rect = pill_rect.translate(Vec2::new(0.0, 1.0));
        ui.painter().rect_filled(
            shadow_rect,
            CornerRadius::same(7),
            Color32::from_rgba_unmultiplied(0, 0, 0, if theme.is_dark { 85 } else { 22 }),
        );
    }
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::same(7), pill_fill);
    if theme.is_high_contrast {
        ui.painter().rect_stroke(
            pill_rect,
            CornerRadius::same(7),
            Stroke::new(1.0_f32, Color32::WHITE),
            StrokeKind::Inside,
        );
    } else {
        ui.painter().line_segment(
            [
                Pos2::new(pill_rect.left() + 7.0, pill_rect.top() + 0.75),
                Pos2::new(pill_rect.right() - 7.0, pill_rect.top() + 0.75),
            ],
            Stroke::new(
                1.0_f32,
                if theme.is_dark {
                    Color32::from_rgb(0x38, 0x38, 0x3F)
                } else {
                    Color32::WHITE
                },
            ),
        );
    }

    let mut chosen = None;
    for (idx, label) in labels.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(
                track_rect.left() + pad + idx as f32 * (seg_w + gap),
                track_rect.top() + pad,
            ),
            Vec2::new(seg_w, height),
        );
        let resp = ui.interact(seg_rect, ui.id().with((id_salt, idx)), Sense::click());
        let is_active = idx == active_idx;
        if resp.hovered() && !is_active {
            ui.painter().rect_filled(
                seg_rect,
                CornerRadius::same(7),
                mix_color(
                    theme.bg_elevated,
                    theme.text_primary,
                    if theme.is_dark { 0.08 } else { 0.06 },
                ),
            );
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(
                seg_rect.shrink(1.0),
                CornerRadius::same(6),
                Stroke::new(1.5_f32, theme.blue),
                StrokeKind::Inside,
            );
        }
        let fg = if is_active {
            theme.text_primary
        } else {
            theme.text_secondary
        };
        ui.painter().text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            if is_active {
                font_semibold(11.5)
            } else {
                FontId::proportional(11.5)
            },
            fg,
        );
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                is_active,
                *label,
            )
        });
        let has_focus = resp.has_focus();
        let enabled = ui.is_enabled();
        if enabled
            && has_focus
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft))
        {
            chosen = Some((idx + count - 1) % count);
        } else if enabled
            && has_focus
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight))
        {
            chosen = Some((idx + 1) % count);
        } else if enabled
            && (resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                || (has_focus
                    && ui.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                    })))
        {
            chosen = Some(idx);
        }
    }
    chosen
}

fn styled_slider(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    accent: Color32,
    theme: Theme,
    a11y_label: &str,
) -> egui::Response {
    custom_slider_impl(ui, id_salt, value, range, accent, theme, a11y_label, false)
}

fn bipolar_slider(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    accent: Color32,
    theme: Theme,
    a11y_label: &str,
) -> egui::Response {
    custom_slider_impl(ui, id_salt, value, range, accent, theme, a11y_label, true)
}

#[allow(clippy::too_many_arguments)]
fn custom_slider_impl(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    accent: Color32,
    theme: Theme,
    a11y_label: &str,
    bipolar: bool,
) -> egui::Response {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);
    let w = ui.available_width().max(60.0);
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, 20.0), Sense::click_and_drag());
    let thumb_r = 7.0_f32;
    let track_l = rect.left() + thumb_r;
    let track_r = rect.right() - thumb_r;
    let track_w = (track_r - track_l).max(1.0);
    let cy = rect.center().y;

    let enabled = ui.is_enabled();
    let mut changed = false;
    if enabled && (resp.dragged() || resp.clicked()) {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_l) / track_w).clamp(0.0, 1.0) as f64;
            let next = (min + t * span).clamp(min, max);
            if (next - *value).abs() > 1e-6 {
                *value = next;
                changed = true;
            }
        }
    }
    if enabled && resp.has_focus() {
        let step = span * 0.02;
        if ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
        }) {
            *value = (*value - step).clamp(min, max);
            changed = true;
        } else if ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)
        }) {
            *value = (*value + step).clamp(min, max);
            changed = true;
        } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Home)) {
            *value = min;
            changed = true;
        } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::End)) {
            *value = max;
            changed = true;
        }
    }
    if changed {
        resp.mark_changed();
    }

    let frac = ((*value - min) / span).clamp(0.0, 1.0) as f32;
    let knob_x = track_l + frac * track_w;

    // Track rail
    let rail_h = 4.0_f32;
    let rail_rect = Rect::from_min_max(
        Pos2::new(track_l, cy - rail_h * 0.5),
        Pos2::new(track_r, cy + rail_h * 0.5),
    );
    let rail_fill = if theme.is_high_contrast {
        Color32::from_rgb(0x5E, 0x5E, 0x66)
    } else if theme.is_dark {
        Color32::from_rgb(0x42, 0x42, 0x4C)
    } else {
        Color32::from_rgb(0xC6, 0xC6, 0xD2)
    };
    ui.painter()
        .rect_filled(rail_rect, CornerRadius::same(2), rail_fill);
    if theme.is_high_contrast {
        ui.painter().rect_stroke(
            rail_rect,
            CornerRadius::same(2),
            Stroke::new(0.75_f32, theme.border),
            StrokeKind::Inside,
        );
    }

    // Active filled segment
    let active_accent = if enabled { accent } else { theme.text_muted };
    if bipolar {
        let mid_x = track_l + 0.5 * track_w;
        let fill_rect = Rect::from_min_max(
            Pos2::new(mid_x.min(knob_x), cy - rail_h * 0.5),
            Pos2::new(mid_x.max(knob_x), cy + rail_h * 0.5),
        );
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(2), active_accent);
        // Subtle center Neutral notch
        ui.painter().line_segment(
            [Pos2::new(mid_x, cy - 5.5), Pos2::new(mid_x, cy + 5.5)],
            Stroke::new(1.0_f32, theme.border_strong),
        );
    } else {
        let fill_rect = Rect::from_min_max(
            Pos2::new(track_l, cy - rail_h * 0.5),
            Pos2::new(knob_x, cy + rail_h * 0.5),
        );
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(2), active_accent);
    }

    // Hover/drag halo + solid white thumb with soft drop shadow
    let active = enabled && (resp.hovered() || resp.dragged() || resp.has_focus());
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(ui.id().with(id_salt), active, 0.12);
    if hover_t > 0.01 {
        ui.painter().circle_filled(
            Pos2::new(knob_x, cy),
            thumb_r + 3.5 * hover_t,
            with_alpha(accent, (48.0 * hover_t) as u8),
        );
    }
    if enabled && resp.has_focus() {
        ui.painter().circle_stroke(
            Pos2::new(knob_x, cy),
            thumb_r + 2.5,
            Stroke::new(1.5_f32, theme.blue),
        );
    }
    let r = thumb_r + 0.6 * hover_t;
    ui.painter().circle_filled(
        Pos2::new(knob_x, cy + 1.0),
        r,
        Color32::from_rgba_unmultiplied(0, 0, 0, if theme.is_dark { 105 } else { 42 }),
    );
    ui.painter()
        .circle_filled(Pos2::new(knob_x, cy), r, Color32::WHITE);
    if !theme.is_dark || theme.is_high_contrast {
        ui.painter().circle_stroke(
            Pos2::new(knob_x, cy),
            r,
            Stroke::new(
                0.75_f32,
                if theme.is_high_contrast {
                    Color32::BLACK
                } else {
                    Color32::from_rgba_unmultiplied(0, 0, 0, 40)
                },
            ),
        );
    }

    resp.widget_info(|| egui::WidgetInfo::slider(enabled, *value, a11y_label));
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    resp
}

fn inline_notice(ui: &mut egui::Ui, theme: Theme, accent: Color32, on_card: bool, text: &str) {
    let base = if on_card {
        theme.bg_card
    } else {
        theme.bg_base
    };
    let fill = if theme.is_high_contrast {
        Color32::BLACK
    } else {
        mix_color(base, accent, if theme.is_dark { 0.10 } else { 0.08 })
    };
    let border = if theme.is_high_contrast {
        accent
    } else {
        mix_color(base, accent, 0.38)
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .size(10.5)
                        .color(accent_fg_on(theme, accent)),
                )
                .wrap(),
            );
        });
}

fn empty_packs_message(total_count: usize, filter: PackFilter, query: &str) -> &'static str {
    if total_count == 0 {
        "No sound packs found. Place the SoundPacks folder next to klickr.exe or import a custom pack."
    } else if filter == PackFilter::Custom && query.is_empty() {
        "No custom packs installed yet."
    } else {
        "No matching sound packs."
    }
}

fn toggle_row(
    ui: &mut egui::Ui,
    value: &mut bool,
    title: &str,
    subtitle: Option<&str>,
    theme: Theme,
    accent: Color32,
    dirty: &mut bool,
) {
    let text_w = (ui.available_width() - 48.0).max(80.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(
                egui::Label::new(
                    RichText::new(title)
                        .size(12.5)
                        .strong()
                        .color(theme.text_primary),
                )
                .wrap(),
            );
            if let Some(sub) = subtitle {
                ui.add(
                    egui::Label::new(RichText::new(sub).size(10.5).color(theme.text_muted)).wrap(),
                );
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if pill_switch(ui, value, theme, accent, title) {
                *dirty = true;
            }
        });
    });
}

fn pill_switch(
    ui: &mut egui::Ui,
    on: &mut bool,
    theme: Theme,
    accent: Color32,
    tooltip: &str,
) -> bool {
    let size = Vec2::new(36.0, 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let activated = ui.is_enabled()
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    if activated {
        *on = !*on;
    }

    let anim_t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.14);
    let off_fill = if resp.hovered() && ui.is_enabled() {
        if theme.is_dark {
            theme.bg_hover
        } else {
            Color32::from_rgb(0x64, 0x64, 0x6E)
        }
    } else if theme.is_high_contrast {
        theme.bg_elevated
    } else if theme.is_dark {
        Color32::from_rgb(0x45, 0x45, 0x4E)
    } else {
        Color32::from_rgb(0x78, 0x78, 0x82)
    };
    let track_fill = mix_color(off_fill, accent, anim_t);

    let radius = CornerRadius::same(10);
    ui.painter().rect_filled(rect, radius, track_fill);
    if theme.is_high_contrast {
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, if *on { accent } else { theme.border }),
            StrokeKind::Inside,
        );
    }

    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(12),
            Stroke::new(1.2_f32, theme.blue),
            StrokeKind::Inside,
        );
    }

    let knob_r = 7.5;
    let x_off = rect.left() + knob_r + 2.5;
    let x_on = rect.right() - knob_r - 2.5;
    let knob_x = x_off + (x_on - x_off) * anim_t;
    let knob_color = if theme.is_dark {
        mix_color(Color32::WHITE, Color32::BLACK, anim_t)
    } else {
        Color32::WHITE
    };
    ui.painter().circle_filled(
        Pos2::new(knob_x, rect.center().y + 0.8),
        knob_r,
        Color32::from_rgba_unmultiplied(0, 0, 0, if theme.is_dark { 85 } else { 38 }),
    );
    ui.painter()
        .circle_filled(Pos2::new(knob_x, rect.center().y), knob_r, knob_color);

    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, tooltip)
    });
    resp.on_hover_text(tooltip)
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn speaker_toggle_button(ui: &mut egui::Ui, muted: bool, theme: Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    let activated = ui.is_enabled()
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    if resp.hovered() && ui.is_enabled() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), theme.bg_hover);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.2_f32, theme.blue),
            StrokeKind::Inside,
        );
    }
    let c = rect.center();
    let color = if muted {
        theme.amber
    } else {
        theme.text_secondary
    };
    paint_speaker_icon(ui.painter(), c, color, muted);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            if muted {
                "Restore volume"
            } else {
                "Mute volume"
            },
        )
    });
    resp.on_hover_text(if muted {
        "Restore volume"
    } else {
        "Mute volume"
    })
    .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn paint_speaker_icon(painter: &egui::Painter, c: Pos2, color: Color32, muted: bool) {
    let cone = vec![
        Pos2::new(c.x - 5.8, c.y - 2.3),
        Pos2::new(c.x - 2.8, c.y - 2.3),
        Pos2::new(c.x + 1.0, c.y - 5.2),
        Pos2::new(c.x + 1.0, c.y + 5.2),
        Pos2::new(c.x - 2.8, c.y + 2.3),
        Pos2::new(c.x - 5.8, c.y + 2.3),
    ];
    painter.add(Shape::convex_polygon(cone, color, Stroke::NONE));
    if muted {
        let s = Stroke::new(1.4_f32, color);
        painter.line_segment(
            [
                Pos2::new(c.x + 3.2, c.y - 2.3),
                Pos2::new(c.x + 7.2, c.y + 2.3),
            ],
            s,
        );
        painter.line_segment(
            [
                Pos2::new(c.x + 7.2, c.y - 2.3),
                Pos2::new(c.x + 3.2, c.y + 2.3),
            ],
            s,
        );
    } else {
        let s = Stroke::new(1.25_f32, color);
        for (rad, span) in [(3.4_f32, 0.72_f32), (6.0_f32, 0.78_f32)] {
            let pts: Vec<Pos2> = (0..=8)
                .map(|i| {
                    let a = -span + (2.0 * span) * (i as f32 / 8.0);
                    Pos2::new(c.x + 1.2 + rad * a.cos(), c.y + rad * a.sin())
                })
                .collect();
            painter.add(Shape::line(pts, s));
        }
    }
}

fn preview_icon_button(ui: &mut egui::Ui, theme: Theme, silent_vol: bool, flashing: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    let bg = if theme.is_high_contrast {
        Color32::BLACK
    } else if flashing {
        mix_color(
            theme.bg_card,
            theme.blue,
            if theme.is_dark { 0.14 } else { 0.10 },
        )
    } else if resp.hovered() && enabled {
        mix_color(
            theme.bg_card,
            theme.blue,
            if theme.is_dark { 0.10 } else { 0.08 },
        )
    } else {
        theme.bg_elevated
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
    if resp.has_focus() || theme.is_high_contrast || flashing {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(
                1.0_f32,
                if resp.has_focus() || flashing {
                    theme.blue
                } else {
                    theme.border
                },
            ),
            StrokeKind::Inside,
        );
    }
    let fg = if flashing || (resp.hovered() && enabled) {
        accent_fg_on(theme, theme.blue)
    } else if silent_vol {
        theme.text_muted
    } else {
        theme.text_secondary
    };
    paint_speaker_icon(ui.painter(), rect.center(), fg, false);
    let tip = if silent_vol {
        "Volume is 0% — raise Volume to hear preview"
    } else {
        "Preview pack"
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tip));
    resp.on_hover_text(tip)
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn trash_icon_button(ui: &mut egui::Ui, theme: Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    let bg = if theme.is_high_contrast {
        Color32::BLACK
    } else if resp.hovered() && enabled {
        mix_color(
            theme.bg_card,
            theme.crimson,
            if theme.is_dark { 0.12 } else { 0.09 },
        )
    } else {
        mix_color(
            theme.bg_card,
            theme.crimson,
            if theme.is_dark { 0.08 } else { 0.06 },
        )
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
    if resp.has_focus() || theme.is_high_contrast {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(
                1.2_f32,
                if resp.has_focus() {
                    theme.blue
                } else {
                    theme.crimson
                },
            ),
            StrokeKind::Inside,
        );
    }
    let c = rect.center();
    let color = accent_fg_on(theme, theme.crimson);
    let s = Stroke::new(1.25_f32, color);
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 4.5, c.y - 3.0),
            Pos2::new(c.x + 4.5, c.y - 3.0),
        ],
        s,
    );
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 2.0, c.y - 4.8),
            Pos2::new(c.x + 2.0, c.y - 4.8),
        ],
        s,
    );
    let body = Rect::from_min_max(
        Pos2::new(c.x - 3.3, c.y - 1.5),
        Pos2::new(c.x + 3.3, c.y + 4.8),
    );
    ui.painter()
        .rect_stroke(body, CornerRadius::same(1), s, StrokeKind::Inside);
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 1.0, c.y + 0.2),
            Pos2::new(c.x - 1.0, c.y + 3.2),
        ],
        s,
    );
    ui.painter().line_segment(
        [
            Pos2::new(c.x + 1.0, c.y + 0.2),
            Pos2::new(c.x + 1.0, c.y + 3.2),
        ],
        s,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            "Remove custom pack",
        )
    });
    resp.on_hover_text("Remove custom pack")
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn demo_ctrl_button(
    ui: &mut egui::Ui,
    glyph: &str,
    tooltip: &str,
    fg: Color32,
    theme: Theme,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    let bg = if theme.is_high_contrast {
        Color32::BLACK
    } else if resp.hovered() && enabled {
        mix_color(theme.bg_card, fg, if theme.is_dark { 0.12 } else { 0.09 })
    } else {
        theme.bg_elevated
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    if resp.has_focus() || theme.is_high_contrast {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(
                1.2_f32,
                if resp.has_focus() {
                    theme.blue
                } else {
                    theme.border
                },
            ),
            StrokeKind::Inside,
        );
    }
    let draw_fg = if resp.hovered() && enabled && fg != theme.text_primary {
        accent_fg_on(theme, fg)
    } else {
        fg
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(10.5),
        draw_fg,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    resp.on_hover_text(tooltip)
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn folder_icon_button(ui: &mut egui::Ui, theme: Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(25.0, 21.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    let bg = if resp.hovered() && enabled {
        theme.bg_hover
    } else {
        theme.bg_elevated
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    if resp.has_focus() || theme.is_high_contrast {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(
                1.2_f32,
                if resp.has_focus() {
                    theme.blue
                } else {
                    theme.border
                },
            ),
            StrokeKind::Inside,
        );
    }
    let c = rect.center();
    let col = if resp.hovered() {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    let tab = Rect::from_min_max(
        Pos2::new(c.x - 5.5, c.y - 4.0),
        Pos2::new(c.x - 1.0, c.y - 2.0),
    );
    let body = Rect::from_min_max(
        Pos2::new(c.x - 5.5, c.y - 2.5),
        Pos2::new(c.x + 5.5, c.y + 4.0),
    );
    ui.painter().rect_filled(
        tab,
        CornerRadius {
            nw: 2,
            ne: 2,
            sw: 0,
            se: 0,
        },
        col,
    );
    ui.painter().rect_filled(body, CornerRadius::same(2), col);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            "Open custom SoundPacks folder",
        )
    });
    resp.on_hover_text("Open custom SoundPacks folder")
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn mini_reset_icon_button(ui: &mut egui::Ui, theme: Theme, tooltip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    if resp.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), theme.bg_hover);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.2_f32, theme.blue),
            StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "↺",
        font_semibold(11.5),
        if resp.hovered() {
            theme.text_primary
        } else {
            theme.text_secondary
        },
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    resp.on_hover_text(tooltip)
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn titlebar_pin_button(ui: &mut egui::Ui, pinned: bool, theme: Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    let bg = if pinned {
        mix_color(
            theme.bg_base,
            theme.blue,
            if theme.is_dark { 0.24 } else { 0.16 },
        )
    } else if resp.hovered() && enabled {
        theme.bg_hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    if resp.has_focus() || (theme.is_high_contrast && pinned) {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, theme.blue),
            StrokeKind::Inside,
        );
    }
    let c = rect.center();
    let fg = if pinned {
        theme.blue
    } else if resp.hovered() {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    let s = Stroke::new(1.3_f32, fg);
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 3.5, c.y - 4.0),
            Pos2::new(c.x + 3.5, c.y - 4.0),
        ],
        s,
    );
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 2.3, c.y - 4.0),
            Pos2::new(c.x - 2.3, c.y + 0.5),
        ],
        s,
    );
    ui.painter().line_segment(
        [
            Pos2::new(c.x + 2.3, c.y - 4.0),
            Pos2::new(c.x + 2.3, c.y + 0.5),
        ],
        s,
    );
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 4.2, c.y + 0.8),
            Pos2::new(c.x + 4.2, c.y + 0.8),
        ],
        s,
    );
    ui.painter()
        .line_segment([Pos2::new(c.x, c.y + 0.8), Pos2::new(c.x, c.y + 5.2)], s);
    let tip = if pinned {
        "Unpin window (auto-hide on click outside)"
    } else {
        "Pin window on top (stays open)"
    };
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), pinned, tip)
    });
    resp.on_hover_text(tip)
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn titlebar_minimize_button(ui: &mut egui::Ui, theme: Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    if resp.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), theme.bg_hover);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.2_f32, theme.blue),
            StrokeKind::Inside,
        );
    }
    let c = rect.center();
    let fg = if resp.hovered() {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 4.5, c.y + 1.5),
            Pos2::new(c.x + 4.5, c.y + 1.5),
        ],
        Stroke::new(1.4_f32, fg),
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "Minimize")
    });
    resp.on_hover_text("Minimize to taskbar")
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn titlebar_close_button(ui: &mut egui::Ui, theme: Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    if resp.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), theme.crimson);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.2_f32, theme.blue),
            StrokeKind::Inside,
        );
    }
    let c = rect.center();
    let fg = if resp.hovered() {
        if theme.is_dark {
            Color32::BLACK
        } else {
            Color32::WHITE
        }
    } else {
        theme.text_secondary
    };
    let s = Stroke::new(1.4_f32, fg);
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 3.8, c.y - 3.8),
            Pos2::new(c.x + 3.8, c.y + 3.8),
        ],
        s,
    );
    ui.painter().line_segment(
        [
            Pos2::new(c.x + 3.8, c.y - 3.8),
            Pos2::new(c.x - 3.8, c.y + 3.8),
        ],
        s,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "Close to tray")
    });
    resp.on_hover_text("Close to tray (keeps keyboard sounds running)")
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn icon_close_button(ui: &mut egui::Ui, theme: Theme, color: Color32, tooltip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    let enabled = ui.is_enabled();
    let activated = enabled
        && (resp.clicked()
            || (resp.has_focus()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                })));
    if resp.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme.bg_hover);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.2_f32, theme.blue),
            StrokeKind::Inside,
        );
    }
    let c = rect.center();
    let stroke_color = if resp.hovered() {
        theme.text_primary
    } else {
        color
    };
    let s = Stroke::new(1.4_f32, stroke_color);
    ui.painter().line_segment(
        [
            Pos2::new(c.x - 3.2, c.y - 3.2),
            Pos2::new(c.x + 3.2, c.y + 3.2),
        ],
        s,
    );
    ui.painter().line_segment(
        [
            Pos2::new(c.x + 3.2, c.y - 3.2),
            Pos2::new(c.x - 3.2, c.y + 3.2),
        ],
        s,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    resp.on_hover_text(tooltip)
        .on_hover_cursor(CursorIcon::PointingHand);
    activated
}

fn paint_checkmark(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.42;
    let pts = vec![
        Pos2::new(center.x - half, center.y + 0.5),
        Pos2::new(center.x - half * 0.2, center.y + half * 0.72),
        Pos2::new(center.x + half, center.y - half * 0.65),
    ];
    painter.add(Shape::line(pts, Stroke::new(1.8_f32, color)));
}

fn paint_up_down_arrows(painter: &egui::Painter, center: Pos2, color: Color32) {
    let s = Stroke::new(1.15_f32, color);
    // Up arrow (left)
    let lx = center.x - 3.2;
    painter.line_segment(
        [Pos2::new(lx, center.y + 3.5), Pos2::new(lx, center.y - 3.5)],
        s,
    );
    painter.line_segment(
        [
            Pos2::new(lx - 2.0, center.y - 1.5),
            Pos2::new(lx, center.y - 3.5),
        ],
        s,
    );
    painter.line_segment(
        [
            Pos2::new(lx + 2.0, center.y - 1.5),
            Pos2::new(lx, center.y - 3.5),
        ],
        s,
    );
    // Down arrow (right)
    let rx = center.x + 3.2;
    painter.line_segment(
        [Pos2::new(rx, center.y - 3.5), Pos2::new(rx, center.y + 3.5)],
        s,
    );
    painter.line_segment(
        [
            Pos2::new(rx - 2.0, center.y + 1.5),
            Pos2::new(rx, center.y + 3.5),
        ],
        s,
    );
    painter.line_segment(
        [
            Pos2::new(rx + 2.0, center.y + 1.5),
            Pos2::new(rx, center.y + 3.5),
        ],
        s,
    );
}

fn paint_shield(painter: &egui::Painter, center: Pos2, r: f32, color: Color32, theme: Theme) {
    let pts = vec![
        Pos2::new(center.x, center.y - r),
        Pos2::new(center.x + r * 0.78, center.y - r * 0.58),
        Pos2::new(center.x + r * 0.65, center.y + r * 0.25),
        Pos2::new(center.x, center.y + r),
        Pos2::new(center.x - r * 0.65, center.y + r * 0.25),
        Pos2::new(center.x - r * 0.78, center.y - r * 0.58),
    ];
    let fill = if theme.is_high_contrast {
        Color32::BLACK
    } else {
        mix_color(
            theme.bg_card,
            color,
            if theme.is_dark { 0.14 } else { 0.10 },
        )
    };
    let fg = accent_fg_on(theme, color);
    painter.add(Shape::convex_polygon(pts, fill, Stroke::new(1.3_f32, fg)));
    paint_checkmark(painter, Pos2::new(center.x, center.y + 0.5), r * 0.95, fg);
}

fn paint_mini_waveform(
    painter: &egui::Painter,
    center: Pos2,
    color: Color32,
    animated: bool,
    time: f64,
) {
    let base_heights = [5.0_f32, 9.0, 12.0, 7.0];
    let bar_w = 2.0_f32;
    let gap = 1.6_f32;
    let total_w = 4.0 * bar_w + 3.0 * gap;
    let x0 = center.x - total_w * 0.5;
    for (i, bh) in base_heights.iter().enumerate() {
        let h = if animated {
            let phase = time * 11.0 + i as f64 * 1.4;
            let wave = (phase.sin() * 0.5 + 0.5) as f32;
            3.5 + wave * 9.0
        } else {
            *bh
        };
        let x = x0 + i as f32 * (bar_w + gap);
        let r = Rect::from_center_size(Pos2::new(x + bar_w * 0.5, center.y), Vec2::new(bar_w, h));
        painter.rect_filled(r, CornerRadius::same(1), color);
    }
}

fn paint_badge_inline(
    ui: &mut egui::Ui,
    text: &str,
    fg: Color32,
    bg: Color32,
    border: Color32,
    mono: bool,
) {
    let font = if mono {
        FontId::monospace(8.5)
    } else {
        font_bold(8.5)
    };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let w = galley.size().x + 9.0;
    let h = 14.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    if bg.a() > 0 {
        ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    }
    if border.a() > 0 {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(0.75_f32, border),
            StrokeKind::Inside,
        );
    }
    ui.painter().galley(
        Pos2::new(rect.left() + 4.5, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
}

fn paint_mini_pill(
    painter: &egui::Painter,
    left_center: Pos2,
    text: &str,
    fg: Color32,
    bg: Color32,
    border: Color32,
    max_text_width: f32,
) -> f32 {
    let galley = elided_galley(painter, text, font_bold(9.0), fg, max_text_width);
    let w = galley.size().x + 9.0;
    let h = 14.0;
    let rect = Rect::from_min_size(
        Pos2::new(left_center.x, left_center.y - h * 0.5),
        Vec2::new(w, h),
    );
    painter.rect_filled(rect, CornerRadius::same(4), bg);
    if border.a() > 0 {
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(0.75_f32, border),
            StrokeKind::Inside,
        );
    }
    painter.galley(
        Pos2::new(rect.left() + 4.5, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    w
}

fn paint_velocity_bars(
    ui: &mut egui::Ui,
    active_level: usize,
    intensity: f32,
    active_color: Color32,
    idle_fill: Color32,
    border: Color32,
) {
    let total = Vec2::new(33.0, 18.0);
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    let heights = [7.0_f32, 10.0, 13.0, 16.0];
    let bar_w = 6.0;
    let gap = 3.0;
    for (idx, h) in heights.iter().enumerate() {
        let x = rect.left() + (idx as f32) * (bar_w + gap);
        let lit = idx < active_level && intensity > 0.02;
        let bar_rect = Rect::from_min_max(
            Pos2::new(x, rect.bottom() - *h),
            Pos2::new(x + bar_w, rect.bottom()),
        );
        let fill = if lit {
            mix_color(
                idle_fill,
                active_color,
                (0.45 + 0.55 * intensity).clamp(0.0, 1.0),
            )
        } else if idx < active_level {
            mix_color(idle_fill, active_color, 0.30)
        } else {
            idle_fill
        };
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(2), fill);
        if border.a() > 0 {
            ui.painter().rect_stroke(
                bar_rect,
                CornerRadius::same(2),
                Stroke::new(0.75_f32, border),
                StrokeKind::Inside,
            );
        }
    }
}

fn key_group_glyph(group: KeyGroup) -> &'static str {
    match group {
        KeyGroup::Alpha => "A",
        KeyGroup::Space => "␣",
        KeyGroup::Enter => "↵",
        KeyGroup::Modifier => "⇧",
        KeyGroup::Backspace => "⌫",
        KeyGroup::Navigation => "↕",
    }
}

fn key_group_label(group: KeyGroup) -> &'static str {
    match group {
        KeyGroup::Alpha => "Alpha",
        KeyGroup::Space => "Space",
        KeyGroup::Enter => "Enter",
        KeyGroup::Modifier => "Modifier",
        KeyGroup::Backspace => "Backspace",
        KeyGroup::Navigation => "Navigation",
    }
}

fn non_empty_trimmed(s: &str) -> Option<&str> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t)
    }
}

fn poll_import_channel(
    rx_slot: &mut Option<std::sync::mpsc::Receiver<Result<SoundPack, String>>>,
) -> Option<Result<SoundPack, String>> {
    let rx = rx_slot.as_ref()?;
    match rx.try_recv() {
        Ok(Ok(pack)) => {
            *rx_slot = None;
            Some(Ok(pack))
        }
        Ok(Err(err)) => {
            *rx_slot = None;
            Some(Err(format!("Import failed: {err}")))
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            *rx_slot = None;
            Some(Err(
                "Import failed: background worker stopped unexpectedly.".to_string(),
            ))
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => None,
    }
}

fn elide_job(text: &str, font_id: FontId, color: Color32, max_width: f32) -> egui::text::LayoutJob {
    let w = max_width.max(0.0);
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font_id, color, w);
    job.break_on_newline = false;
    job.wrap = egui::text::TextWrapping::truncate_at_width(w);
    job
}

fn elided_galley(
    painter: &egui::Painter,
    text: &str,
    font_id: FontId,
    color: Color32,
    max_width: f32,
) -> Arc<egui::Galley> {
    painter.layout_job(elide_job(text, font_id, color, max_width))
}

fn elided_label(
    ui: &mut egui::Ui,
    text: &str,
    font_id: FontId,
    color: Color32,
    max_width: f32,
) -> egui::Response {
    ui.add(egui::Label::new(elide_job(text, font_id, color, max_width)).selectable(false))
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn accent_fg_on(theme: Theme, accent: Color32) -> Color32 {
    if theme.is_high_contrast {
        accent
    } else if theme.is_dark {
        mix_color(accent, theme.text_primary, 0.24)
    } else {
        mix_color(accent, theme.text_primary, 0.18)
    }
}

fn tinted_pill_colors(theme: Theme, base: Color32, accent: Color32) -> (Color32, Color32, Color32) {
    if theme.is_high_contrast {
        (accent, Color32::BLACK, accent)
    } else {
        let fg = accent_fg_on(theme, accent);
        let bg = mix_color(base, accent, if theme.is_dark { 0.10 } else { 0.08 });
        let border = mix_color(base, accent, if theme.is_dark { 0.34 } else { 0.28 });
        (fg, bg, border)
    }
}

fn mix_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let k = t.clamp(0.0, 1.0);
    let inv = 1.0 - k;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * k).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * k).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * k).round() as u8,
        (a.a() as f32 * inv + b.a() as f32 * k).round() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use klickr::pack::ManifestSounds;
    use std::collections::HashMap;

    fn linearize_channel(c: u8) -> f64 {
        let s = c as f64 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(c: Color32) -> f64 {
        0.2126 * linearize_channel(c.r())
            + 0.7152 * linearize_channel(c.g())
            + 0.0722 * linearize_channel(c.b())
    }

    fn contrast_ratio(fg: Color32, bg: Color32) -> f64 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (lighter + 0.05) / (darker + 0.05)
    }

    #[test]
    fn theme_obsidian_and_light_meet_wcag_aa_primary_text_contrast() {
        for (name, theme) in [
            ("obsidian", Theme::obsidian()),
            ("light", Theme::light()),
            ("high_contrast", Theme::high_contrast()),
        ] {
            for (surface, bg) in [
                ("bg_base", theme.bg_base),
                ("bg_card", theme.bg_card),
                ("bg_elevated", theme.bg_elevated),
                ("bg_input", theme.bg_input),
                ("bg_hover", theme.bg_hover),
            ] {
                for (role, fg) in [
                    ("text_primary", theme.text_primary),
                    ("text_secondary", theme.text_secondary),
                    ("text_muted", theme.text_muted),
                ] {
                    let ratio = contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "{name}.{role} on {surface} contrast ratio {ratio:.2} < 4.5"
                    );
                }
            }
            let off_track = if theme.is_high_contrast {
                theme.bg_elevated
            } else if theme.is_dark {
                Color32::from_rgb(0x45, 0x45, 0x4E)
            } else {
                Color32::from_rgb(0x78, 0x78, 0x82)
            };
            let off_knob_ratio = contrast_ratio(Color32::WHITE, off_track);
            assert!(
                off_knob_ratio >= 3.0,
                "{name} pill_switch OFF knob contrast ratio {off_knob_ratio:.2} < 3.0"
            );
            let active_knob = if theme.is_dark {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            for (accent_name, accent) in [
                ("emerald", theme.emerald),
                ("amber", theme.amber),
                ("blue", theme.blue),
                ("crimson", theme.crimson),
                ("indigo", theme.indigo),
                ("purple", theme.purple),
                ("teal", theme.teal),
                ("brown", theme.brown),
                ("slate", theme.slate),
            ] {
                let base_ratio = contrast_ratio(accent, theme.bg_card);
                assert!(
                    base_ratio >= 4.5,
                    "{name}.{accent_name} on bg_card contrast ratio {base_ratio:.2} < 4.5"
                );
                // Tinted pills on base card AND on selected/touring row fills
                for (row_label, row_bg) in [
                    ("bg_card", theme.bg_card),
                    (
                        "tour_row",
                        if theme.is_high_contrast {
                            Color32::BLACK
                        } else {
                            mix_color(
                                theme.bg_card,
                                accent,
                                if theme.is_dark { 0.10 } else { 0.07 },
                            )
                        },
                    ),
                ] {
                    let (p_fg, p_bg, _) = tinted_pill_colors(theme, row_bg, accent);
                    let pill_ratio = contrast_ratio(p_fg, p_bg);
                    assert!(
                        pill_ratio >= 4.5,
                        "{name}.{accent_name} tinted pill on {row_label} contrast ratio {pill_ratio:.2} < 4.5"
                    );
                }
            }
            for (accent_name, accent) in [
                ("emerald", theme.emerald),
                ("amber", theme.amber),
                ("blue", theme.blue),
                ("crimson", theme.crimson),
            ] {
                let knob_ratio = contrast_ratio(active_knob, accent);
                assert!(
                    knob_ratio >= 3.0,
                    "{name} active knob on {accent_name} contrast ratio {knob_ratio:.2} < 3.0"
                );
            }
            // Shield checkmark vs shield fill
            let shield_fill = if theme.is_high_contrast {
                Color32::BLACK
            } else {
                mix_color(
                    theme.bg_card,
                    theme.emerald,
                    if theme.is_dark { 0.14 } else { 0.10 },
                )
            };
            let shield_ratio = contrast_ratio(accent_fg_on(theme, theme.emerald), shield_fill);
            assert!(
                shield_ratio >= 4.5,
                "{name} paint_shield checkmark contrast ratio {shield_ratio:.2} < 4.5"
            );
            let del_ratio = contrast_ratio(active_knob, theme.crimson);
            assert!(
                del_ratio >= 4.5,
                "{name} Delete label on crimson contrast ratio {del_ratio:.2} < 4.5"
            );
        }
    }

    #[test]
    fn vintage_filter_matches_skcm_blue_alps() {
        let alps_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks")
            .join("skcm-blue-alps");
        let alps = SoundPack::load_from_dir(&alps_dir, false)
            .expect("skcm-blue-alps built-in pack should load");

        assert!(PackFilter::Vintage.matches(&alps));
        assert!(PackFilter::Clicky.matches(&alps));
        assert!(!PackFilter::Linear.matches(&alps));

        let modern_clicky = SoundPack {
            schema_version: Some(2),
            id: "box-jade".to_string(),
            name: "Kailh Box Jade".to_string(),
            pack_type: "Clicky".to_string(),
            description: "Crisp modern thick-clickbar switch.".to_string(),
            author: "Tester".to_string(),
            license: Some("MIT".to_string()),
            source_url: None,
            key_groups: vec!["alpha".to_string()],
            sounds: ManifestSounds {
                press: HashMap::new(),
                release: None,
            },
            directory: PathBuf::new(),
            is_custom: false,
            has_release_cached: false,
        };
        assert!(PackFilter::Clicky.matches(&modern_clicky));
        assert!(!PackFilter::Vintage.matches(&modern_clicky));
    }

    #[test]
    fn empty_packs_message_distinguishes_missing_packs_from_filtered_empty() {
        assert!(empty_packs_message(0, PackFilter::All, "").contains("SoundPacks"));
        assert!(empty_packs_message(0, PackFilter::Custom, "").contains("SoundPacks"));
        assert_eq!(
            empty_packs_message(14, PackFilter::Custom, ""),
            "No custom packs installed yet."
        );
        assert_eq!(
            empty_packs_message(14, PackFilter::All, "nope"),
            "No matching sound packs."
        );
    }

    #[test]
    fn elide_job_enforces_single_line_ellipsis_and_clamps_width() {
        let job = elide_job(
            "line1\nline2",
            FontId::proportional(11.0),
            Color32::WHITE,
            -5.0,
        );
        assert!(!job.break_on_newline);
        assert_eq!(job.wrap.max_rows, 1);
        assert!(job.wrap.break_anywhere);
        assert_eq!(job.wrap.overflow_character, Some('…'));
        assert_eq!(job.wrap.max_width, 0.0);
    }

    #[test]
    fn poll_import_channel_handles_ok_err_and_disconnect() {
        let (tx, rx) = std::sync::mpsc::channel::<Result<SoundPack, String>>();
        let mut slot = Some(rx);
        assert!(poll_import_channel(&mut slot).is_none());
        assert!(slot.is_some());

        tx.send(Err("bad manifest".to_string())).unwrap();
        let err = poll_import_channel(&mut slot)
            .expect("err outcome")
            .unwrap_err();
        assert!(err.contains("bad manifest"));
        assert!(slot.is_none());

        let (tx2, rx2) = std::sync::mpsc::channel::<Result<SoundPack, String>>();
        let mut slot2 = Some(rx2);
        drop(tx2);
        let disc = poll_import_channel(&mut slot2)
            .expect("disconnected outcome")
            .unwrap_err();
        assert!(disc.contains("unexpectedly"));
        assert!(slot2.is_none());
    }
}
