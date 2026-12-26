//! Minimalist Cinema Library (影视厅) with async video covers, smart Series + Season + Episode grouping,
//! and Continue Watching strip.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Stroke, Vec2};

use crate::config::{normalize_path_key, RecentEntry};
use crate::i18n::{is_en, tr};
use crate::media::{
    clean_media_title, format_file_size, format_time, is_playable_media_deep, is_url, natural_cmp,
};

use super::icons::{paint_icon, Icon};
use super::theme::{pal, soft_button, RADIUS_MD};
use super::thumbs::ThumbCache;

const VIEWPORT_CULL_MARGIN: f32 = 200.0;
const PATH_EXISTS_CACHE_TTL: Duration = Duration::from_secs(10);
const FINISHED_RATIO_THRESHOLD: f64 = 0.95;

#[derive(Debug, Clone)]
pub struct LibraryItem {
    pub path: String,
    pub title: String,
    pub folder: String,
    pub ext: String,
    pub size_mb: f32,
}

#[derive(Debug, Clone)]
pub struct EpisodeItem {
    pub item: LibraryItem,
    pub ep_num: Option<u32>,
    pub ep_label: String,
    pub display_title: String,
}

#[derive(Debug, Clone)]
pub struct SeasonGroup {
    pub label: String,
    pub sort_key: u32,
    pub episodes: Vec<EpisodeItem>,
}

#[derive(Debug, Clone)]
pub struct SeriesGroup {
    pub id: String,
    pub title: String,
    pub cover_path: String,
    pub seasons: Vec<SeasonGroup>,
    pub total_episodes: usize,
}

#[derive(Debug, Clone)]
pub enum LibraryEntry {
    Single(LibraryItem),
    Series(SeriesGroup),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibrarySort {
    #[default]
    Name,
    Recent,
    Episodes,
}

#[derive(Debug, Default)]
pub struct LibraryViewState {
    pub selected_series: Option<String>,
    pub selected_season_idx: usize,
    pub episode_list_mode: bool, // false = compact number tiles, true = detailed thumbnail list
    pub sort_mode: LibrarySort,
    cached_entries: Vec<LibraryEntry>,
    cache_revision: u64,
    cached_grouped_rev: u64,
    cached_items_len: usize,
    cached_dirs_sig: u64,
    cached_search_query: String,
    cached_search_rev: u64,
    cached_search_sort: LibrarySort,
    cached_recent_sig: u64,
    cached_filtered_indices: Vec<usize>,
    path_exists_cache: HashMap<String, (bool, Instant)>,
}

impl LibraryViewState {
    /// Marks the cached series/episode grouping and search index stale so the next render recomputes them once.
    pub fn invalidate_cache(&mut self) {
        self.cache_revision = self.cache_revision.wrapping_add(1);
        self.cached_entries.clear();
        self.cached_filtered_indices.clear();
        self.path_exists_cache.clear();
    }
}

#[derive(Debug, Clone)]
pub enum LibraryAction {
    Play(String),
    PlayEpisode {
        path: String,
        queue: Vec<String>,
        index: usize,
    },
    AddFolder,
    RemoveFolder(String),
    Rescan,
    Close,
}

/// Normalizes a path into a canonical lookup key with trailing slashes removed (keeping URLs intact).
fn canonical_path_key(path: &str) -> String {
    let key = normalize_path_key(path);
    if is_url(&key) {
        key
    } else {
        key.trim_end_matches(['\\', '/']).to_string()
    }
}

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn hash_dirs(dirs: &[String]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for d in dirs {
        h = fnv1a_update(h, d.as_bytes());
        h = fnv1a_update(h, &[0]);
    }
    h
}

fn hash_recent_order(recent: &[RecentEntry]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for r in recent {
        h = fnv1a_update(h, r.path.as_bytes());
        h = fnv1a_update(h, &[0]);
    }
    h
}

fn is_near_viewport(ui: &egui::Ui, rect: Rect) -> bool {
    ui.clip_rect()
        .expand2(Vec2::new(0.0, VIEWPORT_CULL_MARGIN))
        .intersects(rect)
}

fn local_path_exists_cached(view: &mut LibraryViewState, path: &str, now: Instant) -> bool {
    if is_url(path) {
        return true;
    }
    if let Some(&(exists, checked_at)) = view.path_exists_cache.get(path) {
        if now.duration_since(checked_at) < PATH_EXISTS_CACHE_TTL {
            return exists;
        }
    }
    let exists = Path::new(path).exists();
    if view.path_exists_cache.len() > 512 {
        view.path_exists_cache
            .retain(|_, (_, t)| now.duration_since(*t) < PATH_EXISTS_CACHE_TTL);
    }
    view.path_exists_cache
        .insert(path.to_string(), (exists, now));
    exists
}

fn entry_title(entry: &LibraryEntry) -> &str {
    match entry {
        LibraryEntry::Single(i) => &i.title,
        LibraryEntry::Series(s) => &s.title,
    }
}

fn entry_episode_count(entry: &LibraryEntry) -> usize {
    match entry {
        LibraryEntry::Single(_) => 1,
        LibraryEntry::Series(s) => s.total_episodes,
    }
}

fn entry_matches_query(entry: &LibraryEntry, q_lower: &str) -> bool {
    if q_lower.is_empty() {
        return true;
    }
    match entry {
        LibraryEntry::Single(it) => {
            it.title.to_lowercase().contains(q_lower)
                || it.folder.to_lowercase().contains(q_lower)
                || it.path.to_lowercase().contains(q_lower)
        }
        LibraryEntry::Series(s) => {
            s.title.to_lowercase().contains(q_lower)
                || s.seasons.iter().any(|sg| {
                    sg.episodes
                        .iter()
                        .any(|ep| ep.item.title.to_lowercase().contains(q_lower))
                })
        }
    }
}

fn entry_recent_rank(entry: &LibraryEntry, recent_rank_map: &HashMap<String, usize>) -> usize {
    match entry {
        LibraryEntry::Single(it) => recent_rank_map
            .get(&canonical_path_key(&it.path))
            .copied()
            .unwrap_or(usize::MAX),
        LibraryEntry::Series(s) => s
            .seasons
            .iter()
            .flat_map(|sg| sg.episodes.iter())
            .filter_map(|ep| recent_rank_map.get(&canonical_path_key(&ep.item.path)).copied())
            .min()
            .unwrap_or(usize::MAX),
    }
}

fn build_filtered_indices(
    entries: &[LibraryEntry],
    q_lower: &str,
    sort_mode: LibrarySort,
    recent_rank_map: &HashMap<String, usize>,
) -> Vec<usize> {
    let mut indices: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, e)| entry_matches_query(e, q_lower).then_some(idx))
        .collect();

    match sort_mode {
        LibrarySort::Name => {
            // `entries` is already sorted with `natural_cmp`.
        }
        LibrarySort::Recent => {
            indices.sort_by(|&a, &b| {
                let ra = entry_recent_rank(&entries[a], recent_rank_map);
                let rb = entry_recent_rank(&entries[b], recent_rank_map);
                ra.cmp(&rb)
                    .then_with(|| natural_cmp(entry_title(&entries[a]), entry_title(&entries[b])))
            });
        }
        LibrarySort::Episodes => {
            indices.sort_by(|&a, &b| {
                entry_episode_count(&entries[b])
                    .cmp(&entry_episode_count(&entries[a]))
                    .then_with(|| natural_cmp(entry_title(&entries[a]), entry_title(&entries[b])))
            });
        }
    }
    indices
}

