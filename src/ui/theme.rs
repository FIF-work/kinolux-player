//! Kinolux Player — Adaptive Dark / Light / System minimalist cinema palette, theme, and reusable rows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Visuals,
};

use crate::config::ThemeMode;

pub const CANVAS_BLACK: Color32 = Color32::from_rgb(0, 0, 0);
pub const STATUS_OK: Color32 = Color32::from_rgb(82, 196, 126);
pub const AMBER: Color32 = Color32::from_rgb(220, 172, 82);
/// Deep crimson danger fill (#B83B44) achieving 5.60:1 contrast with white text.
pub const DANGER: Color32 = Color32::from_rgb(184, 59, 68);

pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 10.0;
pub const RADIUS_LG: f32 = 14.0;
pub const DRAWER_WIDTH: f32 = 324.0;

/// Optional registered bold font family (backed by `msyhbd.ttc` on Windows when available).
pub const FONT_FAMILY_BOLD: &str = "bold";

/// Threshold below which slider rows stack into two lines (label + value above full-width slider).
const SLIDER_STACK_WIDTH: f32 = 236.0;

static ACTIVE_DARK: AtomicBool = AtomicBool::new(true);

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub studio_bg: Color32,
    pub drawer_bg: Color32,
    pub drawer_overlay_bg: Color32,
    pub dock_bg: Color32,
    pub topbar_bg: Color32,
    pub card_bg: Color32,
    pub card_border: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    pub surface_active: Color32,
    pub hairline: Color32,
    pub hairline_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_fg: Color32,
    pub accent_soft: Color32,
    pub status_ok: Color32,
    pub status_amber: Color32,
    pub status_danger: Color32,
    pub danger_bg: Color32,
    pub danger_fg: Color32,
    pub toggle_off_bg: Color32,
    pub toggle_off_knob: Color32,
    pub toggle_on_knob: Color32,
    pub seek_rail: Color32,
    pub slider_fill: Color32,
    pub slider_knob: Color32,
    pub play_hover: Color32,
    pub thumb_active_bg: Color32,
    pub shadow_soft: Color32,
    pub extreme_bg: Color32,
    pub selection_bg: Color32,
    pub focus_ring: Color32,
    pub modal_bg: Color32,
    pub hud_bg: Color32,
    pub hud_opaque_bg: Color32,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            studio_bg: Color32::from_rgb(11, 12, 15),
            drawer_bg: Color32::from_rgb(13, 14, 18),
            // Unified unmultiplied alpha across both themes to avoid premultiplied interpolation drift.
            drawer_overlay_bg: Color32::from_rgba_unmultiplied(13, 14, 18, 226),
            dock_bg: Color32::from_rgba_unmultiplied(12, 14, 18, 178),
            topbar_bg: Color32::from_rgba_unmultiplied(12, 14, 18, 168),
            card_bg: Color32::from_rgb(20, 23, 29),
            card_border: Color32::TRANSPARENT,
            surface: Color32::from_rgb(28, 32, 40),
            surface_hover: Color32::from_rgb(38, 42, 52),
            surface_active: Color32::from_rgb(48, 53, 64),
            // Solid subtle dark shades prevent egui gamma-lifting from turning hairlines into bright lines.
            hairline: Color32::from_rgb(32, 36, 45),
            hairline_strong: Color32::from_rgb(48, 54, 66),
            text_primary: Color32::from_rgb(222, 226, 234),
            text_secondary: Color32::from_rgb(156, 163, 176),
            // #8A93A6 — >= 5.29:1 on surface and >= 5.82:1 on card_bg (WCAG AA).
            text_muted: Color32::from_rgb(138, 147, 166),
            accent: Color32::from_rgb(220, 226, 236),
            accent_fg: Color32::from_rgb(14, 15, 19),
            accent_soft: Color32::from_rgb(34, 39, 50),
            // Semantic status colors (all >= 5.30:1 on dark surface/card).
            status_ok: Color32::from_rgb(82, 196, 126),
            status_amber: Color32::from_rgb(220, 172, 82),
            status_danger: Color32::from_rgb(232, 108, 114),
            // #B83B44 + #FFFFFF = 5.60:1 WCAG AA.
            danger_bg: Color32::from_rgb(184, 59, 68),
            danger_fg: Color32::from_rgb(255, 255, 255),
            toggle_off_bg: Color32::from_rgb(44, 49, 60),
            toggle_off_knob: Color32::from_rgb(164, 170, 182),
            toggle_on_knob: Color32::from_rgb(14, 16, 20),
            seek_rail: Color32::from_rgb(48, 53, 66),
            slider_fill: Color32::from_rgb(220, 226, 236),
            slider_knob: Color32::from_rgb(238, 242, 248),
            play_hover: Color32::from_rgb(248, 250, 252),
            thumb_active_bg: Color32::from_rgb(56, 61, 74),
            shadow_soft: Color32::from_rgba_unmultiplied(0, 0, 0, 96),
            extreme_bg: CANVAS_BLACK,
            selection_bg: Color32::from_rgba_unmultiplied(220, 226, 236, 175),
            focus_ring: Color32::from_rgba_unmultiplied(220, 226, 236, 170),
            modal_bg: Color32::from_rgb(18, 20, 25),
            hud_bg: Color32::from_rgba_unmultiplied(12, 13, 17, 234),
            hud_opaque_bg: Color32::from_rgb(14, 16, 21),
        }
    }

    pub fn light() -> Self {
        // Refined calm studio daylight theme: soft surfaces, zero harsh borders, AA contrast everywhere.
        Self {
            is_dark: false,
            studio_bg: Color32::from_rgb(242, 244, 248),
            drawer_bg: Color32::from_rgb(246, 247, 250),
            drawer_overlay_bg: Color32::from_rgba_unmultiplied(246, 247, 250, 236),
            dock_bg: Color32::from_rgba_unmultiplied(248, 249, 252, 238),
            topbar_bg: Color32::from_rgba_unmultiplied(242, 244, 248, 228),
            card_bg: Color32::from_rgb(255, 255, 255),
            card_border: Color32::from_rgba_unmultiplied(20, 30, 48, 12),
            surface: Color32::from_rgb(235, 238, 243),
            surface_hover: Color32::from_rgb(225, 230, 238),
            surface_active: Color32::from_rgb(214, 220, 230),
            hairline: Color32::from_rgba_unmultiplied(20, 30, 48, 18),
            hairline_strong: Color32::from_rgba_unmultiplied(20, 30, 48, 36),
            // #2A303C / #4E5666 / #5E6778 — all >= 4.90:1 on surface and >= 5.70:1 on white card.
            text_primary: Color32::from_rgb(42, 48, 60),
            text_secondary: Color32::from_rgb(78, 86, 102),
            text_muted: Color32::from_rgb(94, 103, 120),
            accent: Color32::from_rgb(66, 86, 114),
            accent_fg: Color32::from_rgb(252, 253, 255),
            accent_soft: Color32::from_rgba_unmultiplied(66, 86, 114, 28),
            // Semantic status colors calibrated for light backgrounds (all >= 4.80:1 on surface).
            status_ok: Color32::from_rgb(26, 118, 68),
            status_amber: Color32::from_rgb(146, 92, 14),
            status_danger: Color32::from_rgb(176, 44, 54),
            danger_bg: Color32::from_rgb(184, 59, 68),
            danger_fg: Color32::from_rgb(255, 255, 255),
            toggle_off_bg: Color32::from_rgb(208, 214, 224),
            toggle_off_knob: Color32::from_rgb(255, 255, 255),
            toggle_on_knob: Color32::from_rgb(255, 255, 255),
            seek_rail: Color32::from_rgba_unmultiplied(30, 42, 62, 30),
            slider_fill: Color32::from_rgb(78, 98, 128),
            slider_knob: Color32::from_rgb(255, 255, 255),
            play_hover: Color32::from_rgb(50, 67, 90),
            thumb_active_bg: Color32::from_rgb(255, 255, 255),
            shadow_soft: Color32::from_rgba_unmultiplied(20, 30, 48, 26),
            extreme_bg: Color32::from_rgb(232, 235, 240),
            selection_bg: Color32::from_rgba_unmultiplied(66, 86, 114, 165),
            focus_ring: Color32::from_rgba_unmultiplied(66, 86, 114, 175),
            modal_bg: Color32::from_rgb(252, 253, 255),
            hud_bg: Color32::from_rgba_unmultiplied(248, 249, 252, 242),
            hud_opaque_bg: Color32::from_rgb(248, 249, 252),
        }
    }
}

