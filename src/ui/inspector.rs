//! Adaptive Dark / Light collapsible inspector drawer with progressive disclosure.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Vec2};

use crate::ai_interp::GpuInfo;
use crate::config::{
    discover_builtin_shaders, AiInterpConfig, AppConfig, Bookmark, FullscreenBarMode,
    InspectorTab, InterpMode, RepeatMode, ThemeMode, VideoConfig, EQ_FREQUENCIES,
};
use crate::i18n::{is_en, set_language, tr, UiLanguage};
use crate::media::{display_name, format_time, lang_label, subtitle_codec_label};
use crate::mpv::{AudioDeviceInfo, TrackInfo};

use super::icons::{icon_button, paint_icon, Icon};
use super::theme::{
    card, chip, hairline, minimal_vertical_slider_f32, pal, section_header, segmented_control,
    slider_row_f32_prec, slider_row_i32, soft_button, toggle_row, toggle_switch, AMBER, RADIUS_SM,
    STATUS_OK,
};

const COMBO_W: f32 = 148.0;

#[derive(Clone, Copy)]
enum ShaderParamField {
    AdaptiveSharpen,
    Anime4kPush,
    Anime4kThin,
    Cas,
    Clarity,
    Vibrance,
    AnimeEdge,
    CinemaTone,
    NightClarity,
}

impl ShaderParamField {
    fn get_mut(self, opts: &mut crate::config::ShaderOpts) -> &mut f32 {
        match self {
            Self::AdaptiveSharpen => &mut opts.adaptive_sharpen,
            Self::Anime4kPush => &mut opts.anime4k_push,
            Self::Anime4kThin => &mut opts.anime4k_thin,
            Self::Cas => &mut opts.cas,
            Self::Clarity => &mut opts.clarity,
            Self::Vibrance => &mut opts.vibrance,
            Self::AnimeEdge => &mut opts.anime_edge,
            Self::CinemaTone => &mut opts.cinema_tone,
            Self::NightClarity => &mut opts.night_clarity,
        }
    }
}

struct ShaderParamMeta {
    label: &'static str,
    label_en: &'static str,
    field: ShaderParamField,
    min: f32,
    max: f32,
    default: f32,
    suffix: &'static str,
}

struct ShaderMeta {
    stem: &'static str,
    short_label: &'static str,
    short_label_en: &'static str,
    params: &'static [ShaderParamMeta],
}

const BUILTIN_SHADERS: &[ShaderMeta] = &[
    ShaderMeta {
        stem: "kinolux_adaptive_sharpen",
        short_label: "自适应锐化",
        short_label_en: "Adaptive",
        params: &[ShaderParamMeta {
            label: "自适应锐化",
            label_en: "Adaptive",
            field: ShaderParamField::AdaptiveSharpen,
            min: 0.0,
            max: 2.0,
            default: 1.0,
            suffix: "×",
        }],
    },
    ShaderMeta {
        stem: "kinolux_anime4k",
        short_label: "Anime4K",
        short_label_en: "Anime4K",
        params: &[
            ShaderParamMeta {
                label: "边缘收紧",
                label_en: "Line Push",
                field: ShaderParamField::Anime4kPush,
                min: 0.0,
                max: 1.5,
                default: 0.55,
                suffix: "",
            },
            ShaderParamMeta {
                label: "线稿细化",
                label_en: "Line Thin",
                field: ShaderParamField::Anime4kThin,
                min: 0.0,
                max: 1.5,
                default: 0.35,
                suffix: "",
            },
        ],
    },
    ShaderMeta {
        stem: "kinolux_cas",
        short_label: "CAS 锐化",
        short_label_en: "CAS",
        params: &[ShaderParamMeta {
            label: "CAS 锐化",
            label_en: "CAS",
            field: ShaderParamField::Cas,
            min: 0.0,
            max: 2.0,
            default: 1.0,
            suffix: "×",
        }],
    },
    ShaderMeta {
        stem: "kinolux_clarity",
        short_label: "细节通透",
        short_label_en: "Clarity",
        params: &[ShaderParamMeta {
            label: "细节通透",
            label_en: "Clarity",
            field: ShaderParamField::Clarity,
            min: 0.0,
            max: 2.0,
            default: 1.0,
            suffix: "×",
        }],
    },
    ShaderMeta {
        stem: "kinolux_vibrance",
        short_label: "鲜活色彩",
        short_label_en: "Vibrance",
        params: &[ShaderParamMeta {
            label: "鲜活色彩",
            label_en: "Vibrance",
            field: ShaderParamField::Vibrance,
            min: 0.0,
            max: 2.0,
            default: 1.0,
            suffix: "×",
        }],
    },
    ShaderMeta {
        stem: "kinolux_anime_edge",
        short_label: "动漫轮廓",
        short_label_en: "Anime Edge",
        params: &[ShaderParamMeta {
            label: "动漫轮廓",
            label_en: "Anime Edge",
            field: ShaderParamField::AnimeEdge,
            min: 0.0,
            max: 2.0,
            default: 1.0,
            suffix: "×",
        }],
    },
    ShaderMeta {
        stem: "kinolux_cinema_tone",
        short_label: "胶片暖调",
        short_label_en: "Cinema",
        params: &[ShaderParamMeta {
            label: "胶片暖调",
            label_en: "Cinema",
            field: ShaderParamField::CinemaTone,
            min: 0.0,
            max: 2.0,
            default: 1.0,
            suffix: "×",
        }],
    },
    ShaderMeta {
        stem: "kinolux_night_clarity",
        short_label: "夜间提亮",
        short_label_en: "Night Lift",
        params: &[ShaderParamMeta {
            label: "夜间提亮",
            label_en: "Night Lift",
            field: ShaderParamField::NightClarity,
            min: 0.0,
            max: 2.0,
            default: 1.0,
            suffix: "×",
        }],
    },
];

#[derive(Debug, Clone)]
pub enum InspectorAction {
    Close,
    VideoChanged,
    VideoFiltersChanged,
    AudioChanged,
    SubtitleChanged,
    AiInterpChanged,
    ConfigChanged,
    SetNvidiaSmoothMotion(bool),
    SetVsrQuality(Option<u32>),
    ThemeChanged,
    OpenShortcutsDialog,
    SelectVideoTrack(i64),
    SelectAudioTrack(i64),
    SelectSecondaryAudioTrack(i64),
    DualAudioMixChanged,
    SelectSubTrack(i64),
    SelectSecondarySubTrack(i64),
    AddSubtitleFile,
    AddCustomShader,
    RemoveCustomShader(String),
    ToggleShader(String),
    RescanGpu,
    OpenNvidiaApp,
    AddPlaylistFiles,
    AddPlaylistFolder,
    AddUrlPrompt,
    ImportPlaylist,
    ExportPlaylist,
    ClearPlaylist,
    PlayPlaylistIndex(usize),
    RemovePlaylistIndex(usize),
    MovePlaylistItem(usize, isize),
    CycleRepeatMode,
    AddBookmark(String),
    JumpToTime(f64),
    RemoveBookmark(usize),
    PickScreenshotDir,
    OpenConfigDir,
    ResetAllConfig,
    SetLoopA,
    SetLoopB,
    ClearLoop,
}

pub struct InspectorState<'a> {
    pub cfg: &'a mut AppConfig,
    pub tracks: &'a [TrackInfo],
    pub audio_devices: &'a [AudioDeviceInfo],
    pub current_sid: i64,
    pub current_sec_sid: i64,
    pub current_aid: i64,
    pub current_sec_aid: i64,
    pub current_vid: i64,
    pub current_file: Option<&'a str>,
    pub current_time: f64,
    pub loop_a: Option<f64>,
    pub loop_b: Option<f64>,
    pub playlist: &'a [String],
    pub playlist_index: Option<usize>,
    pub playlist_filter: &'a mut String,
    pub bookmark_draft: &'a mut String,
    pub gpu: &'a GpuInfo,
    pub nv_status: &'a crate::nvidia_drs::NvidiaEnhanceStatus,
    pub mpv_dll_path: &'a str,
    pub mpv_api_version: (u64, u64),
    pub mpv_logs: &'a [String],
    pub overlay_mode: bool,
    pub d3d11_wid_active: bool,
    pub d3d11vpp_supported: bool,
}

pub fn render_inspector(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    st: InspectorState<'_>,
) -> Vec<InspectorAction> {
    let p = pal();
    let mut actions = Vec::new();

    let bg = if st.overlay_mode {
        p.drawer_overlay_bg
    } else {
        p.drawer_bg
    };
    ui.painter().rect_filled(rect, 0.0, bg);
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.top()),
            egui::pos2(rect.left(), rect.bottom()),
        ],
        Stroke::new(1.0_f32, p.hairline_strong),
    );

    let inner = rect.shrink2(Vec2::new(12.0, 10.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        // Header row
        ui.horizontal(|ui| {
            let title = match st.cfg.ui.active_tab {
                InspectorTab::Video => tr("画面", "Video"),
                InspectorTab::Audio => tr("声音", "Audio"),
                InspectorTab::Subtitle => tr("字幕", "Subtitles"),
                InspectorTab::AiInterp => tr("增强", "Enhance"),
                InspectorTab::Playlist => tr("列表", "Playlist"),
                InspectorTab::Settings => tr("设置", "Settings"),
            };
            ui.label(
                egui::RichText::new(title)
                    .size(13.5)
                    .strong()
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(
                    ui,
                    Icon::Close,
                    24.0,
                    false,
                    tr("收起面板 (I)", "Close Panel (I)"),
                )
                .clicked()
                {
                    actions.push(InspectorAction::Close);
                }
            });
        });

        ui.add_space(6.0);

        // Minimal segmented tab rail
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tabs = [
                (
                    InspectorTab::Video,
                    Icon::Video,
                    tr("画面", "Video"),
                    tr(
                        "画面调色、比例、旋转与硬件解码",
                        "Color, aspect ratio, rotation & hardware decoding",
                    ),
                ),
                (
                    InspectorTab::Audio,
                    Icon::Audio,
                    tr("声音", "Audio"),
                    tr(
                        "音量、音轨、双轨混音与均衡器",
                        "Volume, tracks, dual-track mix & equalizer",
                    ),
                ),
                (
                    InspectorTab::Subtitle,
                    Icon::Subtitle,
                    tr("字幕", "Subs"),
                    tr(
                        "字幕轨道、双语显示、样式与编码",
                        "Tracks, dual subtitles, style & encoding",
                    ),
                ),
                (
                    InspectorTab::AiInterp,
                    Icon::Spark,
                    tr("增强", "Enhance"),
                    tr(
                        "RTX 超分、HDR、补帧与实时滤镜",
                        "RTX VSR, HDR, motion smoothing & live shaders",
                    ),
                ),
                (
                    InspectorTab::Playlist,
                    Icon::Playlist,
                    tr("列表", "List"),
                    tr(
                        "A-B 循环、播放列表与时间书签",
                        "A-B loop, playlist & bookmarks",
                    ),
                ),
                (
                    InspectorTab::Settings,
                    Icon::Settings,
                    tr("设置", "Settings"),
                    tr(
                        "语言、主题、控制栏、快捷键与系统设置",
                        "Language, theme, bars, shortcuts & system",
                    ),
                ),
            ];
            let tab_w = (ui.available_width() - 10.0) / tabs.len() as f32;
            for (tab, icon, label, tip) in tabs {
                let selected = st.cfg.ui.active_tab == tab;
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::new(tab_w, 40.0), egui::Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let fill = if selected {
                    p.accent_soft
                } else if resp.hovered() {
                    p.surface_hover
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(r, CornerRadius::same(7), fill);
                let col = if selected {
                    p.text_primary
                } else {
                    p.text_muted
                };
                let ir = egui::Rect::from_center_size(
                    egui::pos2(r.center().x, r.top() + 13.0),
                    Vec2::splat(14.0),
                );
                paint_icon(ui.painter(), icon, ir, col);
                ui.painter().text(
                    egui::pos2(r.center().x, r.bottom() - 9.0),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(10.5),
                    col,
                );
                if resp.on_hover_text(tip).clicked() && st.cfg.ui.active_tab != tab {
                    st.cfg.ui.active_tab = tab;
                    actions.push(InspectorAction::ConfigChanged);
                }
            }
        });

        hairline(ui);

        egui::ScrollArea::vertical()
            .id_salt("inspector_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(2.0);
                match st.cfg.ui.active_tab {
                    InspectorTab::Video => {
                        render_video_tab(ui, st.cfg, st.tracks, st.current_vid, &mut actions)
                    }
                    InspectorTab::Audio => render_audio_tab(
                        ui,
                        st.cfg,
                        st.tracks,
                        st.audio_devices,
                        st.current_aid,
                        st.current_sec_aid,
                        &mut actions,
                    ),
                    InspectorTab::Subtitle => render_subtitle_tab(
                        ui,
                        st.cfg,
                        st.tracks,
                        st.current_sid,
                        st.current_sec_sid,
                        &mut actions,
                    ),
                    InspectorTab::AiInterp => render_ai_tab(
                        ui,
                        &mut st.cfg.ai_interp,
                        &mut st.cfg.video,
                        st.cfg.ui.show_advanced_ai,
                        st.gpu,
                        st.nv_status,
                        st.d3d11_wid_active,
                        st.d3d11vpp_supported,
                        &mut actions,
                    ),
                    InspectorTab::Playlist => render_playlist_tab(
                        ui,
                        st.cfg,
                        st.playlist,
                        st.playlist_index,
                        st.playlist_filter,
                        st.current_file,
                        st.current_time,
                        st.bookmark_draft,
                        st.loop_a,
                        st.loop_b,
                        &mut actions,
                    ),
                    InspectorTab::Settings => render_settings_tab(
                        ui,
                        st.cfg,
                        st.mpv_dll_path,
                        st.mpv_api_version,
                        st.mpv_logs,
                        &mut actions,
                    ),
                }
                ui.add_space(16.0);
            });
    });

    actions
}