fn find_series_resume_episode<'a>(
    series: &'a SeriesGroup,
    recent: &'a [RecentEntry],
) -> Option<(usize, usize, &'a EpisodeItem, &'a RecentEntry)> {
    if recent.is_empty() {
        return None;
    }
    let mut ep_lookup: HashMap<String, (usize, usize, &'a EpisodeItem)> = HashMap::new();
    for (s_idx, season) in series.seasons.iter().enumerate() {
        for (e_idx, ep) in season.episodes.iter().enumerate() {
            ep_lookup
                .entry(canonical_path_key(&ep.item.path))
                .or_insert((s_idx, e_idx, ep));
        }
    }
    for r in recent {
        if let Some(&(s_idx, e_idx, ep)) = ep_lookup.get(&canonical_path_key(&r.path)) {
            return Some((s_idx, e_idx, ep, r));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub fn render_library(
    ui: &mut egui::Ui,
    rect: Rect,
    items: &[LibraryItem],
    library_dirs: &[String],
    recent: &[RecentEntry],
    resume_positions: &HashMap<String, f64>,
    thumbs: &mut ThumbCache,
    view: &mut LibraryViewState,
    search: &mut String,
    has_active_media: bool,
) -> Option<LibraryAction> {
    let p = pal();

    ui.painter().rect_filled(rect, 0.0, p.studio_bg);
    let inner = rect.shrink2(Vec2::new(26.0, 20.0));
    if inner.width() < 80.0 || inner.height() < 80.0 {
        return None;
    }

    // Cache grouped series/episodes across frames without deep-cloning the whole library at 60 FPS.
    let dirs_sig = hash_dirs(library_dirs);
    let mut grouping_rebuilt = false;
    if items.is_empty() {
        if !view.cached_entries.is_empty() {
            view.cached_entries.clear();
            view.cached_filtered_indices.clear();
            grouping_rebuilt = true;
        }
        view.cached_grouped_rev = view.cache_revision;
        view.cached_items_len = 0;
        view.cached_dirs_sig = dirs_sig;
    } else if view.cached_entries.is_empty()
        || view.cached_grouped_rev != view.cache_revision
        || view.cached_items_len != items.len()
        || view.cached_dirs_sig != dirs_sig
    {
        view.cached_entries = group_library_entries(items, library_dirs);
        view.cached_grouped_rev = view.cache_revision;
        view.cached_items_len = items.len();
        view.cached_dirs_sig = dirs_sig;
        grouping_rebuilt = true;
    }

    let entries = std::mem::take(&mut view.cached_entries);
    let out = render_library_inner(
        ui,
        inner,
        &entries,
        grouping_rebuilt,
        items,
        library_dirs,
        recent,
        resume_positions,
        thumbs,
        view,
        search,
        has_active_media,
    );
    view.cached_entries = entries;
    out
}

#[allow(clippy::too_many_arguments)]
fn render_library_inner(
    ui: &mut egui::Ui,
    inner: Rect,
    entries: &[LibraryEntry],
    grouping_rebuilt: bool,
    items: &[LibraryItem],
    library_dirs: &[String],
    recent: &[RecentEntry],
    resume_positions: &HashMap<String, f64>,
    thumbs: &mut ThumbCache,
    view: &mut LibraryViewState,
    search: &mut String,
    has_active_media: bool,
) -> Option<LibraryAction> {
    let p = pal();
    let mut action = None;

    // Build normalized lookup maps once per frame for reliable Windows path matching.
    let mut recent_by_key: HashMap<String, (usize, &RecentEntry)> =
        HashMap::with_capacity(recent.len());
    for (idx, r) in recent.iter().enumerate() {
        recent_by_key
            .entry(canonical_path_key(&r.path))
            .or_insert((idx, r));
    }
    let mut resume_by_key: HashMap<String, f64> = HashMap::with_capacity(resume_positions.len());
    for (path, &pos) in resume_positions {
        let k = canonical_path_key(path);
        resume_by_key
            .entry(k)
            .and_modify(|cur| {
                if pos > *cur {
                    *cur = pos;
                }
            })
            .or_insert(pos);
    }

    // If the currently opened series no longer exists after a rescan, fall back to the main grid.
    if let Some(ref sid) = view.selected_series {
        let still_exists = entries
            .iter()
            .any(|e| matches!(e, LibraryEntry::Series(s) if &s.id == sid));
        if !still_exists {
            view.selected_series = None;
            view.selected_season_idx = 0;
        }
    }

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(inner);

        if let Some(series_id) = view.selected_series.clone() {
            if let Some(LibraryEntry::Series(series)) = entries
                .iter()
                .find(|e| matches!(e, LibraryEntry::Series(s) if s.id == series_id))
            {
                if let Some(act) = render_series_detail(
                    ui,
                    series,
                    recent,
                    &recent_by_key,
                    resume_positions,
                    &resume_by_key,
                    thumbs,
                    view,
                    has_active_media,
                ) {
                    action = Some(act);
                }
                return;
            }
        }

        // --- Main Library Header ---
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("影视厅", "Library"))
                    .size(20.0)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(6.0);
            let series_cnt = entries
                .iter()
                .filter(|e| matches!(e, LibraryEntry::Series(_)))
                .count();
            let count_txt = if series_cnt > 0 {
                if is_en() {
                    format!("{} items · {} series", entries.len(), series_cnt)
                } else {
                    format!("{} 项 · 含 {} 部系列", entries.len(), series_cnt)
                }
            } else if is_en() {
                format!("{} local media", items.len())
            } else {
                format!("{} 部本地媒体", items.len())
            };
            ui.label(
                egui::RichText::new(count_txt)
                    .size(12.0)
                    .color(p.text_muted),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if has_active_media && soft_button(ui, tr("返回播放", "Back to Player")).clicked() {
                    action = Some(LibraryAction::Close);
                }
                if soft_button(ui, tr("重新扫描", "Rescan")).clicked() {
                    action = Some(LibraryAction::Rescan);
                }
                if soft_button(ui, tr("添加文件夹", "Add Folder")).clicked() {
                    action = Some(LibraryAction::AddFolder);
                }
                let search_w = (ui.available_width() - 12.0).clamp(100.0, 200.0);
                ui.add(
                    egui::TextEdit::singleline(search)
                        .hint_text(tr("搜索片名或剧集…", "Search titles or series…"))
                        .desired_width(search_w),
                );
            });
        });

        // Library folder pills
        if !library_dirs.is_empty() {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                for dir in library_dirs {
                    let short = Path::new(dir)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(dir);
                    let display_short = truncate_chars(short, 28);
                    egui::Frame::new()
                        .fill(p.surface)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    egui::RichText::new(display_short)
                                        .size(11.0)
                                        .color(p.text_secondary),
                                )
                                .on_hover_text(dir);
                                let x_resp = ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new("×").size(11.0).color(p.text_muted),
                                        )
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(tr(
                                        "移除此媒体库目录",
                                        "Remove this library folder",
                                    ));
                                if x_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if x_resp.clicked() {
                                    action = Some(LibraryAction::RemoveFolder(dir.clone()));
                                }
                            });
                        });
                }
            });
        }

        ui.add_space(14.0);

        let now = Instant::now();
        let q = search.trim().to_lowercase();

        egui::ScrollArea::vertical()
            .id_salt("kinolux_library_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // --- Continue watching strip (filter missing local files and finished videos) ---
                let mut cont: Vec<&RecentEntry> = Vec::with_capacity(6);
                for r in recent {
                    if cont.len() >= 6 {
                        break;
                    }
                    let finished =
                        r.duration > 1.0 && (r.position / r.duration) >= FINISHED_RATIO_THRESHOLD;
                    if finished {
                        continue;
                    }
                    if !q.is_empty() && !r.title.to_lowercase().contains(&q) {
                        continue;
                    }
                    if !local_path_exists_cached(view, &r.path, now) {
                        continue;
                    }
                    cont.push(r);
                }

                if !cont.is_empty() {
                    ui.label(
                        egui::RichText::new(tr("继续观看", "Continue Watching"))
                            .size(12.5)
                            .strong()
                            .color(p.text_secondary),
                    );
                    ui.add_space(6.0);
                    let card_w = 228.0;
                    let cols = ((ui.available_width() + 14.0) / (card_w + 14.0))
                        .floor()
                        .max(1.0) as usize;
                    egui::Grid::new("lib_continue_grid")
                        .num_columns(cols)
                        .spacing([14.0, 14.0])
                        .show(ui, |ui| {
                            for (i, r) in cont.iter().enumerate() {
                                let has_dur = r.duration > 1.0;
                                let frac = if has_dur {
                                    (r.position / r.duration).clamp(0.0, 1.0) as f32
                                } else {
                                    0.0
                                };
                                let sub = if has_dur {
                                    format!(
                                        "{} / {}",
                                        format_time(r.position),
                                        format_time(r.duration)
                                    )
                                } else {
                                    tr("最近打开", "Recently opened").to_string()
                                };
                                let clean_title = clean_media_title(&r.title);
                                if media_card(
                                    ui,
                                    card_w,
                                    &clean_title,
                                    &sub,
                                    tr("续播", "Resume"),
                                    frac,
                                    false,
                                    thumbs,
                                    &r.path,
                                    &r.path,
                                    false,
                                )
                                .clicked()
                                {
                                    action = Some(LibraryAction::Play(r.path.clone()));
                                }
                                if (i + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                    ui.add_space(18.0);
                }

                // --- All Library Section Header + minimal sort switcher ---
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(tr("全部影片", "All Videos"))
                            .size(12.5)
                            .strong()
                            .color(p.text_secondary),
                    );
                    ui.add_space(10.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (mode, label) in [
                        (LibrarySort::Name, tr("名称", "Name")),
                        (LibrarySort::Recent, tr("最近", "Recent")),
                        (LibrarySort::Episodes, tr("集数", "Episodes")),
                    ] {
                        let active = view.sort_mode == mode;
                        let resp = ui.add(
                            egui::Button::new(
                                egui::RichText::new(label).size(11.0).color(if active {
                                    p.accent_fg
                                } else {
                                    p.text_muted
                                }),
                            )
                            .fill(if active { p.accent } else { p.surface })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(5))
                            .min_size(Vec2::new(38.0, 20.0)),
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            view.sort_mode = mode;
                        }
                    }
                });
                ui.add_space(6.0);

                // --- Cached search & sort index ---
                let recent_sig = if view.sort_mode == LibrarySort::Recent {
                    hash_recent_order(recent)
                } else {
                    0
                };
                let search_stale = grouping_rebuilt
                    || view.cached_search_rev != view.cache_revision
                    || view.cached_search_query != q
                    || view.cached_search_sort != view.sort_mode
                    || (view.sort_mode == LibrarySort::Recent
                        && view.cached_recent_sig != recent_sig)
                    || view.cached_filtered_indices.len() > entries.len();
                if search_stale {
                    let recent_rank_map: HashMap<String, usize> =
                        if view.sort_mode == LibrarySort::Recent {
                            recent_by_key
                                .iter()
                                .map(|(k, (idx, _))| (k.clone(), *idx))
                                .collect()
                        } else {
                            HashMap::new()
                        };
                    view.cached_filtered_indices =
                        build_filtered_indices(entries, &q, view.sort_mode, &recent_rank_map);
                    view.cached_search_query = q;
                    view.cached_search_rev = view.cache_revision;
                    view.cached_search_sort = view.sort_mode;
                    view.cached_recent_sig = recent_sig;
                }

                if view.cached_filtered_indices.is_empty() {
                    egui::Frame::new()
                        .fill(p.card_bg)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(RADIUS_MD as u8))
                        .inner_margin(Margin::symmetric(24, 34))
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                let msg = if library_dirs.is_empty() {
                                    tr(
                                        "尚未添加本地媒体库文件夹",
                                        "No local library folders added yet",
                                    )
                                } else {
                                    tr("未找到匹配的媒体文件", "No matching media files found")
                                };
                                ui.label(egui::RichText::new(msg).size(13.0).color(p.text_secondary));
                                ui.add_space(8.0);
                                if ui.button(tr("选择影片文件夹", "Choose Media Folder")).clicked() {
                                    action = Some(LibraryAction::AddFolder);
                                }
                            });
                        });
                } else {
                    let card_w = 228.0;
                    let cols = ((ui.available_width() + 14.0) / (card_w + 14.0))
                        .floor()
                        .max(1.0) as usize;
                    let indices = std::mem::take(&mut view.cached_filtered_indices);
                    egui::Grid::new("lib_all_grid")
                        .num_columns(cols)
                        .spacing([14.0, 14.0])
                        .show(ui, |ui| {
                            for (i, &entry_idx) in indices.iter().enumerate() {
                                let Some(entry) = entries.get(entry_idx) else {
                                    continue;
                                };
                                match entry {
                                    LibraryEntry::Single(it) => {
                                        let key = canonical_path_key(&it.path);
                                        let resume_pos = resume_positions
                                            .get(&it.path)
                                            .copied()
                                            .or_else(|| resume_by_key.get(&key).copied())
                                            .unwrap_or(0.0);
                                        let known_dur = recent_by_key
                                            .get(&key)
                                            .map(|(_, r)| r.duration)
                                            .unwrap_or(0.0);
                                        let has_resume = resume_pos > 3.0;
                                        let (frac, resume_badge) = if has_resume && known_dur > 1.0 {
                                            ((resume_pos / known_dur).clamp(0.0, 1.0) as f32, false)
                                        } else if has_resume {
                                            (0.0, true)
                                        } else {
                                            (0.0, false)
                                        };
                                        let clean_title = clean_media_title(&it.title);
                                        let size_str = format_file_size(it.size_mb);
                                        let sub = if it.folder.is_empty()
                                            || it.folder.eq_ignore_ascii_case(&it.title)
                                            || clean_media_title(&it.folder) == clean_title
                                        {
                                            format!("{} · {}", it.ext, size_str)
                                        } else {
                                            format!(
                                                "{} · {}",
                                                truncate_chars(&it.folder, 16),
                                                size_str
                                            )
                                        };
                                        if media_card(
                                            ui,
                                            card_w,
                                            &clean_title,
                                            &sub,
                                            &it.ext,
                                            frac,
                                            resume_badge,
                                            thumbs,
                                            &it.path,
                                            &it.path,
                                            false,
                                        )
                                        .clicked()
                                        {
                                            action = Some(LibraryAction::Play(it.path.clone()));
                                        }
                                    }
                                    LibraryEntry::Series(s) => {
                                        let tag = if s.seasons.len() > 1 {
                                            if is_en() {
                                                format!(
                                                    "{} seasons · {} ep",
                                                    s.seasons.len(),
                                                    s.total_episodes
                                                )
                                            } else {
                                                format!(
                                                    "{} 季 · {} 集",
                                                    s.seasons.len(),
                                                    s.total_episodes
                                                )
                                            }
                                        } else if is_en() {
                                            format!("{} ep", s.total_episodes)
                                        } else {
                                            format!("{} 集", s.total_episodes)
                                        };
                                        let sub = if s.seasons.len() > 1 {
                                            tr("系列 · 点击选集", "Series · Click to browse")
                                                .to_string()
                                        } else if is_en() {
                                            format!("Series · {} ep", s.total_episodes)
                                        } else {
                                            format!("剧集 · 共 {} 集", s.total_episodes)
                                        };
                                        let hover_tip = if is_en() {
                                            format!("{} ({} ep)", s.title, s.total_episodes)
                                        } else {
                                            format!(
                                                "{}（点击查看 {} 集）",
                                                s.title, s.total_episodes
                                            )
                                        };
                                        if media_card(
                                            ui,
                                            card_w,
                                            &s.title,
                                            &sub,
                                            &tag,
                                            0.0,
                                            false,
                                            thumbs,
                                            &s.cover_path,
                                            &hover_tip,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            view.selected_series = Some(s.id.clone());
                                            view.selected_season_idx =
                                                find_series_resume_episode(s, recent)
                                                    .map(|(s_idx, _, _, _)| s_idx)
                                                    .unwrap_or(0);
                                        }
                                    }
                                }
                                if (i + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                    view.cached_filtered_indices = indices;
                }
                ui.add_space(20.0);
            });
    });

    action
}

