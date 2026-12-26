//! Crisp monochrome geometric vector icons rendered via `egui::Painter` (zero emojis, zero glyph tofu).

use std::f32::consts::PI;

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, Vec2};

use super::theme::{pal, snap_px};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    #[allow(dead_code)] // Retained for backward API compatibility.
    Stop,
    Prev,
    Next,
    #[allow(dead_code)] // Retained for backward API compatibility.
    StepBack,
    #[allow(dead_code)] // Retained for backward API compatibility.
    StepFwd,
    VolumeHigh,
    VolumeLow,
    VolumeMute,
    Subtitle,
    Audio,
    Video,
    Spark,
    Playlist,
    Settings,
    Fullscreen,
    ExitFullscreen,
    Pin,
    Camera,
    Folder,
    FileOpen,
    Globe,
    #[allow(dead_code)] // Retained for backward API compatibility.
    Repeat,
    #[allow(dead_code)] // Retained for backward API compatibility.
    Shuffle,
    #[allow(dead_code)] // Retained for backward API compatibility.
    LoopAB,
    Close,
    Minimize,
    Maximize,
    Restore,
    #[allow(dead_code)] // Retained for backward API compatibility.
    Plus,
    Trash,
    Up,
    Down,
    Reset,
    Info,
    #[allow(dead_code)] // Retained for backward API compatibility.
    Bookmark,
    #[allow(dead_code)] // Retained for backward API compatibility.
    Check,
    Sliders,
    Library,
}

fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Interactive icon button with smooth hover transition, press state, focus ring, and tooltip.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let p = pal();
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_responsive(resp.id.with("hov"), enabled && resp.hovered());
    let pressed = enabled && resp.is_pointer_button_down_on();

    if pressed {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), p.surface_active);
    } else if active {
        let fill = blend_color(p.accent_soft, p.surface_hover, hov * 0.45);
        ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    } else if hov > 0.01 {
        let fill = blend_color(Color32::TRANSPARENT, p.surface_hover, hov);
        ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    }

    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(8),
            Stroke::new(1.5_f32, p.focus_ring),
            egui::StrokeKind::Outside,
        );
    }

    let color = if !enabled {
        p.text_muted
    } else if active {
        p.text_primary
    } else {
        blend_color(p.text_secondary, p.text_primary, hov)
    };

    let shrink = size * if pressed {
        0.26
    } else if size <= 22.0 {
        0.20
    } else {
        0.23
    };
    paint_icon(ui.painter(), icon, rect.shrink(shrink), color);
    resp.on_hover_text(tooltip)
}

/// Prominent circular play/pause transport button.
pub fn play_circle_button(ui: &mut egui::Ui, paused: bool, size: f32) -> egui::Response {
    let p = pal();
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hov = ui
        .ctx()
        .animate_bool_responsive(resp.id.with("hov"), enabled && resp.hovered());
    let pressed = enabled && resp.is_pointer_button_down_on();
    let bg = if !enabled {
        p.surface
    } else if pressed {
        p.text_secondary
    } else {
        blend_color(p.accent, p.play_hover, hov)
    };
    let radius = size * if pressed { 0.47 } else { 0.5 };
    ui.painter().circle_filled(rect.center(), radius, bg);
    if resp.has_focus() {
        ui.painter().circle_stroke(
            rect.center(),
            size * 0.5 + 2.0,
            Stroke::new(1.5_f32, p.focus_ring),
        );
    }
    let icon = if paused { Icon::Play } else { Icon::Pause };
    let inner = rect.shrink(size * 0.28);
    let inner = if paused {
        inner.translate(Vec2::new(size * 0.035, 0.0))
    } else {
        inner
    };
    paint_icon(
        ui.painter(),
        icon,
        inner,
        if enabled { p.accent_fg } else { p.text_muted },
    );
    resp.on_hover_text(if paused {
        "播放 (Space)"
    } else {
        "暂停 (Space)"
    })
}

