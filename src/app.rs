use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    Align, Color32, FontId, Frame, Layout, Margin, Pos2, Rect, RichText, Rounding, Sense,
    Stroke, Vec2,
};

use crate::api;
use crate::cache::{self, Cache};
use crate::model::{Config, Post};
use crate::theme::{self, BORDER, CARD, FAINT, MUTED, PANEL2, TEXT, WHITE};

const MAX_THUMB_INFLIGHT: usize = 8;

enum Msg {
    Api {
        append: bool,
        result: Result<Vec<Post>, String>,
    },
    Thumb {
        id: i64,
        result: Result<Vec<u8>, String>,
    },
    Full {
        id: i64,
        result: Result<Vec<u8>, String>,
    },
    Downloaded {
        id: i64,
        result: Result<PathBuf, String>,
    },
}

struct Toast {
    text: String,
    at: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Browse,
    Favorites,
}

enum ViewerAction {
    None,
    Back,
    Prev,
    Next,
    Favorite,
    Download,
    OpenFile,
    OpenSource,
    RetryFull,
    SetQuery(String),
}

pub struct App {
    ctx: egui::Context,
    client: reqwest::blocking::Client,
    cache: Arc<Cache>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    query: String,
    search_widget_id: Option<egui::Id>,
    search_focus: bool,

    posts: Vec<Post>,
    favorites: Vec<Post>,
    fav_ids: HashSet<i64>,
    mode: Mode,
    page: i32,
    has_more: bool,
    loading_api: bool,
    last_load_at: Instant,

    thumbs: HashMap<i64, egui::TextureHandle>,
    thumb_at: HashMap<i64, Instant>,
    thumb_pending: HashSet<i64>,
    thumb_failed: HashSet<i64>,
    thumbs_inflight: usize,

    full: HashMap<i64, egui::TextureHandle>,
    full_pending: HashSet<i64>,
    full_failed: HashSet<i64>,
    downloads_pending: HashSet<i64>,

    selected_id: Option<i64>,
    viewer_at: Instant,

    show_settings: bool,
    config: Config,
    toasts: Vec<Toast>,