// =========================================================================
// SERIES DETAIL & EPISODE SELECTOR VIEW
// =========================================================================
fn format_season_display(season: &SeasonGroup) -> String {
    if season.sort_key >= 900 {
        tr("OVA / 特别篇", "OVA / Specials").to_string()
    } else if is_en() {
        format!("Season {}", season.sort_key)
    } else {
        season.label.clone()
    }
}

fn format_episode_display(ep: &EpisodeItem) -> String {
    if !is_en() {
        return ep.ep_label.clone();
    }
    if let Some(n) = ep.ep_num {
        return format!("Ep {n:02}");
    }
    if let Some(inner) = ep
        .ep_label
        .strip_prefix("第 ")
        .and_then(|s| s.strip_suffix(" 集"))
    {
        if let Ok(n) = inner.parse::<u32>() {
            return format!("Ep {n:02}");
        }
    }
    ep.ep_label.clone()
}

#[allow(clippy::too_many_arguments)]
fn render_series_detail(
    ui: &mut egui::Ui,
    series: &SeriesGroup,
    recent: &[RecentEntry],
    recent_by_key: &HashMap<String, (usize, &RecentEntry)>,
    resume_positions: &HashMap<String, f64>,
    resume_by_key: &HashMap<String, f64>,
    thumbs: &mut ThumbCache,
    view: &mut LibraryViewState,
    has_active_media: bool,
) -> Option<LibraryAction> {
    let p = pal();
    let mut action = None;
    let ctx = ui.ctx().clone();

    // Top navigation bar
    ui.horizontal(|ui| {
        if ui
            .add(
                egui::Button::new(
                    egui::RichText::new(tr("← 返回影视厅", "← Back to Library"))
                        .size(12.0)
                        .color(p.text_primary),
                )
                .fill(p.surface)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(7)),
            )
            .clicked()
        {
            view.selected_series = None;
            view.selected_season_idx = 0;
            return;
        }
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(&series.title)
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if has_active_media && soft_button(ui, tr("返回播放", "Back to Player")).clicked() {
                action = Some(LibraryAction::Close);
            }
            let mode_lbl = if view.episode_list_mode {
                tr("切换选集格", "Tile View")
            } else {
                tr("切换详细列表", "List View")
            };
            if soft_button(ui, mode_lbl).clicked() {
                view.episode_list_mode = !view.episode_list_mode;
            }
        });
    });

    ui.add_space(12.0);

    // Clamp active season index
    if view.selected_season_idx >= series.seasons.len() {
        view.selected_season_idx = 0;
    }
    let active_season = &series.seasons[view.selected_season_idx];
    let season_queue: Vec<String> = active_season
        .episodes
        .iter()
        .map(|e| e.item.path.clone())
        .collect();

    // Find most recently watched episode across ALL seasons for quick resume
    let resume_ep = find_series_resume_episode(series, recent);

    // Hero banner card
    egui::Frame::new()
        .fill(p.card_bg)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let cov_w = 216.0_f32;
                let cov_h = (cov_w * 9.0 / 16.0).round();
                let (cov_r, _) =
                    ui.allocate_exact_size(Vec2::new(cov_w, cov_h), egui::Sense::hover());
                if let Some(tex) = (!series.cover_path.is_empty())
                    .then(|| thumbs.get_or_request(&ctx, &series.cover_path))
                    .flatten()
                {
                    egui::Image::new(egui::load::SizedTexture::new(tex.id(), cov_r.size()))
                        .corner_radius(CornerRadius::same(8))
                        .paint_at(ui, cov_r);
                } else {
                    ui.painter()
                        .rect_filled(cov_r, CornerRadius::same(8), p.surface);
                    paint_icon(
                        ui.painter(),
                        Icon::Play,
                        Rect::from_center_size(cov_r.center(), Vec2::splat(26.0)),
                        p.text_muted,
                    );
                }

                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(&series.title)
                            .size(18.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(4.0);
                    let active_season_lbl = format_season_display(active_season);
                    let meta = if series.seasons.len() > 1 {
                        if is_en() {
                            format!(
                                "{} seasons · {} ep · Showing: {}",
                                series.seasons.len(),
                                series.total_episodes,
                                active_season_lbl
                            )
                        } else {
                            format!(
                                "共 {} 季 · {} 集 · 当前显示：{}",
                                series.seasons.len(),
                                series.total_episodes,
                                active_season_lbl
                            )
                        }
                    } else if is_en() {
                        format!("{} ep · Auto-plays next episode", series.total_episodes)
                    } else {
                        format!("共 {} 集 · 点击任意集数自动连播", series.total_episodes)
                    };
                    ui.label(egui::RichText::new(meta).size(12.0).color(p.text_secondary));
                    ui.add_space(14.0);

                    let (target_s_idx, target_e_idx, btn_label) =
                        if let Some((s_idx, e_idx, ep, _)) = resume_ep {
                            let ep_lbl = format_episode_display(ep);
                            let label = if series.seasons.len() > 1 {
                                format!(
                                    "{} · {} · {}",
                                    tr("继续观看", "Resume"),
                                    format_season_display(&series.seasons[s_idx]),
                                    ep_lbl
                                )
                            } else {
                                format!("{} · {}", tr("继续观看", "Resume"), ep_lbl)
                            };
                            (s_idx, e_idx, label)
                        } else if let Some(first) = active_season.episodes.first() {
                            (
                                view.selected_season_idx,
                                0,
                                format!("{} · {}", tr("开始播放", "Play"), format_episode_display(first)),
                            )
                        } else {
                            (
                                view.selected_season_idx,
                                0,
                                tr("开始播放", "Play").to_string(),
                            )
                        };
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(btn_label)
                                    .size(12.5)
                                    .color(p.accent_fg),
                            )
                            .fill(p.accent)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(8))
                            .min_size(Vec2::new(148.0, 34.0)),
                        )
                        .clicked()
                    {
                        if let Some(target_season) = series.seasons.get(target_s_idx) {
                            if let Some(ep) = target_season.episodes.get(target_e_idx) {
                                view.selected_season_idx = target_s_idx;
                                let queue: Vec<String> = target_season
                                    .episodes
                                    .iter()
                                    .map(|e| e.item.path.clone())
                                    .collect();
                                action = Some(LibraryAction::PlayEpisode {
                                    path: ep.item.path.clone(),
                                    queue,
                                    index: target_e_idx,
                                });
                            }
                        }
                    }
                });
            });
        });

    // Season switcher pills when multiple seasons exist
    if series.seasons.len() > 1 {
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for (idx, season) in series.seasons.iter().enumerate() {
                let selected = idx == view.selected_season_idx;
                let resp = ui.add(
                    egui::Button::new(
                        egui::RichText::new(format!(
                            "{} ({})",
                            format_season_display(season),
                            season.episodes.len()
                        ))
                        .size(12.0)
                        .color(if selected {
                            p.accent_fg
                        } else {
                            p.text_secondary
                        }),
                    )
                    .fill(if selected { p.accent } else { p.surface })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(7))
                    .min_size(Vec2::new(0.0, 28.0)),
                );
                if resp.clicked() {
                    view.selected_season_idx = idx;
                }
            }
        });
    }

    ui.add_space(12.0);

    egui::ScrollArea::vertical()
        .id_salt("kinolux_series_episodes_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if !view.episode_list_mode {
                // Compact numbered episode grid (great for 12/24/50+ episodes)
                let tile_w = 104.0;
                let tile_h = 46.0;
                let cols = ((ui.available_width() + 10.0) / (tile_w + 10.0))
                    .floor()
                    .max(1.0) as usize;
                egui::Grid::new("series_ep_tiles")
                    .num_columns(cols)
                    .spacing([10.0, 10.0])
                    .show(ui, |ui| {
                        for (idx, ep) in active_season.episodes.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(
                                Vec2::new(tile_w, tile_h),
                                egui::Sense::click(),
                            );
                            if !is_near_viewport(ui, r) {
                                if (idx + 1) % cols == 0 {
                                    ui.end_row();
                                }
                                continue;
                            }
                            let key = canonical_path_key(&ep.item.path);
                            let resume_pos = resume_positions
                                .get(&ep.item.path)
                                .copied()
                                .or_else(|| resume_by_key.get(&key).copied())
                                .unwrap_or(0.0);
                            let recent_info = recent_by_key.get(&key).copied();
                            let known_dur = recent_info.map(|(_, re)| re.duration).unwrap_or(0.0);
                            let watched = resume_pos > 3.0;
                            let is_last = recent_info.map(|(ri, _)| ri < 5).unwrap_or(false);
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let fill = if resp.hovered() {
                                p.surface_hover
                            } else if is_last {
                                p.accent_soft
                            } else {
                                p.card_bg
                            };
                            ui.painter().rect_filled(r, CornerRadius::same(8), fill);
                            if is_last || resp.hovered() {
                                ui.painter().rect_stroke(
                                    r,
                                    CornerRadius::same(8),
                                    Stroke::new(1.0_f32, p.accent),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            ui.painter().text(
                                Pos2::new(
                                    r.center().x,
                                    r.center().y - if watched { 3.0 } else { 0.0 },
                                ),
                                egui::Align2::CENTER_CENTER,
                                format_episode_display(ep),
                                egui::FontId::proportional(13.0),
                                if is_last || resp.hovered() {
                                    p.text_primary
                                } else {
                                    p.text_secondary
                                },
                            );
                            if watched {
                                let bar_w = r.width() - 28.0;
                                let bar_track = Rect::from_min_size(
                                    Pos2::new(r.left() + 14.0, r.bottom() - 8.0),
                                    Vec2::new(bar_w, 2.5),
                                );
                                if known_dur > 1.0 {
                                    let ratio = (resume_pos / known_dur).clamp(0.0, 1.0) as f32;
                                    ui.painter().rect_filled(
                                        bar_track,
                                        2.0,
                                        Color32::from_rgba_unmultiplied(128, 128, 128, 80),
                                    );
                                    let bar = Rect::from_min_size(
                                        bar_track.min,
                                        Vec2::new((bar_w * ratio).max(4.0), 2.5),
                                    );
                                    ui.painter().rect_filled(bar, 2.0, p.accent);
                                } else {
                                    ui.painter().circle_filled(
                                        Pos2::new(r.center().x, r.bottom() - 7.0),
                                        2.2,
                                        p.accent,
                                    );
                                }
                            }
                            if resp.on_hover_text(&ep.display_title).clicked() {
                                action = Some(LibraryAction::PlayEpisode {
                                    path: ep.item.path.clone(),
                                    queue: season_queue.clone(),
                                    index: idx,
                                });
                            }
                            if (idx + 1) % cols == 0 {
                                ui.end_row();
                            }
                        }
                    });
            } else {
                // Detailed thumbnail list view with viewport culling and watched/resume markers
                for (idx, ep) in active_season.episodes.iter().enumerate() {
                    let row_h = 74.0;
                    let (r, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        egui::Sense::click(),
                    );
                    if !is_near_viewport(ui, r) {
                        ui.add_space(6.0);
                        continue;
                    }
                    let key = canonical_path_key(&ep.item.path);
                    let resume_pos = resume_positions
                        .get(&ep.item.path)
                        .copied()
                        .or_else(|| resume_by_key.get(&key).copied())
                        .unwrap_or(0.0);
                    let recent_info = recent_by_key.get(&key).copied();
                    let known_dur = recent_info.map(|(_, re)| re.duration).unwrap_or(0.0);
                    let finished = known_dur > 1.0
                        && (resume_pos / known_dur) >= FINISHED_RATIO_THRESHOLD;
                    let watched = resume_pos > 3.0;
                    let is_last = recent_info.map(|(ri, _)| ri < 5).unwrap_or(false);

                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let fill = if resp.hovered() {
                        p.surface_hover
                    } else if is_last {
                        p.accent_soft
                    } else {
                        p.card_bg
                    };
                    ui.painter().rect_filled(r, CornerRadius::same(9), fill);
                    if is_last || resp.hovered() {
                        ui.painter().rect_stroke(
                            r,
                            CornerRadius::same(9),
                            Stroke::new(1.0_f32, p.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let thumb_rect = Rect::from_min_size(
                        Pos2::new(r.left() + 8.0, r.top() + 7.0),
                        Vec2::new(106.0, 60.0),
                    );
                    if let Some(tex) = thumbs.get_or_request(&ctx, &ep.item.path) {
                        egui::Image::new(egui::load::SizedTexture::new(tex.id(), thumb_rect.size()))
                            .corner_radius(CornerRadius::same(6))
                            .paint_at(ui, thumb_rect);
                    } else {
                        ui.painter()
                            .rect_filled(thumb_rect, CornerRadius::same(6), p.surface);
                    }
                    if watched && known_dur > 1.0 {
                        let ratio = (resume_pos / known_dur).clamp(0.0, 1.0) as f32;
                        let track = Rect::from_min_size(
                            Pos2::new(thumb_rect.left() + 2.0, thumb_rect.bottom() - 4.0),
                            Vec2::new(thumb_rect.width() - 4.0, 2.5),
                        );
                        ui.painter().rect_filled(
                            track,
                            1.0,
                            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
                        );
                        let bar = Rect::from_min_size(
                            track.min,
                            Vec2::new(track.width() * ratio, 2.5),
                        );
                        ui.painter().rect_filled(bar, 1.0, p.accent);
                    }

                    let badge_txt = if finished {
                        Some((tr("已看", "Watched"), p.status_ok))
                    } else if watched {
                        Some((tr("续播", "Resume"), p.accent))
                    } else {
                        None
                    };
                    let mut right_pad = 16.0;
                    if let Some((txt, fg)) = badge_txt {
                        let g = ui.painter().layout_no_wrap(
                            txt.to_string(),
                            egui::FontId::proportional(10.5),
                            fg,
                        );
                        let pill_sz = g.size() + Vec2::new(12.0, 4.0);
                        let pill_r = Rect::from_center_size(
                            Pos2::new(r.right() - 16.0 - pill_sz.x * 0.5, r.center().y),
                            pill_sz,
                        );
                        ui.painter()
                            .rect_filled(pill_r, CornerRadius::same(5), p.surface);
                        ui.painter()
                            .galley(pill_r.min + Vec2::new(6.0, 2.0), g, fg);
                        right_pad = 26.0 + pill_sz.x;
                    }

                    let tx = thumb_rect.right() + 14.0;
                    let text_area = Rect::from_min_max(
                        Pos2::new(tx, r.top() + 8.0),
                        Pos2::new(r.right() - right_pad, r.bottom() - 8.0),
                    );
                    let tp = ui.painter().with_clip_rect(text_area);
                    tp.text(
                        Pos2::new(text_area.left(), r.center().y - 10.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{}  {}", format_episode_display(ep), ep.display_title),
                        egui::FontId::proportional(13.0),
                        if is_last { p.accent } else { p.text_primary },
                    );
                    let sub = if watched && known_dur > 1.0 {
                        format!(
                            "{} · {} · {} / {}",
                            ep.item.ext,
                            format_file_size(ep.item.size_mb),
                            format_time(resume_pos),
                            format_time(known_dur)
                        )
                    } else {
                        format!("{} · {}", ep.item.ext, format_file_size(ep.item.size_mb))
                    };
                    tp.text(
                        Pos2::new(text_area.left(), r.center().y + 12.0),
                        egui::Align2::LEFT_CENTER,
                        sub,
                        egui::FontId::proportional(11.0),
                        p.text_muted,
                    );
                    if resp.clicked() {
                        action = Some(LibraryAction::PlayEpisode {
                            path: ep.item.path.clone(),
                            queue: season_queue.clone(),
                            index: idx,
                        });
                    }
                    ui.add_space(6.0);
                }
            }
            ui.add_space(20.0);
        });

    action
}

#[allow(clippy::too_many_arguments)]
fn media_card(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    subtitle: &str,
    tag: &str,
    progress: f32,
    show_resume_badge: bool,
    thumbs: &mut ThumbCache,
    thumb_path: &str,
    hover_tip: &str,
    is_series: bool,
) -> egui::Response {
    let p = pal();
    let poster_h = (width * 9.0 / 16.0).round();
    let meta_h = 50.0;
    let stack_pad = if is_series { 6.0 } else { 0.0 };
    let height = poster_h + meta_h + stack_pad;
    let (outer, resp) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    if !is_near_viewport(ui, outer) {
        return resp;
    }

    let ctx = ui.ctx().clone();
    let cover_tex = if !thumb_path.is_empty() {
        thumbs.get_or_request(&ctx, thumb_path).map(|t| t.id())
    } else {
        None
    };

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // Stacked deck hint for Series cards so users immediately recognize multi-episode collections!
    if is_series {
        let back_rect = Rect::from_min_max(
            Pos2::new(outer.left() + 10.0, outer.top()),
            Pos2::new(outer.right() - 10.0, outer.top() + 16.0),
        );
        ui.painter().rect_filled(
            back_rect,
            CornerRadius::same(7),
            if p.is_dark {
                Color32::from_rgb(34, 38, 46)
            } else {
                Color32::from_rgb(220, 226, 236)
            },
        );
    }

    let rect = Rect::from_min_max(
        Pos2::new(outer.left(), outer.top() + stack_pad),
        outer.max,
    );

    let bg = if resp.hovered() {
        p.surface_hover
    } else {
        p.card_bg
    };
    let stroke = if resp.hovered() {
        Stroke::new(1.0_f32, p.accent)
    } else {
        Stroke::new(1.0_f32, p.hairline)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(RADIUS_MD as u8),
        bg,
        stroke,
        egui::StrokeKind::Inside,
    );

    // 16:9 poster zone with rounded top corners
    let poster_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), poster_h));
    let top_corners = CornerRadius {
        nw: RADIUS_MD as u8,
        ne: RADIUS_MD as u8,
        sw: 0,
        se: 0,
    };

    if let Some(tex_id) = cover_tex {
        let inner_poster = poster_rect.shrink(1.0);
        egui::Image::new(egui::load::SizedTexture::new(tex_id, inner_poster.size()))
            .corner_radius(top_corners)
            .paint_at(ui, inner_poster);
        if resp.hovered() {
            ui.painter().rect_filled(
                inner_poster,
                top_corners,
                Color32::from_rgba_unmultiplied(0, 0, 0, 92),
            );
        }
    } else {
        ui.painter()
            .rect_filled(poster_rect.shrink(1.0), top_corners, p.surface);
    }

    if resp.hovered() || cover_tex.is_none() {
        if cover_tex.is_some() {
            let c = poster_rect.center();
            ui.painter().circle_filled(
                c,
                19.0,
                Color32::from_rgba_unmultiplied(15, 16, 22, 210),
            );
            ui.painter().circle_stroke(
                c,
                19.0,
                Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 210)),
            );
            let ic_rect = Rect::from_center_size(c + Vec2::new(1.5, 0.0), Vec2::splat(16.0));
            paint_icon(ui.painter(), Icon::Play, ic_rect, Color32::WHITE);
        } else {
            let ic_rect = Rect::from_center_size(poster_rect.center(), Vec2::splat(22.0));
            paint_icon(
                ui.painter(),
                if is_series {
                    Icon::Library
                } else {
                    Icon::Play
                },
                ic_rect,
                if resp.hovered() {
                    p.text_primary
                } else {
                    p.text_muted
                },
            );
        }
    }

    // Format / episode count tag pill top-right
    let tag_fg = if cover_tex.is_some() || is_series {
        Color32::from_rgb(244, 246, 250)
    } else {
        p.text_secondary
    };
    let tag_galley = ui.painter().layout_no_wrap(
        tag.to_string(),
        egui::FontId::proportional(9.5),
        tag_fg,
    );
    let tag_r = Rect::from_min_size(
        Pos2::new(
            poster_rect.right() - tag_galley.size().x - 16.0,
            poster_rect.top() + 8.0,
        ),
        tag_galley.size() + Vec2::new(8.0, 4.0),
    );
    let tag_bg = if is_series {
        Color32::from_rgba_unmultiplied(64, 84, 114, 225)
    } else if cover_tex.is_some() {
        Color32::from_rgba_unmultiplied(12, 14, 18, 200)
    } else {
        p.surface
    };
    ui.painter().rect_filled(tag_r, CornerRadius::same(4), tag_bg);
    ui.painter()
        .galley(tag_r.min + Vec2::new(4.0, 2.0), tag_galley, tag_fg);

    // Subtle resume dot/pill top-left when resume position exists but real duration is unknown
    if show_resume_badge && progress <= 0.01 {
        let badge_fg = Color32::from_rgb(244, 246, 250);
        let badge_galley = ui.painter().layout_no_wrap(
            tr("续播", "Resume").to_string(),
            egui::FontId::proportional(9.0),
            badge_fg,
        );
        let badge_r = Rect::from_min_size(
            Pos2::new(poster_rect.left() + 8.0, poster_rect.top() + 8.0),
            Vec2::new(badge_galley.size().x + 16.0, badge_galley.size().y + 4.0),
        );
        ui.painter().rect_filled(
            badge_r,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(12, 14, 18, 200),
        );
        ui.painter().circle_filled(
            Pos2::new(badge_r.left() + 6.0, badge_r.center().y),
            2.4,
            p.accent,
        );
        ui.painter()
            .galley(badge_r.min + Vec2::new(12.0, 2.0), badge_galley, badge_fg);
    }

    // Real progress bar along bottom edge of poster (only drawn when duration is known)
    if progress > 0.01 {
        let track = Rect::from_min_size(
            Pos2::new(poster_rect.left() + 1.0, poster_rect.bottom() - 3.0),
            Vec2::new(poster_rect.width() - 2.0, 3.0),
        );
        ui.painter()
            .rect_filled(track, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 120));
        let bar = Rect::from_min_size(
            track.min,
            Vec2::new(track.width() * progress.clamp(0.0, 1.0), 3.0),
        );
        ui.painter().rect_filled(bar, 0.0, p.accent);
    }

    // Properly clipped title + metadata
    let meta_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 10.0, poster_rect.bottom() + 4.0),
        Pos2::new(rect.right() - 10.0, rect.bottom() - 4.0),
    );
    let text_painter = ui.painter().with_clip_rect(meta_rect);
    let mut title_job = egui::text::LayoutJob::single_section(
        title.to_string(),
        egui::TextFormat::simple(egui::FontId::proportional(12.0), p.text_primary),
    );
    title_job.wrap = egui::text::TextWrapping {
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
        max_width: meta_rect.width(),
    };
    let title_galley = ui.painter().layout_job(title_job);
    text_painter.galley(
        Pos2::new(meta_rect.left(), meta_rect.top() + 5.0),
        title_galley,
        p.text_primary,
    );

    let mut sub_job = egui::text::LayoutJob::single_section(
        subtitle.to_string(),
        egui::TextFormat::simple(egui::FontId::proportional(10.5), p.text_muted),
    );
    sub_job.wrap = egui::text::TextWrapping {
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
        max_width: meta_rect.width(),
    };
    let sub_galley = ui.painter().layout_job(sub_job);
    text_painter.galley(
        Pos2::new(meta_rect.left(), meta_rect.top() + 25.0),
        sub_galley,
        p.text_muted,
    );

    resp.on_hover_text(hover_tip)
}

