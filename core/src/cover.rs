//! Картинка значка сборки: кадр из её игры вместо буквы на цвете.
//!
//! Выбор хранится в `Instance::cover`: пусто — последний скриншот сборки, `off` — буква,
//! `shot:<файл>` — выбранный скриншот, `custom` — своя картинка (`cover.png` в папке профиля).
//! Скриншот в 4K декодируется долго, поэтому маленькая копия кэшируется рядом
//! (`cover-thumb.png`) с ключом «откуда и какого времени файл».

use crate::error::{Error, IoContext, Result};
use crate::instance::{Instance, InstanceStore};
use crate::paths::write_atomic;
use base64::Engine;
use std::path::{Path, PathBuf};

/// Сторона маленькой копии для значка, пикселей (значок до 44 px, ×2 для чётких экранов, с запасом).
const THUMB: u32 = 128;
/// Сторона своей картинки после обрезки.
const CUSTOM: u32 = 256;
/// Сколько скриншотов показывать при выборе.
const SHOTS_MAX: usize = 60;

pub const OFF: &str = "off";
pub const CUSTOM_CHOICE: &str = "custom";
const SHOT: &str = "shot:";

/// Проверить выбор картинки значка перед сохранением.
pub fn check_choice(choice: &str) -> Result<()> {
    match choice {
        OFF | CUSTOM_CHOICE => Ok(()),
        c => match c.strip_prefix(SHOT) {
            Some(f) if plain_file(f) => Ok(()),
            _ => Err(Error::invalid("Неизвестная картинка значка")),
        },
    }
}

/// Имя файла без папок: из выбора игрока путь не собирается.
fn plain_file(f: &str) -> bool {
    !f.is_empty()
        && f.len() <= 200
        && !f.contains(['/', '\\', '\0'])
        && f != "."
        && f != ".."
        && is_image(Path::new(f))
}

fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
}

fn shots_dir(store: &InstanceStore, id: &str) -> Result<PathBuf> {
    Ok(store.game_dir(id)?.join("screenshots"))
}

/// Скриншоты сборки, новые первыми.
pub fn shots(store: &InstanceStore, id: &str) -> Result<Vec<String>> {
    let Ok(dir) = std::fs::read_dir(shots_dir(store, id)?) else {
        return Ok(Vec::new());
    };
    let mut list: Vec<(std::time::SystemTime, String)> = dir
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && is_image(&e.path()))
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            Some((e.metadata().ok()?.modified().ok()?, name))
        })
        .collect();
    list.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    Ok(list.into_iter().take(SHOTS_MAX).map(|(_, n)| n).collect())
}

/// Откуда брать картинку значка; `None` — показывать букву.
fn source(store: &InstanceStore, inst: &Instance) -> Option<PathBuf> {
    match inst.cover.as_deref() {
        Some(OFF) => None,
        Some(CUSTOM_CHOICE) => Some(store.dir(&inst.id).ok()?.join("cover.png")),
        Some(c) => {
            let f = c.strip_prefix(SHOT).filter(|f| plain_file(f))?;
            let p = shots_dir(store, &inst.id).ok()?.join(f);
            // Выбранный скриншот удалили — берём последний.
            if p.is_file() {
                Some(p)
            } else {
                latest(store, &inst.id)
            }
        }
        None => latest(store, &inst.id),
    }
}

fn latest(store: &InstanceStore, id: &str) -> Option<PathBuf> {
    let name = shots(store, id).ok()?.into_iter().next()?;
    Some(shots_dir(store, id).ok()?.join(name))
}

fn decode(path: &Path) -> Result<image::DynamicImage> {
    let mut r = image::ImageReader::open(path)
        .at(path)?
        .with_guessed_format()
        .at(path)?;
    let mut l = image::Limits::default();
    l.max_image_width = Some(8192);
    l.max_image_height = Some(8192);
    l.max_alloc = Some(256 << 20);
    r.limits(l);
    r.decode().map_err(|e| Error::parse("картинка", e))
}

/// Квадрат из середины картинки, уменьшенный до `side`.
fn square(img: &image::DynamicImage, side: u32) -> image::DynamicImage {
    let s = img.width().min(img.height()).max(1);
    let x = (img.width() - s) / 2;
    let y = (img.height() - s) / 2;
    img.crop_imm(x, y, s, s)
        .resize_exact(side, side, image::imageops::FilterType::Triangle)
}

fn png(img: &image::DynamicImage) -> Result<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.to_rgb8()
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| Error::parse("картинка", e))?;
    Ok(out.into_inner())
}

fn data_url(png: &[u8]) -> String {
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    )
}

