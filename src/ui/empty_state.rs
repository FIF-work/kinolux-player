//! Adaptive Dark / Light minimalist empty-state landing canvas.

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Stroke, Vec2};

use crate::config::RecentEntry;
use crate::i18n::{is_en, tr};
use crate::media::{clean_media_title, format_time};

use super::icons::{paint_aperture_logo, paint_icon, Icon};
use super::theme::pal;

pub enum EmptyAction {
    OpenFile,
    OpenFolder,
    OpenUrl,
    OpenLibrary,
    PlayRecent(String),
    RemoveRecent(String),
}

pub fn render_empty_state(
    ui: &mut egui::Ui,
    rect: Rect,
    recent: &[RecentEntry],
    mpv_error: Option<&str>,
) -> Option<EmptyAction> {
    let p = pal();
    let mut action = None;

    ui.painter().rect_filled(rect, 0.0, p.studio_bg);
    if rect.width() < 120.0 || rect.height() < 120.0 {
        return None;
    }

    // Center content vertically inside the REAL visible area (excluding any docked inspector drawer).
    let compact_h = rect.height() < 520.0;
    let logo_box = if compact_h { 52.0 } else { 72.0 };
    let logo_radius = if compact_h { 22.0 } else { 30.0 };
    let logo_title_gap = if compact_h { 10.0 } else { 16.0 };
    let title_size = if compact_h { 19.0 } else { 22.0 };
    let subtitle_btn_gap = if compact_h { 14.0 } else { 22.0 };
    let btn_hint_gap = if compact_h { 8.0 } else { 12.0 };
    let recent_gap = if compact_h { 14.0 } else { 24.0 };
    let row_h = if compact_h { 26.0 } else { 30.0 };
    let card_pad_v = if compact_h { 8 } else { 12 };

    let recent_count = recent.len().min(5);
    let recent_h = if recent_count > 0 {
        (card_pad_v as f32 * 2.0 + 24.0) + recent_count as f32 * (row_h + 4.0)
    } else {
        0.0
    };
    let err_h = if mpv_error.is_some() { 54.0 } else { 0.0 };
    let content_h = logo_box
        + logo_title_gap
        + (title_size + 6.0)
        + 22.0
        + err_h
        + subtitle_btn_gap
        + 38.0
        + btn_hint_gap
        + 18.0
        + if recent_count > 0 {
            recent_gap + recent_h
        } else {
            0.0
        };
    let min_top_pad = if compact_h { 14.0 } else { 28.0 };
    let top_pad = ((rect.height() - content_h) * 0.42).max(min_top_pad);

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect);
        egui::ScrollArea::vertical()
            .id_salt("kinolux_empty_state_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(rect.width());
                ui.vertical_centered(|ui| {
                    ui.add_space(top_pad);

                    let (logo_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(logo_box), egui::Sense::hover());
                    paint_aperture_logo(ui.painter(), logo_rect.center(), logo_radius);

                    ui.add_space(logo_title_gap);
                    ui.label(
                        egui::RichText::new("Kinolux Player")
                            .size(title_size)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(if compact_h { 3.0 } else { 5.0 });
                    ui.label(
                        egui::RichText::new(tr(
                            "拖入任意视频、音频或字幕文件即可开始播放",
                            "Drop any video, audio, or subtitle file to start playing",
                        ))
                        .size(12.5)
                        .color(p.text_secondary),
                    );

                    if let Some(err) = mpv_error {
                        ui.add_space(if compact_h { 10.0 } else { 14.0 });
                        let err_fill = Color32::from_rgba_unmultiplied(
                            p.status_danger.r(),
                            p.status_danger.g(),
                            p.status_danger.b(),
                            if p.is_dark { 36 } else { 22 },
                        );
                        let err_border = Color32::from_rgba_unmultiplied(
                            p.status_danger.r(),
                            p.status_danger.g(),
                            p.status_danger.b(),
                            if p.is_dark { 145 } else { 115 },
                        );
                        egui::Frame::new()
                            .fill(err_fill)
                            .stroke(Stroke::new(1.0_f32, err_border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_max_width((rect.width() - 64.0).max(160.0).min(480.0));
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let (dot_r, _) = ui.allocate_exact_size(
                                        Vec2::new(6.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        dot_r.center(),
                                        3.0,
                                        p.status_danger,
                                    );
                                    ui.label(
                                        egui::RichText::new(err)
                                            .size(12.0)
                                            .color(p.text_primary),
                                    );
                                });
                            });
                    }

                    ui.add_space(subtitle_btn_gap);
                    let gap = 8.0;
                    let btn_w = safe_clamp_f32(
                        (rect.width() - 48.0 - gap * 3.0) / 4.0,
                        64.0,
                        108.0,
                    );
                    let total_w = btn_w * 4.0 + gap * 3.0;
                    let (row_rect, _) =
                        ui.allocate_exact_size(Vec2::new(total_w, 38.0), egui::Sense::hover());
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(row_rect), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            if primary_action_btn(
                                ui,
                                Icon::FileOpen,
                                tr("打开文件", "Open File"),
                                true,
                                btn_w,
                            )
                            .clicked()
                            {
                                action = Some(EmptyAction::OpenFile);
                            }
                            if primary_action_btn(
                                ui,
                                Icon::Library,
                                tr("影视厅", "Library"),
                                false,
                                btn_w,
                            )
                            .clicked()
                            {
                                action = Some(EmptyAction::OpenLibrary);
                            }
                            if primary_action_btn(
                                ui,
                                Icon::Folder,
                                tr("打开目录", "Open Folder"),
                                false,
                                btn_w,
                            )
                            .clicked()
                            {
                                action = Some(EmptyAction::OpenFolder);
                            }
                            if primary_action_btn(
                                ui,
                                Icon::Globe,
                                tr("网络流", "Network URL"),
                                false,
                                btn_w,
                            )
                            .clicked()
                            {
                                action = Some(EmptyAction::OpenUrl);
                            }
                        });
                    });

                    ui.add_space(btn_hint_gap);
                    ui.allocate_ui_with_layout(
                        Vec2::new((rect.width() - 48.0).max(160.0), 0.0),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.label(
                                egui::RichText::new(tr(
                                    "支持 MKV / MP4 / AVI / MOV / WebM / TS / FLAC 及 ASS / SRT / PGS / VobSub 双字幕",
                                    "Supports MKV / MP4 / AVI / MOV / WebM / TS / FLAC and dual ASS / SRT / PGS / VobSub subtitles",
                                ))
                                .size(11.0)
                                .color(p.text_muted),
                            );
                        },
                    );

                    if !recent.is_empty() {
                        ui.add_space(recent_gap);
                        let list_w = safe_clamp_f32(rect.width() - 48.0, 200.0, 500.0);
                        let card_stroke = if p.card_border == Color32::TRANSPARENT {
                            Stroke::NONE
                        } else {
                            Stroke::new(1.0_f32, p.card_border)
                        };
                        egui::Frame::new()
                            .fill(p.card_bg)
                            .stroke(card_stroke)
                            .corner_radius(CornerRadius::same(super::theme::RADIUS_MD as u8))
                            .inner_margin(Margin::symmetric(14, card_pad_v))
                            .show(ui, |ui| {
                                ui.set_width(list_w);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(tr("最近播放", "Recent"))
                                            .size(11.5)
                                            .color(p.text_muted),
                                    );
                                });
                                ui.add_space(if compact_h { 4.0 } else { 6.0 });

                                for entry in recent.iter().take(5) {
                                    let is_missing = is_local_path_missing(&entry.path);
                                    let (row_rect, row_resp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), row_h),
                                        egui::Sense::hover(),
                                    );
                                    let del_size = 22.0;
                                    let del_rect = Rect::from_center_size(
                                        Pos2::new(
                                            row_rect.right() - del_size * 0.5,
                                            row_rect.center().y,
                                        ),
                                        Vec2::splat(del_size),
                                    );
                                    let meta_text = if is_missing {
                                        tr("文件不存在", "File not found").to_string()
                                    } else if entry.duration > 1.0 {
                                        format!(
                                            "{} / {}",
                                            format_time(entry.position),
                                            format_time(entry.duration)
                                        )
                                    } else {
                                        String::new()
                                    };
                                    let meta_color = if is_missing {
                                        apply_alpha(p.status_danger, 0.8)
                                    } else {
                                        p.text_muted
                                    };
                                    let meta_galley = (!meta_text.is_empty()).then(|| {
                                        ui.painter().layout_no_wrap(
                                            meta_text,
                                            if is_missing {
                                                egui::FontId::proportional(10.5)
                                            } else {
                                                egui::FontId::monospace(10.5)
                                            },
                                            meta_color,
                                        )
                                    });
                                    let meta_w = meta_galley
                                        .as_ref()
                                        .map(|g| g.size().x + 12.0)
                                        .unwrap_or(0.0);

                                    let main_rect = Rect::from_min_max(
                                        row_rect.left_top(),
                                        Pos2::new(
                                            (del_rect.left() - 6.0).max(row_rect.left()),
                                            row_rect.bottom(),
                                        ),
                                    );
                                    let main_resp = ui.interact(
                                        main_rect,
                                        egui::Id::new(("kinolux_recent_row", &entry.path)),
                                        egui::Sense::click(),
                                    );
                                    let del_resp = ui.interact(
                                        del_rect,
                                        egui::Id::new(("kinolux_recent_del", &entry.path)),
                                        egui::Sense::click(),
                                    );

                                    if main_resp.hovered()
                                        || del_resp.hovered()
                                        || row_resp.hovered()
                                    {
                                        if main_resp.hovered() || del_resp.hovered() {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        ui.painter().rect_filled(
                                            row_rect,
                                            CornerRadius::same(7),
                                            p.surface_hover,
                                        );
                                    }

                                    // Strictly non-overlapping, left-aligned, clipped title!
                                    let title_left = row_rect.left() + 8.0;
                                    let title_right = (del_rect.left() - meta_w - 8.0)
                                        .max(title_left + 40.0)
                                        .min(del_rect.left().max(title_left));
                                    let title_area = Rect::from_min_max(
                                        Pos2::new(title_left, row_rect.top()),
                                        Pos2::new(title_right, row_rect.bottom()),
                                    );
                                    let title_color = if is_missing {
                                        apply_alpha(p.text_muted, 0.72)
                                    } else {
                                        p.text_primary
                                    };
                                    let clean_title = clean_media_title(&entry.title);
                                    let mut job = egui::text::LayoutJob::single_section(
                                        clean_title,
                                        egui::TextFormat::simple(
                                            egui::FontId::proportional(12.2),
                                            title_color,
                                        ),
                                    );
                                    job.wrap = egui::text::TextWrapping {
                                        max_rows: 1,
                                        break_anywhere: true,
                                        overflow_character: Some('…'),
                                        max_width: title_area.width().max(1.0),
                                    };
                                    let tg = ui.painter().layout_job(job);
                                    let tp = ui.painter().with_clip_rect(title_area);
                                    tp.galley(
                                        Pos2::new(
                                            title_area.left(),
                                            row_rect.center().y - tg.size().y * 0.5,
                                        ),
                                        tg,
                                        title_color,
                                    );

                                    // Right-aligned timestamp / missing badge (guaranteed clear of title!)
                                    if let Some(gg) = meta_galley {
                                        ui.painter().galley(
                                            Pos2::new(
                                                del_rect.left() - gg.size().x - 10.0,
                                                row_rect.center().y - gg.size().y * 0.5,
                                            ),
                                            gg,
                                            meta_color,
                                        );
                                    }

                                    // Subtle remove × button
                                    if del_resp.hovered() {
                                        ui.painter().rect_filled(
                                            del_rect,
                                            CornerRadius::same(5),
                                            p.surface_active,
                                        );
                                    }
                                    paint_icon(
                                        ui.painter(),
                                        Icon::Close,
                                        del_rect.shrink(6.0),
                                        if del_resp.hovered() {
                                            p.text_primary
                                        } else {
                                            p.text_muted
                                        },
                                    );

                                    let hover_tip = if is_missing {
                                        if is_en() {
                                            format!("{} (File not found)", entry.path)
                                        } else {
                                            format!("{} (文件不存在)", entry.path)
                                        }
                                    } else {
                                        entry.path.clone()
                                    };
                                    if main_resp.on_hover_text(hover_tip).clicked() {
                                        action = Some(EmptyAction::PlayRecent(entry.path.clone()));
                                    }
                                    if del_resp.on_hover_text(tr("移除记录", "Remove")).clicked() {
                                        action =
                                            Some(EmptyAction::RemoveRecent(entry.path.clone()));
                                    }
                                }
                            });
                    }

                    ui.add_space(if compact_h { 14.0 } else { 20.0 });
                });
            });
    });

    action
}