// =========================================================================
// SMART SERIES / SEASON / EPISODE GROUPING
// =========================================================================

fn is_generic_category_dir(name: &str) -> bool {
    let trimmed = name.trim();
    let low = trimmed.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "video"
            | "videos"
            | "movie"
            | "movies"
            | "film"
            | "films"
            | "downloads"
            | "download"
            | "captures"
            | "capture"
            | "desktop"
            | "clips"
            | "clip"
            | "demo"
            | "demos"
            | "sample"
            | "samples"
            | "test"
            | "4k"
            | "hdr"
            | "collection"
            | "collections"
            | "misc"
            | "temp"
            | "tmp"
            | "others"
            | "other"
            | "favorite"
            | "favorites"
            | "favourite"
            | "favourites"
            | "unsorted"
            | "media"
    ) {
        return true;
    }
    const GENERIC_EN_WORDS: [&str; 7] = [
        "movies", "movie", "films", "demos", "demo", "samples", "sample",
    ];
    for word in low.split(|c: char| !c.is_ascii_alphanumeric()) {
        if !word.is_empty() && GENERIC_EN_WORDS.contains(&word) {
            return true;
        }
    }
    const GENERIC_CN_KEYWORDS: [&str; 22] = [
        "电影", "影片", "演示", "测试", "收藏", "合集", "杂项", "未分类", "下载", "录屏", "截图",
        "桌面", "片单", "精选", "样片", "短片", "素材", "资源", "分类", "其他", "其它", "临时",
    ];
    GENERIC_CN_KEYWORDS.iter().any(|kw| trimmed.contains(kw))
}