/// Маленькая картинка значка сборки (data URL) или `None`, если показывать букву.
pub fn thumbnail(store: &InstanceStore, inst: &Instance) -> Option<String> {
    let src = source(store, inst)?;
    let meta = std::fs::metadata(&src).ok()?;
    let stamp = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let key = format!("{}|{}|{}", src.display(), stamp, meta.len());
    let dir = store.dir(&inst.id).ok()?;
    let (cache, cache_key) = (dir.join("cover-thumb.png"), dir.join("cover-thumb.key"));
    if std::fs::read_to_string(&cache_key).ok().as_deref() == Some(key.as_str())
        && let Ok(b) = std::fs::read(&cache)
    {
        return Some(data_url(&b));
    }
    let b = png(&square(&decode(&src).ok()?, THUMB)).ok()?;
    // Кэш не обязателен: не записался — просто посчитаем в следующий раз.
    if write_atomic(&cache, &b).is_ok() {
        let _ = write_atomic(&cache_key, key.as_bytes());
    }
    Some(data_url(&b))
}

/// Превью скриншота для окна выбора.
pub fn shot_preview(store: &InstanceStore, id: &str, file: &str) -> Result<String> {
    if !plain_file(file) {
        return Err(Error::invalid("Неизвестный скриншот"));
    }
    let img = decode(&shots_dir(store, id)?.join(file))?;
    let w = 240u32;
    let h = (img.height() as u64 * w as u64 / img.width().max(1) as u64).clamp(1, 480) as u32;
    let small = img.resize_exact(w, h, image::imageops::FilterType::Triangle);
    Ok(data_url(&png(&small)?))
}

/// Поставить свою картинку: обрезать в квадрат и сохранить в папку профиля.
pub fn set_custom(store: &InstanceStore, id: &str, file: &Path) -> Result<Instance> {
    let img = decode(file)?;
    let b = png(&square(&img, CUSTOM))?;
    let mut inst = store.get(id)?;
    write_atomic(&store.dir(id)?.join("cover.png"), &b)?;
    inst.cover = Some(CUSTOM_CHOICE.into());
    store.save(&inst)?;
    Ok(inst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::LoaderKind;
    use crate::paths::DataDir;

    fn shot(path: &Path, w: u32, h: u32, rgb: [u8; 3]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbImage::from_pixel(w, h, image::Rgb(rgb))
            .save(path)
            .unwrap();
    }

    #[test]
    fn cover_follows_the_choice() {
        let root = std::env::temp_dir().join(format!("axel-cover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = InstanceStore::new(DataDir::new(root.clone()));
        let mut inst = store
            .create("Скрины", "1.21.1", LoaderKind::Vanilla, None)
            .unwrap();
        assert!(thumbnail(&store, &inst).is_none(), "нет скриншотов — буква");

        let dir = store.game_dir(&inst.id).unwrap().join("screenshots");
        shot(&dir.join("2026-01-01_old.png"), 320, 180, [200, 0, 0]);
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot(&dir.join("2026-02-02_new.png"), 640, 360, [0, 200, 0]);
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        assert_eq!(
            shots(&store, &inst.id).unwrap(),
            ["2026-02-02_new.png", "2026-01-01_old.png"]
        );

        let first = thumbnail(&store, &inst).unwrap();
        assert!(first.starts_with("data:image/png;base64,"));
        assert_eq!(
            thumbnail(&store, &inst).unwrap(),
            first,
            "второй раз из кэша"
        );

        inst.cover = Some("shot:2026-01-01_old.png".into());
        let old = thumbnail(&store, &inst).unwrap();
        assert_ne!(old, first);
        inst.cover = Some("shot:gone.png".into());
        assert_eq!(
            thumbnail(&store, &inst).unwrap(),
            first,
            "удалённый — последний"
        );
        inst.cover = Some(OFF.into());
        assert!(thumbnail(&store, &inst).is_none());

        let mine = root.join("mine.jpg");
        shot(&mine, 1000, 400, [0, 0, 200]);
        let saved = set_custom(&store, &inst.id, &mine).unwrap();
        assert_eq!(saved.cover.as_deref(), Some(CUSTOM_CHOICE));
        let img = image::open(store.dir(&inst.id).unwrap().join("cover.png")).unwrap();
        assert_eq!((img.width(), img.height()), (CUSTOM, CUSTOM));
        assert!(thumbnail(&store, &saved).is_some());
        assert!(shot_preview(&store, &inst.id, "2026-02-02_new.png").is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hostile_choices_are_refused() {
        for bad in [
            "shot:../x.png",
            "shot:a/b.png",
            "shot:x.exe",
            "shot:",
            "nope",
            "shot:..\\a.png",
        ] {
            assert!(check_choice(bad).is_err(), "{bad}");
        }
        for ok in ["off", "custom", "shot:2026-02-02_19.11.03.png"] {
            assert!(check_choice(ok).is_ok(), "{ok}");
        }
        let root = std::env::temp_dir();
        let store = InstanceStore::new(DataDir::new(root));
        assert!(shot_preview(&store, "x", "../../etc/passwd.png").is_err());
    }
}