pub fn pal() -> Palette {
    if ACTIVE_DARK.load(Ordering::Relaxed) {
        Palette::dark()
    } else {
        Palette::light()
    }
}

/// Snaps a logical coordinate to the nearest physical pixel boundary for crisp strokes and hairlines.
pub fn snap_px(ctx: &egui::Context, v: f32) -> f32 {
    let ppp = ctx.pixels_per_point().max(1.0);
    (v * ppp).round() / ppp
}

/// Returns a `FontId` backed by the bold system font family (`msyhbd.ttc` on Windows when loaded).
pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(Arc::from(FONT_FAMILY_BOLD)))
}

#[cfg(windows)]
pub fn detect_windows_dark_mode() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };
    let subkey: Vec<u16> =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
            .encode_utf16()
            .collect();
    let value: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: Valid NUL-terminated UTF-16 key/value names and output buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    if rc == 0 {
        data == 0 // 0 = dark mode, 1 = light mode
    } else {
        true
    }
}

#[cfg(not(windows))]
pub fn detect_windows_dark_mode() -> bool {
    true
}

pub fn resolve_is_dark(mode: ThemeMode) -> bool {
    match mode {
        ThemeMode::System => detect_windows_dark_mode(),
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
    }
}

/// Loads crisp Chinese + Latin system fonts (Microsoft YaHei UI regular + bold) with graceful
/// fallback across non-C: Windows installs and other desktop platforms.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let mut cjk_candidates: Vec<(&'static str, std::path::PathBuf)> = Vec::new();
    let mut bold_candidates: Vec<(&'static str, std::path::PathBuf)> = Vec::new();
    #[cfg(windows)]
    let latin_fallback: Option<(&'static str, std::path::PathBuf)>;
    #[cfg(not(windows))]
    let latin_fallback: Option<(&'static str, std::path::PathBuf)> = None;

    #[cfg(windows)]
    {
        let win_dir = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("WINDIR"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
        let fonts_dir = win_dir.join("Fonts");
        cjk_candidates.push(("msyh", fonts_dir.join("msyh.ttc")));
        cjk_candidates.push(("msyhl", fonts_dir.join("msyhl.ttc")));
        cjk_candidates.push(("simhei", fonts_dir.join("simhei.ttf")));
        bold_candidates.push(("msyhbd", fonts_dir.join("msyhbd.ttc")));
        latin_fallback = Some(("segoe", fonts_dir.join("segoeui.ttf")));
    }
    #[cfg(target_os = "macos")]
    {
        cjk_candidates.push((
            "pingfang",
            std::path::PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
        ));
        cjk_candidates.push((
            "heiti",
            std::path::PathBuf::from("/System/Library/Fonts/STHeiti Light.ttc"),
        ));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        cjk_candidates.push((
            "noto",
            std::path::PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
        ));
        cjk_candidates.push((
            "wqy",
            std::path::PathBuf::from("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc"),
        ));
        bold_candidates.push((
            "noto-bold",
            std::path::PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"),
        ));
    }

    let mut primary_cjk: Option<String> = None;
    for (name, path) in cjk_candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            let mut data = FontData::from_owned(bytes);
            data.tweak.y_offset_factor = -0.02;
            fonts.font_data.insert(name.to_string(), data.into());
            primary_cjk = Some(name.to_string());
            break;
        }
    }

    // Skip eager bold font loading while `bold_font` is unused so startup avoids reading ~15MB.
    let _ = bold_candidates;
    let bold_cjk: Option<String> = None;

    // Only read Segoe UI if no primary CJK font loaded, avoiding redundant disk I/O and RAM usage.
    let mut latin_sans: Option<String> = None;
    if primary_cjk.is_none() {
        if let Some((name, path)) = latin_fallback {
            if let Ok(bytes) = std::fs::read(&path) {
                fonts
                    .font_data
                    .insert(name.to_string(), FontData::from_owned(bytes).into());
                latin_sans = Some(name.to_string());
            }
        }
    }

    // Use Microsoft YaHei UI for both CJK and Latin so stroke weight, baseline,
    // and optical density remain uniform across mixed text.
    let base_chain = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        if let Some(lat) = &latin_sans {
            prop.insert(0, lat.clone());
        }
        if let Some(cjk) = &primary_cjk {
            prop.insert(0, cjk.clone());
        }
    }

    let mut bold_chain = base_chain;
    if let Some(lat) = &latin_sans {
        bold_chain.insert(0, lat.clone());
    }
    if let Some(cjk) = &primary_cjk {
        bold_chain.insert(0, cjk.clone());
    }
    if let Some(bold) = &bold_cjk {
        bold_chain.insert(0, bold.clone());
    }
    fonts
        .families
        .insert(FontFamily::Name(Arc::from(FONT_FAMILY_BOLD)), bold_chain);

    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        if let Some(cjk) = &primary_cjk {
            mono.push(cjk.clone());
        }
    }

    ctx.set_fonts(fonts);
}