fn common_prefix_chars(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(ca, cb)| ca.eq_ignore_ascii_case(cb))
        .count()
}

/// Heuristic deciding whether an unparsed subfolder with >= 2 videos looks like a TV/series folder
/// rather than a loose collection of unrelated movies.
fn dir_looks_like_series(items_in_dir: &[(String, Option<u32>)]) -> bool {
    if items_in_dir.len() < 2 {
        return false;
    }
    let ep_count = items_in_dir.iter().filter(|(_, ep)| ep.is_some()).count();
    if ep_count >= 2 {
        return true;
    }
    let cleaned: Vec<String> = items_in_dir
        .iter()
        .map(|(title, _)| clean_media_title(title))
        .filter(|s| !s.is_empty())
        .collect();
    for i in 0..cleaned.len() {
        for j in (i + 1)..cleaned.len() {
            let prefix_len = common_prefix_chars(&cleaned[i], &cleaned[j]);
            if prefix_len >= 3 {
                return true;
            }
        }
    }
    false
}

pub fn group_library_entries(items: &[LibraryItem], library_dirs: &[String]) -> Vec<LibraryEntry> {
    let root_set: HashSet<String> = library_dirs.iter().map(|d| canonical_path_key(d)).collect();

    // Key: series_id -> (series_title, season_key -> (season_label, episodes))
    let mut series_map: BTreeMap<String, (String, BTreeMap<u32, (String, Vec<EpisodeItem>)>)> =
        BTreeMap::new();
    let mut singles = Vec::new();

    // Pre-collect parsed episode hints per parent directory for branch-3 heuristics.
    let mut dir_items: HashMap<String, Vec<(String, Option<u32>)>> = HashMap::new();
    for it in items {
        if let Some(parent) = Path::new(&it.path).parent() {
            let pk = canonical_path_key(&parent.to_string_lossy());
            let (_, _, parsed_ep) = parse_filename_series(&it.title);
            dir_items
                .entry(pk)
                .or_default()
                .push((it.title.clone(), parsed_ep));
        }
    }

    for it in items {
        let p = Path::new(&it.path);
        let parent = p.parent();
        let parent_name = parent
            .and_then(|d| d.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let parent_key = parent
            .map(|d| canonical_path_key(&d.to_string_lossy()))
            .unwrap_or_default();

        let (parsed_base, parsed_season, parsed_ep) = parse_filename_series(&it.title);

        // 1. Check if the immediate folder is a season folder (e.g. `SeriesName/Season 1/ep01.mp4`)
        if let Some((folder_s_num, folder_s_label)) = parse_season_folder(parent_name) {
            if let Some(grandparent) = parent.and_then(|d| d.parent()) {
                let gp_name = grandparent
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("未命名系列");
                let sid = format!("dir:{}", canonical_path_key(&grandparent.to_string_lossy()));
                let ep_label = parsed_ep
                    .map(|n| format!("第 {:02} 集", n))
                    .unwrap_or_else(|| truncate_chars(&clean_media_title(&it.title), 10));
                let entry = series_map
                    .entry(sid)
                    .or_insert_with(|| (clean_media_title(gp_name), BTreeMap::new()));
                entry
                    .1
                    .entry(folder_s_num)
                    .or_insert_with(|| (folder_s_label, Vec::new()))
                    .1
                    .push(EpisodeItem {
                        item: it.clone(),
                        ep_num: parsed_ep,
                        ep_label,
                        display_title: clean_media_title(&it.title),
                    });
                continue;
            }
        }

        // 2. Group by parsed series base name when filename clearly indicates SxxExx / EPxx / 第xx集
        if let Some(base) = parsed_base {
            let s_num = parsed_season.unwrap_or(1);
            let s_label = if s_num >= 900 {
                "OVA / 特别篇".to_string()
            } else {
                format!("第 {} 季", s_num)
            };
            let sid = format!("name:{parent_key}:{}", base.to_lowercase());
            let ep_label = parsed_ep
                .map(|n| format!("第 {:02} 集", n))
                .unwrap_or_else(|| truncate_chars(&clean_media_title(&it.title), 10));
            let entry = series_map
                .entry(sid)
                .or_insert_with(|| (clean_media_title(&base), BTreeMap::new()));
            entry
                .1
                .entry(s_num)
                .or_insert_with(|| (s_label, Vec::new()))
                .1
                .push(EpisodeItem {
                    item: it.clone(),
                    ep_num: parsed_ep,
                    ep_label,
                    display_title: clean_media_title(&it.title),
                });
            continue;
        }

        // 3. Otherwise, group files sharing a dedicated non-root subfolder only if it looks like a series
        let in_root = root_set.contains(&parent_key);
        let looks_like_series = !in_root
            && !is_generic_category_dir(parent_name)
            && dir_items
                .get(&parent_key)
                .is_some_and(|list| dir_looks_like_series(list));
        if looks_like_series {
            let sid = format!("dir:{parent_key}");
            let ep_label = parsed_ep
                .map(|n| format!("第 {:02} 集", n))
                .unwrap_or_else(|| "第 01 集".to_string());
            let entry = series_map
                .entry(sid)
                .or_insert_with(|| (clean_media_title(parent_name), BTreeMap::new()));
            entry
                .1
                .entry(1)
                .or_insert_with(|| ("第 1 季".to_string(), Vec::new()))
                .1
                .push(EpisodeItem {
                    item: it.clone(),
                    ep_num: parsed_ep,
                    ep_label,
                    display_title: clean_media_title(&it.title),
                });
            continue;
        }

        singles.push(it.clone());
    }

    let mut out = Vec::new();
    for (id, (title, season_map)) in series_map {
        let mut seasons = Vec::new();
        let mut total_episodes = 0usize;
        for (sort_key, (label, mut eps)) in season_map {
            // Strict weak ordering: numbered episodes first (ascending), then unnumbered (natural).
            eps.sort_by(|a, b| match (a.ep_num, b.ep_num) {
                (Some(na), Some(nb)) => {
                    na.cmp(&nb).then_with(|| natural_cmp(&a.item.title, &b.item.title))
                }
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => natural_cmp(&a.item.title, &b.item.title),
            });
            // Assign unused sequential episode labels to unnumbered files so they never collide.
            let used_nums: HashSet<u32> = eps.iter().filter_map(|e| e.ep_num).collect();
            let mut next_ep: u32 = 1;
            for ep in eps.iter_mut() {
                if ep.ep_num.is_none() {
                    while used_nums.contains(&next_ep) {
                        next_ep += 1;
                    }
                    ep.ep_label = format!("第 {:02} 集", next_ep);
                    next_ep += 1;
                }
            }
            total_episodes += eps.len();
            seasons.push(SeasonGroup {
                label,
                sort_key,
                episodes: eps,
            });
        }
        seasons.sort_by_key(|s| s.sort_key);

        // If a group ended up with only 1 episode, display it directly as a Single movie card!
        if total_episodes <= 1 {
            if let Some(only) = seasons.into_iter().flat_map(|s| s.episodes).next() {
                singles.push(only.item);
            }
            continue;
        }
        let cover_path = seasons
            .first()
            .and_then(|s| s.episodes.first())
            .map(|e| e.item.path.clone())
            .unwrap_or_default();
        out.push(LibraryEntry::Series(SeriesGroup {
            id,
            title,
            cover_path,
            seasons,
            total_episodes,
        }));
    }

    for item in singles {
        out.push(LibraryEntry::Single(item));
    }

    out.sort_by(|a, b| natural_cmp(entry_title(a), entry_title(b)));
    out
}

/// Parses season subfolders like `Season 1`, `Season 02`, `S01`, `第一季`, `第十一季`, `第2季`, `OVA`, `SP`.
fn parse_season_folder(name: &str) -> Option<(u32, String)> {
    let trimmed = name.trim();
    let low = trimmed.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "ova" | "oad" | "sp" | "special" | "specials" | "特别篇" | "番外"
    ) {
        return Some((900, "OVA / 特别篇".to_string()));
    }
    if let Some(rest) = low.strip_prefix("season") {
        if let Ok(n) = rest.trim().parse::<u32>() {
            return Some((n, format!("第 {} 季", n)));
        }
    }
    if let Some(rest) = low.strip_prefix('s') {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = rest.parse::<u32>() {
                return Some((n, format!("第 {} 季", n)));
            }
        }
    }
    if let Some(inner) = trimmed.strip_prefix('第').and_then(|s| s.strip_suffix('季')) {
        if let Some(n) = parse_cn_or_arabic_num(inner.trim()) {
            return Some((n, format!("第 {} 季", n)));
        }
    }
    None
}

