use serde::{Deserialize, Serialize};

/// Один пост из Rule34 API (`index.php?page=dapi&s=post&q=index&json=1`).
/// Все поля с `#[serde(default)]`: API не гарантирует стабильную схему,
/// и один «чужой» тип не должен валить всю выдачу.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Post {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub file_url: String,
    #[serde(default)]
    pub preview_url: String,
    #[serde(default)]
    pub sample_url: String,
    #[serde(default)]
    pub tags: String,
    #[serde(default)]
    pub rating: String,
    #[serde(default)]
    pub score: i64,
    #[serde(default)]
    pub width: i64,
    #[serde(default)]
    pub height: i64,
    #[serde(default)]
    pub file_ext: String,
    #[serde(default)]
    pub md5: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub creator_id: i64,
    /// API отдаёт дату строкой вида "Wed Dec 25 ..." — храним как Value.
    #[serde(default)]
    pub created_at: serde_json::Value,
    #[serde(default)]
    pub has_notes: bool,
    #[serde(default)]
    pub has_children: bool,
    #[serde(default)]
    pub directory: String,
}

impl Post {
    pub fn tag_list(&self) -> Vec<String> {
        self.tags.split_whitespace().map(|s| s.to_string()).collect()
    }

    pub fn is_video(&self) -> bool {
        let e = self.file_ext.to_ascii_lowercase();
        if matches!(e.as_str(), "mp4" | "webm" | "mov" | "mkv" | "avi") {
            return true;
        }
        let u = self.file_url.to_ascii_lowercase();
        ["mp4", "webm", "mov", "mkv"]
            .iter()
            .any(|x| u.ends_with(&format!(".{x}")))
    }

    pub fn is_picture(&self) -> bool {
        !self.is_video()
    }

    pub fn aspect(&self) -> f32 {
        if self.width > 0 && self.height > 0 {
            self.width as f32 / self.height as f32
        } else {
            4.0 / 3.0
        }
    }

    /// Короткая подпись рейтинга для бейджа на карточке.
    pub fn rating_label(&self) -> &'static str {
        match self.rating.as_str() {
            "s" => "safe",
            "q" => "questionable",
            "e" => "explicit",
            _ => "?",
        }
    }

    /// Что качать для миниатюры в сетке: сначала лёгкий preview.
    pub fn thumb_url(&self) -> &str {
        if !self.preview_url.is_empty() {
            &self.preview_url
        } else if !self.sample_url.is_empty() {
            &self.sample_url
        } else {
            &self.file_url
        }
    }

    pub fn created_label(&self) -> String {
        match &self.created_at {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => String::new(),
        }
    }
}

/// Настройки пользователя (хранятся в config.json рядом с избранным).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    /// Желаемое число колонок в сетке (2..=8), на узких окнах уменьшается.
    pub columns: usize,
    /// Сколько постов просить у API за один запрос.
    pub page_size: usize,
    /// "all" | "safe" | "questionable" | "explicit"
    pub rating_filter: String,
    pub animations: bool,
    /// Лимит дискового кэша картинок, МБ (старые файлы вытесняются при старте).
    pub max_cache_mb: u64,
    /// Показывать ли нижнюю статус-строку с FPS и размером кэша.
    pub show_stats: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            columns: 4,
            page_size: 60,
            rating_filter: "all".to_string(),
            animations: true,
            max_cache_mb: 1024,
            show_stats: true,
        }
    }
}

impl Config {
    /// Тег-фильтр рейтинга для API, если выбран не «все».
    pub fn rating_tag(&self) -> Option<&'static str> {
        match self.rating_filter.as_str() {
            "safe" => Some("rating:safe"),
            "questionable" => Some("rating:questionable"),
            "explicit" => Some("rating:explicit"),
            _ => None,
        }
    }
}