/// Applies Dark, Light, or System theme across both egui theme slots so OS events never cause contrast glitches.
pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    let is_dark = resolve_is_dark(mode);
    ACTIVE_DARK.store(is_dark, Ordering::Relaxed);
    let p = if is_dark {
        Palette::dark()
    } else {
        Palette::light()
    };

    if is_dark {
        ctx.set_theme(egui::Theme::Dark);
        ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Dark);
    } else {
        ctx.set_theme(egui::Theme::Light);
        ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Light);
    }

    let mut visuals = if is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = is_dark;
    visuals.panel_fill = p.studio_bg;
    visuals.window_fill = p.drawer_bg;
    visuals.extreme_bg_color = p.extreme_bg;
    visuals.faint_bg_color = p.card_bg;
    visuals.code_bg_color = p.surface;

    visuals.selection.bg_fill = p.selection_bg;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.status_amber;
    visuals.error_fg_color = p.status_danger;

    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG as u8);
    visuals.window_stroke = Stroke::new(1.0_f32, p.hairline);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_MD as u8);

    visuals.widgets.noninteractive.bg_fill = p.card_bg;
    visuals.widgets.noninteractive.weak_bg_fill = p.card_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.hairline);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_SM as u8);

    // Clean borderless soft-pill buttons & smooth slider thumbs.
    visuals.widgets.inactive.bg_fill = p.surface;
    visuals.widgets.inactive.weak_bg_fill = p.surface;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_SM as u8);

    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = p.surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_SM as u8);

    visuals.widgets.active.bg_fill = p.surface_active;
    visuals.widgets.active.weak_bg_fill = p.surface_active;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_SM as u8);

    visuals.widgets.open.bg_fill = p.surface_active;
    visuals.widgets.open.weak_bg_fill = p.surface_active;
    visuals.widgets.open.bg_stroke = Stroke::NONE;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(RADIUS_SM as u8);

    visuals.clip_rect_margin = 4.0;
    visuals.slider_trailing_fill = true;

    let mut style = (*ctx.style_of(if is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    }))
    .clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 24.0;
    style.spacing.window_margin = Margin::same(12);
    style.spacing.slider_width = 148.0;
    style.spacing.slider_rail_height = 3.5;
    style.spacing.scroll.bar_width = 4.0;
    style.spacing.scroll.floating = true;
    // Prevent non-editable labels (like folder pills & titles) from showing the I-beam text cursor on hover.
    style.interaction.selectable_labels = false;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(18.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(11.0, FontFamily::Monospace),
    );

    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