/// Parses `(optional series_base_name, optional season_num, optional episode_num)` from a video stem.
pub fn parse_filename_series(stem: &str) -> (Option<String>, Option<u32>, Option<u32>) {
    let bytes = stem.as_bytes();
    let low = stem.to_ascii_lowercase();

    // 1. `S01E02` / `s2e12` (require non-alphanumeric boundary before `s` to avoid false hits)
    for i in 0..low.len() {
        let boundary_ok = i == 0 || !low.as_bytes()[i - 1].is_ascii_alphanumeric();
        if boundary_ok && low.as_bytes()[i] == b's' && i + 3 < low.len() {
            let mut j = i + 1;
            while j < low.len() && low.as_bytes()[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < low.len() && low.as_bytes()[j] == b'e' {
                let mut k = j + 1;
                while k < low.len() && low.as_bytes()[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 {
                    let s_num = low[i + 1..j].parse::<u32>().ok();
                    let e_num = low[j + 1..k].parse::<u32>().ok();
                    let base = stem[..i].trim_end_matches([' ', '.', '_', '-']).to_string();
                    let base_opt = (!base.is_empty()).then_some(base);
                    return (base_opt, s_num, e_num);
                }
            }
        }
    }

    // 2. `EP05` / `Ep.05` (scan all occurrences, reject resolution/fps suffixes like `ep1080p`, `ep4k`, `ep60fps`)
    let mut search_from = 0;
    while let Some(rel) = low[search_from..].find("ep") {
        let pos = search_from + rel;
        search_from = pos + 2;
        let prev_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
        if !prev_ok {
            continue;
        }
        let mut j = pos + 2;
        if j < low.len() && matches!(bytes[j], b'.' | b' ' | b'-' | b'_') {
            j += 1;
        }
        let start = j;
        while j < low.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > start {
            let suffix = &low[j..];
            let is_res_or_fps = ["p", "k", "fps"].iter().any(|tok| {
                suffix.strip_prefix(tok).is_some_and(|rest| {
                    rest.is_empty()
                        || !rest.chars().next().unwrap_or(' ').is_ascii_alphanumeric()
                })
            });
            if is_res_or_fps {
                continue;
            }
            if let Ok(ep) = low[start..j].parse::<u32>() {
                let base = stem[..pos]
                    .trim_end_matches([' ', '.', '_', '-', '['])
                    .to_string();
                let base_opt = (!base.is_empty()).then_some(base);
                return (base_opt, None, Some(ep));
            }
        }
    }

    // 3. `第03集` / `第3话` / `第03話` / `第二十三集`
    for (di, _) in stem.match_indices('第') {
        let after = &stem[di + '第'.len_utf8()..];
        let mut end_idx = None;
        for marker in ['集', '话', '話'] {
            if let Some(mi) = after.find(marker) {
                if mi <= 15 {
                    end_idx = Some(mi);
                    break;
                }
            }
        }
        if let Some(mi) = end_idx {
            if let Some(ep) = parse_cn_or_arabic_num(after[..mi].trim()) {
                let base = stem[..di]
                    .trim_end_matches([' ', '.', '_', '-', '['])
                    .to_string();
                let base_opt = (!base.is_empty()).then_some(base);
                return (base_opt, None, Some(ep));
            }
        }
    }

    // 4. `Show Name - 01` (ignore resolution suffixes like `- 720p` / `- 1080p`)
    if let Some(dash) = stem.rfind(" - ") {
        let after = stem[dash + 3..].trim();
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        let next_ch = after.chars().nth(digits.len());
        let is_res = matches!(next_ch, Some('p' | 'P'));
        if !is_res && !digits.is_empty() && digits.len() <= 3 {
            if let Ok(ep) = digits.parse::<u32>() {
                let base = stem[..dash].trim().to_string();
                if !base.is_empty() {
                    return (Some(base), None, Some(ep));
                }
            }
        }
    }

    // 5. Bare trailing number like `1` inside a series subfolder
    let bare = stem.trim();
    if !bare.is_empty() && bare.len() <= 3 && bare.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(ep) = bare.parse::<u32>() {
            return (None, None, Some(ep));
        }
    }

    (None, None, None)
}

fn parse_cn_digit(s: &str) -> Option<u32> {
    match s {
        "一" => Some(1),
        "二" => Some(2),
        "三" => Some(3),
        "四" => Some(4),
        "五" => Some(5),
        "六" => Some(6),
        "七" => Some(7),
        "八" => Some(8),
        "九" => Some(9),
        _ => None,
    }
}

/// Parses Arabic numerals or Chinese numerals from `一` through `九十九`.
fn parse_cn_or_arabic_num(s: &str) -> Option<u32> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(n) = trimmed.parse::<u32>() {
        return Some(n);
    }
    if let Some(d) = parse_cn_digit(trimmed) {
        return Some(d);
    }
    if let Some((tens_s, ones_s)) = trimmed.split_once('十') {
        let tens = if tens_s.is_empty() {
            1
        } else {
            parse_cn_digit(tens_s)?
        };
        let ones = if ones_s.is_empty() {
            0
        } else {
            parse_cn_digit(ones_s)?
        };
        return Some(tens * 10 + ones);
    }
    None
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

/// Scans configured local library folders with cancellation support.
/// Returns `(items, skipped_errors)` where `skipped_errors` counts directory/file access failures.
pub fn scan_library_dirs_cancelable(
    dirs: &[String],
    cancel: &AtomicBool,
) -> (Vec<LibraryItem>, usize) {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut skipped_errors = 0usize;

    for dir in dirs {
        if cancel.load(AtomicOrdering::Relaxed) {
            break;
        }
        let root = Path::new(dir);
        if !root.is_dir() {
            if root.exists() {
                skipped_errors += 1;
            }
            continue;
        }
        for res in walkdir::WalkDir::new(root).max_depth(6) {
            if cancel.load(AtomicOrdering::Relaxed) {
                break;
            }
            let entry = match res {
                Ok(e) => e,
                Err(_) => {
                    skipped_errors += 1;
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            if !is_playable_media_deep(p) {
                continue;
            }
            let ps = p.to_string_lossy().into_owned();
            if !seen.insert(canonical_path_key(&ps)) {
                continue;
            }
            let title = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("未命名")
                .to_string();
            let folder = p
                .parent()
                .and_then(|d| d.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_uppercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "MEDIA".to_string());
            let size_mb = match entry.metadata() {
                Ok(m) => m.len() as f32 / (1024.0 * 1024.0),
                Err(_) => {
                    skipped_errors += 1;
                    0.0
                }
            };
            out.push(LibraryItem {
                path: ps,
                title,
                folder,
                ext,
                size_mb,
            });
        }
    }
    out.sort_by(|a, b| natural_cmp(&a.title, &b.title));
    (out, skipped_errors)
}

/// Scans configured local library folders for playable media files (max depth 6, magic-byte fallback).
pub fn scan_library_dirs(dirs: &[String]) -> Vec<LibraryItem> {
    let never = AtomicBool::new(false);
    scan_library_dirs_cancelable(dirs, &never).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_series_season_and_episode() {
        assert_eq!(
            parse_filename_series("Frieren.S01E03.1080p"),
            (Some("Frieren".to_string()), Some(1), Some(3))
        );
        assert_eq!(
            parse_filename_series("鬼灭之刃 第05集"),
            (Some("鬼灭之刃".to_string()), None, Some(5))
        );
        assert_eq!(
            parse_filename_series("Attack on Titan - 12"),
            (Some("Attack on Titan".to_string()), None, Some(12))
        );
        assert_eq!(
            parse_season_folder("Season 2"),
            Some((2, "第 2 季".to_string()))
        );
        assert_eq!(
            parse_season_folder("第一季"),
            Some((1, "第 1 季".to_string()))
        );
    }

    #[test]
    fn parses_chinese_numerals_up_to_ninety_nine() {
        assert_eq!(parse_cn_or_arabic_num("十"), Some(10));
        assert_eq!(parse_cn_or_arabic_num("十一"), Some(11));
        assert_eq!(parse_cn_or_arabic_num("十九"), Some(19));
        assert_eq!(parse_cn_or_arabic_num("二十"), Some(20));
        assert_eq!(parse_cn_or_arabic_num("二十三"), Some(23));
        assert_eq!(parse_cn_or_arabic_num("九十九"), Some(99));
        assert_eq!(parse_cn_or_arabic_num("十十"), None);
        assert_eq!(
            parse_filename_series("某番剧 第二十三集"),
            (Some("某番剧".to_string()), None, Some(23))
        );
        assert_eq!(
            parse_filename_series("某番剧 第十一话"),
            (Some("某番剧".to_string()), None, Some(11))
        );
        assert_eq!(parse_season_folder("第十二季"), Some((12, "第 12 季".to_string())));
    }

    #[test]
    fn ep_rule_rejects_resolution_and_fps_suffixes() {
        assert_eq!(parse_filename_series("demo_ep1080p"), (None, None, None));
        assert_eq!(parse_filename_series("sample ep4K"), (None, None, None));
        assert_eq!(parse_filename_series("clip ep60fps"), (None, None, None));
        assert_eq!(
            parse_filename_series("Show.Ep.05_1080p"),
            (Some("Show".to_string()), None, Some(5))
        );
    }

    #[test]
    fn groups_multi_season_anime_into_series() {
        let items = vec![
            LibraryItem {
                path: "E:\\anime\\MyShow\\Season 1\\01.mp4".into(),
                title: "01".into(),
                folder: "Season 1".into(),
                ext: "MP4".into(),
                size_mb: 100.0,
            },
            LibraryItem {
                path: "E:\\anime\\MyShow\\Season 1\\02.mp4".into(),
                title: "02".into(),
                folder: "Season 1".into(),
                ext: "MP4".into(),
                size_mb: 100.0,
            },
            LibraryItem {
                path: "E:\\anime\\MyShow\\Season 2\\01.mp4".into(),
                title: "01".into(),
                folder: "Season 2".into(),
                ext: "MP4".into(),
                size_mb: 100.0,
            },
        ];
        let entries = group_library_entries(&items, &["E:\\anime".into()]);
        assert_eq!(entries.len(), 1);
        match &entries[0] {
            LibraryEntry::Series(s) => {
                assert_eq!(s.seasons.len(), 2);
                assert_eq!(s.total_episodes, 3);
            }
            _ => panic!("Expected Series group"),
        }
    }

    #[test]
    fn mixed_numbered_and_unnumbered_episodes_do_not_collide() {
        let items = vec![
            LibraryItem {
                path: "E:\\anime\\Mix\\Season 1\\ep01.mp4".into(),
                title: "ep01".into(),
                folder: "Season 1".into(),
                ext: "MP4".into(),
                size_mb: 10.0,
            },
            LibraryItem {
                path: "E:\\anime\\Mix\\Season 1\\ep03.mp4".into(),
                title: "ep03".into(),
                folder: "Season 1".into(),
                ext: "MP4".into(),
                size_mb: 10.0,
            },
            LibraryItem {
                path: "E:\\anime\\Mix\\Season 1\\花絮A.mp4".into(),
                title: "花絮A".into(),
                folder: "Season 1".into(),
                ext: "MP4".into(),
                size_mb: 10.0,
            },
            LibraryItem {
                path: "E:\\anime\\Mix\\Season 1\\花絮B.mp4".into(),
                title: "花絮B".into(),
                folder: "Season 1".into(),
                ext: "MP4".into(),
                size_mb: 10.0,
            },
        ];
        let entries = group_library_entries(&items, &["E:\\anime".into()]);
        assert_eq!(entries.len(), 1);
        if let LibraryEntry::Series(s) = &entries[0] {
            let labels: Vec<&str> = s.seasons[0]
                .episodes
                .iter()
                .map(|e| e.ep_label.as_str())
                .collect();
            let unique: HashSet<&str> = labels.iter().copied().collect();
            assert_eq!(labels.len(), unique.len(), "duplicate labels: {labels:?}");
            assert!(labels.contains(&"第 01 集"));
            assert!(labels.contains(&"第 02 集"));
            assert!(labels.contains(&"第 03 集"));
            assert!(labels.contains(&"第 04 集"));
        } else {
            panic!("Expected Series");
        }
    }

    #[test]
    fn natural_sorting_orders_movie2_before_movie10() {
        let items = vec![
            LibraryItem {
                path: "E:\\movies\\电影10.mp4".into(),
                title: "电影10".into(),
                folder: "movies".into(),
                ext: "MP4".into(),
                size_mb: 100.0,
            },
            LibraryItem {
                path: "E:\\movies\\电影2.mp4".into(),
                title: "电影2".into(),
                folder: "movies".into(),
                ext: "MP4".into(),
                size_mb: 100.0,
            },
        ];
        let entries = group_library_entries(&items, &["E:\\movies".into()]);
        let titles: Vec<&str> = entries.iter().map(entry_title).collect();
        assert_eq!(titles, vec!["电影2", "电影10"]);
    }

    #[test]
    fn normalizes_trailing_slash_and_case_for_series_ids() {
        #[cfg(windows)]
        {
            assert_eq!(
                canonical_path_key(r"\\?\E:\Anime\Show\"),
                canonical_path_key(r"e:/anime/show")
            );
            let items = vec![
                LibraryItem {
                    path: r"E:\Anime\Show\Season 1\01.mp4".into(),
                    title: "01".into(),
                    folder: "Season 1".into(),
                    ext: "MP4".into(),
                    size_mb: 10.0,
                },
                LibraryItem {
                    path: r"e:/anime/show/Season 1/02.mp4".into(),
                    title: "02".into(),
                    folder: "Season 1".into(),
                    ext: "MP4".into(),
                    size_mb: 10.0,
                },
            ];
            let entries = group_library_entries(&items, &[r"E:\Anime\".into()]);
            assert_eq!(entries.len(), 1);
            assert!(matches!(entries[0], LibraryEntry::Series(_)));
        }
        assert_eq!(
            canonical_path_key("/media/show/"),
            canonical_path_key("/media/show")
        );
    }

    #[test]
    fn generic_category_folders_are_not_merged_into_series() {
        let items = vec![
            LibraryItem {
                path: "E:\\lib\\4K 演示\\demo_alpha.mp4".into(),
                title: "demo_alpha".into(),
                folder: "4K 演示".into(),
                ext: "MP4".into(),
                size_mb: 50.0,
            },
            LibraryItem {
                path: "E:\\lib\\4K 演示\\demo_beta.mp4".into(),
                title: "demo_beta".into(),
                folder: "4K 演示".into(),
                ext: "MP4".into(),
                size_mb: 50.0,
            },
            LibraryItem {
                path: "E:\\lib\\收藏电影\\黑客帝国.mp4".into(),
                title: "黑客帝国".into(),
                folder: "收藏电影".into(),
                ext: "MP4".into(),
                size_mb: 500.0,
            },
            LibraryItem {
                path: "E:\\lib\\收藏电影\\盗梦空间.mp4".into(),
                title: "盗梦空间".into(),
                folder: "收藏电影".into(),
                ext: "MP4".into(),
                size_mb: 500.0,
            },
            LibraryItem {
                path: "E:\\lib\\某纪录片\\某纪录片 第一夜.mp4".into(),
                title: "某纪录片 第一夜".into(),
                folder: "某纪录片".into(),
                ext: "MP4".into(),
                size_mb: 200.0,
            },
            LibraryItem {
                path: "E:\\lib\\某纪录片\\某纪录片 第二夜.mp4".into(),
                title: "某纪录片 第二夜".into(),
                folder: "某纪录片".into(),
                ext: "MP4".into(),
                size_mb: 200.0,
            },
        ];
        let entries = group_library_entries(&items, &["E:\\lib".into()]);
        assert_eq!(entries.len(), 5);
        let series_cnt = entries
            .iter()
            .filter(|e| matches!(e, LibraryEntry::Series(s) if s.title == "某纪录片"))
            .count();
        assert_eq!(series_cnt, 1);
    }

    #[test]
    fn scan_cancelable_stops_immediately_when_cancelled() {
        let cancel = AtomicBool::new(true);
        let (items, errs) = scan_library_dirs_cancelable(&[".".to_string()], &cancel);
        assert!(items.is_empty());
        assert_eq!(errs, 0);
    }
}
