//! Continuous full-width top header bar, bottom transport dock/bar, OSD toast, and dismissible stats HUD.

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Stroke, Vec2};

use crate::config::{AiInterpConfig, InterpMode};
use crate::i18n::tr;
use crate::media::{format_bitrate, format_time};
use crate::mpv::{ChapterInfo, MediaStats};

use super::icons::{icon_button, play_circle_button, Icon};
use super::theme::{badge, pal, AMBER, RADIUS_MD, RADIUS_SM, STATUS_OK};

pub const TOPBAR_HEIGHT: f32 = 38.0;
pub const TOPBAR_CONTROLS_W: f32 = 316.0;
pub const BOTTOM_BAR_HEIGHT: f32 = 76.0;
pub const MAX_VOLUME: f64 = 200.0;

#[derive(Debug, Clone)]
pub struct ShortcutHints {
    pub inspector: String,
    pub stats: String,
    pub screenshot: String,
    pub library: String,
    pub open_file: String,
    pub fullscreen: String,
    pub subtitles: String,
    pub mute: String,
    pub prev: String,
    pub next: String,
}

impl Default for ShortcutHints {
    fn default() -> Self {
        Self {
            inspector: tr("调节面板 (I)", "Inspector (I)").to_string(),
            stats: tr("播放参数 HUD (Tab)", "Stats HUD (Tab)").to_string(),
            screenshot: tr("截图 (S)", "Screenshot (S)").to_string(),
            library: tr("影视厅 (G)", "Library (G)").to_string(),
            open_file: tr("打开文件 (Ctrl+O)", "Open File (Ctrl+O)").to_string(),
            fullscreen: tr("全屏 (F)", "Fullscreen (F)").to_string(),
            subtitles: tr("显示/隐藏字幕 (V)", "Toggle Subtitles (V)").to_string(),
            mute: tr("静音 (M)", "Mute (M)").to_string(),
            prev: tr("上一个", "Previous").to_string(),
            next: tr("下一个", "Next").to_string(),
        }
    }
}

pub fn set_shortcut_hints(ctx: &egui::Context, hints: ShortcutHints) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("kinolux_shortcut_hints"), hints);
    });
}

fn get_shortcut_hints(ctx: &egui::Context) -> ShortcutHints {
    ctx.data(|d| {
        d.get_temp::<ShortcutHints>(egui::Id::new("kinolux_shortcut_hints"))
            .unwrap_or_default()
    })
}

pub fn set_seekbar_bookmarks(ctx: &egui::Context, bookmarks: &[f64]) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("kinolux_seekbar_bookmarks"), bookmarks.to_vec());
    });
}

pub fn set_hud_rtx_supported(ctx: &egui::Context, supported: bool) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("kinolux_hud_rtx_supported"), supported);
    });
}

pub fn render_seekbar_bookmarks(
    painter: &egui::Painter,
    rail_rect: Rect,
    duration: f64,
    bookmarks: &[f64],
) {
    if !duration.is_finite() || duration <= 0.0 || bookmarks.is_empty() {
        return;
    }
    let p = pal();
    let cy = rail_rect.center().y;
    let rail_w = rail_rect.width().max(1.0);
    for &t in bookmarks {
        if !t.is_finite() || t <= 0.0 || t >= duration {
            continue;
        }
        let f = safe_clamp_f64(t / duration, 0.0, 1.0) as f32;
        let bx = rail_rect.left() + f * rail_w;
        painter.circle(
            Pos2::new(bx, cy),
            2.6,
            p.status_ok,
            Stroke::new(0.9_f32, p.studio_bg),
        );
    }
}

pub fn format_speed(speed: f64) -> String {
    let spd = if speed.is_finite() && speed > 0.0 {
        speed
    } else {
        1.0
    };
    let mut s = format!("{spd:.2}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    format!("{s}×")
}

#[derive(Debug, Clone)]
pub enum ControlAction {
    TogglePlay,
    Prev,
    Next,
    Seek(f64),
    SetVolume(f64),
    ToggleMute,
    SetSpeed(f64),
    OpenFile,
    Screenshot,
    ToggleLibrary,
    ToggleSubtitles,
    ToggleInspector,
    ToggleStats,
    TogglePin,
    ToggleFullscreen,
    ToggleMaximize,
    MinimizeWindow,
    CloseWindow,
    StartWindowDrag,
}

pub struct TopBarState<'a> {
    pub title: &'a str,
    pub has_media: bool,
    pub stats: &'a MediaStats,
    pub ai_cfg: &'a AiInterpConfig,
    pub always_on_top: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub library_open: bool,
    pub panel_open: bool,
    pub show_stats: bool,
    pub d3d11_wid_active: bool,
    pub alpha: f32,
}