    cache_bytes: u64,
    cache_checked_at: Instant,
    fps_ema: f32,
    last_frame: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);

        let config = load_config();
        let cache = Arc::new(Cache::new());
        cache.purge_to(config.max_cache_mb.saturating_mul(1024 * 1024));
        let cache_bytes = cache.total_size();

        let (tx, rx) = channel::<Msg>();
        let now = Instant::now();

        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            client: api::make_client(),
            cache,
            tx,
            rx,
            query: String::new(),
            search_widget_id: None,
            search_focus: false,
            posts: Vec::new(),
            favorites: load_favorites(),
            fav_ids: HashSet::new(),
            mode: Mode::Browse,
            page: -1,
            has_more: true,
            loading_api: false,
            last_load_at: now,
            thumbs: HashMap::new(),
            thumb_at: HashMap::new(),
            thumb_pending: HashSet::new(),
            thumb_failed: HashSet::new(),
            thumbs_inflight: 0,
            full: HashMap::new(),
            full_pending: HashSet::new(),
            full_failed: HashSet::new(),
            downloads_pending: HashSet::new(),
            selected_id: None,
            viewer_at: now,
            show_settings: false,
            config,
            toasts: Vec::new(),
            cache_bytes,
            cache_checked_at: now,
            fps_ema: 0.0,
            last_frame: now,
        };
        app.fav_ids = app.favorites.iter().map(|p| p.id).collect();
        // Сразу грузим свежую ленту, чтобы при открытии уже было что смотреть.
        app.start_search(false);
        app
    }

    // ---------- persistence ----------

    fn save_config(&self) {
        let _ = std::fs::create_dir_all(cache::config_root());
        if let Ok(text) = serde_json::to_string_pretty(&self.config) {
            let _ = std::fs::write(cache::config_root().join("config.json"), text);
        }
    }

    fn save_favorites(&self) {
        let _ = std::fs::create_dir_all(cache::config_root());
        if let Ok(text) = serde_json::to_string(&self.favorites) {
            let _ = std::fs::write(cache::config_root().join("favorites.json"), text);
        }
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            at: Instant::now(),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    // ---------- data ----------

    fn active_posts(&self) -> &Vec<Post> {
        match self.mode {
            Mode::Browse => &self.posts,
            Mode::Favorites => &self.favorites,
        }
    }

    fn find_post(&self, id: i64) -> Option<Post> {
        self.posts
            .iter()
            .chain(self.favorites.iter())
            .find(|p| p.id == id)
            .cloned()
    }

    fn effective_tags(&self) -> String {
        let mut t = self.query.trim().to_string();
        if let Some(rt) = self.config.rating_tag() {
            if !t.contains("rating:") {
                if !t.is_empty() {
                    t.push(' ');
                }
                t.push_str(rt);
            }
        }
        t
    }

    fn start_search(&mut self, append: bool) {
        if self.loading_api || self.mode == Mode::Favorites {
            return;
        }
        let pid = if append { self.page + 1 } else { 0 };
        self.loading_api = true;
        self.last_load_at = Instant::now();
        let client = self.client.clone();
        let cache_tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let tags = self.effective_tags();
        let limit = self.config.page_size;
        std::thread::spawn(move || {
            let result = api::fetch_posts(&client, &tags, pid, limit);
            let _ = cache_tx.send(Msg::Api { append, result });
            ctx.request_repaint();
        });
    }

    fn refresh(&mut self) {
        if self.mode == Mode::Browse {
            self.page = -1;
            self.has_more = true;
            self.start_search(false);
        }
    }

    fn queue_thumb(&mut self, post: &Post) {
        let id = post.id;
        if self.thumbs.contains_key(&id)
            || self.thumb_pending.contains(&id)
            || self.thumb_failed.contains(&id)
            || self.thumbs_inflight >= MAX_THUMB_INFLIGHT
        {
            return;
        }
        let url = post.thumb_url().to_string();
        if url.is_empty() {
            self.thumb_failed.insert(id);
            return;
        }
        self.thumb_pending.insert(id);
        self.thumbs_inflight += 1;
        let client = self.client.clone();
        let cache = self.cache.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = cache.get_or_fetch(&client, &url);
            let _ = tx.send(Msg::Thumb { id, result });
            ctx.request_repaint();
        });
    }

    fn queue_full(&mut self, id: i64) {
        if self.full.contains_key(&id)
            || self.full_pending.contains(&id)
            || self.full_failed.contains(&id)
        {
            return;
        }
        let Some(post) = self.find_post(id) else {
            return;
        };
        // Для видео не качаем весь файл ради фона — хватит превью.
        let url = if post.is_video() {
            post.thumb_url().to_string()
        } else if !post.file_url.is_empty() {
            post.file_url.clone()
        } else {
            post.sample_url.clone()
        };
        if url.is_empty() {
            self.full_failed.insert(id);
            return;
        }
        self.full_pending.insert(id);
        let client = self.client.clone();
        let cache = self.cache.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = cache.get_or_fetch(&client, &url);
            let _ = tx.send(Msg::Full { id, result });
            ctx.request_repaint();
        });
    }

    fn download(&mut self, post: &Post) {
        let id = post.id;
        if self.downloads_pending.contains(&id) {
            return;
        }
        let url = if !post.file_url.is_empty() {
            post.file_url.clone()
        } else {
            post.thumb_url().to_string()
        };
        if url.is_empty() {
            self.toast("Нет ссылки на файл");
            return;
        }
        self.downloads_pending.insert(id);
        let client = self.client.clone();
        let cache = self.cache.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let filename = download_filename(post);
        std::thread::spawn(move || {
            let result = (|| -> Result<PathBuf, String> {
                let bytes = cache.get_or_fetch(&client, &url)?;
                let dir = cache::downloads_root();
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let path = dir.join(&filename);
                std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
                Ok(path)
            })();
            let _ = tx.send(Msg::Downloaded { id, result });
            ctx.request_repaint();
        });
        self.toast("Скачивание началось…");
    }

    fn poll_msgs(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Api { append, result } => {
                    self.loading_api = false;
                    match result {
                        Ok(mut list) => {
                            let got = list.len();
                            if append {
                                let existing: HashSet<i64> =
                                    self.posts.iter().map(|p| p.id).collect();
                                list.retain(|p| !existing.contains(&p.id));
                                self.page += 1;
                                self.posts.extend(list);
                            } else {
                                self.posts = list;
                                self.page = 0;
                            }
                            self.has_more = got >= self.config.page_size;
                        }
                        Err(e) => {
                            self.toast(format!("Ошибка загрузки: {e}"));
                            if append {
                                self.has_more = false;
                            }
                        }
                    }
                }
                Msg::Thumb { id, result } => {
                    self.thumbs_inflight = self.thumbs_inflight.saturating_sub(1);
                    self.thumb_pending.remove(&id);
                    match result {
                        Ok(bytes) => {
                            match decode_texture(&self.ctx, &format!("thumb_{id}"), &bytes, 480) {
                                Some(tex) => {
                                    self.thumbs.insert(id, tex);
                                    self.thumb_at.insert(id, Instant::now());
                                }
                                None => {
                                    self.thumb_failed.insert(id);
                                }
                            }
                        }
                        Err(_) => {
                            self.thumb_failed.insert(id);
                        }
                    }
                }
                Msg::Full { id, result } => {
                    self.full_pending.remove(&id);
                    match result {
                        Ok(bytes) => {
                            match decode_texture(&self.ctx, &format!("full_{id}"), &bytes, 2048) {
                                Some(tex) => {
                                    self.full.insert(id, tex);
                                }
                                None => {
                                    self.full_failed.insert(id);
                                }
                            }
                        }
                        Err(_) => {
                            self.full_failed.insert(id);
                        }
                    }
                }
                Msg::Downloaded { id, result } => {
                    self.downloads_pending.remove(&id);
                    match result {
                        Ok(path) => self.toast(format!("Сохранено: {}", path.display())),
                        Err(e) => self.toast(format!("Не удалось скачать: {e}")),
                    }
                }
            }
        }
        let now = Instant::now();
        self.toasts.retain(|t| now.duration_since(t.at) < Duration::from_secs(4));
        if now.duration_since(self.cache_checked_at) > Duration::from_secs(5) {
            self.cache_bytes = self.cache.total_size();
            self.cache_checked_at = now;
        }
    }

    // ---------- selection / viewer ----------

    fn selected_index(&self) -> Option<usize> {
        let id = self.selected_id?;
        self.active_posts().iter().position(|p| p.id == id)
    }

    fn selected_post(&self) -> Option<Post> {
        self.selected_index().map(|i| self.active_posts()[i].clone())
    }

    fn open_post(&mut self, id: i64) {
        self.selected_id = Some(id);
        self.viewer_at = Instant::now();
        self.queue_full(id);
    }

    fn step(&mut self, delta: i32) {
        let Some(idx) = self.selected_index() else {
            return;
        };
        let next = idx as i32 + delta;
        let len = self.active_posts().len() as i32;
        if next >= 0 && next < len {
            let id = self.active_posts()[next as usize].id;
            self.selected_id = Some(id);
            self.viewer_at = Instant::now();
            self.queue_full(id);
        }
    }

    fn toggle_favorite(&mut self, post: &Post) {
        if self.fav_ids.contains(&post.id) {
            self.fav_ids.remove(&post.id);
            self.favorites.retain(|p| p.id != post.id);
            self.toast("Удалено из избранного");
        } else {
            self.fav_ids.insert(post.id);
            self.favorites.insert(0, post.clone());
            self.toast("Добавлено в избранное");
        }
        self.save_favorites();
    }

    fn clear_cache(&mut self) {
        self.cache.clear();
        self.thumbs.clear();
        self.thumb_at.clear();
        self.thumb_failed.clear();
        self.full.clear();
        self.full_failed.clear();
        self.cache_bytes = 0;
        self.toast("Кэш очищен");
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.show_settings {
                self.show_settings = false;
                return;
            }
            if self.selected_id.is_some() {
                self.selected_id = None;
                return;
            }
        }
        let typing = ctx.memory(|m| m.focused()).is_some();
        if typing {
            return;
        }
        if ctx.input(|i| (i.modifiers.ctrl && i.key_pressed(egui::Key::K))
            || i.key_pressed(egui::Key::Slash))
        {
            self.search_focus = true;
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::R)) {
            self.refresh();
        }
        if self.selected_id.is_some() {
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                self.step(-1);
            } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                self.step(1);
            } else if ctx.input(|i| i.key_pressed(egui::Key::F)) {
                if let Some(p) = self.selected_post() {
                    self.toggle_favorite(&p);
                }
            } else if ctx.input(|i| i.key_pressed(egui::Key::D)) {
                if let Some(p) = self.selected_post() {
                    self.download(&p);
                }
            }
        }
    }

    // ---------- top bar / status bar ----------

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .frame(
                Frame::default()
                    .fill(theme::PANEL)
                    .stroke(Stroke::new(1.0, BORDER))
                    .inner_margin(Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("rule34").heading().color(TEXT).strong());
                    ui.label(RichText::new(".5").heading().color(MUTED).strong());
                    ui.add_space(12.0);

                    let edit = egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Теги: pink_hair 1girl -rating:explicit")
                        .desired_width(360.0);
                    let resp = ui.add(edit);
                    self.search_widget_id = Some(resp.id);
                    if self.search_focus {
                        ctx.memory_mut(|m| m.request_focus(resp.id));
                        self.search_focus = false;
                    }
                    let enter = resp.lost_focus()
                        && ctx.input(|i| i.key_pressed(egui::Key::Enter));
                    let find = ui
                        .add(theme::mono_button("Найти", false, true))
                        .clicked();
                    if enter || find {
                        self.mode = Mode::Browse;
                        self.selected_id = None;
                        self.page = -1;
                        self.has_more = true;
                        self.start_search(false);
                    }
                    if ui.button("Обновить").clicked() {
                        self.refresh();
                    }

                    ui.separator();
                    if self.mode == Mode::Browse {
                        for (label, value) in [
                            ("Все", "all"),
                            ("Safe", "safe"),
                            ("Questionable", "questionable"),
                            ("Explicit", "explicit"),
                        ] {
                            let selected = self.config.rating_filter == value;
                            if ui
                                .add(theme::mono_button(label, selected, false))
                                .clicked()
                                && !selected
                            {
                                self.config.rating_filter = value.to_string();
                                self.save_config();
                                self.page = -1;
                                self.has_more = true;
                                self.start_search(false);
                            }
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Настройки").clicked() {
                            self.show_settings = !self.show_settings;
                        }
                        let fav_selected = self.mode == Mode::Favorites;
                        if ui
                            .add(theme::mono_button(
                                "Избранное",
                                fav_selected,
                                false,
                            ))
                            .clicked()
                        {
                            self.mode = if fav_selected {
                                Mode::Browse
                            } else {
                                Mode::Favorites
                            };
                            self.selected_id = None;
                            if self.mode == Mode::Browse
                                && self.posts.is_empty()
                                && !self.loading_api
                            {
                                self.start_search(false);
                            }
                        }
                        if self.loading_api {
                            ui.spinner();
                        }
                    });
                });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        if !self.config.show_stats {
            return;
        }
        egui::TopBottomPanel::bottom("statusbar")
            .frame(
                Frame::default()
                    .fill(theme::PANEL)
                    .stroke(Stroke::new(1.0, BORDER))
                    .inner_margin(Margin::same(8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let count = self.active_posts().len();
                    ui.label(
                        RichText::new(format!(
                            "{count} постов · в избранном {} · кэш {} МБ · {:.0} FPS",
                            self.favorites.len(),
                            self.cache_bytes / (1024 * 1024),
                            self.fps_ema
                        ))
                        .color(MUTED)
                        .size(12.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let hint = if self.selected_id.is_some() {
                            "←/→ — листать · F — избранное · D — скачать · Esc — назад"
                        } else {
                            "/ или Ctrl+K — поиск · Ctrl+R — обновить"
                        };
                        ui.label(RichText::new(hint).color(FAINT).size(12.0));
                    });
                });
            });
    }

    // ---------- grid ----------

    fn grid(&mut self, ctx: &egui::Context) {
        let mut clicked_open: Option<i64> = None;
        let mut clicked_fav: Option<Post> = None;
        let mut empty_search: Option<String> = None;
        let mut columns_changed = false;

        egui::CentralPanel::default()
            .frame(Frame::default().fill(theme::BG))
            .show(ctx, |ui| {
                // Подпанель с счётчиком и настройкой колонок.
                ui.horizontal(|ui| {
                    let (title, count) = match self.mode {
                        Mode::Browse => ("Лента", self.posts.len()),
                        Mode::Favorites => ("Избранное", self.favorites.len()),
                    };
                    ui.label(RichText::new(title).strong().color(TEXT));
                    ui.label(RichText::new(format!("· {count}")).color(MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let resp = ui.add(
                            egui::Slider::new(&mut self.config.columns, 2..=8)
                                .show_value(true)
                                .text("колонки"),
                        );
                        if resp.changed() {
                            columns_changed = true;
                        }
                    });
                });
                ui.add_space(6.0);

                let list_len = self.active_posts().len();
                if list_len == 0 && !self.loading_api {
                    // Пустое состояние.
                    self.empty_state(ui, &mut empty_search);
                } else if list_len == 0 {
                    ui.vertical_centered(|ui| {
                        ui.add_space(120.0);
                        ui.spinner();
                        ui.label(RichText::new("Загружаем ленту…").color(MUTED));
                    });
                } else {
                    let spacing = 10.0f32;
                    let avail_w = ui.available_width();
                    let avail_h = ui.available_height();
                    let cols = fit_columns(avail_w, self.config.columns);
                    let cell_w = (avail_w - spacing * (cols as f32 - 1.0)) / cols as f32;
                    let row_h = cell_w * 0.78 + 38.0;
                    let pitch = row_h + spacing;
                    let rows = (list_len + cols - 1) / cols;
                    let total_h = rows as f32 * pitch - spacing;
                    let animations = self.config.animations;

                    let mut near_bottom = false;
                    egui::ScrollArea::vertical()
                        .max_height(avail_h)
                        .auto_shrink([false, false])
                        .show_viewport(ui, |ui, viewport| {
                            ui.set_height(total_h);
                            if viewport.bottom() >= total_h - pitch * 2.0 {
                                near_bottom = true;
                            }
                            let first_row =
                                (((viewport.top() / pitch).floor() as i64) - 1).max(0) as usize;
                            let last_row = (((viewport.bottom() / pitch).ceil() as i64) + 1)
                                .max(first_row as i64)
                                .min(rows as i64) as usize;
                            let start_idx = first_row * cols;
                            let end_idx = (last_row * cols).min(list_len);
                            if start_idx >= end_idx {
                                return;
                            }

                            // Видимые посты: клонируем только их (не весь список).
                            let mut visible: Vec<Post> = Vec::with_capacity(end_idx - start_idx);
                            for idx in start_idx..end_idx {
                                visible.push(self.active_posts()[idx].clone());
                            }
                            for post in &visible {
                                self.queue_thumb(post);
                            }
                            let tex_map: HashMap<i64, egui::TextureHandle> = visible
                                .iter()
                                .filter_map(|p| self.thumbs.get(&p.id).map(|t| (p.id, t.clone())))
                                .collect();
                            let at_map: HashMap<i64, Instant> = visible
                                .iter()
                                .filter_map(|p| self.thumb_at.get(&p.id).map(|t| (p.id, *t)))
                                .collect();
                            let pending = self.thumb_pending.clone();
                            let failed = self.thumb_failed.clone();
                            let fav_set = self.fav_ids.clone();

                            for (offset, post) in visible.iter().enumerate() {
                                let idx = start_idx + offset;
                                let row = idx / cols;
                                let col = idx % cols;
                                let x = col as f32 * (cell_w + spacing);
                                let y = row as f32 * pitch;
                                let rect = Rect::from_min_size(
                                    Pos2::new(x, y),
                                    Vec2::new(cell_w, row_h),
                                );
                                let hovered = ui.rect_contains_pointer(rect);
                                let hover_t = if animations {
                                    ui.ctx().animate_bool_with_time(
                                        egui::Id::new(("card_hover", post.id)),
                                        hovered,
                                        0.18,
                                    )
                                } else if hovered {
                                    1.0
                                } else {
                                    0.0
                                };
                                if hovered {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }

                                ui.allocate_ui_at_rect(rect, |ui| {
                                    let frame = Frame::default()
                                        .fill(CARD)
                                        .stroke(Stroke::new(
                                            1.0,
                                            if hover_t > 0.05 {
                                                Color32::from_rgb(
                                                    0x2a + (hover_t * 90.0) as u8,
                                                    0x2a + (hover_t * 90.0) as u8,
                                                    0x2a + (hover_t * 90.0) as u8,
                                                )
                                            } else {
                                                BORDER
                                            },
                                        ))
                                        .rounding(Rounding::same(10.0))
                                        .inner_margin(Margin::same(6));
                                    frame.show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            let img_w = (cell_w - 12.0).max(10.0);
                                            let img_h = (row_h - 50.0).max(10.0);
                                            let (area, area_resp) = ui.allocate_exact_size(
                                                Vec2::new(img_w, img_h),
                                                Sense::click(),
                                            );
                                            ui.painter().rect_filled(
                                                area,
                                                Rounding::same(8.0),
                                                PANEL2,
                                            );
                                            if let Some(tex) = tex_map.get(&post.id) {
                                                // Плавное появление: alpha + лёгкий сдвиг снизу.
                                                let (alpha, slide) = match at_map.get(&post.id) {
                                                    Some(t) if animations => {
                                                        let e = theme::ease_out_cubic(
                                                            t.elapsed().as_secs_f32() / 0.35,
                                                        );
                                                        ((e * 255.0) as u8, (1.0 - e) * 8.0)
                                                    }
                                                    _ => (255, 0.0),
                                                };
                                                let fit = theme::fit_size(
                                                    tex.size_vec2(),
                                                    Vec2::new(img_w, img_h),
                                                    1.6,
                                                );
                                                let img_rect = Rect::from_center_size(
                                                    area.center() + Vec2::new(0.0, slide),
                                                    fit,
                                                );
                                                ui.put(
                                                    img_rect,
                                                    egui::Image::new((tex.id(), fit))
                                                        .tint(Color32::from_white_alpha(alpha))
                                                        .rounding(Rounding::same(8.0)),
                                                );
                                            } else if pending.contains(&post.id) {
                                                ui.painter().text(
                                                    area.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    "…",
                                                    FontId::proportional(18.0),
                                                    MUTED,
                                                );
                                            } else if failed.contains(&post.id) {
                                                ui.painter().text(
                                                    area.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    "не загрузилось\nклик — повторить",
                                                    FontId::proportional(11.0),
                                                    FAINT,
                                                );
                                            } else {
                                                ui.painter().text(
                                                    area.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    "…",
                                                    FontId::proportional(18.0),
                                                    FAINT,
                                                );
                                            }
                                            if area_resp.clicked() {
                                                clicked_open = Some(post.id);
                                            }

                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(short_tags(&post.tags))
                                                        .color(MUTED)
                                                        .size(12.0),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        let fav = fav_set.contains(&post.id);
                                                        let mark = if fav { "★" } else { "☆" };
                                                        if ui
                                                            .small_button(mark)
                                                            .on_hover_text(
                                                                "В избранное / убрать",
                                                            )
                                                            .clicked()
                                                        {
                                                            clicked_fav = Some(post.clone());
                                                        }
                                                        ui.label(
                                                            RichText::new(post.rating_label())
                                                                .color(if fav {
                                                                    TEXT
                                                                } else {
                                                                    FAINT
                                                                })
                                                                .size(11.0),
                                                        );
                                                        if post.is_video() {
                                                            ui.label(
                                                                RichText::new("video")
                                                                    .color(FAINT)
                                                                    .size(11.0),
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    });
                                });
                            }
                        });

                    // Долистать до конца / контент ниже экрана — подгружаем следующую страницу.
                    if near_bottom
                        && self.mode == Mode::Browse
                        && self.has_more
                        && !self.loading_api
                        && self.last_load_at.elapsed() > Duration::from_millis(600)
                    {
                        self.start_search(true);
                    }
                }
            });

        if columns_changed {
            self.save_config();
        }
        if let Some(q) = empty_search {
            self.query = q;
            self.mode = Mode::Browse;
            self.page = -1;
            self.has_more = true;
            self.start_search(false);
        }
        if let Some(post) = clicked_fav {
            self.toggle_favorite(&post);
        }
        if let Some(id) = clicked_open {
            if self.thumb_failed.contains(&id) {
                // Клик по неудачной миниатюре = повторная загрузка.
                self.thumb_failed.remove(&id);
                if let Some(p) = self.find_post(id) {
                    self.queue_thumb(&p);
                }
            } else {
                self.open_post(id);
            }
        }
    }

    fn empty_state(&self, ui: &mut egui::Ui, search_out: &mut Option<String>) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.28).max(40.0));
            let (title, hint) = match self.mode {
                Mode::Browse => (
                    "Ничего не найдено",
                    "Попробуйте другие теги или посмотрите популярное:",
                ),
                Mode::Favorites => (
                    "Избранное пусто",
                    "Нажимайте звезду на карточках или клавишу F в просмотре.",
                ),
            };
            ui.label(RichText::new(title).heading().color(TEXT));
            ui.label(RichText::new(hint).color(MUTED));
            if self.mode == Mode::Browse {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    for tag in ["1girl", "solo", "anime", "pokemon", "original"] {
                        if ui.button(tag).clicked() {
                            *search_out = Some(tag.to_string());
                        }
                    }
                });
            }
        });
    }

    // ---------- viewer ----------

    fn viewer(&mut self, ctx: &egui::Context) {
        let Some(post) = self.selected_post() else {
            self.selected_id = None;
            return;
        };
        let idx = self.selected_index().unwrap_or(0);
        let count = self.active_posts().len();
        let is_fav = self.fav_ids.contains(&post.id);
        let tex = self.full.get(&post.id).cloned();
        let full_pending = self.full_pending.contains(&post.id);
        let full_failed = self.full_failed.contains(&post.id);
        let downloading = self.downloads_pending.contains(&post.id);
        let progress = if self.config.animations {
            theme::ease_out_cubic(self.viewer_at.elapsed().as_secs_f32() / 0.35)
        } else {
            1.0
        };

        let mut action = ViewerAction::None;

        egui::CentralPanel::default()
            .frame(Frame::default().fill(theme::BG).inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                // Верхняя панель вьювера.
                ui.horizontal(|ui| {
                    if ui.add(theme::mono_button("< Назад", false, false)).clicked() {
                        action = ViewerAction::Back;
                    }
                    if ui.button("<").clicked() {
                        action = ViewerAction::Prev;
                    }
                    if ui.button(">").clicked() {
                        action = ViewerAction::Next;
                    }
                    ui.label(
                        RichText::new(format!("{} / {count}", idx + 1)).color(MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(theme::mono_button(
                                if is_fav {
                                    "В избранном"
                                } else {
                                    "В избранное"
                                },
                                is_fav,
                                false,
                            ))
                            .clicked()
                        {
                            action = ViewerAction::Favorite;
                        }
                        let dl_text = if downloading {
                            "Скачивание…"
                        } else {
                            "Скачать"
                        };
                        if ui
                            .add(theme::mono_button(dl_text, false, true))
                            .clicked()
                        {
                            action = ViewerAction::Download;
                        }
                    });
                });
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    // Левая часть — картинка/видео на чёрном фоне.
                    let avail = ui.available_size();
                    let right_w = 304.0f32;
                    let img_max_w = (avail.x - right_w - 20.0).max(80.0);
                    let img_max_h = avail.y.max(80.0);
                    let frame = Frame::default()
                        .fill(Color32::from_rgb(0x05, 0x05, 0x05))
                        .stroke(Stroke::new(1.0, BORDER))
                        .rounding(Rounding::same(12.0))
                        .inner_margin(Margin::same(10));
                    frame.show(ui, |ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(img_max_w, img_max_h),
                            Sense::hover(),
                        );
                        let painter = ui.painter_at(rect);
                        match (&tex, post.is_video()) {
                            (Some(tex), true) => {
                                let fit = theme::fit_size(
                                    tex.size_vec2(),
                                    rect.size() - Vec2::new(16.0, 16.0),
                                    2.0,
                                );
                                let r = Rect::from_center_size(rect.center(), fit);
                                ui.put(
                                    r,
                                    egui::Image::new((tex.id(), fit))
                                        .tint(Color32::from_white_alpha(
                                            (progress * 140.0) as u8,
                                        ))
                                        .rounding(Rounding::same(10.0)),
                                );
                                draw_play_triangle(&painter, rect.center());
                                painter.text(
                                    rect.center() + Vec2::new(0.0, 44.0),
                                    egui::Align2::CENTER_CENTER,
                                    format!("ВИДЕО · {}", post.file_ext.to_uppercase()),
                                    FontId::proportional(13.0),
                                    TEXT,
                                );
                            }
                            (Some(tex), false) => {
                                let base = theme::fit_size(
                                    tex.size_vec2(),
                                    rect.size() - Vec2::new(16.0, 16.0),
                                    3.0,
                                );
                                let scale = 0.97 + 0.03 * progress;
                                let fit = Vec2::new(
                                    (base.x * scale).min(rect.width() - 16.0),
                                    (base.y * scale).min(rect.height() - 16.0),
                                );
                                let r = Rect::from_center_size(rect.center(), fit);
                                ui.put(
                                    r,
                                    egui::Image::new((tex.id(), fit))
                                        .tint(Color32::from_white_alpha(
                                            (progress * 255.0) as u8,
                                        ))
                                        .rounding(Rounding::same(10.0)),
                                );
                            }
                            (None, _) => {
                                if full_pending {
                                    painter.text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "Загружаем оригинал…",
                                        FontId::proportional(15.0),
                                        MUTED,
                                    );
                                } else if full_failed {
                                    painter.text(
                                        rect.center() + Vec2::new(0.0, -14.0),
                                        egui::Align2::CENTER_CENTER,
                                        if post.is_video() {
                                            "Не удалось загрузить превью видео"
                                        } else {
                                            "Не удалось загрузить изображение"
                                        },
                                        FontId::proportional(14.0),
                                        MUTED,
                                    );
                                } else {
                                    painter.text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "…",
                                        FontId::proportional(20.0),
                                        FAINT,
                                    );
                                }
                            }
                        }
                        if tex.is_none() && full_failed {
                            let btn_rect = Rect::from_center_size(
                                rect.center() + Vec2::new(0.0, 18.0),
                                Vec2::new(150.0, 32.0),
                            );
                            if ui.put(btn_rect, egui::Button::new("Повторить")).clicked() {
                                action = ViewerAction::RetryFull;
                            }
                        }
                    });

                    ui.separator();

                    // Правая панель — метаданные и теги.
                    ui.allocate_ui(Vec2::new(right_w, img_max_h), |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("#{}", post.id))
                                        .heading()
                                        .color(TEXT),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} · score {} · {}",
                                        post.rating_label(),
                                        post.score,
                                        if post.is_video() {
                                            "video"
                                        } else {
                                            "image"
                                        }
                                    ))
                                    .color(MUTED),
                                );
                                ui.add_space(6.0);
                                kv(ui, "Размер", &format!("{} × {}", post.width, post.height));
                                kv(ui, "Формат", &post.file_ext.to_uppercase());
                                if !post.owner.is_empty() {
                                    kv(ui, "Автор", &post.owner);
                                }
                                let created = post.created_label();
                                if !created.is_empty() {
                                    kv(ui, "Добавлен", &created);
                                }
                                if !post.md5.is_empty() {
                                    kv(ui, "MD5", &post.md5);
                                }
                                ui.add_space(10.0);
                                ui.set_min_width(right_w - 8.0);
                                if post.is_video() {
                                    ui.label(
                                        RichText::new(
                                            "Видео не воспроизводится внутри — \
                                             откроется в браузере.",
                                        )
                                        .color(MUTED)
                                        .size(12.0),
                                    );
                                    ui.add_space(4.0);
                                }
                                let full_label = if post.is_video() {
                                    "Открыть видео"
                                } else {
                                    "Открыть оригинал"
                                };
                                if ui
                                    .add(theme::mono_button(full_label, false, true))
                                    .clicked()
                                {
                                    action = ViewerAction::OpenFile;
                                }
                                if ui.button("Страница поста").clicked() {
                                    action = ViewerAction::OpenSource;
                                }

                                ui.add_space(10.0);
                                ui.separator();
                                ui.label(RichText::new("Теги").strong().color(TEXT));
                                ui.horizontal_wrapped(|ui| {
                                    for tag in post.tag_list() {
                                        if ui.small_button(&tag).clicked() {
                                            action = ViewerAction::SetQuery(tag.clone());
                                        }
                                    }
                                });
                            });
                    });
                });
            });

        match action {
            ViewerAction::None => {}
            ViewerAction::Back => self.selected_id = None,
            ViewerAction::Prev => self.step(-1),
            ViewerAction::Next => self.step(1),
            ViewerAction::Favorite => self.toggle_favorite(&post),
            ViewerAction::Download => self.download(&post),
            ViewerAction::OpenFile => {
                let url = if !post.file_url.is_empty() {
                    post.file_url.clone()
                } else {
                    post.thumb_url().to_string()
                };
                if !url.is_empty() {
                    open_url(&url);
                }
            }
            ViewerAction::OpenSource => {
                open_url(&format!(
                    "https://rule34.xxx/index.php?page=post&s=view&id={}",
                    post.id
                ));
            }
            ViewerAction::RetryFull => {
                self.full_failed.remove(&post.id);
                self.queue_full(post.id);
            }
            ViewerAction::SetQuery(tag) => {
                self.query = tag;
                self.mode = Mode::Browse;
                self.selected_id = None;
                self.page = -1;
                self.has_more = true;
                self.start_search(false);
            }
        }
    }

    // ---------- settings / toasts ----------

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut changed = false;
        let mut close_after = false;
        let mut clear_after = false;
        let mut reset_after = false;

        egui::Window::new("Настройки")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(RichText::new("Сетка и загрузка").strong().color(TEXT));

                ui.horizontal(|ui| {
                    ui.label("Колонки:");
                    if ui
                        .add(egui::Slider::new(&mut self.config.columns, 2..=8).show_value(true))
                        .changed()
                    {
                        changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    let current = self.config.page_size;
                    egui::ComboBox::from_label("Постов за страницу")
                        .selected_text(format!("{current}"))
                        .show_ui(ui, |ui| {
                            for n in [30usize, 60, 100] {
                                if ui
                                    .selectable_value(&mut self.config.page_size, n, format!("{n}"))
                                    .clicked()
                                {
                                    changed = true;
                                }
                            }
                        });
                });

                ui.add_space(8.0);
                ui.label(RichText::new("Внешний вид").strong().color(TEXT));
                if ui
                    .checkbox(&mut self.config.animations, "Плавные анимации")
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(&mut self.config.show_stats, "Статус-строка (FPS, кэш)")
                    .changed()
                {
                    changed = true;
                }

                ui.add_space(8.0);
                ui.label(RichText::new("Кэш").strong().color(TEXT));
                ui.label(
                    RichText::new(format!(
                        "Сейчас занято {} МБ. Лимит применяется при старте.",
                        self.cache_bytes / (1024 * 1024)
                    ))
                    .color(MUTED),
                );
                if ui.button("Очистить кэш изображений").clicked() {
                    clear_after = true;
                }

                ui.add_space(8.0);
                ui.label(RichText::new("Сброс").strong().color(TEXT));
                if ui.button("Сбросить все настройки").clicked() {
                    reset_after = true;
                }

                ui.add_space(10.0);
                if ui.add(theme::mono_button("Закрыть", false, true)).clicked() {
                    close_after = true;
                }
            });

        if reset_after {
            self.config = Config::default();
            changed = true;
        }
        if changed {
            self.save_config();
            self.cache_bytes = self.cache.total_size();
        }
        if clear_after {
            self.clear_cache();
        }
        if close_after {
            self.show_settings = false;
        }
    }

    fn toasts_ui(&self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-16.0, 64.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for toast in &self.toasts {
                    let frame = Frame::default()
                        .fill(theme::PANEL)
                        .stroke(Stroke::new(1.0, BORDER))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(Margin::same(10));
                    frame.show(ui, |ui| {
                        ui.label(RichText::new(&toast.text).color(TEXT));
                    });
                    ui.add_space(6.0);
                }
            });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_msgs();

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        if dt > 0.0001 {
            let fps = 1.0 / dt;
            self.fps_ema = if self.fps_ema <= 0.0 {
                fps
            } else {
                self.fps_ema * 0.92 + fps * 0.08
            };
        }

        self.handle_shortcuts(ctx);
        self.top_bar(ctx);
        self.status_bar(ctx);
        if self.selected_id.is_some() {
            self.viewer(ctx);
        } else {
            self.grid(ctx);
        }
        if self.show_settings {
            self.settings_window(ctx);
        }
        self.toasts_ui(ctx);

        // Перерисовка: плотная, пока идут загрузки/анимации; иначе редкая фоновая.
        let animating = self.config.animations
            && (now.duration_since(self.viewer_at) < Duration::from_millis(450)
                || self
                    .thumb_at
                    .values()
                    .any(|t| now.duration_since(*t) < Duration::from_millis(400)));
        if self.loading_api || self.thumbs_inflight > 0 || animating || !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