// =========================================================================
// TAB 1: VIDEO
// =========================================================================
fn render_video_tab(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    tracks: &[TrackInfo],
    current_vid: i64,
    actions: &mut Vec<InspectorAction>,
) {
    let p = pal();
    let v = &mut cfg.video;
    let mut vc = false;
    let mut fc = false;

    let vtracks: Vec<&TrackInfo> = tracks.iter().filter(|t| t.kind == "video").collect();
    if vtracks.len() > 1 {
        section_header(ui, tr("视频轨道", "Video Tracks"));
        for t in vtracks {
            let label = format!(
                "#{} {} {}×{} {:.1} fps",
                t.id, t.codec, t.demux_w, t.demux_h, t.demux_fps
            );
            if chip(ui, t.id == current_vid, &label).clicked() {
                actions.push(InspectorAction::SelectVideoTrack(t.id));
            }
        }
    }

    section_header(ui, tr("预设", "Presets"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
        for (preset, lbl) in [
            ("默认", tr("默认", "Default")),
            ("电影", tr("电影", "Cinema")),
            ("动漫", tr("动漫", "Anime")),
            ("鲜艳", tr("鲜艳", "Vivid")),
            ("夜间", tr("夜间", "Night")),
        ] {
            if chip(ui, v.preset_name == preset, lbl).clicked() {
                v.apply_preset(preset);
                actions.push(InspectorAction::VideoChanged);
                actions.push(InspectorAction::VideoFiltersChanged);
            }
        }
    });

    section_header(ui, tr("基础色彩", "Basic Color"));
    card(ui, |ui| {
        if slider_row_i32(ui, tr("亮度", "Brightness"), &mut v.brightness, -100..=100, 0, "") {
            v.preset_name = "自定义".to_string();
            vc = true;
        }
        if slider_row_i32(ui, tr("对比度", "Contrast"), &mut v.contrast, -100..=100, 0, "") {
            v.preset_name = "自定义".to_string();
            vc = true;
        }
        if slider_row_i32(ui, tr("饱和度", "Saturation"), &mut v.saturation, -100..=100, 0, "") {
            v.preset_name = "自定义".to_string();
            vc = true;
        }
        ui.add_space(2.0);
        if soft_button(ui, tr("重置", "Reset")).clicked() {
            // Preserve `sharpen`, which is adjusted under the Enhance tab.
            v.brightness = 0;
            v.contrast = 0;
            v.saturation = 0;
            v.gamma = 0;
            v.hue = 0;
            v.preset_name = "默认".to_string();
            vc = true;
        }
    });

    section_header(ui, tr("画面比例", "Aspect Ratio"));
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
            for (val, lbl) in [
                ("-1", tr("原始", "Auto")),
                ("16:9", "16:9"),
                ("4:3", "4:3"),
                ("21:9", "21:9"),
                ("1:1", "1:1"),
            ] {
                if chip(ui, v.aspect == val, lbl).clicked() {
                    v.aspect = val.to_string();
                    vc = true;
                }
            }
        });
    });

    if cfg.ui.show_advanced_video {
        section_header(ui, tr("进阶调色", "Advanced Color"));
        card(ui, |ui| {
            if slider_row_i32(ui, tr("伽马", "Gamma"), &mut v.gamma, -100..=100, 0, "") {
                v.preset_name = "自定义".to_string();
                vc = true;
            }
            if slider_row_i32(ui, tr("色调", "Hue"), &mut v.hue, -100..=100, 0, "") {
                v.preset_name = "自定义".to_string();
                vc = true;
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(tr("去隔行", "Deinterlace"))
                    .size(12.0)
                    .color(p.text_primary),
            );
            let cur_di = match v.deinterlace.as_str() {
                "auto" => 1,
                "yes" => 2,
                _ => 0,
            };
            if let Some(idx) = segmented_control(
                ui,
                "deint_seg",
                &[tr("关", "Off"), tr("自动", "Auto"), tr("开", "On")],
                cur_di,
            ) {
                v.deinterlace = ["no", "auto", "yes"][idx].to_string();
                vc = true;
            }
        });

        section_header(ui, tr("旋转与缩放", "Transform"));
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
                for (val, lbl) in [("16:10", "16:10"), ("2.35:1", "2.35:1")] {
                    if chip(ui, v.aspect == val, lbl).clicked() {
                        v.aspect = val.to_string();
                        vc = true;
                    }
                }
                for deg in [0, 90, 180, 270] {
                    if chip(ui, v.rotate == deg, &format!("{deg}°")).clicked() {
                        v.rotate = deg;
                        vc = true;
                    }
                }
                if chip(ui, v.flip_h, tr("水平翻转", "Flip H")).clicked() {
                    v.flip_h = !v.flip_h;
                    fc = true;
                }
                if chip(ui, v.flip_v, tr("垂直翻转", "Flip V")).clicked() {
                    v.flip_v = !v.flip_v;
                    fc = true;
                }
            });
            ui.add_space(4.0);
            vc |= slider_row_f32_prec(ui, tr("缩放", "Zoom"), &mut v.zoom, -0.5..=2.0, 0.0, "", 2, 0.01);
            vc |= slider_row_f32_prec(ui, tr("水平平移", "Pan X"), &mut v.pan_x, -0.5..=0.5, 0.0, "", 2, 0.01);
            vc |= slider_row_f32_prec(ui, tr("垂直平移", "Pan Y"), &mut v.pan_y, -0.5..=0.5, 0.0, "", 2, 0.01);
            if soft_button(ui, tr("重置变换", "Reset Transform")).clicked() {
                v.reset_transform();
                vc = true;
                fc = true;
            }
        });

        section_header(ui, tr("硬解、缩放与 HDR", "Decoding, Scaling & HDR"));
        card(ui, |ui| {
            ui.horizontal(|ui| {
                labeled_with_badge(
                    ui,
                    tr("硬件解码", "Hardware Decode"),
                    p.text_primary,
                    tr("重载生效", "Reload"),
                    false,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("hwdec_combo")
                        .selected_text(hwdec_label(&v.hwdec))
                        .width(COMBO_W)
                        .show_ui(ui, |ui| {
                            for val in [
                                "auto-copy-safe",
                                "nvdec-copy",
                                "d3d11va-copy",
                                "cuda-copy",
                                "no",
                            ] {
                                if ui
                                    .selectable_value(&mut v.hwdec, val.to_string(), hwdec_label(val))
                                    .changed()
                                {
                                    vc = true;
                                }
                            }
                        });
                });
            });
            ui.horizontal(|ui| {
                labeled_with_badge(
                    ui,
                    tr("缩放算法", "Upscaler"),
                    p.text_primary,
                    tr("实时生效", "Live"),
                    false,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (cur_lbl, cur_tip) = {
                        let (l, t) = scale_meta(&v.scale);
                        (l.to_string(), t.to_string())
                    };
                    egui::ComboBox::from_id_salt("scale_combo")
                        .selected_text(cur_lbl)
                        .width(COMBO_W)
                        .show_ui(ui, |ui| {
                            for val in [
                                "ewa_lanczossharp",
                                "ewa_lanczos",
                                "spline36",
                                "mitchell",
                                "bicubic",
                                "bilinear",
                            ] {
                                let (lbl, tip) = scale_meta(val);
                                if ui
                                    .selectable_value(&mut v.scale, val.to_string(), lbl)
                                    .on_hover_text(tip)
                                    .changed()
                                {
                                    vc = true;
                                }
                            }
                        })
                        .response
                        .on_hover_text(cur_tip);
                });
            });
            ui.horizontal(|ui| {
                labeled_with_badge(
                    ui,
                    tr("HDR 映射", "Tone Mapping"),
                    p.text_primary,
                    tr("实时生效", "Live"),
                    false,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (cur_lbl, cur_tip) = {
                        let (l, t) = tone_mapping_meta(&v.tone_mapping);
                        (l.to_string(), t.to_string())
                    };
                    egui::ComboBox::from_id_salt("tm_combo")
                        .selected_text(cur_lbl)
                        .width(COMBO_W)
                        .show_ui(ui, |ui| {
                            for val in [
                                "auto", "bt.2390", "spline", "hable", "reinhard", "mobius", "clip",
                            ] {
                                let (lbl, tip) = tone_mapping_meta(val);
                                if ui
                                    .selectable_value(&mut v.tone_mapping, val.to_string(), lbl)
                                    .on_hover_text(tip)
                                    .changed()
                                {
                                    vc = true;
                                }
                            }
                        })
                        .response
                        .on_hover_text(cur_tip);
                });
            });
            let mut peak = v.target_peak as i32;
            if slider_row_i32(ui, tr("峰值亮度", "Target Peak"), &mut peak, 0..=1000, 0, " nit") {
                v.target_peak = peak as u32;
                vc = true;
            }
        });

    }

    if vc {
        actions.push(InspectorAction::VideoChanged);
    }
    if fc {
        actions.push(InspectorAction::VideoFiltersChanged);
    }
}

fn hwdec_label(v: &str) -> &str {
    match v {
        "auto-copy-safe" => tr("自动硬解", "Auto"),
        "nvdec-copy" => "NVDEC",
        "d3d11va-copy" => "D3D11VA",
        "cuda-copy" => "CUDA",
        "no" => tr("纯软解", "Software"),
        other => other,
    }
}

fn scale_meta(v: &str) -> (&str, &str) {
    match v {
        "ewa_lanczossharp" => (
            tr("高质量锐利", "EWA Sharp"),
            tr(
                "ewa_lanczossharp · 高质量锐利缩放，GPU 开销较高",
                "ewa_lanczossharp · High quality sharp scaling (higher GPU load)",
            ),
        ),
        "ewa_lanczos" => (
            tr("高质量平滑", "EWA Smooth"),
            tr(
                "ewa_lanczos · 高质量平滑缩放，减少振铃伪影",
                "ewa_lanczos · Smooth high quality scaling with less ringing",
            ),
        ),
        "spline36" => (
            tr("均衡清晰", "Spline36"),
            tr(
                "spline36 · 画质与性能均衡（推荐）",
                "spline36 · Balanced quality and performance (recommended)",
            ),
        ),
        "mitchell" => (
            tr("自然柔和", "Mitchell"),
            tr(
                "mitchell · 自然柔和，适合低分辨率片源",
                "mitchell · Soft natural scaling, good for low-res sources",
            ),
        ),
        "bicubic" => (
            tr("双三次", "Bicubic"),
            tr(
                "bicubic · 常规双三次插值",
                "bicubic · Standard bicubic interpolation",
            ),
        ),
        "bilinear" => (
            tr("极速双线性", "Bilinear"),
            tr(
                "bilinear · 最低开销，画质较软",
                "bilinear · Lowest GPU cost, softer image",
            ),
        ),
        other => (other, other),
    }
}

fn tone_mapping_meta(v: &str) -> (&str, &str) {
    match v {
        "auto" => (
            tr("自动", "Auto"),
            tr(
                "auto · 由 mpv 自动选择最佳色调映射",
                "auto · Let mpv pick the best tone mapping",
            ),
        ),
        "bt.2390" => (
            tr("BT.2390 标准", "BT.2390"),
            tr(
                "bt.2390 · BT.2390 标准色调映射",
                "bt.2390 · Standard BT.2390 tone mapping",
            ),
        ),
        "spline" => (
            tr("样条平滑", "Spline"),
            tr(
                "spline · 高光过渡柔和自然",
                "spline · Smooth natural highlight roll-off",
            ),
        ),
        "hable" => (
            tr("Hable 电影", "Hable"),
            tr(
                "hable · 电影感高光滚降，对比稳健",
                "hable · Filmic highlight roll-off with solid contrast",
            ),
        ),
        "reinhard" => (
            tr("Reinhard 柔和", "Reinhard"),
            tr(
                "reinhard · 柔和保留亮部层次",
                "reinhard · Gently preserves bright highlight detail",
            ),
        ),
        "mobius" => (
            tr("Mobius 均衡", "Mobius"),
            tr(
                "mobius · 线性中调并平滑压缩高光",
                "mobius · Linear midtones with smooth highlight compression",
            ),
        ),
        "clip" => (
            tr("硬裁切", "Clip"),
            tr(
                "clip · 直接裁切超出亮度，无压缩",
                "clip · Hard-clip out-of-range highlights",
            ),
        ),
        other => (other, other),
    }
}