/// Renders a crisp monochrome vector icon inside `rect`, preserving the refined rounded
/// geometry while avoiding stacked anti-aliased vertex blobs that blur small icons.
pub fn paint_icon(painter: &egui::Painter, icon: Icon, rect: Rect, color: Color32) {
    let ctx = painter.ctx();
    let snap = |v: f32| snap_px(ctx, v);
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();
    let s = w.min(h);
    let stroke = Stroke::new((s * 0.105).clamp(1.2, 1.85), color);

    match icon {
        Icon::Play => {
            let pts = vec![
                Pos2::new(rect.left() + w * 0.18, rect.top() + h * 0.08),
                Pos2::new(rect.right() - w * 0.08, c.y),
                Pos2::new(rect.left() + w * 0.18, rect.bottom() - h * 0.08),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Pause => {
            let bw = (w * 0.24).max(2.0);
            let left_r = Rect::from_min_max(
                Pos2::new(c.x - w * 0.30, rect.top() + h * 0.10),
                Pos2::new(c.x - w * 0.30 + bw, rect.bottom() - h * 0.10),
            );
            let right_r = Rect::from_min_max(
                Pos2::new(c.x + w * 0.30 - bw, rect.top() + h * 0.10),
                Pos2::new(c.x + w * 0.30, rect.bottom() - h * 0.10),
            );
            painter.rect_filled(left_r, CornerRadius::same(1), color);
            painter.rect_filled(right_r, CornerRadius::same(1), color);
        }
        Icon::Stop => {
            painter.rect_filled(rect.shrink(s * 0.14), CornerRadius::same(2), color);
        }
        Icon::Prev => {
            let bx = rect.left() + w * 0.14;
            painter.line_segment(
                [
                    Pos2::new(bx, rect.top() + h * 0.15),
                    Pos2::new(bx, rect.bottom() - h * 0.15),
                ],
                stroke,
            );
            let pts = vec![
                Pos2::new(rect.right() - w * 0.12, rect.top() + h * 0.16),
                Pos2::new(rect.left() + w * 0.28, c.y),
                Pos2::new(rect.right() - w * 0.12, rect.bottom() - h * 0.16),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Next => {
            let bx = rect.right() - w * 0.14;
            painter.line_segment(
                [
                    Pos2::new(bx, rect.top() + h * 0.15),
                    Pos2::new(bx, rect.bottom() - h * 0.15),
                ],
                stroke,
            );
            let pts = vec![
                Pos2::new(rect.left() + w * 0.12, rect.top() + h * 0.16),
                Pos2::new(rect.right() - w * 0.28, c.y),
                Pos2::new(rect.left() + w * 0.12, rect.bottom() - h * 0.16),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::StepBack => {
            let pts = vec![
                Pos2::new(rect.right() - w * 0.18, rect.top() + h * 0.22),
                Pos2::new(rect.left() + w * 0.34, c.y),
                Pos2::new(rect.right() - w * 0.18, rect.bottom() - h * 0.22),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            painter.line_segment(
                [
                    Pos2::new(rect.left() + w * 0.20, rect.top() + h * 0.22),
                    Pos2::new(rect.left() + w * 0.20, rect.bottom() - h * 0.22),
                ],
                stroke,
            );
        }
        Icon::StepFwd => {
            let pts = vec![
                Pos2::new(rect.left() + w * 0.18, rect.top() + h * 0.22),
                Pos2::new(rect.right() - w * 0.34, c.y),
                Pos2::new(rect.left() + w * 0.18, rect.bottom() - h * 0.22),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            painter.line_segment(
                [
                    Pos2::new(rect.right() - w * 0.20, rect.top() + h * 0.22),
                    Pos2::new(rect.right() - w * 0.20, rect.bottom() - h * 0.22),
                ],
                stroke,
            );
        }
        Icon::VolumeHigh | Icon::VolumeLow | Icon::VolumeMute => {
            let sc = Pos2::new(snap(c.x), snap(c.y));
            let cone = vec![
                Pos2::new(snap(rect.left() + w * 0.08), snap(sc.y - h * 0.17)),
                Pos2::new(snap(rect.left() + w * 0.28), snap(sc.y - h * 0.17)),
                Pos2::new(snap(rect.left() + w * 0.50), snap(rect.top() + h * 0.14)),
                Pos2::new(snap(rect.left() + w * 0.50), snap(rect.bottom() - h * 0.14)),
                Pos2::new(snap(rect.left() + w * 0.28), snap(sc.y + h * 0.17)),
                Pos2::new(snap(rect.left() + w * 0.08), snap(sc.y + h * 0.17)),
            ];
            painter.add(egui::Shape::convex_polygon(cone, color, Stroke::NONE));
            match icon {
                Icon::VolumeHigh => {
                    let ws = Stroke::new((s * 0.085).clamp(1.15, 1.55), color);
                    draw_arc(painter, Pos2::new(sc.x + w * 0.01, sc.y), s * 0.22, -0.82, 0.82, ws);
                    draw_arc(painter, Pos2::new(sc.x + w * 0.01, sc.y), s * 0.39, -0.78, 0.78, ws);
                }
                Icon::VolumeLow => {
                    let ws = Stroke::new((s * 0.09).clamp(1.2, 1.6), color);
                    draw_arc(painter, Pos2::new(sc.x + w * 0.01, sc.y), s * 0.25, -0.82, 0.82, ws);
                }
                Icon::VolumeMute => {
                    let xs = Stroke::new((s * 0.095).clamp(1.2, 1.6), color);
                    let x0 = rect.left() + w * 0.64;
                    let x1 = rect.right() - w * 0.06;
                    let y0 = sc.y - h * 0.17;
                    let y1 = sc.y + h * 0.17;
                    painter.line_segment([Pos2::new(x0, y0), Pos2::new(x1, y1)], xs);
                    painter.line_segment([Pos2::new(x1, y0), Pos2::new(x0, y1)], xs);
                }
                _ => {}
            }
        }
        Icon::Subtitle => {
            let box_r = Rect::from_center_size(c, Vec2::new(w * 0.90, h * 0.68));
            painter.rect_stroke(box_r, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(box_r.left() + w * 0.16, box_r.center().y + h * 0.06),
                    Pos2::new(box_r.right() - w * 0.30, box_r.center().y + h * 0.06),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(box_r.left() + w * 0.16, box_r.center().y + h * 0.20),
                    Pos2::new(box_r.right() - w * 0.16, box_r.center().y + h * 0.20),
                ],
                stroke,
            );
        }
        Icon::Audio => {
            let bars = [0.32, 0.72, 0.50, 0.85, 0.40];
            let step = w / 6.0;
            for (i, amp) in bars.iter().enumerate() {
                let x = rect.left() + step * (i as f32 + 1.0);
                let hh = h * 0.44 * amp;
                painter.line_segment([Pos2::new(x, c.y - hh), Pos2::new(x, c.y + hh)], stroke);
            }
        }
        Icon::Video => {
            let r = Rect::from_center_size(c, Vec2::new(w * 0.90, h * 0.68));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            let pts = vec![
                Pos2::new(c.x - w * 0.10, c.y - h * 0.14),
                Pos2::new(c.x + w * 0.15, c.y),
                Pos2::new(c.x - w * 0.10, c.y + h * 0.14),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Spark => {
            // 4-point optical sparkle for AI interpolation.
            let outer = s * 0.46;
            let inner = s * 0.14;
            let mut pts = Vec::with_capacity(8);
            for i in 0..8 {
                let angle = i as f32 * PI / 4.0 - PI / 2.0;
                let r = if i % 2 == 0 { outer } else { inner };
                pts.push(Pos2::new(c.x + angle.cos() * r, c.y + angle.sin() * r));
            }
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Playlist => {
            for (i, frac) in [0.24, 0.50, 0.76].iter().enumerate() {
                let y = rect.top() + h * frac;
                let start = if i == 2 { 0.40 } else { 0.12 };
                painter.line_segment(
                    [
                        Pos2::new(rect.left() + w * start, y),
                        Pos2::new(rect.right() - w * 0.10, y),
                    ],
                    stroke,
                );
            }
            painter.circle_filled(
                Pos2::new(rect.left() + w * 0.20, rect.top() + h * 0.76),
                s * 0.08,
                color,
            );
        }
        Icon::Settings | Icon::Sliders => {
            let ys = [0.24, 0.50, 0.76];
            let xs = [0.34, 0.68, 0.46];
            for (&fy, &fx) in ys.iter().zip(xs.iter()) {
                let y = rect.top() + h * fy;
                painter.line_segment(
                    [
                        Pos2::new(rect.left() + w * 0.10, y),
                        Pos2::new(rect.right() - w * 0.10, y),
                    ],
                    stroke,
                );
                painter.circle_filled(Pos2::new(rect.left() + w * fx, y), s * 0.11, color);
            }
        }
        Icon::Fullscreen => {
            let l = rect.left() + w * 0.12;
            let r = rect.right() - w * 0.12;
            let t = rect.top() + h * 0.12;
            let b = rect.bottom() - h * 0.12;
            let d = s * 0.24;
            for (x, y, dx, dy) in [(l, t, d, d), (r, t, -d, d), (l, b, d, -d), (r, b, -d, -d)] {
                painter.add(egui::Shape::line(
                    vec![Pos2::new(x + dx, y), Pos2::new(x, y), Pos2::new(x, y + dy)],
                    stroke,
                ));
            }
        }
        Icon::ExitFullscreen => {
            let l = rect.left() + w * 0.34;
            let r = rect.right() - w * 0.34;
            let t = rect.top() + h * 0.34;
            let b = rect.bottom() - h * 0.34;
            let d = s * 0.20;
            for (x, y, dx, dy) in [(l, t, -d, -d), (r, t, d, -d), (l, b, -d, d), (r, b, d, d)] {
                painter.add(egui::Shape::line(
                    vec![Pos2::new(x + dx, y), Pos2::new(x, y), Pos2::new(x, y + dy)],
                    stroke,
                ));
            }
        }
        Icon::Pin => {
            painter.circle_stroke(Pos2::new(c.x, rect.top() + h * 0.32), s * 0.19, stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x, rect.top() + h * 0.51),
                    Pos2::new(c.x, rect.bottom() - h * 0.10),
                ],
                stroke,
            );
        }
        Icon::Camera => {
            let body = Rect::from_center_size(
                c + Vec2::new(0.0, h * 0.06),
                Vec2::new(w * 0.88, h * 0.60),
            );
            painter.rect_stroke(body, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.circle_stroke(body.center(), s * 0.16, stroke);
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(c.x - w * 0.18, body.top()),
                    Pos2::new(c.x - w * 0.10, body.top() - h * 0.12),
                    Pos2::new(c.x + w * 0.10, body.top() - h * 0.12),
                    Pos2::new(c.x + w * 0.18, body.top()),
                ],
                stroke,
            ));
        }
        Icon::Folder => {
            let pts = vec![
                Pos2::new(rect.left() + w * 0.08, rect.top() + h * 0.24),
                Pos2::new(rect.left() + w * 0.38, rect.top() + h * 0.24),
                Pos2::new(rect.left() + w * 0.48, rect.top() + h * 0.34),
                Pos2::new(rect.right() - w * 0.08, rect.top() + h * 0.34),
                Pos2::new(rect.right() - w * 0.08, rect.bottom() - h * 0.18),
                Pos2::new(rect.left() + w * 0.08, rect.bottom() - h * 0.18),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::FileOpen => {
            let r = Rect::from_min_max(
                Pos2::new(rect.left() + w * 0.18, rect.top() + h * 0.10),
                Pos2::new(rect.right() - w * 0.18, rect.bottom() - h * 0.10),
            );
            painter.rect_stroke(r, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(r.left() + w * 0.14, c.y),
                    Pos2::new(r.right() - w * 0.14, c.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x, c.y - h * 0.14),
                    Pos2::new(c.x, c.y + h * 0.14),
                ],
                stroke,
            );
        }
        Icon::Globe => {
            let r = s * 0.42;
            let gs = Stroke::new((s * 0.09).clamp(1.1, 1.65), color);
            painter.circle_stroke(c, r, gs);
            painter.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x + r, c.y)], gs);
            let rx = r * 0.46;
            let segs = 16usize;
            for sign in [-1.0_f32, 1.0_f32] {
                let mut pts = Vec::with_capacity(segs + 1);
                for i in 0..=segs {
                    let a = -PI * 0.5 + (i as f32 / segs as f32) * PI;
                    pts.push(Pos2::new(c.x + sign * a.cos() * rx, c.y + a.sin() * r));
                }
                painter.add(egui::Shape::line(pts, gs));
            }
        }
        Icon::Repeat => {
            let l = rect.left() + w * 0.12;
            let r = rect.right() - w * 0.12;
            let t = rect.top() + h * 0.26;
            let b = rect.bottom() - h * 0.26;
            let ah = s * 0.16;
            painter.add(egui::Shape::line(
                vec![Pos2::new(l, c.y - h * 0.04), Pos2::new(l, t), Pos2::new(r, t)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(r - ah, t - ah * 0.72),
                    Pos2::new(r, t),
                    Pos2::new(r - ah, t + ah * 0.72),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![Pos2::new(r, c.y + h * 0.04), Pos2::new(r, b), Pos2::new(l, b)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(l + ah, b - ah * 0.72),
                    Pos2::new(l, b),
                    Pos2::new(l + ah, b + ah * 0.72),
                ],
                stroke,
            ));
        }
        Icon::Shuffle => {
            let l = rect.left() + w * 0.10;
            let r = rect.right() - w * 0.10;
            let t = rect.top() + h * 0.26;
            let b = rect.bottom() - h * 0.26;
            let m1 = rect.left() + w * 0.34;
            let m2 = rect.right() - w * 0.34;
            let ah = s * 0.14;
            painter.add(egui::Shape::line(
                vec![Pos2::new(l, b), Pos2::new(m1, b), Pos2::new(m2, t), Pos2::new(r, t)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![Pos2::new(l, t), Pos2::new(m1, t), Pos2::new(m2, b), Pos2::new(r, b)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(r - ah, t - ah * 0.75),
                    Pos2::new(r, t),
                    Pos2::new(r - ah, t + ah * 0.75),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(r - ah, b - ah * 0.75),
                    Pos2::new(r, b),
                    Pos2::new(r - ah, b + ah * 0.75),
                ],
                stroke,
            ));
        }
        Icon::LoopAB => {
            let l = rect.left() + w * 0.14;
            let r = rect.right() - w * 0.14;
            let t = rect.top() + h * 0.26;
            let b = rect.bottom() - h * 0.26;
            let ah = s * 0.15;
            painter.line_segment(
                [Pos2::new(l, t - h * 0.05), Pos2::new(l, b + h * 0.05)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(r, t - h * 0.05), Pos2::new(r, b + h * 0.05)],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(l + w * 0.14, t + h * 0.08),
                    Pos2::new(r - w * 0.14, t + h * 0.08),
                ],
                stroke,
            );
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(r - w * 0.14 - ah * 0.7, t + h * 0.08 - ah * 0.65),
                    Pos2::new(r - w * 0.12, t + h * 0.08),
                    Pos2::new(r - w * 0.14 - ah * 0.7, t + h * 0.08 + ah * 0.65),
                ],
                stroke,
            ));
            painter.line_segment(
                [
                    Pos2::new(r - w * 0.14, b - h * 0.08),
                    Pos2::new(l + w * 0.14, b - h * 0.08),
                ],
                stroke,
            );
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(l + w * 0.14 + ah * 0.7, b - h * 0.08 - ah * 0.65),
                    Pos2::new(l + w * 0.12, b - h * 0.08),
                    Pos2::new(l + w * 0.14 + ah * 0.7, b - h * 0.08 + ah * 0.65),
                ],
                stroke,
            ));
        }
        Icon::Close => {
            let d = s * 0.30;
            painter.line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], stroke);
            painter.line_segment([c + Vec2::new(d, -d), c + Vec2::new(-d, d)], stroke);
        }
        Icon::Minimize => {
            let d = s * 0.32;
            painter.line_segment(
                [
                    Pos2::new(c.x - d, c.y + s * 0.08),
                    Pos2::new(c.x + d, c.y + s * 0.08),
                ],
                stroke,
            );
        }
        Icon::Maximize => {
            painter.rect_stroke(
                rect.shrink(s * 0.20),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Icon::Restore => {
            let r1 = Rect::from_min_max(
                Pos2::new(rect.left() + w * 0.16, rect.top() + h * 0.30),
                Pos2::new(rect.right() - w * 0.28, rect.bottom() - h * 0.14),
            );
            painter.rect_stroke(r1, CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
            let r2 = r1.translate(Vec2::new(w * 0.14, -h * 0.14));
            painter.add(egui::Shape::line(
                vec![r2.left_top(), r2.right_top(), r2.right_bottom()],
                stroke,
            ));
        }
        Icon::Plus => {
            let d = s * 0.32;
            painter.line_segment([Pos2::new(c.x - d, c.y), Pos2::new(c.x + d, c.y)], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - d), Pos2::new(c.x, c.y + d)], stroke);
        }
        Icon::Trash => {
            let ts = Stroke::new((s * 0.105).clamp(1.15, 1.75), color);
            let lid_y = rect.top() + h * 0.25;
            let handle_y = rect.top() + h * 0.11;
            let bot_y = rect.bottom() - h * 0.11;
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(rect.left() + w * 0.36, lid_y),
                    Pos2::new(rect.left() + w * 0.36, handle_y),
                    Pos2::new(rect.right() - w * 0.36, handle_y),
                    Pos2::new(rect.right() - w * 0.36, lid_y),
                ],
                ts,
            ));
            painter.line_segment(
                [
                    Pos2::new(rect.left() + w * 0.13, lid_y),
                    Pos2::new(rect.right() - w * 0.13, lid_y),
                ],
                ts,
            );
            let tl = Pos2::new(rect.left() + w * 0.22, lid_y);
            let tr = Pos2::new(rect.right() - w * 0.22, lid_y);
            let bl = Pos2::new(rect.left() + w * 0.27, bot_y);
            let br = Pos2::new(rect.right() - w * 0.27, bot_y);
            painter.add(egui::Shape::line(vec![tl, bl, br, tr], ts));
            let rib_top = lid_y + h * 0.19;
            let rib_bot = bot_y - h * 0.15;
            if rib_bot > rib_top + 1.5 {
                let rib_s = Stroke::new((s * 0.085).clamp(0.95, 1.4), color);
                painter.line_segment(
                    [
                        Pos2::new(c.x - w * 0.11, rib_top),
                        Pos2::new(c.x - w * 0.09, rib_bot),
                    ],
                    rib_s,
                );
                painter.line_segment(
                    [
                        Pos2::new(c.x + w * 0.11, rib_top),
                        Pos2::new(c.x + w * 0.09, rib_bot),
                    ],
                    rib_s,
                );
            }
        }
        Icon::Up => {
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(rect.left() + w * 0.22, c.y + h * 0.14),
                    Pos2::new(c.x, c.y - h * 0.18),
                    Pos2::new(rect.right() - w * 0.22, c.y + h * 0.14),
                ],
                stroke,
            ));
        }
        Icon::Down => {
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(rect.left() + w * 0.22, c.y - h * 0.14),
                    Pos2::new(c.x, c.y + h * 0.18),
                    Pos2::new(rect.right() - w * 0.22, c.y - h * 0.14),
                ],
                stroke,
            ));
        }
        Icon::Reset => {
            draw_arc(painter, c, s * 0.34, -0.5, PI * 1.4, stroke);
            let tip = Pos2::new(
                c.x + (-0.5_f32).cos() * s * 0.34,
                c.y + (-0.5_f32).sin() * s * 0.34,
            );
            painter.circle_filled(tip, s * 0.08, color);
        }
        Icon::Info => {
            painter.circle_stroke(c, s * 0.40, stroke);
            painter.line_segment(
                [Pos2::new(c.x, c.y - h * 0.06), Pos2::new(c.x, c.y + h * 0.22)],
                stroke,
            );
            painter.circle_filled(Pos2::new(c.x, c.y - h * 0.20), s * 0.06, color);
        }
        Icon::Bookmark => {
            let pts = vec![
                Pos2::new(rect.left() + w * 0.24, rect.top() + h * 0.12),
                Pos2::new(rect.right() - w * 0.24, rect.top() + h * 0.12),
                Pos2::new(rect.right() - w * 0.24, rect.bottom() - h * 0.10),
                Pos2::new(c.x, rect.bottom() - h * 0.30),
                Pos2::new(rect.left() + w * 0.24, rect.bottom() - h * 0.10),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::Check => {
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(rect.left() + w * 0.18, c.y + h * 0.02),
                    Pos2::new(c.x - w * 0.04, rect.bottom() - h * 0.22),
                    Pos2::new(rect.right() - w * 0.16, rect.top() + h * 0.24),
                ],
                stroke,
            ));
        }
        Icon::Library => {
            let gap = (s * 0.14).max(2.0);
            let cell = (s - gap) * 0.5;
            let x0 = c.x - s * 0.5;
            let y0 = c.y - s * 0.5;
            for r in 0..2 {
                for col in 0..2 {
                    let cr = Rect::from_min_size(
                        Pos2::new(x0 + col as f32 * (cell + gap), y0 + r as f32 * (cell + gap)),
                        Vec2::splat(cell),
                    );
                    painter.rect_stroke(cr, CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
                }
            }
        }
    }
}

