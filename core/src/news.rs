//! Новости Minecraft: выпуски и снапшоты Java Edition с описанием, как в официальном лаунчере.
//! Источник — launchercontent.mojang.com (список и описание каждой версии). Описание приходит
//! в HTML и превращается в простой текст: в интерфейс не попадает ни одного чужого тега.
//! Список кешируется на час, описания и картинки — навсегда (они не меняются).

use crate::error::{Error, IoContext, Result};
use crate::paths::{DataDir, write_atomic};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const BASE: &str = "https://launchercontent.mojang.com";
const LIST_TTL: u64 = 3600;
const KEEP: usize = 80;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub version: String,
    /// `release` или `snapshot`.
    pub kind: String,
    /// Дата в ISO 8601.
    pub date: String,
    /// Короткий текст.
    pub short: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Body {
    pub text: String,
    /// Картинка версии (data URL JPEG), если есть.
    pub image: Option<String>,
}

#[derive(Deserialize)]
struct Raw {
    entries: Vec<RawEntry>,
}

#[derive(Deserialize)]
struct RawEntry {
    id: String,
    title: String,
    version: String,
    #[serde(rename = "type")]
    kind: String,
    date: String,
    #[serde(default, rename = "shortText")]
    short: String,
    #[serde(default)]
    image: Option<RawImage>,
    #[serde(default)]
    body: Option<String>,
}

#[derive(Deserialize)]
struct RawImage {
    url: String,
}

fn dir(data: &DataDir) -> PathBuf {
    data.cache().join("news")
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn age(path: &std::path::Path) -> Option<u64> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|d| d.as_secs())
}

/// Разобрать список новостей: новые первыми, только с понятным id.
fn parse_list(json: &str) -> Result<Vec<Entry>> {
    let raw: Raw = serde_json::from_str(json).map_err(|e| Error::parse("новости Minecraft", e))?;
    let mut list: Vec<Entry> = raw
        .entries
        .into_iter()
        .filter(|e| id_ok(&e.id))
        .map(|e| Entry {
            id: e.id,
            title: e.title,
            version: e.version,
            kind: if e.kind == "release" {
                "release".into()
            } else {
                "snapshot".into()
            },
            date: e.date,
            short: crate::curseforge::html_to_text(&e.short),
        })
        .collect();
    list.sort_by(|a, b| b.date.cmp(&a.date));
    list.truncate(KEEP);
    Ok(list)
}

/// Выпуски и снапшоты. Без сети — последний сохранённый список.
pub async fn minecraft(data: &DataDir) -> Result<Vec<Entry>> {
    let cache = dir(data).join("minecraft.json");
    let fresh = age(&cache).is_some_and(|a| a < LIST_TTL);
    let cached =
        || -> Option<Vec<Entry>> { serde_json::from_slice(&std::fs::read(&cache).ok()?).ok() };
    if fresh && let Some(l) = cached() {
        return Ok(l);
    }
    match crate::net::get_text(&format!("{BASE}/v2/javaPatchNotes.json"))
        .await
        .and_then(|t| parse_list(&t))
    {
        Ok(list) => {
            std::fs::create_dir_all(dir(data)).at(dir(data))?;
            let json = serde_json::to_vec(&list).map_err(|e| Error::parse("новости", e))?;
            write_atomic(&cache, &json)?;
            Ok(list)
        }
        Err(e) => cached().ok_or(e),
    }
}

/// Картинка версии: только с сервера Mojang, уменьшается и перекодируется в JPEG.
async fn image(url: &str) -> Option<String> {
    if !url.starts_with("/v2/images/") || url.contains("..") {
        return None;
    }
    let bytes = crate::net::get_bytes(&format!("{BASE}{url}")).await.ok()?;
    let mut r = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?;
    let mut l = image::Limits::default();
    l.max_image_width = Some(4096);
    l.max_image_height = Some(4096);
    l.max_alloc = Some(128 << 20);
    r.limits(l);
    let img = r.decode().ok()?.thumbnail(540, 540).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)
        .encode_image(&img)
        .ok()?;
    Some(crate::skin::data_url_of("image/jpeg", &out.into_inner()))
}

/// Полное описание версии.
pub async fn minecraft_body(data: &DataDir, id: &str) -> Result<Body> {
    if !id_ok(id) {
        return Err(Error::invalid("Неизвестная новость"));
    }
    let cache = dir(data).join(format!("{id}.json"));
    if let Ok(b) = std::fs::read(&cache)
        && let Ok(body) = serde_json::from_slice::<Body>(&b)
    {
        return Ok(body);
    }
    let raw: RawEntry = serde_json::from_str(
        &crate::net::get_text(&format!("{BASE}/v2/javaPatchNotes/{id}.json")).await?,
    )
    .map_err(|e| Error::parse("новости Minecraft", e))?;
    let body = Body {
        text: crate::curseforge::html_to_text(raw.body.as_deref().unwrap_or(&raw.short)),
        image: match raw.image {
            Some(i) => image(&i.url).await,
            None => None,
        },
    };
    std::fs::create_dir_all(dir(data)).at(dir(data))?;
    let json = serde_json::to_vec(&body).map_err(|e| Error::parse("новости", e))?;
    write_atomic(&cache, &json)?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_is_parsed_and_cleaned() {
        let json = r#"{"version":1,"entries":[
          {"title":"Minecraft 26.3","version":"26.3","type":"release","id":"26-3","date":"2026-10-01T10:00:00.000Z","shortText":"Big <b>drop</b> &amp; more"},
          {"title":"Snap","version":"26.4-snapshot-1","type":"snapshot","id":"26-4-snapshot-1","date":"2026-10-20T10:00:00.000Z","shortText":"x"},
          {"title":"Bad","version":"x","type":"release","id":"../etc","date":"2026-11-01T10:00:00.000Z","shortText":"x"}
        ]}"#;
        let l = parse_list(json).unwrap();
        assert_eq!(l.len(), 2, "id с путём отброшен");
        assert_eq!(l[0].kind, "snapshot", "новые первыми");
        assert_eq!(l[1].short, "Big drop & more", "теги убраны");
    }
}
