use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, ComboBox, CornerRadius, CursorIcon, FontData,
    FontDefinitions, FontFamily, Frame, Layout, Margin, OpenUrl, Pos2, Rect, RichText, ScrollArea,
    Sense, Shadow, Shape, Slider, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
    ViewportCommand, Visuals,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use klickr::config::{config_file_path, custom_packs_dir, AppConfig};
use klickr::keygroup::{KeyGroup, KeyPhase};
use klickr::pack::{delete_custom_pack, import_custom_pack, SoundPack};
use klickr::velocity::{VelocityMode, VelocityTier};

use crate::apps::{self, RunningApp};
use crate::state::{AppState, AppStatus, UiCommand};
use crate::win_window;

pub const POPOVER_WIDTH: f32 = 368.0;
pub const POPOVER_HEIGHT: f32 = 616.0;
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

const BRAND_ICON_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");
const FOCUS_HIDE_GRACE_MS: u64 = 350;
const PULSE_WINDOW_SEC: f64 = 0.72;
const REPAINT_INTERVAL_MS: u64 = 33;
const REPO_URL: &str = "https://github.com/SanjeevAryanUni/klickr";
const KBSIM_URL: &str = "https://github.com/tplai/kbsim";
const TYPEWRITER_URL: &str = "https://freesound.org/s/259498/";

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
            PackFilter::Tactile => pack.pack_type.eq_ignore_ascii_case("tactile"),
            PackFilter::Linear => pack.pack_type.eq_ignore_ascii_case("linear"),
            PackFilter::Vintage => {
                if pack.pack_type.eq_ignore_ascii_case("vintage") {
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
            bg_base: Color32::from_rgb(0x11, 0x13, 0x18),
            bg_card: Color32::from_rgb(0x18, 0x1B, 0x22),
            bg_elevated: Color32::from_rgb(0x20, 0x24, 0x2E),
            bg_input: Color32::from_rgb(0x13, 0x16, 0x1C),
            bg_hover: Color32::from_rgb(0x27, 0x2C, 0x38),
            border: Color32::from_rgba_unmultiplied(255, 255, 255, 23),
            border_strong: Color32::from_rgba_unmultiplied(255, 255, 255, 44),
            text_primary: Color32::from_rgb(0xF2, 0xF4, 0xF8),
            text_secondary: Color32::from_rgb(0x9C, 0xA5, 0xB6),
            text_muted: Color32::from_rgb(0x6E, 0x77, 0x88),
            amber: Color32::from_rgb(0xE4, 0xA8, 0x62),
            blue: Color32::from_rgb(0x5B, 0xA6, 0xFF),
            emerald: Color32::from_rgb(0x38, 0xC9, 0x84),
            crimson: Color32::from_rgb(0xEF, 0x64, 0x61),
            indigo: Color32::from_rgb(0x8D, 0x9B, 0xFF),
            slate: Color32::from_rgb(0x7B, 0x85, 0x99),
            scrim: Color32::from_rgba_unmultiplied(8, 10, 14, 185),
        }
    }

    fn light() -> Self {
        Self {
            is_dark: false,
            bg_base: Color32::from_rgb(0xF4, 0xF5, 0xF8),
            bg_card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_elevated: Color32::from_rgb(0xEB, 0xEE, 0xF4),
            bg_input: Color32::from_rgb(0xF1, 0xF3, 0xF7),
            bg_hover: Color32::from_rgb(0xE2, 0xE6, 0xEF),
            border: Color32::from_rgba_unmultiplied(15, 23, 42, 26),
            border_strong: Color32::from_rgba_unmultiplied(15, 23, 42, 48),
            text_primary: Color32::from_rgb(0x11, 0x16, 0x21),
            text_secondary: Color32::from_rgb(0x4C, 0x56, 0x6A),
            text_muted: Color32::from_rgb(0x6B, 0x74, 0x87),
            amber: Color32::from_rgb(0xB4, 0x69, 0x18),
            blue: Color32::from_rgb(0x1D, 0x6F, 0xE2),
            emerald: Color32::from_rgb(0x12, 0x85, 0x51),
            crimson: Color32::from_rgb(0xC5, 0x30, 0x30),
            indigo: Color32::from_rgb(0x4A, 0x56, 0xD2),
            slate: Color32::from_rgb(0x5C, 0x66, 0x7A),
            scrim: Color32::from_rgba_unmultiplied(15, 23, 42, 130),
        }
    }

    fn high_contrast() -> Self {
        Self {
            is_dark: true,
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
            slate: Color32::from_rgb(0xD0, 0xD0, 0xD0),
            scrim: Color32::from_rgba_unmultiplied(0, 0, 0, 210),
        }
    }

    fn pack_type_color(self, pack_type: &str) -> Color32 {
        match pack_type.to_ascii_lowercase().as_str() {
            "clicky" => self.blue,
            "tactile" => self.amber,
            "linear" => self.emerald,
            "vintage" => self.indigo,
            _ => self.slate,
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
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if self.is_dark { 140 } else { 42 }),
        };
        visuals.popup_shadow = Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if self.is_dark { 120 } else { 36 }),
        };
        visuals.extreme_bg_color = self.bg_input;
        visuals.faint_bg_color = self.bg_elevated;
        visuals.selection.bg_fill = self.blue;
        visuals.selection.stroke = Stroke::new(1.0_f32, self.blue);
        visuals.hyperlink_color = self.blue;
        visuals.slider_trailing_fill = true;

        visuals.widgets.noninteractive.bg_fill = self.bg_card;
        visuals.widgets.noninteractive.weak_bg_fill = self.bg_elevated;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_secondary);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

        visuals.widgets.inactive.bg_fill = self.bg_elevated;
        visuals.widgets.inactive.weak_bg_fill = self.bg_elevated;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

        visuals.widgets.hovered.bg_fill = self.bg_hover;
        visuals.widgets.hovered.weak_bg_fill = self.bg_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.border_strong);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

        visuals.widgets.active.bg_fill = with_alpha(self.blue, 45);
        visuals.widgets.active.weak_bg_fill = with_alpha(self.blue, 45);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.blue);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.active.corner_radius = CornerRadius::same(8);

        visuals.widgets.open.bg_fill = self.bg_hover;
        visuals.widgets.open.weak_bg_fill = self.bg_hover;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, self.blue);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.open.corner_radius = CornerRadius::same(8);

        ctx.set_visuals(visuals);

        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(9.0, 5.0);
        style.spacing.slider_width = 160.0;
        style.spacing.slider_rail_height = 5.0;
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
    quitting: bool,
    shown_at: Option<Instant>,
    pending_initial_show: bool,
    show_welcome_tip: bool,
    tab: Tab,
    pack_search: String,
    pack_filter: PackFilter,
    confirm_delete_pack_id: Option<String>,
    import_feedback: Option<ImportFeedback>,
    last_nonzero_volume: f64,
    cached_running_apps: Vec<RunningApp>,
    apps_refreshed_this_open: bool,
    autostart_enabled: bool,
    autostart_error: Option<String>,
    credits_open: bool,
    last_applied_telemetry_seq: u64,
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

        let hwnd = extract_hwnd_from_handle(cc.window_handle().ok());
        if hwnd != 0 {
            state.set_popover_hwnd(hwnd);
            win_window::apply_win11_style(hwnd, theme.is_dark);
        }

        let mut cfg = state.config_snapshot();
        let last_nonzero_volume = if cfg.volume > 0.01 { cfg.volume } else { 0.80 };

        let first_launch = !cfg.has_shown_welcome;
        if first_launch {
            cfg.has_shown_welcome = true;
            state.update_config(cfg);
        }

        let autostart_enabled = state.is_autostart_enabled();

        Self {
            state,
            theme,
            brand_tex,
            hwnd,
            visible: false,
            quitting: false,
            shown_at: None,
            pending_initial_show: first_launch,
            show_welcome_tip: first_launch,
            tab: Tab::Play,
            pack_search: String::new(),
            pack_filter: PackFilter::All,
            confirm_delete_pack_id: None,
            import_feedback: None,
            last_nonzero_volume,
            cached_running_apps: Vec::new(),
            apps_refreshed_this_open: false,
            autostart_enabled,
            autostart_error: None,
            credits_open: false,
            last_applied_telemetry_seq: 0,
        }
    }

    fn show_now(&mut self, ctx: &egui::Context) {
        self.theme = Theme::from_system();
        self.theme.apply_to_ctx(ctx);
        if self.hwnd != 0 {
            win_window::apply_win11_style(self.hwnd, self.theme.is_dark);
            win_window::show_popover(
                self.hwnd,
                self.state.tray_hwnd(),
                POPOVER_WIDTH,
                POPOVER_HEIGHT,
            );
        }
        self.visible = true;
        self.shown_at = Some(Instant::now());
        self.autostart_enabled = self.state.is_autostart_enabled();
        self.apps_refreshed_this_open = false;
        self.confirm_delete_pack_id = None;
        if let Some(fb) = &self.import_feedback {
            if !fb.is_error && fb.created_at.elapsed() > Duration::from_secs(6) {
                self.import_feedback = None;
            }
        }
        ctx.request_repaint();
    }

    fn hide_now(&mut self, ctx: &egui::Context) {
        if self.hwnd != 0 {
            win_window::hide_popover(self.hwnd);
        }
        self.visible = false;
        self.shown_at = None;
        self.credits_open = false;
        self.confirm_delete_pack_id = None;
        ctx.request_repaint();
    }

    fn process_commands(&mut self, ctx: &egui::Context) {
        for cmd in self.state.drain_ui_commands() {
            match cmd {
                UiCommand::ShowPopover => self.show_now(ctx),
                UiCommand::HidePopover => self.hide_now(ctx),
                UiCommand::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    fn handle_lifecycle(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.hwnd == 0 {
            let hwnd = extract_hwnd_from_handle(frame.window_handle().ok());
            if hwnd != 0 {
                self.hwnd = hwnd;
                self.state.set_popover_hwnd(hwnd);
                win_window::apply_win11_style(hwnd, self.theme.is_dark);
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
            self.hide_now(ctx);
            return;
        }

        if !self.visible {
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.credits_open {
                self.credits_open = false;
            } else if !self.pack_search.is_empty() {
                self.pack_search.clear();
            } else if self.confirm_delete_pack_id.is_some() {
                self.confirm_delete_pack_id = None;
            } else {
                self.hide_now(ctx);
                return;
            }
        }

        let past_grace = self
            .shown_at
            .map(|t| t.elapsed() > Duration::from_millis(FOCUS_HIDE_GRACE_MS))
            .unwrap_or(false);
        let focused = ctx.input(|i| i.focused);
        if past_grace && !focused && !self.state.is_in_modal_dialog() && !self.credits_open {
            self.hide_now(ctx);
        }
    }

    fn render_top_chrome(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig, dirty: &mut bool) {
        let t = self.theme;

        // Brand bar + Test + Master Enable Switch
        ui.horizontal(|ui| {
            ui.add(
                egui::Image::new(&self.brand_tex)
                    .max_size(Vec2::splat(28.0))
                    .corner_radius(CornerRadius::same(7)),
            );
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Klickr")
                            .size(17.0)
                            .strong()
                            .color(t.text_primary),
                    );
                    pill_badge(
                        ui,
                        &format!("v{}", APP_VERSION),
                        t.text_secondary,
                        t.bg_elevated,
                        t.border,
                        true,
                    );
                });
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut enabled = cfg.is_enabled;
                if pill_switch(ui, &mut enabled, t, t.emerald, "Toggle Klickr sound") {
                    cfg.is_enabled = enabled;
                    *dirty = true;
                }

                let test_btn = egui::Button::new(
                    RichText::new("Test")
                        .size(12.0)
                        .strong()
                        .color(t.text_primary),
                )
                .fill(t.bg_elevated)
                .stroke(Stroke::new(1.0_f32, t.border))
                .corner_radius(CornerRadius::same(7))
                .min_size(Vec2::new(48.0, 24.0));
                if ui
                    .add(test_btn)
                    .on_hover_text("Play a key press + 90 ms release sample")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.state.trigger_test_sound();
                }
            });
        });

        ui.add_space(6.0);

        // Honest status banner
        self.render_status_banner(ui, cfg);

        // Optional inline warnings (hotkey collision / config save failure)
        if let Some(err) = self.state.hotkey_error() {
            ui.add_space(4.0);
            inline_notice(
                ui,
                t.amber,
                "Global hotkey conflict — hover for details",
                &err,
            );
        }
        if let Some(err) = self.state.save_error() {
            ui.add_space(4.0);
            inline_notice(
                ui,
                t.crimson,
                "Could not save settings — hover for details",
                &err,
            );
        }

        // First-launch subtle welcome tip
        if self.show_welcome_tip {
            ui.add_space(4.0);
            Frame::new()
                .fill(with_alpha(t.blue, if t.is_dark { 24 } else { 18 }))
                .stroke(Stroke::new(1.0_f32, with_alpha(t.blue, 90)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(
                                "Tip: Klickr lives in your system tray — click the icon anytime or press Ctrl+Shift+M to mute.",
                            )
                            .size(11.0)
                            .color(t.text_primary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_close_button(ui, t.text_secondary, "Dismiss tip") {
                                self.show_welcome_tip = false;
                            }
                        });
                    });
                });
        }

        ui.add_space(6.0);

        // 3-tab segmented bar
        let total_w = ui.available_width();
        Frame::new()
            .fill(t.bg_elevated)
            .stroke(Stroke::new(1.0_f32, t.border))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::same(3))
            .show(ui, |ui| {
                ui.set_min_width((total_w - 6.0).max(0.0));
                let seg_w = ((total_w - 6.0 - 4.0) / 3.0).max(40.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (tab, label) in [
                        (Tab::Play, "Play"),
                        (Tab::Feel, "Feel"),
                        (Tab::Rules, "Rules"),
                    ] {
                        let active = self.tab == tab;
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(seg_w, 26.0), Sense::click());
                        let fill = if active {
                            t.bg_card
                        } else if resp.hovered() {
                            with_alpha(t.bg_hover, 150)
                        } else {
                            Color32::TRANSPARENT
                        };
                        ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
                        if active {
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(6),
                                Stroke::new(1.0_f32, t.border_strong),
                                StrokeKind::Inside,
                            );
                        }
                        if resp.has_focus() {
                            ui.painter().rect_stroke(
                                rect.expand(1.0),
                                CornerRadius::same(7),
                                Stroke::new(1.0_f32, t.blue),
                                StrokeKind::Inside,
                            );
                        }
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(12.5),
                            if active {
                                t.text_primary
                            } else {
                                t.text_secondary
                            },
                        );
                        let has_focus = resp.has_focus();
                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                            || (has_focus
                                && ui.input(|i| {
                                    i.key_pressed(egui::Key::Enter)
                                        || i.key_pressed(egui::Key::Space)
                                }))
                        {
                            self.tab = tab;
                            if tab == Tab::Rules {
                                self.refresh_running_apps();
                                self.autostart_enabled = self.state.is_autostart_enabled();
                            }
                        }
                    }
                });
            });
    }

    fn render_status_banner(&self, ui: &mut egui::Ui, cfg: &AppConfig) {
        let t = self.theme;
        let audio_err = self.state.audio_error();
        let hook_err = self.state.hook_error();
        let status = self.state.current_status();
        let detail = self.state.status_detail();
        let device = self.state.audio_device_name();

        let (dot_color, primary, right_note, tooltip): (
            Color32,
            String,
            Option<String>,
            Option<String>,
        ) = if let Some(err) = audio_err {
            (
                t.crimson,
                "Audio output error".to_string(),
                Some("Details".to_string()),
                Some(err),
            )
        } else if let Some(err) = hook_err {
            (
                t.crimson,
                "Keyboard hook unavailable".to_string(),
                Some("Details".to_string()),
                Some(err),
            )
        } else {
            match status {
                AppStatus::MicActive => {
                    let app = non_empty_trimmed(&detail);
                    let label = if let Some(name) = app {
                        format!("Auto-muted · Mic ({})", truncate_chars(name, 16))
                    } else {
                        "Auto-muted · Mic active".to_string()
                    };
                    (
                        t.amber,
                        label,
                        None,
                        app.map(|s| format!("Microphone in use by {}", s)),
                    )
                }
                AppStatus::ExcludedApp => {
                    let app = non_empty_trimmed(&detail);
                    let label = if let Some(name) = app {
                        format!("Paused · {}", truncate_chars(name, 22))
                    } else {
                        "Paused · Excluded app".to_string()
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
                    let msg = non_empty_trimmed(&detail).unwrap_or("Error — check audio & hook");
                    (
                        t.crimson,
                        truncate_chars(msg, 30),
                        None,
                        Some(msg.to_string()),
                    )
                }
                AppStatus::Active => {
                    let dev_short = device.as_deref().map(|d| truncate_chars(d, 18));
                    (t.emerald, "Active".to_string(), dev_short, device)
                }
            }
        };

        let frame_resp = Frame::new()
            .fill(with_alpha(dot_color, if t.is_dark { 22 } else { 18 }))
            .stroke(Stroke::new(
                1.0_f32,
                with_alpha(dot_color, if t.is_dark { 72 } else { 64 }),
            ))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 3.8, dot_color);
                    ui.label(
                        RichText::new(primary)
                            .size(11.5)
                            .strong()
                            .color(t.text_primary),
                    );
                    if let Some(right) = right_note {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(right)
                                    .size(10.5)
                                    .monospace()
                                    .color(t.text_secondary),
                            );
                        });
                    }
                });
            })
            .response;

        if let Some(tip) = tooltip {
            frame_resp.on_hover_text(tip);
        }
    }

    fn render_play_tab(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        dirty: &mut bool,
    ) {
        self.render_telemetry_card(ctx, ui);
        ui.add_space(10.0);
        self.render_master_sound_card(ui, cfg, dirty);
        ui.add_space(10.0);
        self.render_pack_picker_card(ui, cfg);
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
            if s.seq != self.last_applied_telemetry_seq {
                self.last_applied_telemetry_seq = s.seq;
            }
            (intensity, active, s.active_voices)
        } else {
            (0.0, false, 0)
        };

        card_frame(ui, t, |ui| {
            ui.horizontal(|ui| {
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                let dot_color = if pulse_active {
                    mix_color(t.text_muted, t.emerald, pulse_intensity.clamp(0.25, 1.0))
                } else {
                    t.text_muted
                };
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.2, dot_color);
                section_label(ui, "LIVE TELEMETRY", t);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    pill_badge(
                        ui,
                        &format!("{}/16", voices.min(16)),
                        if voices > 0 { t.blue } else { t.text_secondary },
                        t.bg_elevated,
                        t.border,
                        true,
                    );
                });
            });

            ui.add_space(6.0);

            if let Some(s) = snap {
                let group_name = key_group_label(s.group);
                let (phase_label, phase_color) = match s.phase {
                    KeyPhase::Press => ("DOWN", t.amber),
                    KeyPhase::Release => ("UP", t.blue),
                };
                let tier_level = match s.tier {
                    VelocityTier::Soft => 1,
                    VelocityTier::Medium => 2,
                    VelocityTier::Hard => 3,
                    VelocityTier::Slam => 4,
                };
                let tier_color = match s.tier {
                    VelocityTier::Soft => t.emerald,
                    VelocityTier::Medium => t.blue,
                    VelocityTier::Hard => t.amber,
                    VelocityTier::Slam => t.crimson,
                };

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(group_name)
                                    .size(14.0)
                                    .strong()
                                    .color(t.text_primary),
                            );
                            pill_badge(
                                ui,
                                phase_label,
                                phase_color,
                                with_alpha(phase_color, 26),
                                with_alpha(phase_color, 85),
                                true,
                            );
                        });
                        ui.label(
                            RichText::new(format!(
                                "{} · {:.2}×",
                                s.tier.display_name(),
                                s.velocity_multiplier
                            ))
                            .size(11.5)
                            .color(t.text_secondary),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        paint_velocity_bars(
                            ui,
                            tier_level,
                            pulse_intensity,
                            tier_color,
                            t.bg_elevated,
                            t.border,
                        );
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Type any key to see live response")
                            .size(12.0)
                            .color(t.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        paint_velocity_bars(ui, 0, 0.0, t.blue, t.bg_elevated, t.border);
                    });
                });
            }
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
            section_label(ui, "MASTER SOUND", t);
            ui.add_space(6.0);

            // Volume row
            let mut vol_pct = (cfg.volume * 100.0).clamp(0.0, 100.0);
            ui.horizontal(|ui| {
                let muted_vol = cfg.volume <= 0.001;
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
                ui.label(
                    RichText::new("Volume")
                        .size(12.5)
                        .strong()
                        .color(t.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", vol_pct))
                            .size(11.5)
                            .monospace()
                            .color(if muted_vol { t.amber } else { t.text_secondary }),
                    );
                });
            });
            ui.spacing_mut().slider_width = ui.available_width();
            let vol_resp = ui.add(
                Slider::new(&mut vol_pct, 0.0..=100.0)
                    .show_value(false)
                    .trailing_fill(true),
            );
            if vol_resp.changed() {
                cfg.volume = (vol_pct / 100.0).clamp(0.0, 1.0);
                if cfg.volume > 0.01 {
                    self.last_nonzero_volume = cfg.volume;
                }
                *dirty = true;
            }
            if cfg.volume <= 0.001 {
                ui.label(
                    RichText::new("Output volume is 0% — raise the slider to hear keys.")
                        .size(11.0)
                        .color(t.amber),
                );
            }

            ui.add_space(6.0);

            // Tone balance row (Thock <-> Clack)
            let mut tone = cfg.tone_balance.clamp(-1.0, 1.0);
            let tone_text = if tone.abs() < 0.02 {
                "Neutral".to_string()
            } else if tone < 0.0 {
                format!("Thock {:.2}", tone)
            } else {
                format!("Clack +{:.2}", tone)
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Tone")
                        .size(12.5)
                        .strong()
                        .color(t.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tone.abs() >= 0.02
                        && ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Reset").size(10.0).color(t.text_secondary),
                                )
                                .fill(t.bg_elevated)
                                .stroke(Stroke::new(1.0_f32, t.border))
                                .corner_radius(CornerRadius::same(5)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                    {
                        tone = 0.0;
                        cfg.tone_balance = 0.0;
                        *dirty = true;
                    }
                    ui.label(
                        RichText::new(tone_text)
                            .size(11.5)
                            .monospace()
                            .color(t.text_secondary),
                    );
                });
            });
            ui.spacing_mut().slider_width = ui.available_width();
            let tone_resp = ui
                .add(
                    Slider::new(&mut tone, -1.0..=1.0)
                        .show_value(false)
                        .trailing_fill(false),
                )
                .on_hover_text("Double-click to reset to Neutral");
            if tone_resp.double_clicked() {
                cfg.tone_balance = 0.0;
                *dirty = true;
            } else if tone_resp.changed() {
                cfg.tone_balance = tone.clamp(-1.0, 1.0);
                *dirty = true;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Thock (warm)").size(10.5).color(t.text_muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("Clack (crisp)")
                            .size(10.5)
                            .color(t.text_muted),
                    );
                });
            });

            divider(ui, t);

            // Upstroke release toggle + release volume
            toggle_row(
                ui,
                &mut cfg.release_enabled,
                "Upstroke Release",
                Some("Key-up sound when the pack includes one"),
                t,
                t.blue,
                dirty,
            );
            if cfg.release_enabled {
                ui.add_space(4.0);
                let mut rel_pct = (cfg.release_volume * 100.0).clamp(0.0, 100.0);
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Release Volume")
                            .size(11.5)
                            .color(t.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.0}%", rel_pct))
                                .size(11.0)
                                .monospace()
                                .color(t.text_secondary),
                        );
                    });
                });
                ui.spacing_mut().slider_width = ui.available_width();
                let rel_resp = ui.add(
                    Slider::new(&mut rel_pct, 0.0..=100.0)
                        .show_value(false)
                        .trailing_fill(true),
                );
                if rel_resp.changed() {
                    cfg.release_volume = (rel_pct / 100.0).clamp(0.0, 1.0);
                    *dirty = true;
                }
            }
        });
    }

    fn render_pack_picker_card(&mut self, ui: &mut egui::Ui, cfg: &AppConfig) {
        let t = self.theme;
        let packs = self.state.packs_snapshot();
        let total_count = packs.len();
        let query = self.pack_search.trim().to_ascii_lowercase();

        let filtered: Vec<SoundPack> = packs
            .into_iter()
            .filter(|p| self.pack_filter.matches(p))
            .filter(|p| {
                if query.is_empty() {
                    return true;
                }
                p.name.to_ascii_lowercase().contains(&query)
                    || p.pack_type.to_ascii_lowercase().contains(&query)
                    || p.author.to_ascii_lowercase().contains(&query)
                    || p.id.to_ascii_lowercase().contains(&query)
            })
            .collect();

        let filtered_count = filtered.len();
        let mut do_import = false;
        let mut select_id: Option<String> = None;
        let mut preview_pack: Option<SoundPack> = None;
        let mut delete_id: Option<String> = None;

        card_frame(ui, t, |ui| {
            ui.horizontal(|ui| {
                section_label(ui, "SOUND PACKS", t);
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
                    t.border,
                    true,
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let import_btn = egui::Button::new(
                        RichText::new("+ Import…").size(11.5).strong().color(t.blue),
                    )
                    .fill(with_alpha(t.blue, if t.is_dark { 24 } else { 18 }))
                    .stroke(Stroke::new(1.0_f32, with_alpha(t.blue, 95)))
                    .corner_radius(CornerRadius::same(7))
                    .min_size(Vec2::new(68.0, 22.0));
                    if ui
                        .add(import_btn)
                        .on_hover_text("Import a custom Schema v2 sound pack folder")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        do_import = true;
                    }
                });
            });

            if let Some(fb) = self.import_feedback.clone() {
                ui.add_space(4.0);
                let accent = if fb.is_error { t.crimson } else { t.emerald };
                Frame::new()
                    .fill(with_alpha(accent, 22))
                    .stroke(Stroke::new(1.0_f32, with_alpha(accent, 90)))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&fb.message).size(11.0).color(if fb.is_error {
                                accent
                            } else {
                                t.text_primary
                            }));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_close_button(ui, t.text_secondary, "Dismiss message") {
                                    self.import_feedback = None;
                                }
                            });
                        });
                    });
            }

            ui.add_space(6.0);

            // Search box with optional clear button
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
                        .hint_text("Search packs…")
                        .margin(Margin::symmetric(8, 5)),
                );
                if !self.pack_search.is_empty()
                    && icon_close_button(ui, t.text_secondary, "Clear search")
                {
                    self.pack_search.clear();
                }
            });

            ui.add_space(5.0);

            // Category chips
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for filter in PackFilter::ALL {
                    let active = self.pack_filter == filter;
                    let chip_btn = egui::Button::new(
                        RichText::new(filter.label())
                            .size(11.0)
                            .strong()
                            .color(if active { t.blue } else { t.text_secondary }),
                    )
                    .fill(if active {
                        with_alpha(t.blue, if t.is_dark { 30 } else { 22 })
                    } else {
                        t.bg_elevated
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active {
                            with_alpha(t.blue, 140)
                        } else {
                            t.border
                        },
                    ))
                    .corner_radius(CornerRadius::same(12))
                    .min_size(Vec2::new(0.0, 21.0));
                    if ui
                        .add(chip_btn)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.pack_filter = filter;
                    }
                }
            });

            ui.add_space(6.0);

            if filtered.is_empty() {
                Frame::new()
                    .fill(t.bg_input)
                    .stroke(Stroke::new(1.0_f32, t.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 14))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let msg = if self.pack_filter == PackFilter::Custom && query.is_empty()
                            {
                                "No custom packs installed yet."
                            } else {
                                "No matching sound packs."
                            };
                            ui.label(RichText::new(msg).size(12.0).color(t.text_secondary));
                            if !self.pack_search.is_empty() || self.pack_filter != PackFilter::All {
                                ui.add_space(4.0);
                                if ui
                                    .button(RichText::new("Clear filter").size(11.0))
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
                    let is_confirming_delete =
                        self.confirm_delete_pack_id.as_deref() == Some(pack.id.as_str());
                    let badge_color = t.pack_type_color(&pack.pack_type);

                    let row_fill = if is_selected {
                        with_alpha(t.blue, if t.is_dark { 26 } else { 18 })
                    } else {
                        t.bg_input
                    };
                    let row_stroke = Stroke::new(
                        1.0_f32,
                        if is_selected {
                            with_alpha(t.blue, 175)
                        } else {
                            t.border
                        },
                    );

                    Frame::new()
                        .fill(row_fill)
                        .stroke(row_stroke)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(9, 7))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                // Left clickable select region
                                let info_w = (ui.available_width()
                                    - if pack.is_custom {
                                        if is_confirming_delete {
                                            98.0
                                        } else {
                                            56.0
                                        }
                                    } else {
                                        30.0
                                    })
                                .max(120.0);
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::new(info_w, 34.0), Sense::click());
                                if resp.hovered() && !is_selected {
                                    ui.painter().rect_filled(
                                        rect.expand2(Vec2::new(4.0, 2.0)),
                                        CornerRadius::same(6),
                                        with_alpha(t.bg_hover, 75),
                                    );
                                }

                                // Top line: checkmark (if selected) + pack name
                                let mut name_x = rect.left();
                                if is_selected {
                                    paint_checkmark(
                                        ui.painter(),
                                        Pos2::new(name_x + 6.0, rect.top() + 9.0),
                                        11.0,
                                        t.blue,
                                    );
                                    name_x += 17.0;
                                }
                                let max_name_chars = if is_selected { 22 } else { 24 };
                                ui.painter().text(
                                    Pos2::new(name_x, rect.top() + 9.0),
                                    Align2::LEFT_CENTER,
                                    truncate_chars(&pack.name, max_name_chars),
                                    egui::FontId::proportional(12.5),
                                    t.text_primary,
                                );

                                // Bottom line: type badge + release indicator + custom tag
                                let meta_y = rect.top() + 26.0;
                                let mut cursor_x = rect.left();
                                let badge_w = paint_mini_pill(
                                    ui.painter(),
                                    Pos2::new(cursor_x, meta_y),
                                    &pack.pack_type,
                                    badge_color,
                                    with_alpha(badge_color, 26),
                                    with_alpha(badge_color, 95),
                                );
                                cursor_x += badge_w + 5.0;

                                if pack.has_release_sounds() {
                                    let rel_rect = Rect::from_center_size(
                                        Pos2::new(cursor_x + 11.0, meta_y),
                                        Vec2::new(22.0, 14.0),
                                    );
                                    ui.painter().rect_filled(
                                        rel_rect,
                                        CornerRadius::same(4),
                                        t.bg_elevated,
                                    );
                                    ui.painter().rect_stroke(
                                        rel_rect,
                                        CornerRadius::same(4),
                                        Stroke::new(1.0_f32, t.border),
                                        StrokeKind::Inside,
                                    );
                                    paint_up_down_arrows(
                                        ui.painter(),
                                        rel_rect.center(),
                                        t.text_secondary,
                                    );
                                    cursor_x += 27.0;
                                } else {
                                    ui.painter().text(
                                        Pos2::new(cursor_x, meta_y),
                                        Align2::LEFT_CENTER,
                                        "Press only",
                                        egui::FontId::proportional(10.0),
                                        t.text_muted,
                                    );
                                    cursor_x += 54.0;
                                }

                                if pack.is_custom {
                                    paint_mini_pill(
                                        ui.painter(),
                                        Pos2::new(cursor_x, meta_y),
                                        "Custom",
                                        t.text_secondary,
                                        t.bg_elevated,
                                        t.border,
                                    );
                                }

                                let tip = if pack.has_release_sounds() {
                                    format!(
                                        "{} ({})\nIncludes press & upstroke release samples",
                                        pack.name, pack.pack_type
                                    )
                                } else {
                                    format!(
                                        "{} ({})\nPress-only pack (silent key-up)",
                                        pack.name, pack.pack_type
                                    )
                                };
                                if resp
                                    .on_hover_text(tip)
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    select_id = Some(pack.id.clone());
                                }

                                // Right action buttons
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;

                                    if pack.is_custom {
                                        if is_confirming_delete {
                                            let yes_btn = egui::Button::new(
                                                RichText::new("Delete")
                                                    .size(10.5)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(t.crimson)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(6))
                                            .min_size(Vec2::new(42.0, 22.0));
                                            if ui
                                                .add(yes_btn)
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                delete_id = Some(pack.id.clone());
                                            }
                                            if icon_close_button(
                                                ui,
                                                t.text_secondary,
                                                "Cancel delete",
                                            ) {
                                                self.confirm_delete_pack_id = None;
                                            }
                                        } else if trash_icon_button(ui, t) {
                                            self.confirm_delete_pack_id = Some(pack.id.clone());
                                        }
                                    }

                                    if preview_icon_button(ui, t) {
                                        preview_pack = Some(pack.clone());
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        });

        if do_import {
            self.import_pack_dialog();
        }
        if let Some(id) = select_id {
            self.confirm_delete_pack_id = None;
            self.state.select_pack(&id);
        }
        if let Some(pack) = preview_pack {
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

            let total_w = ui.available_width();
            Frame::new()
                .fill(t.bg_elevated)
                .stroke(Stroke::new(1.0_f32, t.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    let seg_w = ((total_w - 6.0 - 2.0) / 2.0).max(80.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (mode, label) in [
                            (VelocityMode::Cadence, "Adaptive Cadence"),
                            (VelocityMode::Fixed, "Fixed Medium"),
                        ] {
                            let active = cfg.velocity_mode == mode;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(seg_w, 27.0), Sense::click());
                            let fill = if active {
                                t.bg_card
                            } else if resp.hovered() {
                                with_alpha(t.bg_hover, 150)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
                            if active {
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(6),
                                    Stroke::new(1.0_f32, t.border_strong),
                                    StrokeKind::Inside,
                                );
                            }
                            ui.painter().text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                label,
                                egui::FontId::proportional(12.0),
                                if active {
                                    t.text_primary
                                } else {
                                    t.text_secondary
                                },
                            );
                            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                cfg.velocity_mode = mode;
                                *dirty = true;
                            }
                        }
                    });
                });

            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Windows laptops rarely expose an ~800 Hz chassis accelerometer to apps (unlike Apple Silicon MacBooks), so Adaptive Cadence estimates strike force from typing rhythm and key mass.",
                )
                .size(11.0)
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
                    ui.label(RichText::new("Sensitivity").size(12.5).strong().color(
                        if cadence_on {
                            t.text_primary
                        } else {
                            t.text_muted
                        },
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.2}×", sens))
                                .size(11.5)
                                .monospace()
                                .color(if cadence_on {
                                    t.text_secondary
                                } else {
                                    t.text_muted
                                }),
                        );
                    });
                });
                ui.spacing_mut().slider_width = ui.available_width();
                let resp = ui.add(
                    Slider::new(&mut sens, 0.4..=2.0)
                        .show_value(false)
                        .trailing_fill(true),
                );
                if resp.changed() {
                    cfg.sensitivity = sens.clamp(0.4, 2.0);
                    *dirty = true;
                }
            });
            if !cadence_on {
                ui.label(
                    RichText::new("Switch to Adaptive Cadence to tune sensitivity.")
                        .size(10.5)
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
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Stereo Width")
                            .size(11.5)
                            .color(t.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.0}%", width_pct))
                                .size(11.0)
                                .monospace()
                                .color(t.text_secondary),
                        );
                    });
                });
                ui.spacing_mut().slider_width = ui.available_width();
                if ui
                    .add(
                        Slider::new(&mut width_pct, 0.0..=100.0)
                            .show_value(false)
                            .trailing_fill(true),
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

            // Room reverb (0%..=25%)
            let mut reverb_pct = (cfg.reverb_mix * 100.0).clamp(0.0, 25.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Room Reverb")
                        .size(12.5)
                        .strong()
                        .color(t.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(if reverb_pct < 0.5 {
                            "Dry".to_string()
                        } else {
                            format!("{:.0}%", reverb_pct)
                        })
                        .size(11.5)
                        .monospace()
                        .color(t.text_secondary),
                    );
                });
            });
            ui.label(
                RichText::new("Subtle stereo desk ambience tail (0% = dry)")
                    .size(10.5)
                    .color(t.text_muted),
            );
            ui.spacing_mut().slider_width = ui.available_width();
            if ui
                .add(
                    Slider::new(&mut reverb_pct, 0.0..=25.0)
                        .show_value(false)
                        .trailing_fill(true),
                )
                .changed()
            {
                cfg.reverb_mix = (reverb_pct / 100.0).clamp(0.0, 0.25);
                *dirty = true;
            }

            divider(ui, t);

            toggle_row(
                ui,
                &mut cfg.play_modifier_keys,
                "Play Modifier Keys",
                Some("Shift, Ctrl, Alt, Win, Caps Lock"),
                t,
                t.blue,
                dirty,
            );
            ui.add_space(4.0);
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

            divider(ui, t);

            let mut hotkey_on = cfg.hotkey_enabled;
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        RichText::new("Global Mute Hotkey")
                            .size(12.5)
                            .strong()
                            .color(t.text_primary),
                    );
                    ui.label(
                        RichText::new("Ctrl+Shift+M toggles sound anywhere")
                            .size(10.5)
                            .color(t.text_muted),
                    );
                });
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
                inline_notice(
                    ui,
                    t.amber,
                    "Ctrl+Shift+M unavailable — hover for details",
                    &err,
                );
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
                let combo_resp = ComboBox::from_id_salt("running_apps_picker")
                    .selected_text(RichText::new("+ Add App").size(11.5).color(t.text_primary))
                    .width(156.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .button(RichText::new("Refresh running apps").size(11.0))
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
                                let display = if app.title.trim().is_empty() {
                                    app.exe_name.clone()
                                } else {
                                    format!("{} — {}", app.exe_name, truncate_chars(&app.title, 20))
                                };
                                let resp = ui.add_enabled(
                                    !already,
                                    egui::Button::new(RichText::new(display).size(11.0))
                                        .frame(false),
                                );
                                if resp.clicked() {
                                    add_exe = Some(app.exe_name.clone());
                                }
                            }
                        }
                    });
                if combo_resp.response.clicked() {
                    do_refresh_apps = true;
                }

                let browse_btn = egui::Button::new(
                    RichText::new("Browse .exe…")
                        .size(11.5)
                        .color(t.text_primary),
                )
                .fill(t.bg_elevated)
                .stroke(Stroke::new(1.0_f32, t.border))
                .corner_radius(CornerRadius::same(7));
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
                    RichText::new("No excluded apps yet.")
                        .size(11.0)
                        .color(t.text_muted),
                );
            } else {
                let mut remove_idx: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                    for (idx, exe) in cfg.excluded_exes.iter().enumerate() {
                        Frame::new()
                            .fill(t.bg_elevated)
                            .stroke(Stroke::new(1.0_f32, t.border))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.label(
                                        RichText::new(exe)
                                            .size(11.0)
                                            .monospace()
                                            .color(t.text_primary),
                                    );
                                    if icon_close_button(
                                        ui,
                                        t.text_secondary,
                                        &format!("Remove {}", exe),
                                    ) {
                                        remove_idx = Some(idx);
                                    }
                                });
                            });
                    }
                });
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
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        RichText::new("Launch at Login")
                            .size(12.5)
                            .strong()
                            .color(t.text_primary),
                    );
                    ui.label(
                        RichText::new("Start silently in the system tray on sign-in")
                            .size(10.5)
                            .color(t.text_muted),
                    );
                });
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
                inline_notice(
                    ui,
                    t.crimson,
                    "Startup setting failed — hover for details",
                    err,
                );
            }
        });

        ui.add_space(10.0);

        // Privacy & Credits card
        card_frame(ui, t, |ui| {
            ui.horizontal(|ui| {
                let (shield_rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                paint_shield(ui.painter(), shield_rect.center(), 8.5, t.emerald);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        RichText::new("Zero Keystroke Logging")
                            .size(12.5)
                            .strong()
                            .color(t.emerald),
                    );
                    ui.label(
                        RichText::new(
                            "100% local & offline. No characters, passwords, or audio ever leave your PC.",
                        )
                        .size(10.5)
                        .color(t.text_secondary),
                    );
                });
            });

            divider(ui, t);

            ui.horizontal(|ui| {
                pill_badge(
                    ui,
                    &format!("Klickr v{}", APP_VERSION),
                    t.text_secondary,
                    t.bg_elevated,
                    t.border,
                    true,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Licenses & Credits…")
                                    .size(11.0)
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

            ui.add_space(6.0);

            let btn_w = ((ui.available_width() - 12.0) / 3.0).max(72.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui
                    .add(
                        egui::Button::new(RichText::new("Open Config").size(11.0))
                            .fill(t.bg_elevated)
                            .stroke(Stroke::new(1.0_f32, t.border))
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(btn_w, 27.0)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    open_config_file();
                }

                if ui
                    .add(
                        egui::Button::new(RichText::new("Open Packs").size(11.0))
                            .fill(t.bg_elevated)
                            .stroke(Stroke::new(1.0_f32, t.border))
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(btn_w, 27.0)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    open_custom_packs_folder();
                }

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Quit Klickr")
                                .size(11.0)
                                .strong()
                                .color(t.crimson),
                        )
                        .fill(with_alpha(t.crimson, if t.is_dark { 22 } else { 14 }))
                        .stroke(Stroke::new(1.0_f32, with_alpha(t.crimson, 95)))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(Vec2::new(btn_w, 27.0)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            });
        });
    }

    fn render_credits_modal(&mut self, ctx: &egui::Context) {
        let t = self.theme;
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
        egui::Window::new("Licenses & Credits")
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(330.0, 420.0))
            .frame(
                Frame::new()
                    .fill(t.bg_card)
                    .stroke(Stroke::new(1.0_f32, t.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14)),
            )
            .show(ctx, |ui| {
                ScrollArea::vertical()
                    .id_salt("credits_scroll")
                    .max_height(328.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("Klickr v{}", APP_VERSION))
                                .size(14.0)
                                .strong()
                                .color(t.text_primary),
                        );
                        ui.label(
                            RichText::new(
                                "MIT License — Velocity-sensitive mechanical keyboard acoustics with zero keystroke logging.",
                            )
                            .size(11.0)
                            .color(t.text_secondary),
                        );
                        if ui
                            .link(RichText::new("github.com/SanjeevAryanUni/klickr").size(11.0))
                            .clicked()
                        {
                            ctx.open_url(OpenUrl::new_tab(REPO_URL));
                        }

                        divider(ui, t);

                        ui.label(
                            RichText::new("Mechanical & Electrostatic Switch Packs (13)")
                                .size(12.0)
                                .strong()
                                .color(t.text_primary),
                        );
                        ui.label(
                            RichText::new(
                                "Sourced from tplai/kbsim — Copyright © Thomas Lai, MIT License. Normalized to 44.1 kHz stereo 16-bit PCM with zero clipped samples.",
                            )
                            .size(11.0)
                            .color(t.text_secondary),
                        );
                        if ui
                            .link(RichText::new("github.com/tplai/kbsim").size(11.0))
                            .clicked()
                        {
                            ctx.open_url(OpenUrl::new_tab(KBSIM_URL));
                        }

                        divider(ui, t);

                        ui.label(
                            RichText::new("1960s Typewriter Pack")
                                .size(12.0)
                                .strong()
                                .color(t.text_primary),
                        );
                        ui.label(
                            RichText::new(
                                "OLD_Typewriter_ALL.wav by Spring_Tide (Freesound #259498), adapted via tomdrops/neo-typewriter-sounds — CC0 1.0 Universal. Release sounds omitted honestly (upstream tracks are silent).",
                            )
                            .size(11.0)
                            .color(t.text_secondary),
                        );
                        if ui
                            .link(RichText::new("freesound.org/s/259498/").size(11.0))
                            .clicked()
                        {
                            ctx.open_url(OpenUrl::new_tab(TYPEWRITER_URL));
                        }

                        divider(ui, t);

                        ui.label(
                            RichText::new("Open-Source Rust Crates")
                                .size(12.0)
                                .strong()
                                .color(t.text_primary),
                        );
                        ui.label(
                            RichText::new(
                                "• eframe / egui (MIT OR Apache-2.0)\n\
                                 • cpal (Apache-2.0)\n\
                                 • hound (Apache-2.0)\n\
                                 • rfd (MIT)\n\
                                 • serde / serde_json (MIT OR Apache-2.0)\n\
                                 • windows-sys (MIT OR Apache-2.0)\n\
                                 • raw-window-handle (MIT OR Apache-2.0 OR Zlib)\n\
                                 • winresource (MIT)",
                            )
                            .size(11.0)
                            .color(t.text_secondary),
                        );
                    });

                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Close").size(12.0).strong())
                                .fill(t.bg_elevated)
                                .stroke(Stroke::new(1.0_f32, t.border))
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(72.0, 26.0)),
                        )
                        .clicked()
                    {
                        close_clicked = true;
                    }
                });
            });

        if close_clicked {
            keep_open = false;
        }
        self.credits_open = keep_open;
    }

    fn import_pack_dialog(&mut self) {
        let _guard = ModalGuard::enter(&self.state);
        let picked = rfd::FileDialog::new()
            .set_title("Select Schema v2 Sound Pack Folder")
            .pick_folder();
        drop(_guard);

        let Some(folder) = picked else {
            return;
        };

        match import_custom_pack(&folder) {
            Ok(pack) => {
                let pack_id = pack.id.clone();
                let pack_name = pack.name.clone();
                self.state.reload_packs();
                self.state.select_pack(&pack_id);
                self.import_feedback = Some(ImportFeedback {
                    is_error: false,
                    message: format!("Imported \"{}\".", pack_name),
                    created_at: Instant::now(),
                });
            }
            Err(err) => {
                self.import_feedback = Some(ImportFeedback {
                    is_error: true,
                    message: format!("Import failed: {}", err),
                    created_at: Instant::now(),
                });
            }
        }
    }

    fn delete_pack_and_reload(&mut self, pack_id: &str, selected_id: &str) {
        self.confirm_delete_pack_id = None;
        match delete_custom_pack(pack_id) {
            Ok(()) => {
                let remaining = self.state.reload_packs();
                if selected_id == pack_id {
                    if let Some(first) = remaining.first() {
                        self.state.select_pack(&first.id);
                    }
                }
                self.import_feedback = Some(ImportFeedback {
                    is_error: false,
                    message: format!("Removed custom pack \"{}\".", pack_id),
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

    fn browse_exe_dialog(&self) -> Option<String> {
        let _guard = ModalGuard::enter(&self.state);
        let picked = rfd::FileDialog::new()
            .set_title("Exclude Application Executable")
            .add_filter("Executables", &["exe"])
            .pick_file();
        drop(_guard);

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
        self.handle_lifecycle(ctx, frame);

        let t = self.theme;
        let mut cfg = self.state.config_snapshot();
        let mut dirty = false;
        let mut hotkey_changed: Option<bool> = None;

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(t.bg_base)
                    .stroke(Stroke::new(1.0_f32, t.border))
                    .inner_margin(Margin::same(12)),
            )
            .show(ctx, |ui| {
                self.render_top_chrome(ui, &mut cfg, &mut dirty);
                ui.add_space(8.0);

                ScrollArea::vertical()
                    .id_salt("popover_tab_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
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

        if let Some(on) = hotkey_changed {
            cfg.hotkey_enabled = on;
            dirty = true;
        }
        if dirty {
            self.state.update_config(cfg);
        }
        if hotkey_changed.is_some() {
            self.state.notify_hotkey_setting_changed();
        }

        if self.credits_open {
            self.render_credits_modal(ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.hwnd != 0 {
            win_window::hide_popover(self.hwnd);
        }
    }
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    if let Ok(segoe_bytes) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe_ui".to_owned(),
            Arc::new(FontData::from_owned(segoe_bytes)),
        );
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "segoe_ui".to_owned());
        }
    }

    if let Ok(consolas_bytes) = std::fs::read("C:\\Windows\\Fonts\\consola.ttf") {
        fonts.font_data.insert(
            "consolas".to_owned(),
            Arc::new(FontData::from_owned(consolas_bytes)),
        );
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.insert(0, "consolas".to_owned());
        }
    }

    ctx.set_fonts(fonts);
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
    Frame::new()
        .fill(theme.bg_card)
        .stroke(Stroke::new(1.0_f32, theme.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, add_contents);
}

fn section_label(ui: &mut egui::Ui, label: &str, theme: Theme) {
    ui.label(
        RichText::new(label)
            .size(10.0)
            .strong()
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
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            let mut rt = RichText::new(text).size(10.0).color(fg);
            if mono {
                rt = rt.monospace();
            }
            ui.label(rt);
        });
}

fn inline_notice(ui: &mut egui::Ui, accent: Color32, text: &str, tooltip: &str) {
    Frame::new()
        .fill(with_alpha(accent, 22))
        .stroke(Stroke::new(1.0_f32, with_alpha(accent, 85)))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(text).size(10.5).color(accent));
        })
        .response
        .on_hover_text(tooltip);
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
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(
                RichText::new(title)
                    .size(12.5)
                    .strong()
                    .color(theme.text_primary),
            );
            if let Some(sub) = subtitle {
                ui.label(RichText::new(sub).size(10.5).color(theme.text_muted));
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
    let size = Vec2::new(38.0, 21.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let activated = resp.clicked()
        || (resp.has_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space)));
    if activated {
        *on = !*on;
    }

    let track_fill = if *on {
        accent
    } else if resp.hovered() {
        theme.bg_hover
    } else {
        theme.bg_elevated
    };
    let track_stroke = if *on {
        Stroke::new(1.0_f32, with_alpha(accent, 220))
    } else {
        Stroke::new(1.0_f32, theme.border_strong)
    };

    let radius = CornerRadius::same(11);
    ui.painter().rect_filled(rect, radius, track_fill);
    ui.painter()
        .rect_stroke(rect, radius, track_stroke, StrokeKind::Inside);

    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(12),
            Stroke::new(1.0_f32, theme.blue),
            StrokeKind::Inside,
        );
    }

    let knob_r = 7.5;
    let knob_x = if *on {
        rect.right() - knob_r - 3.0
    } else {
        rect.left() + knob_r + 3.0
    };
    let knob_color = if *on {
        Color32::WHITE
    } else {
        theme.text_secondary
    };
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
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), theme.bg_hover);
    }
    let c = rect.center();
    let color = if muted {
        theme.amber
    } else {
        theme.text_secondary
    };
    // Speaker body + cone
    let cone = vec![
        Pos2::new(c.x - 5.5, c.y - 2.5),
        Pos2::new(c.x - 2.5, c.y - 2.5),
        Pos2::new(c.x + 1.5, c.y - 5.5),
        Pos2::new(c.x + 1.5, c.y + 5.5),
        Pos2::new(c.x - 2.5, c.y + 2.5),
        Pos2::new(c.x - 5.5, c.y + 2.5),
    ];
    ui.painter()
        .add(Shape::convex_polygon(cone, color, Stroke::NONE));
    if muted {
        let s = Stroke::new(1.5_f32, color);
        ui.painter().line_segment(
            [
                Pos2::new(c.x + 3.5, c.y - 2.5),
                Pos2::new(c.x + 7.5, c.y + 2.5),
            ],
            s,
        );
        ui.painter().line_segment(
            [
                Pos2::new(c.x + 7.5, c.y - 2.5),
                Pos2::new(c.x + 3.5, c.y + 2.5),
            ],
            s,
        );
    } else {
        let s = Stroke::new(1.3_f32, color);
        ui.painter().line_segment(
            [
                Pos2::new(c.x + 4.0, c.y - 2.8),
                Pos2::new(c.x + 4.0, c.y + 2.8),
            ],
            s,
        );
        ui.painter().line_segment(
            [
                Pos2::new(c.x + 6.5, c.y - 4.4),
                Pos2::new(c.x + 6.5, c.y + 4.4),
            ],
            s,
        );
    }
    resp.on_hover_text(if muted {
        "Restore volume"
    } else {
        "Mute volume"
    })
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}