fn tscale_meta(v: &str) -> (&str, &str) {
    match v {
        "oversample" => (
            tr("过采样", "Oversample"),
            tr(
                "oversample · 锐利无拖影，适合平滑帧率（推荐）",
                "oversample · Crisp, ghost-free smoothing (recommended)",
            ),
        ),
        "mitchell" => (
            tr("Mitchell 柔和", "Mitchell"),
            tr(
                "mitchell · 柔和混合相邻帧，运动更柔顺",
                "mitchell · Softly blends adjacent frames",
            ),
        ),
        "catmull_rom" => (
            tr("Catmull-Rom 锐利", "Catmull-Rom"),
            tr(
                "catmull_rom · 锐利混合相邻帧",
                "catmull_rom · Sharper frame blending",
            ),
        ),
        "robidoux" => (
            tr("Robidoux 均衡", "Robidoux"),
            tr(
                "robidoux · 锐度与抗振铃均衡",
                "robidoux · Balanced sharpness and anti-ringing",
            ),
        ),
        "linear" => (
            tr("线性混合", "Linear"),
            tr(
                "linear · 低开销帧间线性插值",
                "linear · Low-cost linear interpolation",
            ),
        ),
        "sphinx" => (
            tr("Sphinx 细腻", "Sphinx"),
            tr(
                "sphinx · 细腻高质量时域滤波，开销较高",
                "sphinx · High-quality temporal filter (higher cost)",
            ),
        ),
        other => (other, other),
    }
}

// =========================================================================
// TAB 2: AUDIO
// =========================================================================
fn render_audio_tab(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    tracks: &[TrackInfo],
    devices: &[AudioDeviceInfo],
    current_aid: i64,
    current_sec_aid: i64,
    actions: &mut Vec<InspectorAction>,
) {
    let p = pal();
    let a = &mut cfg.audio;
    let mut ac = false;
    let mut mix_changed = false;

    section_header(ui, tr("音量", "Volume"));
    card(ui, |ui| {
        let mut vol = a.volume as f32;
        if slider_row_f32_prec(ui, tr("音量增益", "Volume"), &mut vol, 0.0..=200.0, 100.0, "%", 0, 1.0) {
            a.volume = vol as f64;
            ac = true;
        }
        ac |= toggle_row(ui, tr("静音", "Mute"), &mut a.muted);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("输出声道", "Channels"))
                    .size(12.0)
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ch_display = match a.channels.as_str() {
                    "auto-safe" => tr("自动", "Auto"),
                    "stereo" => tr("立体声", "Stereo"),
                    "mono" => tr("单声道", "Mono"),
                    "5.1" => tr("5.1 环绕", "5.1 Surround"),
                    "7.1" => tr("7.1 环绕", "7.1 Surround"),
                    other => other,
                };
                egui::ComboBox::from_id_salt("ch_combo")
                    .selected_text(ch_display)
                    .width(COMBO_W)
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [
                            ("auto-safe", tr("自动", "Auto")),
                            ("stereo", tr("立体声", "Stereo")),
                            ("mono", tr("单声道", "Mono")),
                            ("5.1", tr("5.1 环绕", "5.1 Surround")),
                            ("7.1", tr("7.1 环绕", "7.1 Surround")),
                        ] {
                            if ui
                                .selectable_value(&mut a.channels, val.to_string(), lbl)
                                .changed()
                            {
                                ac = true;
                            }
                        }
                    });
            });
        });
    });

    let atracks: Vec<&TrackInfo> = tracks.iter().filter(|t| t.kind == "audio").collect();
    section_header(ui, tr("音轨", "Audio Tracks"));
    card(ui, |ui| {
        if atracks.is_empty() {
            ui.label(
                egui::RichText::new(tr("当前媒体无音轨", "No audio tracks in this media"))
                    .size(12.0)
                    .color(p.text_muted),
            );
        } else {
            for t in &atracks {
                let title = if !t.title.is_empty() {
                    format!("{} ({})", t.title, lang_label(&t.lang))
                } else if is_en() {
                    format!("Track {} ({})", t.id, lang_label(&t.lang))
                } else {
                    format!("音轨 {} ({})", t.id, lang_label(&t.lang))
                };
                let meta = format!(
                    "{} · {} ch · {} Hz",
                    t.codec.to_uppercase(),
                    t.demux_channel_count,
                    t.demux_samplerate
                );
                let is_pri = t.id == current_aid;
                if select_track_row(ui, &title, &meta, is_pri, t.default).clicked() {
                    actions.push(InspectorAction::SelectAudioTrack(t.id));
                }
            }
            if a.dual_mix_enabled && current_sec_aid > 0 {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(tr(
                        "已在高级设置中启用双音轨混音",
                        "Dual-track mixing enabled in Advanced settings",
                    ))
                    .size(10.5)
                    .color(STATUS_OK),
                );
            }
        }
    });

    section_header(ui, tr("音效预设", "EQ Presets"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
        for (preset, lbl) in [
            ("平坦", tr("平坦", "Flat")),
            ("重低音", tr("重低音", "Bass")),
            ("人声", tr("人声", "Vocal")),
            ("影院", tr("影院", "Cinema")),
            ("深夜", tr("深夜", "Night")),
        ] {
            if chip(ui, a.eq_preset == preset, lbl).clicked() {
                a.apply_eq_preset(preset);
                a.eq_enabled = preset != "平坦";
                ac = true;
            }
        }
    });

    if cfg.ui.show_advanced_audio {
        // Dual-track mix lives cleanly under Advanced with independent volume sliders.
        if atracks.len() >= 2 {
            section_header(ui, tr("双音轨混音", "Dual-Track Mix"));
            card(ui, |ui| {
                let was_enabled = a.dual_mix_enabled;
                if toggle_row(
                    ui,
                    tr("启用双音轨混音", "Enable Dual-Track Mix"),
                    &mut a.dual_mix_enabled,
                ) {
                    ac = true;
                    if a.dual_mix_enabled && !was_enabled {
                        let fallback_sec = atracks
                            .iter()
                            .find(|t| t.id != current_aid)
                            .map(|t| t.id)
                            .unwrap_or(0);
                        if fallback_sec > 0 {
                            actions.push(InspectorAction::SelectSecondaryAudioTrack(fallback_sec));
                        }
                    } else if !a.dual_mix_enabled {
                        actions.push(InspectorAction::SelectSecondaryAudioTrack(0));
                    }
                }
                if a.dual_mix_enabled {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(tr("副音轨", "Secondary"))
                                .size(12.0)
                                .color(p.text_secondary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let cur_label = atracks
                                .iter()
                                .find(|t| t.id == current_sec_aid)
                                .map(|t| audio_track_short_label(t))
                                .unwrap_or_else(|| tr("选择副音轨", "Select Track").to_string());
                            let (disp, was_trunc) =
                                truncate_to_width(ui, &cur_label, COMBO_W - 34.0, 11.5);
                            let cb_resp = egui::ComboBox::from_id_salt("sec_aid_combo")
                                .selected_text(disp)
                                .width(COMBO_W)
                                .show_ui(ui, |ui| {
                                    for t in &atracks {
                                        if t.id == current_aid {
                                            continue;
                                        }
                                        let lbl = audio_track_short_label(t);
                                        if ui
                                            .selectable_label(t.id == current_sec_aid, lbl)
                                            .clicked()
                                        {
                                            actions.push(
                                                InspectorAction::SelectSecondaryAudioTrack(t.id),
                                            );
                                        }
                                    }
                                })
                                .response;
                            if was_trunc {
                                cb_resp.on_hover_text(&cur_label);
                            }
                        });
                    });
                    let mut p_pct = a.primary_track_vol * 100.0;
                    if slider_row_f32_prec(
                        ui,
                        tr("主音轨", "Primary"),
                        &mut p_pct,
                        0.0..=150.0,
                        100.0,
                        "%",
                        0,
                        1.0,
                    ) {
                        a.primary_track_vol = (p_pct / 100.0).clamp(0.0, 1.5);
                        mix_changed = true;
                        ac = true;
                    }
                    let mut s_pct = a.secondary_track_vol * 100.0;
                    if slider_row_f32_prec(
                        ui,
                        tr("副音轨", "Secondary"),
                        &mut s_pct,
                        0.0..=150.0,
                        80.0,
                        "%",
                        0,
                        1.0,
                    ) {
                        a.secondary_track_vol = (s_pct / 100.0).clamp(0.0, 1.5);
                        mix_changed = true;
                        ac = true;
                    }
                    ui.label(
                        egui::RichText::new(tr(
                            "可独立滑动调节主、副音轨音量比例",
                            "Adjust primary and secondary track levels independently",
                        ))
                        .size(10.5)
                        .color(p.text_muted),
                    );
                }
            });
        }

        section_header(ui, tr("同步与设备", "Sync & Output"));
        card(ui, |ui| {
            let mut delay = a.delay as f32;
            if slider_row_f32_prec(
                ui,
                tr("音频延迟", "Audio Delay"),
                &mut delay,
                -5.0..=5.0,
                0.0,
                " s",
                2,
                0.05,
            ) {
                a.delay = delay as f64;
                ac = true;
            }
            ac |= toggle_row(ui, tr("变速保持音调", "Pitch Correction"), &mut a.pitch_correction);
            ac |= toggle_row(
                ui,
                tr("响度均衡 (夜间防爆音)", "Loudness Normalize"),
                &mut a.normalize,
            );
            ui.horizontal(|ui| {
                labeled_with_badge(
                    ui,
                    tr("输出设备", "Output Device"),
                    p.text_secondary,
                    tr("实时生效", "Live"),
                    true,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let current_desc = devices
                        .iter()
                        .find(|d| d.name == a.device)
                        .map(|d| d.description.as_str())
                        .unwrap_or(tr("自动默认", "System Default"));
                    let (disp, was_trunc) =
                        truncate_to_width(ui, current_desc, COMBO_W - 34.0, 11.5);
                    let cb_resp = egui::ComboBox::from_id_salt("adev_combo")
                        .selected_text(disp)
                        .width(COMBO_W)
                        .show_ui(ui, |ui| {
                            for d in devices {
                                if ui
                                    .selectable_value(&mut a.device, d.name.clone(), &d.description)
                                    .changed()
                                {
                                    ac = true;
                                }
                            }
                        })
                        .response;
                    if was_trunc {
                        cb_resp.on_hover_text(current_desc);
                    }
                });
            });
        });

        section_header(ui, tr("10 段均衡器", "10-Band Equalizer"));
        card(ui, |ui| {
            ac |= toggle_row(ui, tr("启用均衡器", "Enable EQ"), &mut a.eq_enabled);
            ui.add_space(4.0);
            let eq_btn_w = ((ui.available_width() - 15.0) / 4.0).max(48.0);
            egui::Grid::new("eq_presets_grid")
                .num_columns(4)
                .spacing([5.0, 5.0])
                .show(ui, |ui| {
                    for (i, (preset, lbl)) in [
                        ("平坦", tr("平坦", "Flat")),
                        ("重低音", tr("重低音", "Bass")),
                        ("人声", tr("人声", "Vocal")),
                        ("影院", tr("影院", "Cinema")),
                        ("清亮", tr("清亮", "Bright")),
                        ("深夜", tr("深夜", "Night")),
                        ("电子", tr("电子", "Electronic")),
                        ("原声", tr("原声", "Acoustic")),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let selected = a.eq_preset == *preset;
                        let resp = ui.add_sized(
                            [eq_btn_w, 24.0],
                            egui::Button::new(egui::RichText::new(*lbl).size(11.0).color(
                                if selected {
                                    p.accent_fg
                                } else {
                                    p.text_secondary
                                },
                            ))
                            .fill(if selected { p.accent } else { p.surface })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(RADIUS_SM as u8)),
                        );
                        if resp.clicked() {
                            a.apply_eq_preset(preset);
                            a.eq_enabled = *preset != "平坦";
                            ac = true;
                        }
                        if i == 3 || i == 7 {
                            ui.end_row();
                        }
                    }
                });
            ui.add_space(6.0);
            let col_w = (ui.available_width() / 10.0).max(20.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for i in 0..10 {
                    ui.allocate_ui(Vec2::new(col_w, 108.0), |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(format!("{:+.0}", a.eq_bands[i]))
                                    .size(10.5)
                                    .monospace()
                                    .color(if a.eq_bands[i].abs() > 0.1 {
                                        p.text_primary
                                    } else {
                                        p.text_muted
                                    }),
                            );
                            if minimal_vertical_slider_f32(
                                ui,
                                &mut a.eq_bands[i],
                                -12.0..=12.0,
                                0.0,
                                74.0,
                            ) {
                                a.eq_preset = "自定义".to_string();
                                a.eq_enabled = true;
                                ac = true;
                            }
                            ui.label(
                                egui::RichText::new(EQ_FREQUENCIES[i])
                                    .size(10.5)
                                    .color(p.text_muted),
                            );
                        });
                    });
                }
            });
        });
    }

    if mix_changed {
        actions.push(InspectorAction::DualAudioMixChanged);
    }
    if ac {
        actions.push(InspectorAction::AudioChanged);
    }
}

fn audio_track_short_label(t: &TrackInfo) -> String {
    if !t.title.is_empty() {
        format!("{} ({})", t.title, lang_label(&t.lang))
    } else if is_en() {
        format!("Track #{} ({})", t.id, lang_label(&t.lang))
    } else {
        format!("音轨 #{} ({})", t.id, lang_label(&t.lang))
    }
}