pub fn render_top_bar(ui: &mut egui::Ui, rect: Rect, st: TopBarState<'_>) -> Vec<ControlAction> {
    let p = pal();
    let mut actions = Vec::new();
    if st.alpha <= 0.02 {
        return actions;
    }

    let bg = if st.fullscreen {
        apply_alpha(p.topbar_bg, st.alpha * 0.86)
    } else {
        p.studio_bg
    };
    ui.painter().rect_filled(rect, 0.0, bg);
    if !st.fullscreen {
        ui.painter().line_segment(
            [
                Pos2::new(rect.left(), rect.bottom()),
                Pos2::new(rect.right(), rect.bottom()),
            ],
            Stroke::new(1.0_f32, apply_alpha(p.hairline, st.alpha)),
        );
    }

    // Strictly non-overlapping split: [drag zone] | [fixed right controls pinned to real window edge].
    let controls_w = TOPBAR_CONTROLS_W;
    let controls_rect = Rect::from_min_max(
        Pos2::new((rect.right() - controls_w).max(rect.left() + 40.0), rect.top()),
        rect.right_bottom(),
    );
    let drag_rect = Rect::from_min_max(
        rect.left_top(),
        Pos2::new(controls_rect.left(), rect.bottom()),
    );

    let info_rect = drag_rect.shrink2(Vec2::new(12.0, 0.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(info_rect), |ui| {
        ui.set_clip_rect(info_rect);
        ui.set_opacity(st.alpha);
        ui.horizontal_centered(|ui| {
            let (mark_r, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
            ui.painter().circle_stroke(
                mark_r.center(),
                6.0,
                Stroke::new(
                    1.4_f32,
                    if st.has_media {
                        p.accent
                    } else {
                        p.text_secondary
                    },
                ),
            );
            ui.painter()
                .circle_filled(mark_r.center(), 2.2, p.text_primary);

            let display_title = if st.library_open {
                tr("影视厅", "Library")
            } else if st.title.is_empty() {
                "Kinolux Player"
            } else {
                st.title
            };
            // Reserve room for trailing status badges so the title truncates cleanly by pixel width.
            let reserve_badges = if st.has_media && !st.library_open {
                let mut w = 0.0;
                if st.stats.height > 0 {
                    w += 52.0;
                }
                if !st.stats.hwdec_current.is_empty() && st.stats.hwdec_current != "no" {
                    w += 62.0;
                }
                if st.d3d11_wid_active && st.ai_cfg.rtx_vsr_enabled {
                    w += 68.0;
                }
                if st.d3d11_wid_active && st.ai_cfg.rtx_hdr_enabled {
                    w += 68.0;
                }
                if matches!(st.ai_cfg.mode, InterpMode::SmoothMotion) {
                    w += 72.0;
                }
                w
            } else {
                0.0
            };
            let title_max_w = (ui.available_width() - reserve_badges).max(60.0);
            ui.allocate_ui_with_layout(
                Vec2::new(title_max_w, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(title_max_w);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(display_title)
                                .size(12.5)
                                .strong()
                                .color(p.text_primary),
                        )
                        .truncate(),
                    );
                },
            );

            if st.has_media && !st.library_open {
                if st.stats.height >= 2160 {
                    badge(ui, "4K", None);
                } else if st.stats.height >= 1080 {
                    badge(ui, "1080p", None);
                } else if st.stats.height > 0 {
                    badge(ui, &format!("{}p", st.stats.height), None);
                }

                if !st.stats.hwdec_current.is_empty() && st.stats.hwdec_current != "no" {
                    let label = if st.stats.hwdec_current.contains("nvdec")
                        || st.stats.hwdec_current.contains("cuda")
                    {
                        "NVDEC"
                    } else if st.stats.hwdec_current.contains("d3d11") {
                        "D3D11"
                    } else {
                        "HWDEC"
                    };
                    badge(ui, label, Some(STATUS_OK));
                }

                if st.d3d11_wid_active && st.ai_cfg.rtx_vsr_enabled {
                    badge(ui, "RTX VSR", Some(STATUS_OK));
                }
                if st.d3d11_wid_active && st.ai_cfg.rtx_hdr_enabled {
                    badge(ui, "RTX HDR", Some(AMBER));
                }
                match st.ai_cfg.mode {
                    InterpMode::SmoothMotion => badge(ui, tr("平滑补帧", "Smooth"), Some(p.accent)),
                    InterpMode::Off => {}
                }
            }
        });
    });

    // Single clean drag + double-click sensor across entire blank title strip.
    let drag_resp = ui.interact(
        drag_rect,
        egui::Id::new("kinolux_topbar_drag_zone"),
        egui::Sense::click_and_drag(),
    );
    if drag_resp.double_clicked() {
        actions.push(ControlAction::ToggleMaximize);
    } else if drag_resp.drag_started()
        || (drag_resp.is_pointer_button_down_on()
            && ui.input(|i| i.pointer.delta().length_sq() > 2.0))
    {
        actions.push(ControlAction::StartWindowDrag);
    }

    // Window controls ALWAYS anchored to the real top-right corner of the window.
    let hints = get_shortcut_hints(ui.ctx());
    let btn_rect = controls_rect.shrink2(Vec2::new(8.0, 0.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(btn_rect), |ui| {
        ui.set_opacity(st.alpha);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // Always keep Minimize / Restore / Close visible in fullscreen as well!
            if icon_button(ui, Icon::Close, 28.0, false, tr("关闭", "Close")).clicked() {
                actions.push(ControlAction::CloseWindow);
            }
            if icon_button(
                ui,
                if st.fullscreen || st.maximized {
                    Icon::Restore
                } else {
                    Icon::Maximize
                },
                28.0,
                false,
                if st.fullscreen {
                    tr("退出全屏", "Exit Fullscreen")
                } else if st.maximized {
                    tr("还原", "Restore")
                } else {
                    tr("最大化", "Maximize")
                },
            )
            .clicked()
            {
                actions.push(ControlAction::ToggleMaximize);
            }
            if icon_button(ui, Icon::Minimize, 28.0, false, tr("最小化", "Minimize")).clicked() {
                actions.push(ControlAction::MinimizeWindow);
            }
            ui.add_space(6.0);

            if icon_button(ui, Icon::Sliders, 28.0, st.panel_open, &hints.inspector).clicked() {
                actions.push(ControlAction::ToggleInspector);
            }
            if icon_button(ui, Icon::Info, 28.0, st.show_stats, &hints.stats).clicked() {
                actions.push(ControlAction::ToggleStats);
            }
            if icon_button(
                ui,
                Icon::Pin,
                28.0,
                st.always_on_top,
                tr("窗口置顶", "Always on Top"),
            )
            .clicked()
            {
                actions.push(ControlAction::TogglePin);
            }
            if st.has_media && icon_button(ui, Icon::Camera, 28.0, false, &hints.screenshot).clicked() {
                actions.push(ControlAction::Screenshot);
            }
            if icon_button(ui, Icon::Library, 28.0, st.library_open, &hints.library).clicked() {
                actions.push(ControlAction::ToggleLibrary);
            }
            if icon_button(ui, Icon::FileOpen, 28.0, false, &hints.open_file).clicked() {
                actions.push(ControlAction::OpenFile);
            }
        });
    });

    actions
}