fn draw_focus_ring(ui: &egui::Ui, rect: egui::Rect, radius: u8) {
    let p = pal();
    ui.painter().rect_stroke(
        rect.expand(1.0),
        CornerRadius::same(radius),
        Stroke::new(1.5_f32, p.focus_ring),
        egui::StrokeKind::Outside,
    );
}

pub fn section_header(ui: &mut egui::Ui, title: &str) {
    let p = pal();
    ui.add_space(8.0);
    ui.label(egui::RichText::new(title).size(11.0).color(p.text_muted));
    ui.add_space(2.0);
}

pub fn hairline(ui: &mut egui::Ui) {
    let p = pal();
    ui.add_space(4.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    let y = snap_px(ui.ctx(), rect.center().y);
    let px = (1.0 / ui.ctx().pixels_per_point().max(1.0)).min(1.0);
    let line_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left(), y - px * 0.5),
        egui::pos2(rect.right(), y + px * 0.5),
    );
    ui.painter().rect_filled(line_rect, 0.0, p.hairline);
    ui.add_space(4.0);
}

pub fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let p = pal();
    let w = ui.available_width();
    let inner_w = (w - 24.0).max(120.0);
    let stroke = if p.card_border == Color32::TRANSPARENT {
        Stroke::NONE
    } else {
        Stroke::new(1.0_f32, p.card_border)
    };
    egui::Frame::new()
        .fill(p.card_bg)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(RADIUS_MD as u8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            add_contents(ui);
        });
}

pub fn badge(ui: &mut egui::Ui, text: &str, dot_color: Option<Color32>) {
    let p = pal();
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if let Some(c) = dot_color {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(5.0, 5.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 2.4, c);
                }
                ui.label(
                    egui::RichText::new(text)
                        .size(10.5)
                        .color(p.text_secondary),
                );
            });
        });
}

pub fn chip(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let p = pal();
    let enabled = ui.is_enabled();
    let text_col = if !enabled {
        p.text_muted
    } else if selected {
        p.accent_fg
    } else {
        p.text_secondary
    };
    let fill = if selected && enabled {
        p.accent
    } else {
        p.surface
    };
    let resp = ui.add(
        egui::Button::new(egui::RichText::new(label).size(11.5).color(text_col))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(RADIUS_SM as u8))
            .min_size(egui::vec2(0.0, 24.0)),
    );
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.has_focus() {
        draw_focus_ring(ui, resp.rect, RADIUS_SM as u8);
    }
    resp
}

