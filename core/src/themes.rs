//! Свои темы лаунчера: цвета, фон, курсор, углы. Тема — один JSON-файл, им можно делиться.
//!
//! Чужой файл темы — недоверенные данные: цвета проверяются по формату, а картинки фона и курсора
//! декодируются и кодируются заново (с ограничением размера), так что в тему не пронести ничего,
//! кроме обычной картинки. Темы лежат в `<данные>/themes/<id>.json`.

use crate::error::{Error, IoContext, Result};
use crate::paths::{DataDir, write_atomic};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Файл темы не больше 8 МБ (фон до 1920 px в JPEG — около 0,5 МБ).
const FILE_MAX: u64 = 8 * 1024 * 1024;
const BG_MAX: u32 = 1920;
const CURSOR: u32 = 32;
pub const EXTENSION: &str = "axeltheme";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Colors {
    pub bg: String,
    pub panel: String,
    pub text: String,
    pub accent: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Background {
    /// Картинка data URL (JPEG/PNG), уже перекодированная лаунчером.
    pub image: String,
    /// Затемнение, проценты 0–90.
    #[serde(default)]
    pub dim: u8,
    /// Размытие, пиксели 0–20.
    #[serde(default)]
    pub blur: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    #[serde(default = "one")]
    pub format: u32,
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// `dark` или `light`: от неё берутся цвета, которых нет в теме (ошибки, предупреждения).
    pub base: String,
    pub colors: Colors,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    /// `system`, `pixel` или data URL своей картинки 32×32.
    #[serde(default = "system")]
    pub cursor: String,
    /// `sharp`, `normal` или `round`.
    #[serde(default = "normal")]
    pub radius: String,
}

fn one() -> u32 {
    1
}
fn system() -> String {
    "system".into()
}
fn normal() -> String {
    "normal".into()
}

fn dir(data: &DataDir) -> PathBuf {
    data.root().join("themes")
}

fn color_ok(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn new_id() -> String {
    use rand::Rng;
    let n: u64 = rand::thread_rng().r#gen();
    format!("t{n:016x}")
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn decode_bytes(bytes: &[u8]) -> Result<image::DynamicImage> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| Error::parse("картинка темы", e))?;
    match r.format() {
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP) => {}
        _ => return Err(Error::invalid("Нужна картинка PNG, JPEG или WebP")),
    }
    let mut l = image::Limits::default();
    l.max_image_width = Some(10_000);
    l.max_image_height = Some(10_000);
    l.max_alloc = Some(400 << 20);
    r.limits(l);
    r.decode().map_err(|e| Error::parse("картинка темы", e))
}

fn from_data_url(url: &str) -> Result<Vec<u8>> {
    let b64 = url
        .strip_prefix("data:")
        .and_then(|r| r.split_once(";base64,"))
        .map(|(_, b)| b)
        .ok_or_else(|| Error::invalid("Картинка темы в неизвестном виде"))?;
    base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| Error::parse("картинка темы", e))
}

/// Фон: не шире 1920 px, JPEG.
fn background_bytes(bytes: &[u8]) -> Result<String> {
    let img = decode_bytes(bytes)?;
    let img = if img.width() > BG_MAX || img.height() > BG_MAX {
        img.resize(BG_MAX, BG_MAX, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(&img.to_rgb8())
        .map_err(|e| Error::parse("картинка темы", e))?;
    Ok(data_url("image/jpeg", &out.into_inner()))
}

/// Курсор: 32×32 PNG с прозрачностью.
fn cursor_bytes(bytes: &[u8]) -> Result<String> {
    let img = decode_bytes(bytes)?.resize(CURSOR, CURSOR, image::imageops::FilterType::Nearest);
    let mut out = std::io::Cursor::new(Vec::new());
    img.to_rgba8()
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| Error::parse("картинка темы", e))?;
    Ok(data_url("image/png", &out.into_inner()))
}

/// Картинка для темы из файла, выбранного игроком: `background` или `cursor`.
pub fn image_from_file(path: &Path, kind: &str) -> Result<String> {
    let meta = std::fs::metadata(path).at(path)?;
    if meta.len() > 40 * 1024 * 1024 {
        return Err(Error::invalid("Картинка больше 40 МБ"));
    }
    let bytes = std::fs::read(path).at(path)?;
    match kind {
        "background" => background_bytes(&bytes),
        "cursor" => cursor_bytes(&bytes),
        _ => Err(Error::invalid("Неизвестная картинка темы")),
    }
}

/// Проверить тему и пересобрать её картинки. Возвращает чистую тему.
pub fn sanitize(mut t: Theme) -> Result<Theme> {
    let name: String = t.name.trim().chars().take(40).collect();
    if name.is_empty() {
        return Err(Error::invalid("У темы нет названия"));
    }
    t.name = name;
    t.author = t
        .author
        .map(|a| a.trim().chars().take(40).collect::<String>())
        .filter(|a| !a.is_empty());
    if !matches!(t.base.as_str(), "dark" | "light") {
        return Err(Error::invalid("Основа темы: тёмная или светлая"));
    }
    let c = &t.colors;
    if ![&c.bg, &c.panel, &c.text, &c.accent]
        .iter()
        .all(|x| color_ok(x))
    {
        return Err(Error::invalid("Цвета темы нужны в виде #RRGGBB"));
    }
    if !matches!(t.radius.as_str(), "sharp" | "normal" | "round") {
        t.radius = normal();
    }
    t.cursor = match t.cursor.as_str() {
        "system" | "pixel" => t.cursor,
        url if url.starts_with("data:") => cursor_bytes(&from_data_url(url)?)?,
        _ => system(),
    };
    if let Some(bg) = t.background.take() {
        t.background = Some(Background {
            image: background_bytes(&from_data_url(&bg.image)?)?,
            dim: bg.dim.min(90),
            blur: bg.blur.min(20),
        });
    }
    t.format = 1;
    Ok(t)
}

/// Свои темы, по названию.
pub fn list(data: &DataDir) -> Vec<Theme> {
    let Ok(rd) = std::fs::read_dir(dir(data)) else {
        return Vec::new();
    };
    let mut out: Vec<Theme> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| {
            let t: Theme = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
            id_ok(&t.id).then_some(t)
        })
        .collect();
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

/// Сохранить тему (новая — без `id`). Картинки в сохранённых темах уже чистые, но проверяются снова:
/// тема приходит из интерфейса.
pub fn save(data: &DataDir, t: Theme) -> Result<Theme> {
    let mut t = sanitize(t)?;
    if !id_ok(&t.id) {
        t.id = new_id();
    }
    let path = dir(data).join(format!("{}.json", t.id));
    std::fs::create_dir_all(dir(data)).at(dir(data))?;
    write_atomic(
        &path,
        &serde_json::to_vec(&t).map_err(|e| Error::parse("тема", e))?,
    )?;
    Ok(t)
}

pub fn delete(data: &DataDir, id: &str) -> Result<()> {
    if !id_ok(id) {
        return Err(Error::invalid("Неизвестная тема"));
    }
    let p = dir(data).join(format!("{id}.json"));
    match std::fs::remove_file(&p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).at(&p),
        _ => Ok(()),
    }
}