// =========================================================================
// TAB 3: SUBTITLE
// =========================================================================
fn render_subtitle_tab(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    tracks: &[TrackInfo],
    current_sid: i64,
    current_sec_sid: i64,
    actions: &mut Vec<InspectorAction>,
) {
    let p = pal();
    let s = &mut cfg.subtitle;
    let mut sc = false;
    let stracks: Vec<&TrackInfo> = tracks.iter().filter(|t| t.kind == "sub").collect();

    section_header(ui, tr("字幕轨道", "Subtitle Tracks"));
    card(ui, |ui| {
        // Compact header bar: Add external button on left, master visibility switch on right
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(tr("+ 添加外挂字幕", "+ Add External"))
                            .size(11.5)
                            .color(p.text_primary),
                    )
                    .fill(p.surface)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(RADIUS_SM as u8))
                    .min_size(Vec2::new(0.0, 24.0)),
                )
                .clicked()
            {
                actions.push(InspectorAction::AddSubtitleFile);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                sc |= toggle_switch(ui, &mut s.visible);
                ui.label(
                    egui::RichText::new(tr("显示", "Visible"))
                        .size(11.5)
                        .color(p.text_secondary),
                );
            });
        });

        hairline(ui);

        if stracks.is_empty() {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(tr(
                    "无软字幕轨（若画面自带文字则为硬编码字幕，无法隐藏或改样式）；可点上方添加外挂 .srt / .ass / .sup / .idx",
                    "No soft subtitle tracks (hardcoded text cannot be hidden or restyled). Add an external .srt / .ass / .sup / .idx file above.",
                ))
                .size(11.0)
                .color(p.text_muted),
            );
            ui.add_space(2.0);
        } else {
            for t in &stracks {
                let name = sub_track_display_name(t);
                let src = if t.external {
                    tr("外挂", "External")
                } else {
                    tr("内嵌", "Embedded")
                };
                let is_pri = t.id == current_sid;
                let is_sec = current_sec_sid > 0 && t.id == current_sec_sid;
                let role_tag = if is_pri {
                    tr("主 · ", "Primary · ")
                } else if is_sec {
                    tr("副 · ", "Secondary · ")
                } else {
                    ""
                };
                let meta = format!(
                    "{role_tag}{} · {} · {}",
                    subtitle_codec_label(&t.codec),
                    lang_label(&t.lang),
                    src
                );
                let selected = is_pri || is_sec;
                if select_track_row(ui, &name, &meta, selected, t.default || t.forced).clicked() {
                    if is_pri {
                        actions.push(InspectorAction::SelectSubTrack(0));
                    } else if is_sec {
                        actions.push(InspectorAction::SelectSecondarySubTrack(0));
                    } else {
                        actions.push(InspectorAction::SelectSubTrack(t.id));
                    }
                }
            }

            // Clean secondary dual-subtitle control only when >= 2 tracks exist
            if stracks.len() >= 2 {
                hairline(ui);
                let mut dual_on = current_sec_sid > 0 && s.visible && s.secondary_visible;
                if toggle_row(ui, tr("双语副字幕", "Dual Subtitles"), &mut dual_on) {
                    if dual_on {
                        s.visible = true;
                        s.secondary_visible = true;
                        if current_sid <= 0 {
                            let pri = stracks[0].id;
                            let sec = stracks
                                .iter()
                                .find(|t| t.id != pri)
                                .map(|t| t.id)
                                .unwrap_or(pri);
                            actions.push(InspectorAction::SelectSubTrack(pri));
                            if sec != pri {
                                actions.push(InspectorAction::SelectSecondarySubTrack(sec));
                            }
                        } else {
                            let pick = stracks
                                .iter()
                                .find(|t| t.id != current_sid)
                                .map(|t| t.id)
                                .unwrap_or(stracks[0].id);
                            actions.push(InspectorAction::SelectSecondarySubTrack(pick));
                        }
                        sc = true;
                    } else {
                        s.secondary_visible = false;
                        actions.push(InspectorAction::SelectSecondarySubTrack(0));
                        sc = true;
                    }
                }
                if dual_on {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(tr("副字幕", "Secondary"))
                                .size(11.5)
                                .color(p.text_secondary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let cur_name = stracks
                                .iter()
                                .find(|t| t.id == current_sec_sid)
                                .map(|t| sub_track_display_name(t))
                                .unwrap_or_else(|| tr("选择副字幕", "Select Track").to_string());
                            let (disp, was_trunc) =
                                truncate_to_width(ui, &cur_name, COMBO_W - 34.0, 11.5);
                            let cb_resp = egui::ComboBox::from_id_salt("sec_sub_combo")
                                .selected_text(disp)
                                .width(COMBO_W)
                                .show_ui(ui, |ui| {
                                    for t in &stracks {
                                        if t.id == current_sid {
                                            continue;
                                        }
                                        let lbl = sub_track_display_name(t);
                                        if ui
                                            .selectable_label(t.id == current_sec_sid, lbl)
                                            .clicked()
                                        {
                                            actions.push(InspectorAction::SelectSecondarySubTrack(
                                                t.id,
                                            ));
                                        }
                                    }
                                })
                                .response;
                            if was_trunc {
                                cb_resp.on_hover_text(&cur_name);
                            }
                        });
                    });
                    sc |= slider_row_i32(
                        ui,
                        tr("副位置", "Sec. Position"),
                        &mut s.secondary_pos,
                        0..=100,
                        10,
                        "%",
                    );
                }
            }
        }
    });

    section_header(ui, tr("显示与样式", "Appearance & Style"));
    card(ui, |ui| {
        // Live mini cinema preview strip showing exact configured subtitle look.
        render_subtitle_preview(ui, s);
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
            for (preset, lbl, tip) in [
                (
                    "标准",
                    tr("标准", "Standard"),
                    tr("白字细黑边，日常通用", "White text with thin black outline"),
                ),
                (
                    "清晰描边",
                    tr("清晰描边", "Bold Outline"),
                    tr(
                        "加粗纯白 + 3.2 px 厚黑边，亮场不刺眼",
                        "Bold white with thick 3.2 px outline for bright scenes",
                    ),
                ),
                (
                    "影院底框",
                    tr("影院底框", "Cinema Box"),
                    tr(
                        "暗色半透明底条，无描边，类似流媒体影院",
                        "Dark translucent box, no outline, streaming cinema look",
                    ),
                ),
                (
                    "胶片明黄",
                    tr("胶片明黄", "Film Yellow"),
                    tr(
                        "经典电影明黄加粗黑边",
                        "Classic cinema yellow with bold black outline",
                    ),
                ),
                (
                    "柔和极简",
                    tr("柔和极简", "Soft Minimal"),
                    tr(
                        "低对比柔白字与轻投影，无描边，适合夜间观影",
                        "Soft off-white with gentle shadow, great for night viewing",
                    ),
                ),
            ] {
                if chip(ui, s.style_preset == preset, lbl)
                    .on_hover_text(tip)
                    .clicked()
                {
                    s.apply_style_preset(preset);
                    sc = true;
                }
            }
        });
        // Clear one-click ASS override status when active subtitle is ASS/SSA.
        let active_is_ass = stracks.iter().any(|t| {
            (t.id == current_sid || (current_sec_sid > 0 && t.id == current_sec_sid))
                && t.codec.to_ascii_lowercase().contains("ass")
        });
        if active_is_ass {
            ui.add_space(4.0);
            let forcing = s.ass_override == "force" || s.ass_override == "strip";
            ui.horizontal(|ui| {
                let lw = (ui.available_width() - 80.0).max(80.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(lw, 18.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_max_width(lw);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(if forcing {
                                    tr(
                                        "ASS 特效已覆盖，预设样式生效",
                                        "ASS styles overridden; preset active",
                                    )
                                } else {
                                    tr("ASS 字幕保留原特效", "Keeping native ASS styling")
                                })
                                .size(10.5)
                                .color(if forcing { STATUS_OK } else { AMBER }),
                            )
                            .truncate(),
                        )
                        .on_hover_text(if forcing {
                            tr(
                                "已启用强制覆盖，预设样式将作用于 ASS 字幕",
                                "Force override is on; presets apply to ASS subtitles",
                            )
                        } else {
                            tr(
                                "当前保留 ASS 原生特效，点击右侧「强制改样式」可套用预设",
                                "Native ASS styles are kept; click Override to apply preset",
                            )
                        });
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_lbl = if forcing {
                        tr("恢复原特效", "Keep ASS")
                    } else {
                        tr("强制改样式", "Override")
                    };
                    if soft_button(ui, btn_lbl).clicked() {
                        s.ass_override = if forcing {
                            "no".to_string()
                        } else {
                            "force".to_string()
                        };
                        sc = true;
                    }
                });
            });
        }
        ui.add_space(6.0);

        let mut fs = s.font_size as i32;
        if slider_row_i32(ui, tr("字号", "Font Size"), &mut fs, 16..=80, 38, " pt") {
            s.font_size = fs as u32;
            sc = true;
        }
        sc |= slider_row_i32(ui, tr("垂直位置", "Vertical Pos"), &mut s.pos, 40..=100, 94, "%");
        let mut d = s.delay as f32;
        if slider_row_f32_prec(
            ui,
            tr("字幕延迟", "Sub Delay"),
            &mut d,
            -30.0..=30.0,
            0.0,
            " s",
            2,
            0.05,
        ) {
            s.delay = d as f64;
            sc = true;
        }
    });

    if cfg.ui.show_advanced_sub {
        section_header(ui, tr("时间轴与安全边距", "Timing & Margins"));
        card(ui, |ui| {
            let mut sd = s.secondary_delay as f32;
            if slider_row_f32_prec(
                ui,
                tr("副字幕延迟", "Sec. Delay"),
                &mut sd,
                -30.0..=30.0,
                0.0,
                " s",
                2,
                0.05,
            ) {
                s.secondary_delay = sd as f64;
                sc = true;
            }
            let mut spd = s.speed as f32;
            if slider_row_f32_prec(
                ui,
                tr("字幕速度", "Sub Speed"),
                &mut spd,
                0.8..=1.25,
                1.0,
                "×",
                2,
                0.01,
            ) {
                s.speed = spd as f64;
                sc = true;
            }
            sc |= slider_row_i32(ui, tr("水平边距", "Margin X"), &mut s.margin_x, 0..=120, 32, " px");
            sc |= slider_row_i32(ui, tr("垂直边距", "Margin Y"), &mut s.margin_y, 0..=120, 26, " px");
            let mut scale = s.scale as f32;
            if slider_row_f32_prec(
                ui,
                tr("整体缩放", "Scale"),
                &mut scale,
                0.4..=2.5,
                1.0,
                "×",
                2,
                0.02,
            ) {
                s.scale = scale as f64;
                sc = true;
            }
        });

        section_header(ui, tr("字体与外观", "Font & Appearance"));
        card(ui, |ui| {
            const FONT_PRESETS: &[&str] = &[
                "Microsoft YaHei UI",
                "Microsoft YaHei",
                "SimHei",
                "DengXian",
                "SimSun",
                "Segoe UI",
                "Arial",
            ];
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(tr("字体", "Font"))
                        .size(12.0)
                        .color(p.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (disp, was_trunc) =
                        truncate_to_width(ui, &s.font, COMBO_W - 34.0, 11.5);
                    let cb_resp = egui::ComboBox::from_id_salt("sub_font_combo")
                        .selected_text(disp)
                        .width(COMBO_W)
                        .show_ui(ui, |ui| {
                            for &fname in FONT_PRESETS {
                                if ui
                                    .selectable_value(&mut s.font, fname.to_string(), fname)
                                    .changed()
                                {
                                    sc = true;
                                }
                            }
                        })
                        .response;
                    if was_trunc {
                        cb_resp.on_hover_text(&s.font);
                    }
                });
            });
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 112.0).max(88.0);
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut s.font)
                            .hint_text(tr("自定义字体名…", "Custom font name…"))
                            .desired_width(w),
                    )
                    .changed()
                {
                    sc = true;
                }
                if chip(ui, s.bold, tr("粗体", "Bold")).clicked() {
                    s.bold = !s.bold;
                    s.style_preset = "自定义".to_string();
                    sc = true;
                }
                if chip(ui, s.italic, tr("斜体", "Italic")).clicked() {
                    s.italic = !s.italic;
                    s.style_preset = "自定义".to_string();
                    sc = true;
                }
            });
            ui.add_space(2.0);
            if color_row(ui, tr("文字颜色", "Text Color"), &mut s.color) {
                s.style_preset = "自定义".to_string();
                sc = true;
            }
            if color_row(ui, tr("描边颜色", "Outline Color"), &mut s.border_color) {
                s.style_preset = "自定义".to_string();
                sc = true;
            }
            if color_row(ui, tr("阴影颜色", "Shadow Color"), &mut s.shadow_color) {
                s.style_preset = "自定义".to_string();
                sc = true;
            }
            if color_row(ui, tr("背景底盒", "Box Color"), &mut s.back_color) {
                s.style_preset = "自定义".to_string();
                sc = true;
            }
            if slider_row_f32_prec(
                ui,
                tr("描边粗细", "Outline Size"),
                &mut s.border_size,
                0.0..=5.0,
                1.8,
                "",
                1,
                0.1,
            ) {
                s.style_preset = "自定义".to_string();
                sc = true;
            }
            if slider_row_f32_prec(
                ui,
                tr("阴影偏移", "Shadow Offset"),
                &mut s.shadow_offset,
                0.0..=5.0,
                1.0,
                "",
                1,
                0.1,
            ) {
                s.style_preset = "自定义".to_string();
                sc = true;
            }
            sc |= slider_row_f32_prec(
                ui,
                tr("边缘模糊", "Edge Blur"),
                &mut s.blur,
                0.0..=5.0,
                0.0,
                "",
                2,
                0.05,
            );
        });

        section_header(ui, tr("兼容与编码", "Compatibility & Encoding"));
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(tr("ASS 覆盖", "ASS Override"))
                        .size(12.0)
                        .color(p.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ass_label = match s.ass_override.as_str() {
                        "no" => tr("保留特效", "Keep ASS"),
                        "yes" => tr("部分覆盖", "Partial"),
                        "scale" => tr("随缩放", "Scale Only"),
                        "force" => tr("强制自定义", "Force Preset"),
                        "strip" => tr("去标签", "Strip Tags"),
                        other => other,
                    };
                    egui::ComboBox::from_id_salt("ass_ov_combo")
                        .selected_text(ass_label)
                        .width(COMBO_W)
                        .show_ui(ui, |ui| {
                            for (val, lbl) in [
                                ("no", tr("保留特效", "Keep ASS")),
                                ("yes", tr("部分覆盖", "Partial")),
                                ("scale", tr("随缩放", "Scale Only")),
                                ("force", tr("强制自定义", "Force Preset")),
                                ("strip", tr("去标签", "Strip Tags")),
                            ] {
                                if ui
                                    .selectable_value(&mut s.ass_override, val.to_string(), lbl)
                                    .changed()
                                {
                                    sc = true;
                                }
                            }
                        });
                });
            });
            ui.horizontal(|ui| {
                labeled_with_badge(
                    ui,
                    tr("编码回退", "Fallback Encoding"),
                    p.text_secondary,
                    tr("重载生效", "Reload"),
                    false,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("sub_cp_combo")
                        .selected_text(&s.codepage)
                        .width(COMBO_W)
                        .show_ui(ui, |ui| {
                            for val in [
                                "auto", "utf-8", "gb18030", "big5", "shift_jis", "euc-kr", "cp1252",
                            ] {
                                if ui
                                    .selectable_value(&mut s.codepage, val.to_string(), val)
                                    .changed()
                                {
                                    sc = true;
                                }
                            }
                        });
                });
            });
            ui.horizontal(|ui| {
                labeled_with_badge(
                    ui,
                    tr("自动加载", "Auto-Load"),
                    p.text_primary,
                    tr("重载生效", "Reload"),
                    false,
                );
            });
            let cur_al = match s.auto_load.as_str() {
                "exact" => 1,
                "fuzzy" => 2,
                "all" => 3,
                _ => 0,
            };
            if let Some(idx) = segmented_control(
                ui,
                "sub_auto_seg",
                &[
                    tr("关", "Off"),
                    tr("同名", "Exact"),
                    tr("模糊", "Fuzzy"),
                    tr("全部", "All"),
                ],
                cur_al,
            ) {
                s.auto_load = ["no", "exact", "fuzzy", "all"][idx].to_string();
                sc = true;
            }
            sc |= toggle_row(
                ui,
                tr("外挂自动转码 UTF-8", "Auto-transcode external to UTF-8"),
                &mut s.auto_transcode_encoding,
            );
            sc |= toggle_row(
                ui,
                tr("随窗口等比缩放", "Scale with window"),
                &mut s.scale_by_window,
            );
            sc |= toggle_row(
                ui,
                tr("在黑边渲染字幕", "Render in letterbox"),
                &mut s.use_margins,
            );
            sc |= toggle_row(
                ui,
                tr("修正重叠时间轴", "Fix overlapping timing"),
                &mut s.fix_timing,
            );
        });
    }

    if sc {
        actions.push(InspectorAction::SubtitleChanged);
    }
}

