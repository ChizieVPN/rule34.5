//! Дисковый кэш картинок: файл = FNV-1a-хэш URL + расширение из URL.
//! Deterministic-хэш (не DefaultHasher с рандомными ключами), поэтому
//! один URL всегда даёт один и тот же файл между запусками.

use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).map(PathBuf::from)
}

/// Корень кэша картинок под текущую ОС.
pub fn cache_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(base) = env_path("LOCALAPPDATA").or_else(|| env_path("APPDATA")) {
            return base.join("rule34-5").join("cache");
        }
        home_dir().join("AppData").join("Local").join("rule34-5").join("cache")
    }
    #[cfg(target_os = "macos")]
    {
        home_dir()
            .join("Library")
            .join("Caches")
            .join("rule34-5")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(x) = env_path("XDG_CACHE_HOME") {
            return x.join("rule34-5");
        }
        home_dir().join(".cache").join("rule34-5")
    }
}

/// Корень конфигов (config.json, favorites.json).
pub fn config_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(base) = env_path("APPDATA") {
            return base.join("rule34-5");
        }
        home_dir().join("AppData").join("Roaming").join("rule34-5")
    }
    #[cfg(target_os = "macos")]
    {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("rule34-5")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(x) = env_path("XDG_CONFIG_HOME") {
            return x.join("rule34-5");
        }
        home_dir().join(".config").join("rule34-5")
    }
}

/// Куда складываются файлы по кнопке «Скачать».
pub fn downloads_root() -> PathBuf {
    home_dir().join("Downloads").join("rule34.5")
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn ext_of(url: &str) -> String {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    let last = clean.rsplit('/').next().unwrap_or(clean);
    if let Some((_, ext)) = last.rsplit_once('.') {
        let ext = ext.to_ascii_lowercase();
        if !ext.is_empty()
            && ext.len() <= 5
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return ext;
        }
    }
    "img".to_string()
}

pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new() -> Self {
        let root = cache_root();
        let _ = fs::create_dir_all(&root);
        Self { root }
    }

    pub fn root(&self) -> &PathBuf {
        &self.root
    }

    pub fn path_for(&self, url: &str) -> PathBuf {
        self.root.join(format!("{:016x}.{}", fnv1a(url), ext_of(url)))
    }

    pub fn get(&self, url: &str) -> Option<Vec<u8>> {
        let path = self.path_for(url);
        let bytes = fs::read(&path).ok()?;
        if bytes.is_empty() {
            return None;
        }
        Some(bytes)
    }

    /// Вернуть из кэша или скачать (вызывается из рабочих потоков).
    /// Запись — через временный файл + rename, чтобы битый/недокачанный
    /// файл никогда не остался в кэше под «правильным» именем.
    pub fn get_or_fetch(
        &self,
        client: &reqwest::blocking::Client,
        url: &str,
    ) -> Result<Vec<u8>, String> {
        if let Some(bytes) = self.get(url) {
            return Ok(bytes);
        }
        let resp = client
            .get(url)
            .header("Accept", "image/*,*/*")
            .send()
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let bytes = resp.bytes().map_err(|e| e.to_string())?.to_vec();
        if bytes.is_empty() {
            return Err("пустой ответ сервера".to_string());
        }
        let path = self.path_for(url);
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, &bytes).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
        Ok(bytes)
    }

    pub fn total_size(&self) -> u64 {
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        total += meta.len();
                    }
                }
            }
        }
        total
    }

    /// Удалить самые старые файлы, пока кэш больше `max_bytes`.
    pub fn purge_to(&self, max_bytes: u64) {
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                        total += meta.len();
                        files.push((entry.path(), meta.len(), modified));
                    }
                }
            }
        }
        if total <= max_bytes {
            return;
        }
        files.sort_by_key(|(_, _, t)| *t); // старые первыми
        for (path, len, _) in files {
            if total <= max_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }

    pub fn clear(&self) {
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}