// ---------- helpers ----------

fn load_config() -> Config {
    let path = cache::config_root().join("config.json");
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<Config>(&text) {
            return cfg;
        }
    }
    Config::default()
}

fn load_favorites() -> Vec<Post> {
    let path = cache::config_root().join("favorites.json");
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(list) = serde_json::from_str::<Vec<Post>>(&text) {
            return list;
        }
    }
    Vec::new()
}

/// Декодировать картинку в GPU-текстуру, уменьшив огромные оригиналы до `max_dim`.
fn decode_texture(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
    max_dim: u32,
) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > max_dim || img.height() > max_dim {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        rgba.as_raw(),
    );
    Some(ctx.load_texture(name, color, egui::TextureOptions::LINEAR))
}

fn draw_play_triangle(painter: &egui::Painter, center: Pos2) {
    let pts = vec![
        center + Vec2::new(-16.0, -24.0),
        center + Vec2::new(-16.0, 24.0),
        center + Vec2::new(26.0, 0.0),
    ];
    painter.add(egui::Shape::convex_polygon(pts, WHITE, Stroke::NONE));
}

fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(FAINT).size(12.0));
        ui.label(RichText::new(value).color(TEXT).size(12.0));
    });
}

fn short_tags(tags: &str) -> String {
    let mut out = String::new();
    for (i, tag) in tags.split_whitespace().take(3).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(tag);
    }
    if out.chars().count() > 30 {
        let truncated: String = out.chars().take(29).collect();
        format!("{truncated}…")
    } else {
        out
    }
}

fn fit_columns(avail_w: f32, desired: usize) -> usize {
    let by_width = ((avail_w / 200.0).floor() as i64).clamp(2, 8) as usize;
    desired.clamp(2, 8).min(by_width).max(2)
}

fn download_filename(post: &Post) -> String {
    let base = if !post.md5.is_empty() {
        sanitize(&post.md5)
    } else {
        format!("r34_{}", post.id)
    };
    let ext = if !post.file_ext.is_empty() {
        sanitize(&post.file_ext)
    } else {
        ext_from_url(&post.file_url)
    };
    format!("{base}.{ext}")
}

fn sanitize(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "file".to_string()
    } else {
        cleaned
    }
}

fn ext_from_url(url: &str) -> String {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    let last = clean.rsplit('/').next().unwrap_or(clean);
    match last.rsplit_once('.') {
        Some((_, ext)) if ext.chars().all(|c| c.is_ascii_alphanumeric()) && !ext.is_empty() => {
            ext.to_ascii_lowercase()
        }
        _ => "bin".to_string(),
    }
}