fn sub_track_display_name(t: &TrackInfo) -> String {
    if !t.title.is_empty() {
        t.title.clone()
    } else if t.external && !t.external_filename.is_empty() {
        display_name(&t.external_filename)
    } else if is_en() {
        format!("Sub #{}", t.id)
    } else {
        format!("字幕 #{}", t.id)
    }
}

fn render_subtitle_preview(ui: &mut egui::Ui, s: &crate::config::SubtitleConfig) {
    let h = 50.0;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());

    // Subtle cinema gradient-feel dark stage so subtitle colors/strokes read accurately in both themes.
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(7),
        Color32::from_rgb(16, 18, 24),
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
        egui::StrokeKind::Inside,
    );

    let clip_p = ui.painter().with_clip_rect(rect.shrink(6.0));
    let preview_sz = (s.font_size as f32 * 0.36).clamp(11.0, 18.0);
    let fg = Color32::from_rgba_unmultiplied(s.color[0], s.color[1], s.color[2], s.color[3]);
    let preview_txt = if s.visible {
        tr("字幕预览 · Subtitle", "Subtitle Preview")
    } else {
        tr("（字幕已隐藏）", "(Subtitles hidden)")
    };
    let text_col = if s.visible {
        fg
    } else {
        Color32::from_rgb(110, 116, 128)
    };
    let make_galley = |col: Color32| {
        let mut job = egui::text::LayoutJob::single_section(
            preview_txt.to_string(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(preview_sz),
                color: col,
                italics: s.visible && s.italic,
                ..Default::default()
            },
        );
        job.wrap.max_rows = 1;
        ui.painter().layout_job(job)
    };
    let galley = make_galley(text_col);
    let text_pos = egui::pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );

    if s.visible {
        if s.back_color[3] > 8 {
            let box_r =
                egui::Rect::from_min_size(text_pos, galley.size()).expand2(Vec2::new(10.0, 4.0));
            clip_p.rect_filled(
                box_r,
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(
                    s.back_color[0],
                    s.back_color[1],
                    s.back_color[2],
                    s.back_color[3],
                ),
            );
        }
        if s.border_size > 0.2 && s.border_color[3] > 8 {
            let bc = Color32::from_rgba_unmultiplied(
                s.border_color[0],
                s.border_color[1],
                s.border_color[2],
                s.border_color[3],
            );
            let bg_galley = make_galley(bc);
            let off = (s.border_size * 0.42).clamp(0.7, 1.8);
            for (dx, dy) in [(-off, 0.0), (off, 0.0), (0.0, -off), (0.0, off)] {
                clip_p.galley(text_pos + Vec2::new(dx, dy), bg_galley.clone(), bc);
            }
        } else if s.shadow_offset > 0.2 && s.shadow_color[3] > 8 {
            let sc = Color32::from_rgba_unmultiplied(
                s.shadow_color[0],
                s.shadow_color[1],
                s.shadow_color[2],
                s.shadow_color[3],
            );
            let sg_galley = make_galley(sc);
            let off = (s.shadow_offset * 0.95).clamp(1.0, 2.5);
            clip_p.galley(text_pos + Vec2::new(off, off), sg_galley, sc);
        }
        if s.bold {
            clip_p.galley(text_pos + Vec2::new(0.4, 0.0), galley.clone(), text_col);
        }
    }
    clip_p.galley(text_pos, galley, text_col);
}

fn color_row(ui: &mut egui::Ui, label: &str, rgba: &mut [u8; 4]) -> bool {
    let p = pal();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.0).color(p.text_secondary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.color_edit_button_srgba_unmultiplied(rgba).changed() {
                changed = true;
            }
        });
    });
    changed
}