/// Consistent borderless soft-pill action button replacing mismatched `ui.small_button`.
pub fn soft_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let p = pal();
    let enabled = ui.is_enabled();
    let resp = ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(11.5)
                .color(if enabled { p.text_primary } else { p.text_muted }),
        )
        .fill(p.surface)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(RADIUS_SM as u8))
        .min_size(egui::vec2(0.0, 24.0)),
    );
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.has_focus() {
        draw_focus_ring(ui, resp.rect, RADIUS_SM as u8);
    }
    resp
}

/// Sleek animated sliding segmented control (single recessed track + gliding thumb pill).
pub fn segmented_control(
    ui: &mut egui::Ui,
    id_salt: &str,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let p = pal();
    let enabled = ui.is_enabled();
    let count = options.len().max(1);
    let height = 28.0;
    let total_w = ui.available_width();
    let (track_rect, _) =
        ui.allocate_exact_size(egui::vec2(total_w, height), egui::Sense::hover());

    // Outer recessed track (borderless soft pill).
    ui.painter()
        .rect_filled(track_rect, CornerRadius::same(8), p.surface);

    let pad = 2.5;
    let inner = track_rect.shrink(pad);
    let seg_w = inner.width() / count as f32;

    // Animated gliding thumb (soft elevated pill).
    let id = ui.make_persistent_id(id_salt);
    let anim_idx = ui
        .ctx()
        .animate_value_with_time(id, selected.min(count - 1) as f32, 0.14);
    let thumb_rect = egui::Rect::from_min_size(
        egui::pos2(inner.left() + anim_idx * seg_w, inner.top()),
        egui::vec2(seg_w, inner.height()),
    );
    if !p.is_dark {
        ui.painter().rect_filled(
            thumb_rect.translate(egui::vec2(0.0, 1.0)),
            CornerRadius::same(6),
            p.shadow_soft,
        );
    }
    ui.painter()
        .rect_filled(thumb_rect, CornerRadius::same(6), p.thumb_active_bg);

    let mut clicked = None;
    for (i, label) in options.iter().enumerate() {
        let seg_rect = egui::Rect::from_min_size(
            egui::pos2(inner.left() + i as f32 * seg_w, inner.top()),
            egui::vec2(seg_w, inner.height()),
        );
        let resp = ui.interact(seg_rect, id.with(i), egui::Sense::click());
        if enabled && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.is_pointer_button_down_on() && enabled && i != selected {
            ui.painter()
                .rect_filled(seg_rect, CornerRadius::same(6), p.surface_active);
        }
        if resp.has_focus() {
            draw_focus_ring(ui, seg_rect.shrink(0.5), 6);
        }
        let col = if !enabled {
            p.text_muted
        } else if i == selected || resp.hovered() {
            p.text_primary
        } else {
            p.text_secondary
        };
        ui.painter()
            .with_clip_rect(seg_rect.shrink2(egui::vec2(2.0, 0.0)))
            .text(
                seg_rect.center(),
                egui::Align2::CENTER_CENTER,
                *label,
                FontId::proportional(11.5),
                col,
            );
        if enabled && resp.clicked() && i != selected {
            clicked = Some(i);
        }
    }
    clicked
}

/// Clean borderless slider (soft pill track + tinted active fill + smooth handle + focus ring).
fn minimal_slider_f32(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
) -> bool {
    minimal_slider_f32_resettable(ui, value, range, width, None)
}

