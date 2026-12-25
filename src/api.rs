//! Минимальный клиент Rule34 DAPI (блокирующий reqwest, используется из потоков).

use crate::model::Post;

pub fn make_client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent("rule34-5/0.1.0 (local desktop client; rust)")
        .timeout(std::time::Duration::from_secs(30))
        .pool_max_idle_per_host(8)
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

/// Загрузить страницу постов. `tags` — строка тегов как в поиске на сайте
/// (поддерживаются `rating:safe`, `-tag`, `sort:...` и т.д. — всё решает сервер).
pub fn fetch_posts(
    client: &reqwest::blocking::Client,
    tags: &str,
    pid: i32,
    limit: usize,
) -> Result<Vec<Post>, String> {
    let mut url = reqwest::Url::parse("https://api.rule34.xxx/index.php")
        .map_err(|e| e.to_string())?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("page", "dapi");
        q.append_pair("s", "post");
        q.append_pair("q", "index");
        q.append_pair("json", "1");
        q.append_pair("limit", &limit.to_string());
        q.append_pair("pid", &pid.to_string());
        let tags = tags.trim();
        if !tags.is_empty() {
            q.append_pair("tags", tags);
        }
    }

    let resp = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .map_err(|e| format!("Сеть недоступна: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Сервер ответил HTTP {}", resp.status()));
    }
    let text = resp.text().map_err(|e| e.to_string())?;
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str::<Vec<Post>>(&text)
        .map_err(|e| format!("Не разобрать ответ сервера: {e}"))
}