pub struct DockState<'a> {
    pub paused: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub sub_visible: bool,
    pub loop_a: Option<f64>,
    pub loop_b: Option<f64>,
    pub chapters: &'a [ChapterInfo],
    pub floating: bool,
    pub fullscreen: bool,
    pub has_media: bool,
    pub d3d11_wid_active: bool,
    pub alpha: f32,
}

pub fn dock_rect_for(container: Rect) -> Rect {
    // Open full-width translucent strip matching the top bar (consistent height with docked mode).
    Rect::from_min_max(
        Pos2::new(container.left(), container.bottom() - BOTTOM_BAR_HEIGHT),
        container.right_bottom(),
    )
}

pub fn render_bottom_dock(
    ui: &mut egui::Ui,
    dock_rect: Rect,
    st: DockState<'_>,
) -> Vec<ControlAction> {
    let p = pal();
    let mut actions = Vec::new();
    if st.alpha <= 0.02 || !st.has_media {
        return actions;
    }

    let content_alpha = if st.floating {
        st.alpha * 0.88
    } else {
        st.alpha
    };

    if st.floating {
        // Clean flat open translucent strip matching the fullscreen top bar (no banded fade steps).
        ui.painter()
            .rect_filled(dock_rect, 0.0, apply_alpha(p.dock_bg, st.alpha * 0.82));
    } else {
        ui.painter().rect_filled(dock_rect, 0.0, p.studio_bg);
        ui.painter().line_segment(
            [
                Pos2::new(dock_rect.left(), dock_rect.top()),
                Pos2::new(dock_rect.right(), dock_rect.top()),
            ],
            Stroke::new(1.0_f32, p.hairline),
        );
    }

    let hints = get_shortcut_hints(ui.ctx());
    let inner = dock_rect.shrink2(Vec2::new(18.0, 6.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_opacity(content_alpha);
        ui.vertical(|ui| {
            if let Some(seek_to) =
                render_seekbar(ui, st.position, st.duration, st.loop_a, st.loop_b, st.chapters)
            {
                actions.push(ControlAction::Seek(seek_to));
            }

            ui.add_space(4.0);

            let row_h = (inner.bottom() - ui.cursor().top()).max(36.0);
            let (row_rect, _) =
                ui.allocate_exact_size(Vec2::new(inner.width(), row_h), egui::Sense::hover());

            let row_w = inner.width();
            let compact = row_w < 580.0;
            let show_vol_slider = row_w >= 430.0;
            let vol_slider_w = if compact { 56.0 } else { 84.0 };
            let show_time = row_w >= 470.0;
            let center_w = if compact { 98.0 } else { 112.0 };
            let left_w = if show_time {
                if compact { 64.0 } else { 128.0 }
            } else {
                0.0
            };

            let is_live = !st.duration.is_finite() || st.duration <= 0.0;

            // Left: timestamp (hidden cleanly only on ultra-narrow panes)
            if show_time {
                let left_rect = Rect::from_min_max(
                    row_rect.left_top(),
                    Pos2::new((row_rect.left() + left_w).min(row_rect.right()), row_rect.bottom()),
                );
                let time_text = if is_live {
                    if compact {
                        "00:00".to_string()
                    } else {
                        "00:00 / --:--".to_string()
                    }
                } else if compact {
                    format_time(st.position)
                } else {
                    format!(
                        "{} / {}",
                        format_time(st.position),
                        format_time(st.duration)
                    )
                };
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                    ui.set_clip_rect(left_rect);
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            egui::RichText::new(time_text)
                                .size(if compact { 11.0 } else { 12.0 })
                                .monospace()
                                .color(p.text_secondary),
                        );
                    });
                });
            }

            // Compute exact right rail width so center transport stays truly centered and never clips controls.
            // Right rail items: Fullscreen(28) + Sub(28) + gap(2) + Speed(52) + gap(4) + VolSlider + Mute(28) + spacing(4*n)
            let right_reserve = 28.0
                + 28.0
                + 2.0
                + 52.0
                + 4.0
                + if show_vol_slider { vol_slider_w + 4.0 } else { 0.0 }
                + 28.0
                + 20.0;
            let min_cx = row_rect.left() + left_w + center_w * 0.5 + 4.0;
            let max_cx = (row_rect.right() - right_reserve - center_w * 0.5).max(min_cx);
            let center_cx = safe_clamp_f32(row_rect.center().x, min_cx, max_cx);
            let center_rect = Rect::from_center_size(
                Pos2::new(center_cx, row_rect.center().y),
                Vec2::new(center_w, row_h),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(center_rect), |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = if compact { 4.0 } else { 10.0 };
                    if icon_button(ui, Icon::Prev, 28.0, false, &hints.prev).clicked() {
                        actions.push(ControlAction::Prev);
                    }
                    if play_circle_button(ui, st.paused, 34.0).clicked() {
                        actions.push(ControlAction::TogglePlay);
                    }
                    if icon_button(ui, Icon::Next, 28.0, false, &hints.next).clicked() {
                        actions.push(ControlAction::Next);
                    }
                });
            });

            // Right: Mute · Volume · Speed · Sub · Fullscreen
            let right_rect = Rect::from_min_max(
                Pos2::new((center_rect.right() + 6.0).min(row_rect.right()), row_rect.top()),
                row_rect.right_bottom(),
            );
            let mut vol_tip: Option<(Pos2, String)> = None;
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                ui.set_clip_rect(right_rect);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    if icon_button(
                        ui,
                        if st.fullscreen {
                            Icon::ExitFullscreen
                        } else {
                            Icon::Fullscreen
                        },
                        28.0,
                        st.fullscreen,
                        &hints.fullscreen,
                    )
                    .clicked()
                    {
                        actions.push(ControlAction::ToggleFullscreen);
                    }
                    if icon_button(
                        ui,
                        Icon::Subtitle,
                        28.0,
                        st.sub_visible,
                        &hints.subtitles,
                    )
                    .clicked()
                    {
                        actions.push(ControlAction::ToggleSubtitles);
                    }

                    ui.add_space(2.0);

                    let speed_label = format_speed(st.speed);
                    let speed_modified = (st.speed - 1.0).abs() > 0.01;
                    let speed_popup_id = egui::Id::new("kinolux_speed_popup_open");
                    let was_open = ui
                        .ctx()
                        .data(|d| d.get_temp::<bool>(speed_popup_id).unwrap_or(false));
                    let speed_btn = ui.add(
                        egui::Button::new(
                            egui::RichText::new(speed_label)
                                .size(11.5)
                                .monospace()
                                .color(if speed_modified {
                                    p.accent_fg
                                } else {
                                    p.text_primary
                                }),
                        )
                        .fill(if speed_modified {
                            p.accent
                        } else if was_open {
                            p.surface_active
                        } else {
                            p.surface
                        })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(RADIUS_SM as u8))
                        .min_size(Vec2::new(52.0, 24.0)),
                    );
                    if speed_btn.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let speed_btn = speed_btn.on_hover_text(tr("点击选择播放倍速", "Speed"));
                    let mut popup_open = was_open;
                    if speed_btn.clicked() {
                        popup_open = !popup_open;
                    }

                    let mut speed_popup_rect: Option<Rect> = None;
                    if popup_open {
                        // Close cleanly on Escape (consume only while popup is open).
                        let esc_consumed = ui.input_mut(|i| {
                            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                        });
                        if esc_consumed {
                            popup_open = false;
                        } else {
                            let (picked, rect_out, clicked_outside) = render_speed_popup(
                                ui.ctx(),
                                speed_btn.rect,
                                st.speed,
                                st.d3d11_wid_active,
                            );
                            if let Some(spd) = picked {
                                actions.push(ControlAction::SetSpeed(spd));
                                popup_open = false;
                            } else if clicked_outside
                                && !speed_btn.hovered()
                                && ui.input(|i| i.pointer.any_pressed())
                            {
                                popup_open = false;
                            } else {
                                speed_popup_rect = Some(rect_out);
                            }
                        }
                    }
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(speed_popup_id, popup_open);
                        d.insert_temp(egui::Id::new("kinolux_speed_popup_rect"), speed_popup_rect);
                    });

                    ui.add_space(4.0);

                    if show_vol_slider {
                        let (new_vol, tip) =
                            render_volume_slider(ui, st.volume, st.muted, vol_slider_w);
                        if let Some(v) = new_vol {
                            actions.push(ControlAction::SetVolume(v));
                        }
                        vol_tip = tip;
                    }

                    let vol_icon = if st.muted || st.volume < 0.5 {
                        Icon::VolumeMute
                    } else if st.volume < 55.0 {
                        Icon::VolumeLow
                    } else {
                        Icon::VolumeHigh
                    };
                    if icon_button(ui, vol_icon, 28.0, st.muted, &hints.mute).clicked() {
                        actions.push(ControlAction::ToggleMute);
                    }
                });
            });

            // Paint volume readout bubble on Tooltip layer so it is never clipped by `right_rect`.
            let mut vol_tip_rect: Option<Rect> = None;
            if let Some((tip_anchor, lbl)) = vol_tip {
                let bg = if st.d3d11_wid_active {
                    p.hud_opaque_bg
                } else {
                    p.hud_bg
                };
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("kinolux_vol_tip_layer"),
                ));
                let galley =
                    painter.layout_no_wrap(lbl, egui::FontId::monospace(10.5), p.text_primary);
                let tip_r =
                    Rect::from_center_size(tip_anchor, galley.size() + Vec2::new(10.0, 4.0));
                painter.rect(
                    tip_r,
                    CornerRadius::same(RADIUS_SM as u8),
                    bg,
                    Stroke::new(1.0_f32, p.hairline_strong),
                    egui::StrokeKind::Inside,
                );
                painter.galley(tip_r.min + Vec2::new(5.0, 2.0), galley, p.text_primary);
                vol_tip_rect = Some(tip_r.expand(1.0));
            }
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new("kinolux_vol_tip_rect"), vol_tip_rect);
            });
        });
    });

    actions
}