fn minimal_slider_f32_resettable(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
    default: Option<f32>,
) -> bool {
    let p = pal();
    let enabled = ui.is_enabled();
    let height = 20.0;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click_and_drag());
    if enabled && (resp.hovered() || resp.dragged()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(f32::EPSILON);

    let active_press = enabled && (resp.dragged() || resp.is_pointer_button_down_on());
    let hover_t = ui.ctx().animate_bool_responsive(
        resp.id.with("hov"),
        enabled && (resp.hovered() || resp.dragged()),
    );
    let knob_r = if active_press {
        7.6
    } else {
        6.0 + hover_t * 0.9
    };

    let track_l = rect.left() + 7.0;
    let track_r = rect.right() - 7.0;
    let track_w = (track_r - track_l).max(1.0);
    let cy = snap_px(ui.ctx(), rect.center().y);

    let mut changed = false;
    if enabled {
        if resp.double_clicked() {
            if let Some(def) = default {
                if (*value - def).abs() > f32::EPSILON {
                    *value = def.clamp(min, max);
                    changed = true;
                }
            }
        } else if resp.clicked() || resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let t = ((pos.x - track_l) / track_w).clamp(0.0, 1.0);
                let next = min + t * span;
                if (next - *value).abs() > f32::EPSILON {
                    *value = next;
                    changed = true;
                }
            }
        }
    }

    let t = ((*value - min) / span).clamp(0.0, 1.0);
    let knob_x = track_l + t * track_w;

    // Inactive rail
    let rail_h = 3.6;
    let rail_rect = egui::Rect::from_min_max(
        egui::pos2(track_l, cy - rail_h * 0.5),
        egui::pos2(track_r, cy + rail_h * 0.5),
    );
    ui.painter()
        .rect_filled(rail_rect, CornerRadius::same(2), p.seek_rail);

    // Active filled track
    let fill_rect = egui::Rect::from_min_max(
        egui::pos2(track_l, cy - rail_h * 0.5),
        egui::pos2(knob_x, cy + rail_h * 0.5),
    );
    let fill_col = if enabled {
        p.slider_fill
    } else {
        p.text_muted
    };
    ui.painter()
        .rect_filled(fill_rect, CornerRadius::same(2), fill_col);

    // Subtle press/hover halo behind thumb
    if active_press {
        ui.painter().circle_filled(
            egui::pos2(knob_x, cy),
            knob_r + 3.0,
            p.accent_soft,
        );
    }

    // Soft thumb drop shadow in light mode + crisp handle circle
    if !p.is_dark {
        ui.painter().circle_filled(
            egui::pos2(knob_x, cy + 1.0),
            knob_r + 0.8,
            p.shadow_soft,
        );
    }
    let knob_col = if enabled {
        p.slider_knob
    } else {
        p.toggle_off_knob
    };
    ui.painter()
        .circle_filled(egui::pos2(knob_x, cy), knob_r, knob_col);

    if resp.has_focus() {
        draw_focus_ring(ui, rect.shrink2(egui::vec2(1.0, 2.0)), 6);
    }

    changed
}

/// Clean borderless vertical slider matching `minimal_slider_f32` (fills from midpoint `default`).
/// Double-clicking resets to `default`.
pub fn minimal_vertical_slider_f32(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    height: f32,
) -> bool {
    let p = pal();
    let enabled = ui.is_enabled();
    let width = 20.0;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click_and_drag());
    if enabled && (resp.hovered() || resp.dragged()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(f32::EPSILON);

    let pad = 6.0;
    let track_t = rect.top() + pad;
    let track_b = rect.bottom() - pad;
    let track_h = (track_b - track_t).max(1.0);
    let cx = snap_px(ui.ctx(), rect.center().x);

    let mut changed = false;
    if enabled {
        if resp.double_clicked() {
            if (*value - default).abs() > f32::EPSILON {
                *value = default;
                changed = true;
            }
        } else if resp.clicked() || resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let t = 1.0 - ((pos.y - track_t) / track_h).clamp(0.0, 1.0);
                let next = min + t * span;
                if (next - *value).abs() > f32::EPSILON {
                    *value = next;
                    changed = true;
                }
            }
        }
    }

    let t = ((*value - min) / span).clamp(0.0, 1.0);
    let knob_y = track_b - t * track_h;
    let mid_t = ((default - min) / span).clamp(0.0, 1.0);
    let mid_y = snap_px(ui.ctx(), track_b - mid_t * track_h);

    let rail_w = 3.4;
    let rail_rect = egui::Rect::from_min_max(
        egui::pos2(cx - rail_w * 0.5, track_t),
        egui::pos2(cx + rail_w * 0.5, track_b),
    );
    ui.painter()
        .rect_filled(rail_rect, CornerRadius::same(2), p.seek_rail);

    // Subtle center detent tick at default (e.g. 0 dB).
    ui.painter().line_segment(
        [egui::pos2(cx - 5.0, mid_y), egui::pos2(cx + 5.0, mid_y)],
        Stroke::new(1.0_f32, p.hairline_strong),
    );

    let fill_col = if enabled {
        p.slider_fill
    } else {
        p.text_muted
    };
    let fill_top = knob_y.min(mid_y);
    let fill_bot = knob_y.max(mid_y);
    if fill_bot - fill_top > 0.5 {
        let fill_rect = egui::Rect::from_min_max(
            egui::pos2(cx - rail_w * 0.5, fill_top),
            egui::pos2(cx + rail_w * 0.5, fill_bot),
        );
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(2), fill_col);
    }

    let active_press = enabled && (resp.dragged() || resp.is_pointer_button_down_on());
    let hover_t = ui.ctx().animate_bool_responsive(
        resp.id.with("hov"),
        enabled && (resp.hovered() || resp.dragged()),
    );
    let knob_r = if active_press {
        6.3
    } else {
        4.8 + hover_t * 0.8
    };
    if active_press {
        ui.painter()
            .circle_filled(egui::pos2(cx, knob_y), knob_r + 2.6, p.accent_soft);
    }
    if !p.is_dark {
        ui.painter().circle_filled(
            egui::pos2(cx, knob_y + 0.8),
            knob_r + 0.8,
            p.shadow_soft,
        );
    }
    ui.painter().circle_filled(
        egui::pos2(cx, knob_y),
        knob_r,
        if enabled {
            p.slider_knob
        } else {
            p.toggle_off_knob
        },
    );

    if resp.has_focus() {
        draw_focus_ring(ui, rect.shrink(1.0), 6);
    }

    changed
}