fn preview_icon_button(ui: &mut egui::Ui, theme: Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let bg = if resp.hovered() {
        with_alpha(theme.blue, 36)
    } else {
        theme.bg_elevated
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(
            1.0_f32,
            if resp.hovered() {
                theme.blue
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    let c = rect.center();
    let tri = vec![
        Pos2::new(c.x - 2.8, c.y - 4.5),
        Pos2::new(c.x + 4.2, c.y),
        Pos2::new(c.x - 2.8, c.y + 4.5),
    ];
    ui.painter().add(Shape::convex_polygon(
        tri,
        if resp.hovered() {
            theme.blue
        } else {
            theme.text_primary
        },
        Stroke::NONE,
    ));
    resp.on_hover_text("Preview pack")
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

fn trash_icon_button(ui: &mut egui::Ui, theme: Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let bg = if resp.hovered() {
        with_alpha(theme.crimson, 34)
    } else {
        theme.bg_elevated
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(
            1.0_f32,
            if resp.hovered() {
                theme.crimson
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    let c = rect.center();
    let color = if resp.hovered() {
        theme.crimson
    } else {
        theme.text_secondary
    };
    let s = Stroke::new(1.25_f32, color);
    // Lid + handle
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
    // Can body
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
    resp.on_hover_text("Remove custom pack")
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

fn icon_close_button(ui: &mut egui::Ui, color: Color32, tooltip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
    let c = rect.center();
    let stroke_color = if resp.hovered() {
        color.gamma_multiply(1.2)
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
    resp.on_hover_text(tooltip)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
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

fn paint_shield(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let pts = vec![
        Pos2::new(center.x, center.y - r),
        Pos2::new(center.x + r * 0.78, center.y - r * 0.58),
        Pos2::new(center.x + r * 0.65, center.y + r * 0.25),
        Pos2::new(center.x, center.y + r),
        Pos2::new(center.x - r * 0.65, center.y + r * 0.25),
        Pos2::new(center.x - r * 0.78, center.y - r * 0.58),
    ];
    painter.add(Shape::convex_polygon(
        pts,
        with_alpha(color, 36),
        Stroke::new(1.3_f32, color),
    ));
    paint_checkmark(
        painter,
        Pos2::new(center.x, center.y + 0.5),
        r * 0.95,
        color,
    );
}

fn paint_mini_pill(
    painter: &egui::Painter,
    left_center: Pos2,
    text: &str,
    fg: Color32,
    bg: Color32,
    border: Color32,
) -> f32 {
    let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(9.5), fg);
    let w = galley.size().x + 10.0;
    let h = 14.0;
    let rect = Rect::from_min_size(
        Pos2::new(left_center.x, left_center.y - h * 0.5),
        Vec2::new(w, h),
    );
    painter.rect_filled(rect, CornerRadius::same(4), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    painter.galley(
        Pos2::new(rect.left() + 5.0, rect.center().y - galley.size().y * 0.5),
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
    let total = Vec2::new(38.0, 26.0);
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    let heights = [8.0_f32, 13.0, 18.0, 23.0];
    let bar_w = 6.5;
    let gap = 3.5;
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
                (0.35 + 0.65 * intensity).clamp(0.0, 1.0),
            )
        } else if idx < active_level {
            with_alpha(active_color, 55)
        } else {
            idle_fill
        };
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(2), fill);
        ui.painter().rect_stroke(
            bar_rect,
            CornerRadius::same(2),
            Stroke::new(
                1.0_f32,
                if lit {
                    with_alpha(active_color, 180)
                } else {
                    border
                },
            ),
            StrokeKind::Inside,
        );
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

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let collected: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{}…", collected)
    } else {
        collected
    }
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn mix_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let k = t.clamp(0.0, 1.0);
    let inv = 1.0 - k;
    Color32::from_rgb(
        (a.r() as f32 * inv + b.r() as f32 * k).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * k).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * k).round() as u8,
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
            ] {
                let ratio = contrast_ratio(theme.text_primary, bg);
                assert!(
                    ratio >= 4.5,
                    "{name}.{surface} contrast ratio {ratio:.2} < 4.5"
                );
            }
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
        };
        assert!(PackFilter::Clicky.matches(&modern_clicky));
        assert!(!PackFilter::Vintage.matches(&modern_clicky));
    }
}