fn render_seekbar(
    ui: &mut egui::Ui,
    position: f64,
    duration: f64,
    loop_a: Option<f64>,
    loop_b: Option<f64>,
    chapters: &[ChapterInfo],
) -> Option<f64> {
    let p = pal();
    let can_seek = duration.is_finite() && duration > 0.0;
    let desired = Vec2::new(ui.available_width(), 20.0);
    let sense = if can_seek {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(desired, sense);
    if can_seek && (resp.hovered() || resp.dragged()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let cy = rect.center().y;
    let rail_h = if can_seek && (resp.hovered() || resp.dragged()) {
        5.0
    } else {
        3.2
    };
    let rail_rect = Rect::from_min_max(
        Pos2::new(rect.left(), cy - rail_h * 0.5),
        Pos2::new(rect.right(), cy + rail_h * 0.5),
    );
    ui.painter()
        .rect_filled(rail_rect, CornerRadius::same(3), p.seek_rail);

    if !can_seek {
        ui.ctx().data_mut(|d| {
            d.insert_temp::<Option<(f64, f32, f32, Option<String>)>>(
                egui::Id::new("kinolux_seek_hover"),
                None,
            );
        });
        return None;
    }

    let rail_w = rail_rect.width().max(1.0);
    let frac = safe_clamp_f64(position / duration, 0.0, 1.0) as f32;

    if let (Some(a), Some(b)) = (loop_a, loop_b) {
        let fa = safe_clamp_f64(a / duration, 0.0, 1.0) as f32;
        let fb = safe_clamp_f64(b / duration, 0.0, 1.0) as f32;
        let ab_rect = Rect::from_min_max(
            Pos2::new(rail_rect.left() + fa.min(fb) * rail_w, rail_rect.top()),
            Pos2::new(rail_rect.left() + fa.max(fb) * rail_w, rail_rect.bottom()),
        );
        ui.painter().rect_filled(
            ab_rect,
            CornerRadius::same(3),
            Color32::from_rgba_unmultiplied(208, 160, 74, 180),
        );
    }

    let fill_x = rail_rect.left() + frac * rail_w;
    let fill_rect = Rect::from_min_max(rail_rect.left_top(), Pos2::new(fill_x, rail_rect.bottom()));
    ui.painter()
        .rect_filled(fill_rect, CornerRadius::same(3), p.accent);

    for ch in chapters {
        if !ch.time.is_finite() || ch.time <= 0.5 || ch.time >= duration {
            continue;
        }
        let cf = safe_clamp_f64(ch.time / duration, 0.0, 1.0) as f32;
        let cx = rail_rect.left() + cf * rail_w;
        ui.painter().line_segment(
            [
                Pos2::new(cx, rail_rect.top() - 1.0),
                Pos2::new(cx, rail_rect.bottom() + 1.0),
            ],
            Stroke::new(1.5_f32, p.studio_bg),
        );
    }

    let bookmarks = ui.ctx().data(|d| {
        d.get_temp::<Vec<f64>>(egui::Id::new("kinolux_seekbar_bookmarks"))
            .unwrap_or_default()
    });
    render_seekbar_bookmarks(ui.painter(), rail_rect, duration, &bookmarks);

    let mut target = None;
    let mut hover_data: Option<(f64, f32, f32, Option<String>)> = None;
    let is_interacting = resp.clicked() || resp.dragged();
    let ptr_pos = if is_interacting {
        resp.interact_pointer_pos().or_else(|| resp.hover_pos())
    } else {
        resp.hover_pos()
    };
    if let Some(pos) = ptr_pos {
        let hf = safe_clamp_f32((pos.x - rail_rect.left()) / rail_w, 0.0, 1.0);
        let ht = hf as f64 * duration;
        let ch_name = chapters
            .iter()
            .rev()
            .find(|c| c.time <= ht)
            .map(|c| c.title.clone())
            .filter(|s| !s.is_empty());
        let cx = rail_rect.left() + hf * rail_w;
        hover_data = Some((ht, cx, rect.top(), ch_name));

        if is_interacting {
            target = Some(ht);
        }
    }
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::new("kinolux_seek_hover"), hover_data);
    });

    if resp.hovered() || resp.dragged() {
        ui.painter()
            .circle_filled(Pos2::new(fill_x, cy), 6.0, p.accent);
    }

    let a_only = loop_a.is_some() && loop_b.is_none();
    if let Some(a) = loop_a {
        let ax = rail_rect.left() + safe_clamp_f64(a / duration, 0.0, 1.0) as f32 * rail_w;
        if a_only {
            ui.painter().line_segment(
                [Pos2::new(ax, cy - 7.5), Pos2::new(ax, cy + 7.5)],
                Stroke::new(2.5_f32, AMBER),
            );
            ui.painter().text(
                Pos2::new(ax, cy - 8.5),
                egui::Align2::CENTER_BOTTOM,
                "A",
                egui::FontId::monospace(9.5),
                AMBER,
            );
        } else {
            ui.painter().line_segment(
                [Pos2::new(ax, cy - 6.0), Pos2::new(ax, cy + 6.0)],
                Stroke::new(2.0_f32, AMBER),
            );
        }
    }
    if let Some(b) = loop_b {
        let bx = rail_rect.left() + safe_clamp_f64(b / duration, 0.0, 1.0) as f32 * rail_w;
        ui.painter().line_segment(
            [Pos2::new(bx, cy - 6.0), Pos2::new(bx, cy + 6.0)],
            Stroke::new(2.0_f32, AMBER),
        );
    }

    target
}