/// Renders a quiet, inline editable `DragValue` styled to blend into slider rows.
fn inline_drag_f32(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
    step: f64,
    suffix: &str,
) -> bool {
    let p = pal();
    let enabled = ui.is_enabled();
    let mut changed = false;
    ui.scope(|ui| {
        let vis = ui.visuals_mut();
        vis.widgets.inactive.bg_fill = Color32::TRANSPARENT;
        vis.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        vis.widgets.inactive.bg_stroke = Stroke::NONE;
        vis.widgets.inactive.fg_stroke = Stroke::new(
            1.0_f32,
            if enabled {
                p.text_secondary
            } else {
                p.text_muted
            },
        );
        vis.widgets.hovered.bg_fill = p.surface_hover;
        vis.widgets.hovered.weak_bg_fill = p.surface_hover;
        vis.widgets.active.bg_fill = p.surface_active;
        vis.widgets.active.weak_bg_fill = p.surface_active;
        vis.override_text_color = Some(if enabled {
            p.text_secondary
        } else {
            p.text_muted
        });
        ui.spacing_mut().button_padding = egui::vec2(4.0, 1.0);
        ui.spacing_mut().interact_size = egui::vec2(38.0, 18.0);

        let resp = ui.add(
            egui::DragValue::new(value)
                .range(range)
                .speed(step)
                .fixed_decimals(decimals)
                .suffix(suffix)
                .update_while_editing(true),
        );
        if resp.has_focus() {
            draw_focus_ring(ui, resp.rect, 4);
        }
        changed = resp.changed();
    });
    changed
}

fn inline_drag_i32(
    ui: &mut egui::Ui,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    suffix: &str,
) -> bool {
    let p = pal();
    let enabled = ui.is_enabled();
    let mut changed = false;
    ui.scope(|ui| {
        let vis = ui.visuals_mut();
        vis.widgets.inactive.bg_fill = Color32::TRANSPARENT;
        vis.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        vis.widgets.inactive.bg_stroke = Stroke::NONE;
        vis.widgets.inactive.fg_stroke = Stroke::new(
            1.0_f32,
            if enabled {
                p.text_secondary
            } else {
                p.text_muted
            },
        );
        vis.widgets.hovered.bg_fill = p.surface_hover;
        vis.widgets.hovered.weak_bg_fill = p.surface_hover;
        vis.widgets.active.bg_fill = p.surface_active;
        vis.widgets.active.weak_bg_fill = p.surface_active;
        vis.override_text_color = Some(if enabled {
            p.text_secondary
        } else {
            p.text_muted
        });
        ui.spacing_mut().button_padding = egui::vec2(4.0, 1.0);
        ui.spacing_mut().interact_size = egui::vec2(36.0, 18.0);

        let resp = ui.add(
            egui::DragValue::new(value)
                .range(range)
                .speed(1.0)
                .suffix(suffix)
                .update_while_editing(true),
        );
        if resp.has_focus() {
            draw_focus_ring(ui, resp.rect, 4);
        }
        changed = resp.changed();
    });
    changed
}

fn resettable_label(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let p = pal();
    let enabled = ui.is_enabled();
    let resp = ui.add(
        egui::Label::new(
            egui::RichText::new(label).size(12.0).color(if enabled {
                p.text_primary
            } else {
                p.text_muted
            }),
        )
        .sense(egui::Sense::click()),
    );
    if enabled {
        resp.on_hover_text("双击重置默认值")
    } else {
        resp
    }
}

/// Precision-configurable float slider row with inline editable/draggable readout, double-click reset
/// on both label and slider, and automatic two-line stacking when width `< 236px`.
#[allow(clippy::too_many_arguments)]
pub fn slider_row_f32_prec(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    suffix: &str,
    decimals: usize,
    step: f64,
) -> bool {
    let mut changed = false;
    let enabled = ui.is_enabled();
    let avail_w = ui.available_width();

    if avail_w < SLIDER_STACK_WIDTH {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                let lbl = resettable_label(ui, label);
                if enabled && lbl.double_clicked() && (*value - default).abs() > f32::EPSILON {
                    *value = default;
                    changed = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if inline_drag_f32(ui, value, range.clone(), decimals, step, suffix) {
                        changed = true;
                    }
                });
            });
            let full_w = ui.available_width().max(60.0);
            if minimal_slider_f32_resettable(ui, value, range, full_w, Some(default)) {
                changed = true;
            }
        });
    } else {
        ui.horizontal(|ui| {
            let lbl = ui
                .allocate_ui_with_layout(
                    egui::vec2(78.0, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(78.0);
                        resettable_label(ui, label)
                    },
                )
                .inner;
            if enabled && lbl.double_clicked() && (*value - default).abs() > f32::EPSILON {
                *value = default;
                changed = true;
            }

            let slider_w = (ui.available_width() - 58.0).max(68.0);
            if minimal_slider_f32_resettable(ui, value, range.clone(), slider_w, Some(default)) {
                changed = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if inline_drag_f32(ui, value, range, decimals, step, suffix) {
                    changed = true;
                }
            });
        });
    }
    changed
}