// =========================================================================
// TAB 4: NVIDIA AI INTERPOLATION
// =========================================================================
#[allow(clippy::too_many_arguments)]
fn render_ai_tab(
    ui: &mut egui::Ui,
    ai: &mut AiInterpConfig,
    video: &mut VideoConfig,
    show_advanced: bool,
    gpu: &GpuInfo,
    nv_status: &crate::nvidia_drs::NvidiaEnhanceStatus,
    d3d11_wid_active: bool,
    d3d11vpp_supported: bool,
    actions: &mut Vec<InspectorAction>,
) {
    let p = pal();
    let mut changed = false;
    let mut video_changed = false;
    let mut filter_changed = false;

    section_header(ui, tr("显卡", "GPU"));
    card(ui, |ui| {
        ui.horizontal(|ui| {
            let dot_col = if gpu.nvidia_present { STATUS_OK } else { AMBER };
            let (r, _) = ui.allocate_exact_size(Vec2::splat(6.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 3.0, dot_col);
            let title = if gpu.nvidia_present {
                gpu.name.as_str()
            } else {
                tr("未检测到 NVIDIA 显卡", "No NVIDIA GPU detected")
            };
            let title_w = (ui.available_width() - 28.0).max(80.0);
            ui.allocate_ui_with_layout(
                Vec2::new(title_w, 18.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(title_w);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(title).size(12.0).color(p.text_primary),
                        )
                        .truncate(),
                    );
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Reset, 20.0, false, tr("重新探测", "Rescan GPU")).clicked()
                {
                    actions.push(InspectorAction::RescanGpu);
                }
            });
        });
        if gpu.nvidia_present {
            let gpu_meta = if is_en() {
                format!(
                    "{} MB VRAM · Driver {} · {} Hz",
                    gpu.vram_mb, gpu.driver_version, gpu.display_hz
                )
            } else {
                format!(
                    "{} MB 显存 · 驱动 {} · {} Hz",
                    gpu.vram_mb, gpu.driver_version, gpu.display_hz
                )
            };
            ui.label(egui::RichText::new(gpu_meta).size(11.0).color(p.text_muted));
        }
        ui.horizontal(|ui| {
            let (dot, txt) = if d3d11_wid_active && d3d11vpp_supported {
                (
                    STATUS_OK,
                    tr(
                        "原生 D3D11 零拷贝（已启用 RTX 管线）",
                        "Native D3D11 zero-copy (RTX pipeline active)",
                    ),
                )
            } else if d3d11_wid_active {
                (
                    AMBER,
                    tr(
                        "原生 D3D11（当前 libmpv 不含 d3d11vpp）",
                        "Native D3D11 (libmpv lacks d3d11vpp)",
                    ),
                )
            } else {
                (
                    AMBER,
                    tr(
                        "兼容 OpenGL 模式（无法直通 RTX VSR）",
                        "OpenGL compat mode (RTX VSR unavailable)",
                    ),
                )
            };
            let (r, _) = ui.allocate_exact_size(Vec2::splat(6.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 2.6, dot);
            ui.label(egui::RichText::new(txt).size(10.5).color(p.text_secondary));
        });
    });

    let rtx_block_reason: Option<&str> = if !gpu.nvidia_present {
        Some(tr(
            "未检测到 NVIDIA 显卡，无法启用 RTX 视频增强",
            "No NVIDIA GPU detected; RTX Video unavailable",
        ))
    } else if !d3d11_wid_active {
        Some(tr(
            "需在「设置」中开启原生 D3D11 管线并重启播放器后生效",
            "Enable Native D3D11 in Settings and restart to use RTX Video",
        ))
    } else if !d3d11vpp_supported {
        Some(tr(
            "当前 libmpv 不包含 d3d11vpp 滤镜，无法启用 RTX 视频增强",
            "Current libmpv build lacks d3d11vpp; RTX Video unavailable",
        ))
    } else {
        None
    };
    let rtx_ready = rtx_block_reason.is_none();

    section_header(ui, tr("RTX 视频超分与 HDR", "RTX Super Res & HDR"));
    card(ui, |ui| {
        let vsr_resp = ui
            .add_enabled_ui(rtx_ready || ai.rtx_vsr_enabled, |ui| {
                changed |= toggle_row(
                    ui,
                    tr("RTX 超分辨率 (VSR)", "RTX Super Res (VSR)"),
                    &mut ai.rtx_vsr_enabled,
                );
            })
            .response;
        if let Some(reason) = rtx_block_reason {
            if !ai.rtx_vsr_enabled {
                vsr_resp.on_disabled_hover_text(reason);
            }
        }
        let rtx_resp = ui
            .add_enabled_ui(rtx_ready, |ui| {
                if ai.rtx_vsr_enabled && nv_status.vsr_reg_subkey.is_some() {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(tr(
                            "超分强度（驱动全局）",
                            "VSR Quality (Driver Global)",
                        ))
                        .size(11.0)
                        .color(if rtx_ready {
                            p.text_secondary
                        } else {
                            p.text_muted
                        }),
                    );
                    let cur_q = if nv_status.vsr_auto {
                        4
                    } else {
                        match nv_status.vsr_quality {
                            Some(1) => 0,
                            Some(2) => 1,
                            Some(3) => 2,
                            Some(4) => 3,
                            _ => 4,
                        }
                    };
                    if let Some(idx) = segmented_control(
                        ui,
                        "vsr_quality_seg",
                        &["1", "2", "3", "4", tr("自动", "Auto")],
                        cur_q,
                    ) {
                        let target = match idx {
                            0 => Some(1),
                            1 => Some(2),
                            2 => Some(3),
                            3 => Some(4),
                            _ => None,
                        };
                        actions.push(InspectorAction::SetVsrQuality(target));
                    }
                    ui.label(
                        egui::RichText::new(tr(
                            "修改 NVIDIA 驱动全局设置，影响其他支持 VSR 的应用",
                            "Changes global NVIDIA driver setting affecting other VSR apps",
                        ))
                        .size(10.5)
                        .color(p.text_muted),
                    );
                }
            })
            .response;
        let hdr_resp = ui
            .add_enabled_ui(rtx_ready || ai.rtx_hdr_enabled, |ui| {
                changed |= toggle_row(
                    ui,
                    tr("RTX 视频 HDR (SDR → HDR)", "RTX Video HDR (SDR → HDR)"),
                    &mut ai.rtx_hdr_enabled,
                );
            })
            .response;
        if let Some(reason) = rtx_block_reason {
            rtx_resp.on_disabled_hover_text(reason);
            if !ai.rtx_hdr_enabled {
                hdr_resp.on_disabled_hover_text(reason);
            }
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(reason)
                    .size(10.5)
                    .color(p.status_amber),
            );
        }
    });

    section_header(ui, tr("补帧增强", "Frame Interpolation"));
    card(ui, |ui| {
        let cur_mode = match ai.mode {
            InterpMode::Off => 0,
            InterpMode::SmoothMotion => 1,
        };
        if let Some(idx) = segmented_control(
            ui,
            "interp_mode_seg",
            &[tr("关闭", "Off"), tr("GPU 平滑", "GPU Smooth")],
            cur_mode,
        ) {
            ai.mode = [InterpMode::Off, InterpMode::SmoothMotion][idx];
            changed = true;
        }
        ui.add_space(4.0);
        match ai.mode {
            InterpMode::Off => {
                ui.label(
                    egui::RichText::new(tr(
                        "以原始帧率播放，可配合 NVIDIA App 手动开启驱动插帧。",
                        "Plays at native frame rate. You can enable driver frame gen in NVIDIA App.",
                    ))
                    .size(11.0)
                    .color(p.text_muted),
                );
            }
            InterpMode::SmoothMotion => {
                let sm_txt = if is_en() {
                    format!(
                        "Resamples to display refresh rate ({} Hz); not AI optical flow.",
                        gpu.display_hz
                    )
                } else {
                    format!(
                        "按显示器刷新率（{} Hz）重采样平滑，非 AI 光流插帧。",
                        gpu.display_hz
                    )
                };
                ui.label(
                    egui::RichText::new(sm_txt)
                        .size(11.0)
                        .color(p.text_secondary),
                );
            }
        }
        if gpu.nvidia_present {
            hairline(ui);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("NVIDIA Smooth Motion")
                        .size(11.5)
                        .color(p.text_primary),
                );
                timing_badge(ui, tr("重启生效", "Restart"), true);
            });
            let desc = if nv_status.smooth_motion_enabled {
                tr(
                    "驱动 AI 插帧已开启（支持多帧生成的显卡可在驱动内选更高倍率；建议上方补帧选「关闭」）",
                    "Driver AI frame gen is enabled (multi-frame GPUs can select higher ratios; keep mode Off above).",
                )
            } else {
                tr(
                    "打开 NVIDIA App → 图形 → 程序设置，添加 kinolux-player.exe 并开启「平滑移动」（高阶显卡支持更高倍数插帧）",
                    "Open NVIDIA App → Graphics → Program Settings, add kinolux-player.exe and enable Smooth Motion.",
                )
            };
            ui.label(egui::RichText::new(desc).size(10.5).color(
                if nv_status.smooth_motion_enabled {
                    STATUS_OK
                } else {
                    p.text_muted
                },
            ));
            if gpu.nvidia_app_path.is_some() {
                ui.add_space(4.0);
                if soft_button(ui, tr("打开 NVIDIA App", "Open NVIDIA App")).clicked() {
                    actions.push(InspectorAction::OpenNvidiaApp);
                }
            }
        }
    });

    section_header(ui, tr("画面滤镜（GPU 实时增强）", "Shaders (Real-time GPU)"));
    card(ui, |ui| {
        let builtins = discover_builtin_shaders();
        if builtins.is_empty() {
            ui.label(
                egui::RichText::new(tr("未找到内置 GLSL 滤镜", "No built-in GLSL shaders found"))
                    .size(11.0)
                    .color(p.text_muted),
            );
        } else {
            // Fixed display order driven by `BUILTIN_SHADERS` for clean 2x4 equal-width grid.
            let mut ordered: Vec<(String, String, String)> = Vec::new();
            for meta in BUILTIN_SHADERS {
                if let Some((label, path)) = builtins
                    .iter()
                    .find(|(_, p)| p.file_stem().and_then(|s| s.to_str()) == Some(meta.stem))
                {
                    let tip = if is_en() {
                        meta.short_label_en.to_string()
                    } else {
                        label.clone()
                    };
                    ordered.push((
                        tr(meta.short_label, meta.short_label_en).to_string(),
                        tip,
                        path.to_string_lossy().into_owned(),
                    ));
                }
            }
            for (label, path) in &builtins {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if !BUILTIN_SHADERS.iter().any(|m| m.stem == stem) {
                    ordered.push((
                        label.clone(),
                        label.clone(),
                        path.to_string_lossy().into_owned(),
                    ));
                }
            }

            let gap = 6.0;
            let cell_w = ((ui.available_width() - gap) * 0.5).max(80.0);
            let cell_h = 28.0;
            egui::Grid::new("kinolux_filter_grid_2col")
                .num_columns(2)
                .spacing([gap, gap])
                .show(ui, |ui| {
                    for (idx, (short, full_label, pstr)) in ordered.iter().enumerate() {
                        let active = video.active_shaders.contains(pstr);
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(cell_w, cell_h),
                            egui::Sense::click(),
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let fill = if active {
                            p.accent
                        } else if resp.hovered() {
                            p.surface_hover
                        } else {
                            p.surface
                        };
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(RADIUS_SM as u8), fill);
                        let fg = if active {
                            p.accent_fg
                        } else if resp.hovered() {
                            p.text_primary
                        } else {
                            p.text_secondary
                        };
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            short,
                            egui::FontId::proportional(11.5),
                            fg,
                        );
                        if resp.on_hover_text(full_label).clicked() {
                            actions.push(InspectorAction::ToggleShader(pstr.clone()));
                        }
                        if idx % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        }

        // Data-driven live parameter sliders for active built-in shaders (zero shader reload!)
        let is_on = |stem: &str| {
            video.active_shaders.iter().any(|p| {
                std::path::Path::new(p)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    == Some(stem)
            })
        };
        let active_metas: Vec<&ShaderMeta> = BUILTIN_SHADERS
            .iter()
            .filter(|m| is_on(m.stem) && !m.params.is_empty())
            .collect();
        let opts = &mut video.shader_opts;
        if !active_metas.is_empty() {
            hairline(ui);
            ui.label(
                egui::RichText::new(tr(
                    "已启用滤镜强度（实时生效）",
                    "Active Shader Strength (Live)",
                ))
                .size(11.0)
                .color(p.text_muted),
            );
            for meta in active_metas {
                for param in meta.params {
                    video_changed |= slider_row_f32_prec(
                        ui,
                        tr(param.label, param.label_en),
                        param.field.get_mut(opts),
                        param.min..=param.max,
                        param.default,
                        param.suffix,
                        2,
                        0.05,
                    );
                }
            }
        }

        // Unified always-available enhancement controls
        hairline(ui);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("基础画质微调", "Basic Image Tuning"))
                    .size(11.0)
                    .color(p.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if soft_button(ui, tr("重置参数", "Reset")).clicked() {
                    video.sharpen = 0.0;
                    video.denoise = 0.0;
                    video.deband = false;
                    video.deband_grain = 24.0;
                    video.shader_opts = crate::config::ShaderOpts::default();
                    video_changed = true;
                    filter_changed = true;
                }
            });
        });
        video_changed |= slider_row_f32_prec(
            ui,
            tr("锐化强度", "Sharpen"),
            &mut video.sharpen,
            -1.0..=2.0,
            0.0,
            "",
            2,
            0.05,
        );
        filter_changed |= slider_row_f32_prec(
            ui,
            tr("时域降噪", "Denoise"),
            &mut video.denoise,
            0.0..=3.0,
            0.0,
            "",
            2,
            0.05,
        );
        video_changed |= toggle_row(ui, tr("去色带 (Deband)", "Deband"), &mut video.deband);
        if video.deband {
            video_changed |= slider_row_f32_prec(
                ui,
                tr("胶片颗粒", "Grain"),
                &mut video.deband_grain,
                0.0..=64.0,
                24.0,
                "",
                1,
                0.5,
            );
            if show_advanced {
                let mut it = video.deband_iterations as i32;
                if slider_row_i32(ui, tr("去色带迭代", "Deband Iterations"), &mut it, 1..=8, 2, "") {
                    video.deband_iterations = it as u32;
                    video_changed = true;
                }
                video_changed |= slider_row_f32_prec(
                    ui,
                    tr("去色带阈值", "Deband Threshold"),
                    &mut video.deband_threshold,
                    16.0..=128.0,
                    48.0,
                    "",
                    0,
                    1.0,
                );
                video_changed |= slider_row_f32_prec(
                    ui,
                    tr("去色带范围", "Deband Range"),
                    &mut video.deband_range,
                    4.0..=48.0,
                    16.0,
                    "",
                    1,
                    0.5,
                );
            }
        }

        if !video.custom_shaders.is_empty() {
            hairline(ui);
            for path in video.custom_shaders.clone() {
                let active = video.active_shaders.contains(&path);
                ui.horizontal(|ui| {
                    if chip(ui, active, &display_name(&path)).clicked() {
                        actions.push(InspectorAction::ToggleShader(path.clone()));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_button(ui, Icon::Trash, 20.0, false, tr("移除", "Remove")).clicked() {
                            actions.push(InspectorAction::RemoveCustomShader(path));
                        }
                    });
                });
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if soft_button(ui, tr("添加自定义 .glsl 滤镜", "Add Custom .glsl Shader")).clicked() {
                actions.push(InspectorAction::AddCustomShader);
            }
        });
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(tr(
                "滤镜支持多选叠加，可与 RTX VSR / HDR 同时生效。",
                "Multiple shaders can be stacked alongside RTX VSR / HDR.",
            ))
            .size(10.5)
            .color(p.text_muted),
        );
    });

    if show_advanced {
        section_header(ui, tr("超分细节与驱动状态", "Upscaling Details & Driver"));
        card(ui, |ui| {
            let adv_rtx = ui
                .add_enabled_ui(rtx_ready, |ui| {
                    changed |= toggle_row(
                        ui,
                        tr("仅低分辨率自动启用 VSR", "Auto-enable VSR for low-res"),
                        &mut ai.rtx_vsr_auto,
                    );
                    changed |= slider_row_f32_prec(
                        ui,
                        tr("超分倍率", "VSR Scale"),
                        &mut ai.rtx_vsr_scale,
                        1.2..=2.5,
                        2.0,
                        "×",
                        2,
                        0.05,
                    );
                })
                .response;
            if let Some(reason) = rtx_block_reason {
                adv_rtx.on_disabled_hover_text(reason);
            }
            hairline(ui);
            status_line(
                ui,
                tr("d3d11vpp (RTX 超分/HDR)", "d3d11vpp (RTX VSR/HDR)"),
                d3d11vpp_supported,
            );
            status_line(ui, "NVIDIA App", gpu.nvidia_app_path.is_some());
            status_line(
                ui,
                tr("NVIDIA 光流 (nvofapi64)", "NVIDIA Optical Flow (nvofapi64)"),
                gpu.has_nvof,
            );
            status_line(ui, tr("mpv GPU 平滑", "mpv GPU Smooth"), true);
            if nv_status.smooth_motion_drs_supported || nv_status.smooth_motion_enabled {
                ui.add_space(4.0);
                let btn_lbl = if nv_status.smooth_motion_enabled {
                    tr("关闭驱动插帧", "Disable Driver FG")
                } else {
                    tr("一键开启驱动插帧", "Enable Driver FG")
                };
                if soft_button(ui, btn_lbl).clicked() {
                    actions.push(InspectorAction::SetNvidiaSmoothMotion(
                        !nv_status.smooth_motion_enabled,
                    ));
                }
            }
        });

        if ai.mode == InterpMode::SmoothMotion {
            section_header(ui, tr("平滑插帧参数", "Motion Smoothing Params"));
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(tr("时域滤波", "Temporal Filter"))
                            .size(12.0)
                            .color(p.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (cur_lbl, cur_tip) = {
                            let (l, t) = tscale_meta(&ai.tscale);
                            (l.to_string(), t.to_string())
                        };
                        egui::ComboBox::from_id_salt("tscale_combo")
                            .selected_text(cur_lbl)
                            .width(COMBO_W)
                            .show_ui(ui, |ui| {
                                for val in [
                                    "oversample",
                                    "mitchell",
                                    "catmull_rom",
                                    "robidoux",
                                    "linear",
                                    "sphinx",
                                ] {
                                    let (lbl, tip) = tscale_meta(val);
                                    if ui
                                        .selectable_value(&mut ai.tscale, val.to_string(), lbl)
                                        .on_hover_text(tip)
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                }
                            })
                            .response
                            .on_hover_text(cur_tip);
                    });
                });
                let mut th = ai.interpolation_threshold as f32;
                if slider_row_f32_prec(
                    ui,
                    tr("激活阈值", "Threshold"),
                    &mut th,
                    0.0..=0.2,
                    0.01,
                    "",
                    2,
                    0.005,
                ) {
                    ai.interpolation_threshold = th as f64;
                    changed = true;
                }
            });
        }
    }

    if changed {
        actions.push(InspectorAction::AiInterpChanged);
    }
    if video_changed {
        actions.push(InspectorAction::VideoChanged);
    }
    if filter_changed {
        actions.push(InspectorAction::VideoFiltersChanged);
    }
}

fn status_line(ui: &mut egui::Ui, label: &str, ok: bool) {
    let p = pal();
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(11.5).color(p.text_secondary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let dot = if ok { STATUS_OK } else { p.text_muted };
            let txt = if ok {
                tr("就绪", "Ready")
            } else {
                tr("未安装", "Missing")
            };
            ui.label(
                egui::RichText::new(txt).size(11.0).color(if ok {
                    p.text_primary
                } else {
                    p.text_muted
                }),
            );
            let (r, _) = ui.allocate_exact_size(Vec2::splat(6.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 2.6, dot);
        });
    });
}