/// Center-aligned floating playback speed menu anchored directly above the speed pill button.
/// Uses the exact same surface/border/radius tokens as Stats HUD and Seek Preview Card.
/// Returns `(picked_speed, popup_outer_rect, pointer_outside)`.
fn render_speed_popup(
    ctx: &egui::Context,
    anchor: Rect,
    current_speed: f64,
    opaque_bg: bool,
) -> (Option<f64>, Rect, bool) {
    let p = pal();
    const SPEEDS: &[f64] = &[4.0, 3.0, 2.0, 1.75, 1.5, 1.25, 1.0, 0.75, 0.5, 0.25];
    let item_h = 26.0;
    let item_gap = 2.0;
    let inner_pad = Vec2::new(6.0, 6.0);
    let popup_w = 104.0;
    let full_popup_h =
        SPEEDS.len() as f32 * item_h + (SPEEDS.len() - 1) as f32 * item_gap + inner_pad.y * 2.0;

    let screen = ctx.screen_rect();
    let top_limit = screen.top() + TOPBAR_HEIGHT + 4.0;
    let avail_h = (anchor.top() - 8.0 - top_limit).max(60.0);
    let popup_h = full_popup_h.min(avail_h);
    let needs_scroll = full_popup_h > avail_h + 0.5;
    let min_x = screen.left() + 8.0;
    let max_x = (screen.right() - popup_w - 8.0).max(min_x);
    let x = safe_clamp_f32(anchor.center().x - popup_w * 0.5, min_x, max_x);
    let y = (anchor.top() - popup_h - 8.0).max(top_limit);
    let popup_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(popup_w, popup_h));

    let bg = if opaque_bg {
        p.hud_opaque_bg
    } else {
        p.hud_bg
    };

    let mut picked = None;
    let resp = egui::Area::new(egui::Id::new("kinolux_speed_popup_area"))
        .order(egui::Order::Tooltip)
        .fixed_pos(popup_rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, p.hairline_strong))
                .corner_radius(CornerRadius::same(RADIUS_MD as u8))
                .inner_margin(Margin::symmetric(inner_pad.x as i8, inner_pad.y as i8))
                .show(ui, |ui| {
                    let row_w = popup_w - inner_pad.x * 2.0;
                    ui.set_width(row_w);
                    let mut draw_items = |ui: &mut egui::Ui| {
                        ui.spacing_mut().item_spacing.y = item_gap;
                        for &spd in SPEEDS {
                            let is_normal = (spd - 1.0).abs() < 0.01;
                            let selected = (current_speed - spd).abs() < 0.01;
                            let (r, row_resp) = ui.allocate_exact_size(
                                Vec2::new(row_w, item_h),
                                egui::Sense::click(),
                            );
                            if row_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if selected {
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::same(RADIUS_SM as u8),
                                    p.accent_soft,
                                );
                            } else if row_resp.hovered() {
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::same(RADIUS_SM as u8),
                                    p.surface_hover,
                                );
                            }
                            if selected {
                                ui.painter().circle_filled(
                                    Pos2::new(r.left() + 10.0, r.center().y),
                                    2.6,
                                    p.accent,
                                );
                            }
                            let text_col = if selected || row_resp.hovered() {
                                p.text_primary
                            } else {
                                p.text_secondary
                            };
                            let label = format_speed(spd);
                            ui.painter().text(
                                Pos2::new(r.left() + 20.0, r.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                egui::FontId::monospace(11.5),
                                text_col,
                            );
                            if is_normal {
                                ui.painter().text(
                                    Pos2::new(r.right() - 8.0, r.center().y),
                                    egui::Align2::RIGHT_CENTER,
                                    tr("正常", "Normal"),
                                    egui::FontId::proportional(10.0),
                                    if selected {
                                        p.text_secondary
                                    } else {
                                        p.text_muted
                                    },
                                );
                            }
                            if row_resp.clicked() {
                                picked = Some(spd);
                            }
                        }
                    };
                    if needs_scroll {
                        let inner_max_h = (popup_h - inner_pad.y * 2.0).max(32.0);
                        egui::ScrollArea::vertical()
                            .id_salt("kinolux_speed_popup_scroll")
                            .max_height(inner_max_h)
                            .auto_shrink([false, true])
                            .show(ui, draw_items);
                    } else {
                        draw_items(ui);
                    }
                });
        });

    let outer = resp.response.rect.expand(1.0);
    let outside = ctx.input(|i| {
        i.pointer
            .interact_pos()
            .or_else(|| i.pointer.hover_pos())
            .map(|pos| !outer.contains(pos))
            .unwrap_or(true)
    });
    (picked, outer, outside)
}