/// Paints a timeless, ultra-minimal folded play prism mark for the empty state:
/// zero outer box, zero circle/spinner ring, zero glow — just two crisp geometric facets.
pub fn paint_aperture_logo(painter: &egui::Painter, center: Pos2, radius: f32) {
    let p = pal();
    let h = radius * 1.48;
    let w = h * 0.92;
    let cx = center.x + w * 0.06;

    let back_col = if p.is_dark {
        p.text_muted
    } else {
        p.hairline_strong
    };
    let front_col = if p.is_dark {
        p.text_primary
    } else {
        p.accent
    };

    let left_top = Pos2::new(cx - w * 0.48, center.y - h * 0.50);
    let left_bot = Pos2::new(cx - w * 0.48, center.y + h * 0.50);
    let tip = Pos2::new(cx + w * 0.52, center.y);
    let mid_left = Pos2::new(cx - w * 0.48, center.y + h * 0.06);

    let r = h * 0.095;
    paint_rounded_triangle_solid(painter, mid_left, tip, left_bot, r * 0.9, back_col);
    paint_rounded_triangle_solid(painter, left_top, tip, mid_left, r * 0.9, front_col);
}

fn paint_rounded_triangle_solid(
    painter: &egui::Painter,
    a: Pos2,
    b: Pos2,
    c: Pos2,
    corner_r: f32,
    color: Color32,
) {
    let verts = [a, b, c];
    let segs = 6usize;
    let mut pts = Vec::with_capacity(3 * (segs + 1));
    for i in 0..3 {
        let prev = verts[(i + 2) % 3];
        let cur = verts[i];
        let next = verts[(i + 1) % 3];
        let d1 = (prev - cur).normalized();
        let d2 = (next - cur).normalized();
        let p_in = cur + d1 * corner_r;
        let p_out = cur + d2 * corner_r;
        for s in 0..=segs {
            let t = s as f32 / segs as f32;
            let omt = 1.0 - t;
            pts.push(Pos2::new(
                omt * omt * p_in.x + 2.0 * omt * t * cur.x + t * t * p_out.x,
                omt * omt * p_in.y + 2.0 * omt * t * cur.y + t * t * p_out.y,
            ));
        }
    }
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start: f32,
    end: f32,
    stroke: Stroke,
) {
    let steps = 16;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start + (end - start) * t;
        pts.push(Pos2::new(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(egui::Shape::line(pts, stroke));
}