/// Загрузить тему из файла: всегда новая, с новым id, даже если такая уже есть.
pub fn import(data: &DataDir, path: &Path) -> Result<Theme> {
    let meta = std::fs::metadata(path).at(path)?;
    if meta.len() > FILE_MAX {
        return Err(Error::invalid("Файл темы больше 8 МБ"));
    }
    let mut t: Theme = serde_json::from_slice(&std::fs::read(path).at(path)?)
        .map_err(|e| Error::parse("файл темы", e))?;
    t.id.clear();
    save(data, t)
}

/// Выгрузить свою тему в файл, чтобы поделиться.
pub fn export(data: &DataDir, id: &str, to: &Path) -> Result<()> {
    let t = list(data)
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| Error::invalid("Тема не найдена"))?;
    let mut shared = t.clone();
    shared.id.clear();
    write_atomic(
        to,
        &serde_json::to_vec_pretty(&shared).map_err(|e| Error::parse("тема", e))?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 200, 30, 255]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn theme() -> Theme {
        Theme {
            format: 1,
            id: String::new(),
            name: "  Незер  ".into(),
            author: Some(" Вова ".into()),
            base: "dark".into(),
            colors: Colors {
                bg: "#1a0b0b".into(),
                panel: "#2a1212".into(),
                text: "#f5e6e6".into(),
                accent: "#ff5a36".into(),
            },
            background: Some(Background {
                image: data_url("image/png", &png(3000, 1500)),
                dim: 200,
                blur: 5,
            }),
            cursor: data_url("image/png", &png(64, 64)),
            radius: "weird".into(),
        }
    }

    #[test]
    fn themes_are_saved_shared_and_cleaned() {
        let root = std::env::temp_dir().join(format!("axel-themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = DataDir::new(root.clone());
        let saved = save(&data, theme()).unwrap();
        assert_eq!(saved.name, "Незер");
        assert_eq!(saved.author.as_deref(), Some("Вова"));
        assert_eq!(saved.radius, "normal");
        let bg = saved.background.as_ref().unwrap();
        assert_eq!(bg.dim, 90);
        assert!(bg.image.starts_with("data:image/jpeg;base64,"));
        let img = image::load_from_memory(&from_data_url(&bg.image).unwrap()).unwrap();
        assert!(img.width() <= BG_MAX && img.height() <= BG_MAX);
        let cur = image::load_from_memory(&from_data_url(&saved.cursor).unwrap()).unwrap();
        assert_eq!((cur.width(), cur.height()), (CURSOR, CURSOR));
        assert_eq!(list(&data).len(), 1);

        let file = root.join(format!("nether.{EXTENSION}"));
        export(&data, &saved.id, &file).unwrap();
        let again = import(&data, &file).unwrap();
        assert_ne!(again.id, saved.id, "загруженная — отдельная тема");
        assert_eq!(again.colors, saved.colors);
        assert_eq!(list(&data).len(), 2);
        delete(&data, &again.id).unwrap();
        assert_eq!(list(&data).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hostile_themes_are_refused() {
        let mut t = theme();
        t.colors.bg = "red;background:url(x)".into();
        assert!(sanitize(t).is_err());
        let mut t = theme();
        t.base = "<script>".into();
        assert!(sanitize(t).is_err());
        let mut t = theme();
        t.background.as_mut().unwrap().image = "data:text/html;base64,PHNjcmlwdD4=".into();
        assert!(sanitize(t).is_err());
        let mut t = theme();
        t.cursor = "url(javascript:alert(1))".into();
        assert_eq!(sanitize(t).unwrap().cursor, "system");
        let mut t = theme();
        t.name = "   ".into();
        assert!(sanitize(t).is_err());
        let data = DataDir::new(std::env::temp_dir());
        assert!(delete(&data, "../../x").is_err());
    }
}