/// Sleek slim volume slider matching the seekbar aesthetic, with a 100% boost marker
/// and floating percentage readout anchor (painted on tooltip layer to avoid clipping).
fn render_volume_slider(
    ui: &mut egui::Ui,
    volume: f64,
    muted: bool,
    width: f32,
) -> (Option<f64>, Option<(Pos2, String)>) {
    let p = pal();
    let desired = Vec2::new(width, 22.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click_and_drag());
    let active = resp.hovered() || resp.dragged();
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let cy = rect.center().y;
    let rail_h = if active { 4.8 } else { 3.2 };
    let rail_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 4.0, cy - rail_h * 0.5),
        Pos2::new(rect.right() - 4.0, cy + rail_h * 0.5),
    );
    ui.painter()
        .rect_filled(rail_rect, CornerRadius::same(3), p.seek_rail);

    let rail_w = rail_rect.width().max(1.0);
    let frac = if muted {
        0.0
    } else {
        safe_clamp_f64(volume / MAX_VOLUME, 0.0, 1.0) as f32
    };
    let fill_x = rail_rect.left() + frac * rail_w;
    let fill_rect = Rect::from_min_max(rail_rect.left_top(), Pos2::new(fill_x, rail_rect.bottom()));
    let fill_col = if muted { p.text_muted } else { p.accent };
    ui.painter()
        .rect_filled(fill_rect, CornerRadius::same(3), fill_col);

    // Subtle tick at 100% so normal vs gain-boost zone (100-MAX_VOLUME%) is immediately readable.
    let mid_x = rail_rect.center().x;
    ui.painter().line_segment(
        [
            Pos2::new(mid_x, rail_rect.top() - 1.5),
            Pos2::new(mid_x, rail_rect.bottom() + 1.5),
        ],
        Stroke::new(1.0_f32, p.hairline_strong),
    );

    let knob_r = if active { 5.4 } else { 3.8 };
    ui.painter()
        .circle_filled(Pos2::new(fill_x, cy), knob_r, fill_col);

    let tip = if active {
        let lbl = if muted {
            tr("静音", "Muted").to_string()
        } else {
            format!("{:.0}%", volume)
        };
        let min_x = rect.left() + 18.0;
        let max_x = (rect.right() - 18.0).max(min_x);
        let tip_pos = Pos2::new(safe_clamp_f32(fill_x, min_x, max_x), rect.top() - 12.0);
        Some((tip_pos, lbl))
    } else {
        None
    };

    let new_vol = if resp.clicked() || resp.dragged() {
        resp.interact_pointer_pos().map(|pos| {
            let f = safe_clamp_f32((pos.x - rail_rect.left()) / rail_w, 0.0, 1.0);
            (f as f64 * MAX_VOLUME).round()
        })
    } else {
        None
    };
    (new_vol, tip)
}