pub fn slider_row_f32(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    suffix: &str,
) -> bool {
    let span = (*range.end() - *range.start()).abs();
    let step = (span / 200.0).clamp(0.01, 1.0) as f64;
    let _ = minimal_slider_f32;
    slider_row_f32_prec(ui, label, value, range, default, suffix, 1, step)
}

pub fn slider_row_i32(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    default: i32,
    suffix: &str,
) -> bool {
    let mut changed = false;
    let enabled = ui.is_enabled();
    let avail_w = ui.available_width();
    let frange = *range.start() as f32..=*range.end() as f32;

    if avail_w < SLIDER_STACK_WIDTH {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                let lbl = resettable_label(ui, label);
                if enabled && lbl.double_clicked() && *value != default {
                    *value = default;
                    changed = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if inline_drag_i32(ui, value, range.clone(), suffix) {
                        changed = true;
                    }
                });
            });
            let mut fval = *value as f32;
            let full_w = ui.available_width().max(60.0);
            if minimal_slider_f32_resettable(ui, &mut fval, frange, full_w, Some(default as f32)) {
                let next = fval.round() as i32;
                if next != *value {
                    *value = next;
                    changed = true;
                }
            }
        });
    } else {
        ui.horizontal(|ui| {
            let lbl = ui
                .allocate_ui_with_layout(
                    egui::vec2(78.0, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(78.0);
                        resettable_label(ui, label)
                    },
                )
                .inner;
            if enabled && lbl.double_clicked() && *value != default {
                *value = default;
                changed = true;
            }

            let slider_w = (ui.available_width() - 54.0).max(68.0);
            let mut fval = *value as f32;
            if minimal_slider_f32_resettable(ui, &mut fval, frange, slider_w, Some(default as f32))
            {
                let next = fval.round() as i32;
                if next != *value {
                    *value = next;
                    changed = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if inline_drag_i32(ui, value, range, suffix) {
                    changed = true;
                }
            });
        });
    }
    changed
}

/// Compact pill toggle switch without a leading label (shared by `toggle_row` and inline bars).
pub fn toggle_switch(ui: &mut egui::Ui, value: &mut bool) -> bool {
    let p = pal();
    let enabled = ui.is_enabled();
    let mut changed = false;
    let desired = egui::vec2(30.0, 16.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if enabled && resp.clicked() {
        *value = !*value;
        changed = true;
    }
    let anim = ui.ctx().animate_bool_responsive(resp.id, *value);
    let on_bg = if enabled { p.accent } else { p.text_muted };
    let bg = Color32::from_rgb(
        lerp_u8(p.toggle_off_bg.r(), on_bg.r(), anim),
        lerp_u8(p.toggle_off_bg.g(), on_bg.g(), anim),
        lerp_u8(p.toggle_off_bg.b(), on_bg.b(), anim),
    );
    ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
    let press_squeeze = if enabled && resp.is_pointer_button_down_on() {
        0.5
    } else {
        0.0
    };
    let knob_x = rect.left() + 8.0 + anim * (rect.width() - 16.0);
    let knob_col = Color32::from_rgb(
        lerp_u8(p.toggle_off_knob.r(), p.toggle_on_knob.r(), anim),
        lerp_u8(p.toggle_off_knob.g(), p.toggle_on_knob.g(), anim),
        lerp_u8(p.toggle_off_knob.b(), p.toggle_on_knob.b(), anim),
    );
    ui.painter().circle_filled(
        egui::pos2(knob_x, rect.center().y),
        5.6 - press_squeeze,
        knob_col,
    );
    if resp.has_focus() {
        draw_focus_ring(ui, rect, 8);
    }
    changed
}

pub fn toggle_row(ui: &mut egui::Ui, label: &str, value: &mut bool) -> bool {
    let p = pal();
    let enabled = ui.is_enabled();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.0).color(if enabled {
            p.text_primary
        } else {
            p.text_muted
        }));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            changed = toggle_switch(ui, value);
        });
    });
    changed
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}