// =========================================================================
// TAB 5: PLAYLIST & BOOKMARKS
// =========================================================================
#[allow(clippy::too_many_arguments)]
fn render_playlist_tab(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    playlist: &[String],
    playlist_index: Option<usize>,
    filter: &mut String,
    current_file: Option<&str>,
    current_time: f64,
    bookmark_draft: &mut String,
    loop_a: Option<f64>,
    loop_b: Option<f64>,
    actions: &mut Vec<InspectorAction>,
) {
    let p = pal();
    section_header(ui, tr("A-B 循环", "A-B Loop"));
    card(ui, |ui| {
        let gap = 4.0;
        let btn_w = ((ui.available_width() - gap * 2.0) / 3.0).max(40.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let a_lbl = loop_a.map(format_time).unwrap_or_else(|| "—".to_string());
            let b_lbl = loop_b.map(format_time).unwrap_or_else(|| "—".to_string());
            if ui
                .add_sized(
                    [btn_w, 24.0],
                    egui::Button::new(egui::RichText::new(format!("A: {a_lbl}")).size(11.0).color(
                        if loop_a.is_some() { p.accent_fg } else { p.text_primary },
                    ))
                    .fill(if loop_a.is_some() { p.accent } else { p.surface })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(RADIUS_SM as u8)),
                )
                .clicked()
            {
                actions.push(InspectorAction::SetLoopA);
            }
            if ui
                .add_sized(
                    [btn_w, 24.0],
                    egui::Button::new(egui::RichText::new(format!("B: {b_lbl}")).size(11.0).color(
                        if loop_b.is_some() { p.accent_fg } else { p.text_primary },
                    ))
                    .fill(if loop_b.is_some() { p.accent } else { p.surface })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(RADIUS_SM as u8)),
                )
                .clicked()
            {
                actions.push(InspectorAction::SetLoopB);
            }
            if ui
                .add_sized(
                    [btn_w, 24.0],
                    egui::Button::new(
                        egui::RichText::new(tr("清除", "Clear"))
                            .size(11.0)
                            .color(p.text_secondary),
                    )
                    .fill(p.surface)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(RADIUS_SM as u8)),
                )
                .clicked()
            {
                actions.push(InspectorAction::ClearLoop);
            }
        });
    });

    let pl_hdr = if is_en() {
        format!("Playlist ({})", playlist.len())
    } else {
        format!("播放列表 ({})", playlist.len())
    };
    section_header(ui, &pl_hdr);
    card(ui, |ui| {
        let gap = 4.0;
        let btn_w = ((ui.available_width() - gap * 2.0) / 3.0).max(40.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if ui
                .add_sized(
                    [btn_w, 22.0],
                    egui::Button::new(egui::RichText::new(tr("文件", "Files")).size(11.5))
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                actions.push(InspectorAction::AddPlaylistFiles);
            }
            if ui
                .add_sized(
                    [btn_w, 22.0],
                    egui::Button::new(egui::RichText::new(tr("目录", "Folder")).size(11.5))
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                actions.push(InspectorAction::AddPlaylistFolder);
            }
            if ui
                .add_sized(
                    [btn_w, 22.0],
                    egui::Button::new(egui::RichText::new("URL").size(11.5))
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                actions.push(InspectorAction::AddUrlPrompt);
            }
        });
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if ui
                .add_sized(
                    [btn_w, 22.0],
                    egui::Button::new(egui::RichText::new(tr("导入", "Import")).size(11.5))
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                actions.push(InspectorAction::ImportPlaylist);
            }
            if ui
                .add_sized(
                    [btn_w, 22.0],
                    egui::Button::new(egui::RichText::new(tr("导出", "Export")).size(11.5))
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                actions.push(InspectorAction::ExportPlaylist);
            }
            if two_step_danger_button(
                ui,
                "kinolux_clear_pl_confirm_until",
                tr("清空", "Clear"),
                tr("确认清空", "Confirm Clear"),
                btn_w,
                22.0,
                !playlist.is_empty(),
            ) {
                actions.push(InspectorAction::ClearPlaylist);
            }
        });
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let rep_lbl = match cfg.playback.repeat_mode {
                RepeatMode::Off => tr("顺序", "Seq"),
                RepeatMode::One => tr("单曲", "One"),
                RepeatMode::All => tr("循环", "All"),
                RepeatMode::Shuffle => tr("随机", "Rand"),
            };
            let rep_w = 48.0;
            let clear_w = if filter.is_empty() { 0.0 } else { 22.0 + 4.0 };
            let fw = (ui.available_width() - rep_w - clear_w - 6.0).max(50.0);
            ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text(tr("筛选…", "Filter…"))
                    .desired_width(fw),
            );
            if !filter.is_empty()
                && ui
                    .add_sized(
                        [22.0, 22.0],
                        egui::Button::new(
                            egui::RichText::new("×")
                                .size(13.0)
                                .color(p.text_secondary),
                        )
                        .fill(p.surface)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text(tr("清除筛选", "Clear filter"))
                    .clicked()
            {
                filter.clear();
            }
            if ui
                .add_sized(
                    [rep_w, 22.0],
                    egui::Button::new(egui::RichText::new(rep_lbl).size(11.5))
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                actions.push(InspectorAction::CycleRepeatMode);
            }
        });
        ui.add_space(5.0);
        let q = filter.trim().to_ascii_lowercase();
        if playlist.is_empty() {
            ui.label(
                egui::RichText::new(tr(
                    "列表为空，可拖入多个文件",
                    "Playlist is empty — drop files here",
                ))
                .size(11.5)
                .color(p.text_muted),
            );
        } else {
            let matching: Vec<(usize, String)> = playlist
                .iter()
                .enumerate()
                .filter_map(|(idx, item)| {
                    let name = display_name(item);
                    if q.is_empty() || name.to_ascii_lowercase().contains(&q) {
                        Some((idx, name))
                    } else {
                        None
                    }
                })
                .collect();
            if matching.is_empty() {
                ui.label(
                    egui::RichText::new(tr("无匹配项", "No matches"))
                        .size(11.5)
                        .color(p.text_muted),
                );
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("playlist_items_scroll")
                    .max_height(260.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (idx, name) in matching {
                            let active = playlist_index == Some(idx);
                            let row_h = 26.0;
                            let (row_r, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), row_h),
                                egui::Sense::hover(),
                            );
                            let icon_sz = 22.0;
                            let icon_gap = 2.0;
                            let icons_w = icon_sz * 3.0 + icon_gap * 2.0;
                            let btn_r = egui::Rect::from_min_max(
                                row_r.left_top(),
                                egui::pos2(
                                    (row_r.right() - icons_w - 4.0).max(row_r.left() + 40.0),
                                    row_r.bottom(),
                                ),
                            );
                            let resp = ui.interact(
                                btn_r,
                                ui.make_persistent_id(("kinolux_pl_row", idx)),
                                egui::Sense::click(),
                            );
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if active || resp.hovered() {
                                ui.painter().rect_filled(
                                    btn_r,
                                    CornerRadius::same(6),
                                    if active {
                                        p.accent_soft
                                    } else {
                                        p.surface_hover
                                    },
                                );
                            }
                            let text_pad = egui::Rect::from_min_max(
                                egui::pos2(btn_r.left() + 6.0, btn_r.top()),
                                egui::pos2(
                                    (btn_r.right() - 4.0).max(btn_r.left() + 12.0),
                                    btn_r.bottom(),
                                ),
                            );
                            let mut job = egui::text::LayoutJob::single_section(
                                name.clone(),
                                egui::TextFormat::simple(
                                    egui::FontId::proportional(11.8),
                                    if active {
                                        p.text_primary
                                    } else {
                                        p.text_secondary
                                    },
                                ),
                            );
                            job.wrap = egui::text::TextWrapping {
                                max_rows: 1,
                                break_anywhere: true,
                                overflow_character: Some('…'),
                                max_width: text_pad.width(),
                            };
                            let g = ui.painter().layout_job(job);
                            ui.painter().with_clip_rect(text_pad).galley(
                                egui::pos2(text_pad.left(), text_pad.center().y - g.size().y * 0.5),
                                g,
                                if active {
                                    p.text_primary
                                } else {
                                    p.text_secondary
                                },
                            );
                            if resp.on_hover_text(&name).clicked() {
                                actions.push(InspectorAction::PlayPlaylistIndex(idx));
                            }

                            let icons_r = egui::Rect::from_min_max(
                                egui::pos2(row_r.right() - icons_w, row_r.top()),
                                row_r.right_bottom(),
                            );
                            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(icons_r), |ui| {
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x = icon_gap;
                                    if icon_button(
                                        ui,
                                        Icon::Up,
                                        icon_sz,
                                        false,
                                        tr("上移", "Move up"),
                                    )
                                    .clicked()
                                    {
                                        actions.push(InspectorAction::MovePlaylistItem(idx, -1));
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::Down,
                                        icon_sz,
                                        false,
                                        tr("下移", "Move down"),
                                    )
                                    .clicked()
                                    {
                                        actions.push(InspectorAction::MovePlaylistItem(idx, 1));
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::Trash,
                                        icon_sz,
                                        false,
                                        tr("移除", "Remove"),
                                    )
                                    .clicked()
                                    {
                                        actions.push(InspectorAction::RemovePlaylistIndex(idx));
                                    }
                                });
                            });
                        }
                    });
            }
        }
    });

    if let Some(file) = current_file {
        section_header(ui, tr("书签", "Bookmarks"));
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let bm_hint = if is_en() {
                    format!("{} note…", format_time(current_time))
                } else {
                    format!("{} 备注…", format_time(current_time))
                };
                let bm_resp = ui.add(
                    egui::TextEdit::singleline(bookmark_draft)
                        .hint_text(bm_hint)
                        .desired_width((ui.available_width() - 54.0).max(60.0)),
                );
                let enter_pressed =
                    bm_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if enter_pressed || soft_button(ui, tr("添加", "Add")).clicked() {
                    let lbl = if bookmark_draft.trim().is_empty() {
                        if is_en() {
                            format!("Bookmark {}", format_time(current_time))
                        } else {
                            format!("书签 {}", format_time(current_time))
                        }
                    } else {
                        bookmark_draft.trim().to_string()
                    };
                    bookmark_draft.clear();
                    actions.push(InspectorAction::AddBookmark(lbl));
                    if enter_pressed {
                        bm_resp.request_focus();
                    }
                }
            });
            let list: Vec<Bookmark> = cfg.bookmarks.get(file).cloned().unwrap_or_default();
            for (idx, bm) in list.iter().enumerate() {
                let bm_label = format!("{}  {}", format_time(bm.time), bm.label);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let lw = (ui.available_width() - 24.0).max(40.0);
                    let btn = egui::Button::new(
                        egui::RichText::new(&bm_label)
                            .size(11.5)
                            .color(p.text_secondary),
                    )
                    .truncate()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(5));
                    if ui.add_sized([lw, 22.0], btn).on_hover_text(&bm_label).clicked() {
                        actions.push(InspectorAction::JumpToTime(bm.time));
                    }
                    if icon_button(
                        ui,
                        Icon::Trash,
                        18.0,
                        false,
                        tr("删除书签", "Delete bookmark"),
                    )
                    .clicked()
                    {
                        actions.push(InspectorAction::RemoveBookmark(idx));
                    }
                });
            }
        });
    }
}