/// Renders the floating seekbar hover preview card (video frame thumbnail + timestamp + chapter)
/// and returns its bounding rect so D3D11 `SetWindowRgn` can cut a clean hole behind it.
pub fn render_seek_preview_card(
    ctx: &egui::Context,
    video_rect: Rect,
    hover_time: f64,
    hover_x: f32,
    bar_top: f32,
    chapter: Option<&str>,
    tex: Option<&egui::TextureHandle>,
    opaque_bg: bool,
) -> Rect {
    let p = pal();
    let label = match chapter {
        Some(name) if !name.is_empty() => format!("{}  {}", format_time(hover_time), name),
        _ => format_time(hover_time),
    };
    let bg = if opaque_bg {
        p.hud_opaque_bg
    } else {
        p.hud_bg
    };

    if let Some(texture) = tex {
        let img_w = super::seek_preview::PREVIEW_W as f32;
        let img_h = super::seek_preview::PREVIEW_H as f32;
        let card_w = img_w + 8.0;
        let card_h = img_h + 26.0;
        let min_cx = video_rect.left() + card_w * 0.5 + 8.0;
        let max_cx = (video_rect.right() - card_w * 0.5 - 8.0).max(min_cx);
        let cx = safe_clamp_f32(hover_x, min_cx, max_cx);
        let top_y = (bar_top - card_h - 10.0).max(video_rect.top() + 8.0);
        let card_rect = Rect::from_min_size(Pos2::new(cx - card_w * 0.5, top_y), Vec2::new(card_w, card_h));

        egui::Area::new(egui::Id::new("kinolux_seek_preview_card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(card_rect.min)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, p.hairline_strong))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(4))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.image((texture.id(), Vec2::new(img_w, img_h)));
                            ui.label(
                                egui::RichText::new(truncate_chars(&label, 28))
                                    .size(11.0)
                                    .monospace()
                                    .color(p.text_primary),
                            );
                        });
                    });
            });
        card_rect.expand(1.0)
    } else {
        let galley = ctx.fonts(|f| {
            f.layout_no_wrap(label.clone(), egui::FontId::monospace(11.0), p.text_primary)
        });
        let box_sz = galley.size() + Vec2::new(14.0, 7.0);
        let min_cx = video_rect.left() + box_sz.x * 0.5 + 8.0;
        let max_cx = (video_rect.right() - box_sz.x * 0.5 - 8.0).max(min_cx);
        let cx = safe_clamp_f32(hover_x, min_cx, max_cx);
        let tip_rect = Rect::from_center_size(Pos2::new(cx, bar_top - 14.0), box_sz);
        egui::Area::new(egui::Id::new("kinolux_seek_preview_card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(tip_rect.min)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, p.hairline_strong))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(label)
                                .size(11.0)
                                .monospace()
                                .color(p.text_primary),
                        );
                    });
            });
        tip_rect.expand(1.0)
    }
}

fn layout_osd_toast(
    ctx: &egui::Context,
    video_rect: Rect,
    text: &str,
    color: Color32,
) -> (std::sync::Arc<egui::Galley>, Rect) {
    let max_box_w = (video_rect.width() - 48.0).max(120.0);
    let max_text_w = (max_box_w - 24.0).max(96.0);
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat::simple(egui::FontId::proportional(13.0), color),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 3,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ctx.fonts(|f| f.layout_job(job));
    let box_sz = galley.size() + Vec2::new(24.0, 12.0);
    let center_y = video_rect.top() + (box_sz.y * 0.5 + 8.0).max(34.0);
    let box_rect = Rect::from_center_size(Pos2::new(video_rect.center().x, center_y), box_sz);
    (galley, box_rect)
}

pub fn osd_toast_rect(ctx: &egui::Context, video_rect: Rect, text: &str) -> Rect {
    let p = pal();
    layout_osd_toast(ctx, video_rect, text, p.text_primary).1
}

