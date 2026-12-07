//! Библиотека своих скинов: `<данные>/skins/<id>.png` и `<id>.json` (название, тип рук).
//! Каждый скин при добавлении проверяется и перекодируется в чистый PNG 64×64.

use super::{is_slim, modern_png};
use crate::error::{Error, IoContext, Result};
use crate::paths::{DataDir, write_atomic};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    pub name: String,
    /// Тонкие руки (модель Alex).
    pub slim: bool,
    pub added: u64,
}

/// Скин из библиотеки для интерфейса: метаданные и картинка data URL.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub id: String,
    #[serde(flatten)]
    pub meta: Meta,
    pub image: String,
}

fn dir(data: &DataDir) -> PathBuf {
    data.root().join("skins")
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn checked(id: &str) -> Result<&str> {
    if id_ok(id) {
        Ok(id)
    } else {
        Err(Error::invalid("Неизвестный скин"))
    }
}

fn entry(data: &DataDir, id: &str) -> Option<Entry> {
    let d = dir(data);
    let meta: Meta =
        serde_json::from_slice(&std::fs::read(d.join(format!("{id}.json"))).ok()?).ok()?;
    let png = std::fs::read(d.join(format!("{id}.png"))).ok()?;
    Some(Entry {
        id: id.to_string(),
        meta,
        image: super::data_url(&png),
    })
}

/// Все скины библиотеки, новые первыми.
pub fn list(data: &DataDir) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir(data)) else {
        return Vec::new();
    };
    let mut out: Vec<Entry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json")?;
            id_ok(id).then(|| entry(data, id)).flatten()
        })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.meta.added));
    out
}

fn write_meta(data: &DataDir, id: &str, meta: &Meta) -> Result<()> {
    let json = serde_json::to_vec(meta).map_err(|e| Error::parse("скин", e))?;
    write_atomic(&dir(data).join(format!("{id}.json")), &json)
}

/// Добавить скин из байтов PNG. Тип рук берётся из самого скина.
pub fn add(data: &DataDir, png: &[u8], name: &str) -> Result<Entry> {
    let clean = modern_png(png)?;
    let slim = is_slim(&clean);
    let id = format!("s{:016x}", rand::random::<u64>());
    std::fs::create_dir_all(dir(data)).at(dir(data))?;
    write_atomic(&dir(data).join(format!("{id}.png")), &clean)?;
    let name: String = name.trim().chars().take(40).collect();
    let meta = Meta {
        name: if name.is_empty() {
            "Скин".into()
        } else {
            name
        },
        slim,
        added: crate::instance::now(),
    };
    write_meta(data, &id, &meta)?;
    entry(data, &id).ok_or_else(|| Error::invalid("Скин не сохранился"))
}

/// Добавить скин из файла, выбранного игроком. Название — имя файла.
pub fn add_file(data: &DataDir, path: &Path) -> Result<Entry> {
    let len = std::fs::metadata(path).at(path)?.len();
    if len > 1024 * 1024 {
        return Err(Error::invalid("Файл скина больше 1 МБ"));
    }
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    add(data, &std::fs::read(path).at(path)?, name)
}

/// Переименовать скин или сменить тип рук.
pub fn update(data: &DataDir, id: &str, name: &str, slim: bool) -> Result<Entry> {
    let id = checked(id)?;
    let mut e = entry(data, id).ok_or_else(|| Error::invalid("Скин не найден"))?;
    let name: String = name.trim().chars().take(40).collect();
    if !name.is_empty() {
        e.meta.name = name;
    }
    e.meta.slim = slim;
    write_meta(data, id, &e.meta)?;
    Ok(e)
}

pub fn delete(data: &DataDir, id: &str) -> Result<()> {
    let id = checked(id)?;
    for ext in ["png", "json"] {
        let p = dir(data).join(format!("{id}.{ext}"));
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).at(&p),
            _ => {}
        }
    }
    Ok(())
}

/// Байты PNG скина и тип рук (для загрузки на аккаунт или в файл).
pub fn png(data: &DataDir, id: &str) -> Result<(Vec<u8>, bool)> {
    let id = checked(id)?;
    let e = entry(data, id).ok_or_else(|| Error::invalid("Скин не найден"))?;
    let p = dir(data).join(format!("{id}.png"));
    Ok((std::fs::read(&p).at(&p)?, e.meta.slim))
}

/// Сохранить скин в файл (поделиться или загрузить на ely.by).
pub fn export(data: &DataDir, id: &str, to: &Path) -> Result<()> {
    write_atomic(to, &png(data, id)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat};

    fn skin(w: u32, h: u32, slim: bool) -> Vec<u8> {
        let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([90, 60, 30, 255]));
        if slim {
            for y in 16..32 {
                for x in 54..56 {
                    img.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
                }
            }
        }
        let mut out = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn library_keeps_skins() {
        let root = std::env::temp_dir().join(format!("axel-skins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = DataDir::new(root.clone());
        let a = add(&data, &skin(64, 32, false), " Старый ").unwrap();
        assert_eq!(a.meta.name, "Старый");
        assert!(!a.meta.slim);
        let (bytes, _) = png(&data, &a.id).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!(
            (img.width(), img.height()),
            (64, 64),
            "старый формат переведён в 64×64"
        );
        let b = add(&data, &skin(64, 64, true), "Тонкий").unwrap();
        assert!(b.meta.slim);
        assert_eq!(list(&data).len(), 2);
        let b = update(&data, &b.id, "Алекс", false).unwrap();
        assert_eq!((b.meta.name.as_str(), b.meta.slim), ("Алекс", false));
        delete(&data, &a.id).unwrap();
        assert_eq!(list(&data).len(), 1);
        assert!(add(&data, &skin(128, 128, false), "x").is_err());
        assert!(delete(&data, "../x").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