// =========================================================================
// TAB 6: SETTINGS (Language, Theme, Fullscreen Bar Mode, Shortcuts Dialog)
// =========================================================================
fn render_settings_tab(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    dll_path: &str,
    api_version: (u64, u64),
    mpv_logs: &[String],
    actions: &mut Vec<InspectorAction>,
) {
    let p = pal();

    section_header(ui, tr("界面", "Appearance"));
    card(ui, |ui| {
        ui.label(
            egui::RichText::new(tr("语言", "Language"))
                .size(12.0)
                .color(p.text_primary),
        );
        let cur_lang_idx = match cfg.ui.language {
            UiLanguage::System => 0,
            UiLanguage::ZhCn => 1,
            UiLanguage::En => 2,
        };
        if let Some(idx) = segmented_control(
            ui,
            "lang_seg",
            &[tr("跟随系统", "System"), "简体中文", "English"],
            cur_lang_idx,
        ) {
            cfg.ui.language = [UiLanguage::System, UiLanguage::ZhCn, UiLanguage::En][idx];
            set_language(cfg.ui.language);
            actions.push(InspectorAction::ConfigChanged);
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(tr("外观主题", "Theme"))
                .size(12.0)
                .color(p.text_primary),
        );
        let cur = match cfg.ui.theme_mode {
            ThemeMode::System => 0,
            ThemeMode::Dark => 1,
            ThemeMode::Light => 2,
        };
        if let Some(idx) = segmented_control(
            ui,
            "theme_mode_seg",
            &[tr("跟随系统", "System"), tr("深色", "Dark"), tr("浅色", "Light")],
            cur,
        ) {
            cfg.ui.theme_mode = [ThemeMode::System, ThemeMode::Dark, ThemeMode::Light][idx];
            actions.push(InspectorAction::ThemeChanged);
        }
    });

    section_header(ui, tr("播放与控制栏", "Playback & Controls"));
    let mut cfg_changed = false;
    card(ui, |ui| {
        cfg_changed |= toggle_row(
            ui,
            tr("记住上次播放进度", "Resume last position"),
            &mut cfg.playback.resume_enabled,
        );
        cfg_changed |= toggle_row(
            ui,
            tr("重启保留播放列表", "Remember playlist"),
            &mut cfg.playback.remember_playlist,
        );
        cfg_changed |= toggle_row(
            ui,
            tr("最小化时自动暂停", "Pause when minimized"),
            &mut cfg.playback.pause_on_minimize,
        );
        cfg_changed |= toggle_row(
            ui,
            tr("显示参数 HUD (Tab)", "Show stats HUD (Tab)"),
            &mut cfg.ui.show_stats,
        );
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(tr("全屏控制栏", "Fullscreen Bar"))
                .size(12.0)
                .color(p.text_primary),
        );
        let cur_fs = match cfg.ui.fullscreen_bar_mode {
            FullscreenBarMode::AutoHide => 0,
            FullscreenBarMode::Docked => 1,
            FullscreenBarMode::Manual => 2,
        };
        if let Some(idx) = segmented_control(
            ui,
            "fs_bar_seg",
            &[
                tr("自动隐藏", "Auto-hide"),
                tr("底部停靠", "Docked"),
                tr("手动 (H)", "Manual (H)"),
            ],
            cur_fs,
        ) {
            cfg.ui.fullscreen_bar_mode = [
                FullscreenBarMode::AutoHide,
                FullscreenBarMode::Docked,
                FullscreenBarMode::Manual,
            ][idx];
            cfg_changed = true;
        }
        ui.add_space(2.0);
        let mut s_short = cfg.playback.seek_short as f32;
        if slider_row_f32_prec(
            ui,
            tr("短跳转", "Short Seek"),
            &mut s_short,
            1.0..=30.0,
            5.0,
            " s",
            1,
            0.5,
        ) {
            cfg.playback.seek_short = s_short as f64;
            cfg_changed = true;
        }
        let mut s_med = cfg.playback.seek_medium as f32;
        if slider_row_f32_prec(
            ui,
            tr("中跳转", "Medium Seek"),
            &mut s_med,
            10.0..=180.0,
            30.0,
            " s",
            0,
            1.0,
        ) {
            cfg.playback.seek_medium = s_med as f64;
            cfg_changed = true;
        }
        let mut s_long = cfg.playback.seek_long as f32;
        if slider_row_f32_prec(
            ui,
            tr("长跳转", "Long Seek"),
            &mut s_long,
            30.0..=300.0,
            60.0,
            " s",
            0,
            5.0,
        ) {
            cfg.playback.seek_long = s_long as f64;
            cfg_changed = true;
        }
        let mut w_step = cfg.playback.wheel_volume_step as f32;
        if slider_row_f32_prec(
            ui,
            tr("滚轮调音", "Wheel Volume"),
            &mut w_step,
            1.0..=15.0,
            5.0,
            "%",
            0,
            1.0,
        ) {
            cfg.playback.wheel_volume_step = w_step.round() as f64;
            cfg_changed = true;
        }
        cfg_changed |= slider_row_f32_prec(
            ui,
            tr("自动隐藏", "Auto-hide Delay"),
            &mut cfg.playback.auto_hide_secs,
            0.8..=8.0,
            2.5,
            " s",
            1,
            0.1,
        );
    });

    section_header(ui, tr("高级设置显示", "Advanced Options"));
    card(ui, |ui| {
        let mut all_on = cfg.ui.show_advanced_video
            || cfg.ui.show_advanced_audio
            || cfg.ui.show_advanced_sub
            || cfg.ui.show_advanced_ai;
        if toggle_row(ui, tr("显示高级选项", "Show advanced options"), &mut all_on) {
            cfg.ui.show_advanced_video = all_on;
            cfg.ui.show_advanced_audio = all_on;
            cfg.ui.show_advanced_sub = all_on;
            cfg.ui.show_advanced_ai = all_on;
            cfg_changed = true;
        }
        ui.label(
            egui::RichText::new(tr(
                "同时展开或收起画面、声音、字幕、增强中的进阶参数",
                "Expand or collapse advanced controls across Video, Audio, Subtitles & Enhance",
            ))
            .size(10.5)
            .color(p.text_muted),
        );
    });

    section_header(ui, tr("快捷键", "Shortcuts"));
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("可视化查看与重绑", "View & rebind keys"))
                    .size(12.0)
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(tr("打开设置", "Configure"))
                                .size(11.5)
                                .color(p.text_primary),
                        )
                        .fill(p.surface)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(Vec2::new(68.0, 26.0)),
                    )
                    .clicked()
                {
                    actions.push(InspectorAction::OpenShortcutsDialog);
                }
            });
        });
    });

    section_header(ui, tr("截图与渲染", "Screenshot & Render"));
    card(ui, |ui| {
        ui.horizontal(|ui| {
            labeled_with_badge(
                ui,
                tr("原生 D3D11 管线", "Native D3D11 Pipeline"),
                p.text_primary,
                tr("重启生效", "Restart"),
                true,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                cfg_changed |= toggle_switch(ui, &mut cfg.ai_interp.use_native_d3d11);
            });
        });
        hairline(ui);
        cfg_changed |= toggle_row(
            ui,
            tr("截图包含字幕", "Include subtitles"),
            &mut cfg.playback.screenshot_subtitles,
        );
        ui.label(
            egui::RichText::new(tr("格式", "Format"))
                .size(12.0)
                .color(p.text_primary),
        );
        let cur_fmt = match cfg.playback.screenshot_format.as_str() {
            "jpg" => 1,
            "webp" => 2,
            _ => 0,
        };
        if let Some(idx) = segmented_control(ui, "shot_fmt_seg", &["png", "jpg", "webp"], cur_fmt) {
            cfg.playback.screenshot_format = ["png", "jpg", "webp"][idx].to_string();
            cfg_changed = true;
        }
        ui.horizontal(|ui| {
            let dir_txt = if cfg.playback.screenshot_dir.is_empty() {
                tr("当前目录", "Current folder")
            } else {
                &cfg.playback.screenshot_dir
            };
            let btn_w = 68.0;
            let lw = (ui.available_width() - btn_w - 6.0).max(40.0);
            ui.allocate_ui_with_layout(
                Vec2::new(lw, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(lw);
                    ui.add(
                        egui::Label::new(egui::RichText::new(dir_txt).size(11.0).color(p.text_muted))
                            .truncate(),
                    )
                    .on_hover_text(dir_txt);
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if soft_button(ui, tr("选择目录", "Browse")).clicked() {
                    actions.push(InspectorAction::PickScreenshotDir);
                }
            });
        });
    });

    section_header(ui, tr("系统", "System"));
    card(ui, |ui| {
        ui.horizontal(|ui| {
            if soft_button(ui, tr("配置目录", "Config Folder")).clicked() {
                actions.push(InspectorAction::OpenConfigDir);
            }
            if two_step_danger_button(
                ui,
                "kinolux_reset_confirm_until",
                tr("重置全部", "Reset All"),
                tr("确认重置", "Confirm Reset"),
                0.0,
                24.0,
                true,
            ) {
                actions.push(InspectorAction::ResetAllConfig);
            }
        });
        if cfg_changed {
            actions.push(InspectorAction::ConfigChanged);
        }
        if !mpv_logs.is_empty() {
            ui.add_space(2.0);
            egui::CollapsingHeader::new(tr("引擎日志", "Engine Log"))
                .id_salt("engine_log_collapsing")
                .show(ui, |ui| {
                    for line in mpv_logs.iter().rev().take(12) {
                        ui.label(
                            egui::RichText::new(line)
                                .size(10.5)
                                .monospace()
                                .color(p.text_muted),
                        );
                    }
                });
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!(
                "libmpv {}.{} · {}",
                api_version.0, api_version.1, dll_path
            ))
            .size(10.5)
            .color(p.text_muted),
        );
    });
}

fn select_track_row(
    ui: &mut egui::Ui,
    title: &str,
    meta: &str,
    selected: bool,
    is_default: bool,
) -> egui::Response {
    let p = pal();
    let h = 40.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), egui::Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let fill = if selected {
        p.accent_soft
    } else if resp.hovered() {
        p.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(7), fill);

    // Subtle selection radio dot
    let dot_c = egui::pos2(rect.left() + 14.0, rect.center().y);
    if selected {
        ui.painter().circle_filled(dot_c, 4.0, p.accent);
    } else {
        ui.painter()
            .circle_stroke(dot_c, 4.0, Stroke::new(1.1_f32, p.text_muted));
    }

    // Properly clipped, pixel-width-truncated title & meta (zero overflow!)
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 26.0, rect.top() + 3.0),
        egui::pos2(rect.right() - 10.0, rect.bottom() - 3.0),
    );
    let tp = ui.painter().with_clip_rect(text_rect);
    let display = if is_default {
        if is_en() {
            format!("{title} · Default")
        } else {
            format!("{title} · 默认")
        }
    } else {
        title.to_string()
    };
    let mut title_job = egui::text::LayoutJob::single_section(
        display.clone(),
        egui::TextFormat::simple(
            egui::FontId::proportional(11.8),
            if selected {
                p.text_primary
            } else {
                p.text_secondary
            },
        ),
    );
    title_job.wrap = egui::text::TextWrapping {
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
        max_width: text_rect.width(),
    };
    let tg = ui.painter().layout_job(title_job);
    tp.galley(
        egui::pos2(text_rect.left(), rect.top() + 6.0),
        tg,
        if selected {
            p.text_primary
        } else {
            p.text_secondary
        },
    );

    let mut meta_job = egui::text::LayoutJob::single_section(
        meta.to_string(),
        egui::TextFormat::simple(egui::FontId::proportional(10.5), p.text_muted),
    );
    meta_job.wrap = egui::text::TextWrapping {
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
        max_width: text_rect.width(),
    };
    let mg = ui.painter().layout_job(meta_job);
    tp.galley(
        egui::pos2(text_rect.left(), rect.bottom() - 16.0),
        mg,
        p.text_muted,
    );

    resp.on_hover_text(display)
}

fn timing_badge(ui: &mut egui::Ui, text: &str, amber: bool) {
    let p = pal();
    let fg = if amber {
        p.status_amber
    } else {
        p.text_secondary
    };
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.5).color(fg));
        });
}

fn labeled_with_badge(
    ui: &mut egui::Ui,
    label: &str,
    label_color: Color32,
    badge_text: &str,
    badge_amber: bool,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(egui::RichText::new(label).size(12.0).color(label_color));
        timing_badge(ui, badge_text, badge_amber);
    });
}

fn two_step_danger_button(
    ui: &mut egui::Ui,
    id_salt: &str,
    idle_label: &str,
    confirm_label: &str,
    exact_w: f32,
    height: f32,
    enabled: bool,
) -> bool {
    let p = pal();
    let confirm_id = egui::Id::new(id_salt);
    if !enabled {
        ui.ctx()
            .data_mut(|d| d.insert_temp::<Option<std::time::Instant>>(confirm_id, None));
    }
    let confirm_until = ui
        .ctx()
        .data(|d| d.get_temp::<Option<std::time::Instant>>(confirm_id).flatten());
    let confirming = enabled
        && confirm_until
            .map(|t| std::time::Instant::now() < t)
            .unwrap_or(false);

    let mut triggered = false;
    ui.add_enabled_ui(enabled, |ui| {
        if confirming {
            let btn = egui::Button::new(
                egui::RichText::new(confirm_label)
                    .size(11.5)
                    .color(p.danger_fg),
            )
            .fill(p.danger_bg)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(RADIUS_SM as u8));
            let resp = if exact_w > 0.0 {
                ui.add_sized([exact_w, height], btn)
            } else {
                ui.add(btn.min_size(Vec2::new(0.0, height)))
            };
            if resp.clicked() {
                ui.ctx()
                    .data_mut(|d| d.insert_temp::<Option<std::time::Instant>>(confirm_id, None));
                triggered = true;
            }
            if let Some(t) = confirm_until {
                ui.ctx().request_repaint_after(
                    t.saturating_duration_since(std::time::Instant::now()),
                );
            }
        } else {
            let btn = egui::Button::new(egui::RichText::new(idle_label).size(11.5).color(
                if enabled {
                    p.text_primary
                } else {
                    p.text_muted
                },
            ))
            .fill(p.surface)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(RADIUS_SM as u8));
            let resp = if exact_w > 0.0 {
                ui.add_sized([exact_w, height], btn)
            } else {
                ui.add(btn.min_size(Vec2::new(0.0, height)))
            };
            if resp.clicked() {
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        confirm_id,
                        Some(std::time::Instant::now() + std::time::Duration::from_secs(3)),
                    )
                });
            }
        }
    });
    triggered
}

/// Truncates `s` to fit within `max_px` logical pixels at `font_size`, returning `(display, truncated)`.
fn truncate_to_width(ui: &egui::Ui, s: &str, max_px: f32, font_size: f32) -> (String, bool) {
    let target_w = max_px.max(24.0);
    let font = egui::FontId::proportional(font_size);
    let full_w = ui
        .painter()
        .layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE)
        .size()
        .x;
    if full_w <= target_w {
        return (s.to_string(), false);
    }
    let chars: Vec<char> = s.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    let mut best = "…".to_string();
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let mut cand: String = chars[..mid].iter().collect();
        cand.push('…');
        let w = ui
            .painter()
            .layout_no_wrap(cand.clone(), font.clone(), Color32::WHITE)
            .size()
            .x;
        if w <= target_w {
            best = cand;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    (best, true)
}