pub fn render_osd_toast(ui: &mut egui::Ui, video_rect: Rect, text: &str, alpha: f32) {
    let p = pal();
    if alpha <= 0.02 || text.is_empty() {
        return;
    }
    let text_col = apply_alpha(p.text_primary, alpha);
    let (galley, box_rect) = layout_osd_toast(ui.ctx(), video_rect, text, text_col);
    let bg = if alpha >= 0.99 {
        p.hud_opaque_bg
    } else {
        apply_alpha(p.hud_bg, alpha)
    };
    ui.painter().rect(
        box_rect,
        CornerRadius::same(10),
        bg,
        Stroke::new(1.0_f32, apply_alpha(p.hairline_strong, alpha)),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(box_rect.min + Vec2::new(12.0, 6.0), galley, text_col);
}

pub fn render_stats_hud(
    ctx: &egui::Context,
    video_rect: Rect,
    stats: &MediaStats,
    ai_cfg: &AiInterpConfig,
    display_hz: u32,
    opaque_bg: bool,
) -> (bool, Rect) {
    let p = pal();
    let mut close_clicked = false;
    let pos = Pos2::new(video_rect.left() + 14.0, video_rect.top() + 14.0);
    let fill = if opaque_bg {
        p.hud_opaque_bg
    } else {
        p.hud_bg
    };
    let rtx_supported = ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new("kinolux_hud_rtx_supported"))
            .unwrap_or(true)
    });
    let resp = egui::Area::new(egui::Id::new("kinolux_stats_hud"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0_f32, p.hairline_strong))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    let max_hud_w = safe_clamp_f32(video_rect.width() - 28.0, 220.0, 420.0);
                    ui.set_min_width(max_hud_w.min(292.0));
                    ui.set_max_width(max_hud_w);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(tr("实时播放参数", "Stats HUD"))
                                .size(11.5)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(
                                ui,
                                Icon::Close,
                                20.0,
                                false,
                                tr("关闭参数面板 (Tab)", "Close Stats HUD (Tab)"),
                            )
                            .clicked()
                            {
                                close_clicked = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let has_video =
                        stats.width > 0 || stats.height > 0 || !stats.video_codec.is_empty();
                    let short_codec = stats
                        .video_codec
                        .split(" / ")
                        .next()
                        .unwrap_or(&stats.video_codec);
                    let hw = if stats.hwdec_current.is_empty() {
                        "sw"
                    } else {
                        &stats.hwdec_current
                    };
                    let hz = if stats.display_fps > 1.0 {
                        stats.display_fps
                    } else {
                        display_hz as f64
                    };
                    if has_video {
                        stat_row(
                            ui,
                            tr("视频解码", "Video Decoder"),
                            &format!("{} ({hw})", empty_dash(short_codec)),
                        );
                        let res_str = if stats.video_out_w > 0
                            && stats.video_out_h > 0
                            && (stats.video_out_w != stats.width
                                || stats.video_out_h != stats.height)
                        {
                            format!(
                                "{}×{} → {}×{} ({})",
                                stats.width,
                                stats.height,
                                stats.video_out_w,
                                stats.video_out_h,
                                empty_dash(&stats.video_format)
                            )
                        } else {
                            format!(
                                "{} × {} ({})",
                                stats.width,
                                stats.height,
                                empty_dash(&stats.video_format)
                            )
                        };
                        stat_row(ui, tr("分辨率", "Resolution"), &res_str);
                        stat_row(
                            ui,
                            tr("帧率", "Frame Rate"),
                            &format!(
                                "{:.2} → {:.1} fps ({:.0} Hz)",
                                stats.container_fps, stats.estimated_vf_fps, hz
                            ),
                        );
                        stat_row(
                            ui,
                            tr("视频码率", "Video Bitrate"),
                            &format_bitrate(stats.video_bitrate),
                        );
                        stat_row(
                            ui,
                            tr("色彩空间", "Color Space"),
                            &format!(
                                "{} / {}",
                                empty_dash(&stats.colormatrix),
                                empty_dash(&stats.primaries)
                            ),
                        );
                    }
                    let has_audio = !stats.audio_codec.is_empty()
                        || !stats.audio_channels.is_empty()
                        || stats.audio_samplerate > 0;
                    if has_audio {
                        stat_row(
                            ui,
                            tr("音频", "Audio"),
                            &format!(
                                "{} / {}ch / {} Hz",
                                empty_dash(&stats.audio_codec),
                                empty_dash(&stats.audio_channels),
                                stats.audio_samplerate
                            ),
                        );
                    } else {
                        stat_row(ui, tr("音频", "Audio"), tr("无音轨", "No Audio"));
                    }
                    if has_video {
                        stat_row(
                            ui,
                            tr("音视频同步", "A/V Sync"),
                            &format!("{:+.3} s", stats.av_sync),
                        );
                        stat_row(
                            ui,
                            tr("丢帧 (渲染/解码)", "Dropped (VO/Dec)"),
                            &format!("{} / {}", stats.dropped_frames, stats.decoder_dropped_frames),
                        );
                        let rtx_str = if rtx_supported {
                            let vsr = if ai_cfg.rtx_vsr_enabled {
                                format!("VSR {:.1}×", ai_cfg.rtx_vsr_scale)
                            } else {
                                tr("VSR 关", "VSR Off").to_string()
                            };
                            let hdr = if ai_cfg.rtx_hdr_enabled {
                                tr("HDR 开", "HDR On")
                            } else {
                                tr("HDR 关", "HDR Off")
                            };
                            format!("{vsr} · {hdr}")
                        } else {
                            tr("当前环境不支持", "Not supported").to_string()
                        };
                        stat_row(ui, tr("RTX 增强", "RTX Enhance"), &rtx_str);
                        let ai_str = match ai_cfg.mode {
                            InterpMode::Off => tr("关闭", "Off"),
                            InterpMode::SmoothMotion => tr("GPU 平滑增强", "GPU Smooth"),
                        };
                        stat_row(ui, tr("补帧增强", "Frame Interp"), ai_str);
                    }
                });
        });
    (close_clicked, resp.response.rect)
}

fn stat_row(ui: &mut egui::Ui, k: &str, v: &str) {
    let p = pal();
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(104.0, 15.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(104.0);
                ui.label(egui::RichText::new(k).size(11.0).color(p.text_secondary));
            },
        );
        let avail_w = ui.available_width().max(40.0);
        let font = egui::FontId::monospace(11.0);
        let full_w = ui
            .painter()
            .layout_no_wrap(v.to_string(), font.clone(), p.text_primary)
            .size()
            .x;
        let lbl_resp = ui.allocate_ui_with_layout(
            Vec2::new(avail_w, 15.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_max_width(avail_w);
                ui.add(
                    egui::Label::new(egui::RichText::new(v).size(11.0).monospace().color(p.text_primary))
                        .truncate(),
                )
            },
        );
        if full_w > avail_w + 0.5 {
            lbl_resp.inner.on_hover_text(v);
        }
    });
}

fn empty_dash(s: &str) -> &str {
    if s.is_empty() {
        "-"
    } else {
        s
    }
}

fn safe_clamp_f32(val: f32, min_v: f32, max_v: f32) -> f32 {
    let lo = if min_v.is_finite() { min_v } else { 0.0 };
    let hi = if max_v.is_finite() { max_v.max(lo) } else { lo };
    if val.is_finite() {
        val.clamp(lo, hi)
    } else {
        lo
    }
}

fn safe_clamp_f64(val: f64, min_v: f64, max_v: f64) -> f64 {
    let lo = if min_v.is_finite() { min_v } else { 0.0 };
    let hi = if max_v.is_finite() { max_v.max(lo) } else { lo };
    if val.is_finite() {
        val.clamp(lo, hi)
    } else {
        lo
    }
}

fn apply_alpha(c: Color32, a: f32) -> Color32 {
    let f = safe_clamp_f32(a, 0.0, 1.0);
    Color32::from_rgba_premultiplied(
        (c.r() as f32 * f).round() as u8,
        (c.g() as f32 * f).round() as u8,
        (c.b() as f32 * f).round() as u8,
        (c.a() as f32 * f).round() as u8,
    )
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