fn is_local_path_missing(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    let is_url = path.contains("://") && !low.starts_with("file://");
    let is_unc = path.starts_with("\\\\");
    !is_url && !is_unc && !std::path::Path::new(path).exists()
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

fn apply_alpha(c: Color32, a: f32) -> Color32 {
    let f = safe_clamp_f32(a, 0.0, 1.0);
    Color32::from_rgba_premultiplied(
        (c.r() as f32 * f).round() as u8,
        (c.g() as f32 * f).round() as u8,
        (c.b() as f32 * f).round() as u8,
        (c.a() as f32 * f).round() as u8,
    )
}

fn primary_action_btn(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    primary: bool,
    width: f32,
) -> egui::Response {
    let p = pal();
    let size = Vec2::new(width, 36.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let fill = if primary {
        if resp.hovered() {
            p.play_hover
        } else {
            p.accent
        }
    } else if resp.hovered() {
        p.surface_hover
    } else {
        p.surface
    };
    let fg = if primary { p.accent_fg } else { p.text_primary };
    let stroke = Stroke::NONE;
    ui.painter()
        .rect(rect, CornerRadius::same(8), fill, stroke, egui::StrokeKind::Inside);

    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(12.2),
        fg,
    );
    let icon_sz = 14.0;
    let inner_gap = 6.0;
    let content_w = icon_sz + inner_gap + galley.size().x;
    let start_x = rect.center().x - content_w * 0.5;
    let icon_rect = Rect::from_center_size(
        Pos2::new(start_x + icon_sz * 0.5, rect.center().y),
        Vec2::splat(icon_sz),
    );
    paint_icon(ui.painter(), icon, icon_rect, fg);
    ui.painter().galley(
        Pos2::new(
            start_x + icon_sz + inner_gap,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    resp
}
