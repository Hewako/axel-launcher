//! OptiFine: скачивать его за игрока нельзя (автор запрещает распространять файлы, загрузка
//! только со страницы optifine.net). Поэтому игрок скачивает файл сам, а Axel' замечает его в
//! папке «Загрузки», проверяет и кладёт в mods/ как обычный файл с диска.
//!
//! Имя файла: `OptiFine_1.20.1_HD_U_I6.jar`, предварительные — `preview_OptiFine_1.21.4_HD_U_J3_pre9.jar`.
//! Внутри — классы `net/optifine/…` (в старых — `optifine/…` и `notch/net/optifine/…`).

use crate::error::{Error, IoContext, Result};
use crate::loader::LoaderKind;
use crate::mods::meta::{ModLoader, ModMeta, Side};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Страница загрузок OptiFine.
pub const DOWNLOADS: &str = "https://optifine.net/downloads";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OptiFineFile {
    /// Версия игры из имени файла.
    pub game: String,
    /// Выпуск: `HD U I6`.
    pub edition: String,
    pub preview: bool,
}

/// Разобрать имя файла OptiFine.
pub fn parse_name(name: &str) -> Option<OptiFineFile> {
    let stem = name.strip_suffix(".jar")?;
    let (preview, stem) = match stem.strip_prefix("preview_") {
        Some(s) => (true, s),
        None => (false, stem),
    };
    let rest = stem.strip_prefix("OptiFine_")?;
    let (game, edition) = rest.split_once('_')?;
    if !game.chars().next()?.is_ascii_digit() || edition.is_empty() {
        return None;
    }
    Some(OptiFineFile {
        game: game.to_string(),
        edition: edition.replace('_', " "),
        preview,
    })
}

/// Похоже ли содержимое архива на OptiFine.
pub fn looks_like_optifine(path: &Path) -> bool {
    let Ok(f) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(z) = zip::ZipArchive::new(f) else {
        return false;
    };
    z.file_names().flatten().any(|n| {
        n.starts_with("net/optifine/")
            || n.starts_with("notch/net/optifine/")
            || n.starts_with("optifine/")
    })
}

/// Описание для списка модов: у OptiFine нет метаданных загрузчика.
pub fn meta(path: &Path) -> Option<ModMeta> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let file = parse_name(&name)?;
    looks_like_optifine(path).then(|| ModMeta {
        loader: ModLoader::Forge,
        id: "optifine".into(),
        name: "OptiFine".into(),
        version: format!("{} {}", file.game, file.edition),
        side: Side::Client,
        dependencies: Vec::new(),
        provides: Vec::new(),
        mixins: Vec::new(),
        nested: Vec::new(),
    })
}

/// Подходит ли OptiFine к сборке. `Ok(true)` — нужен ещё мод OptiFabric (Fabric и Quilt).
pub fn fits(file: &OptiFineFile, game: &str, loader: LoaderKind) -> Result<bool> {
    if file.game != game {
        return Err(Error::invalid(format!(
            "Этот OptiFine для Minecraft {}, а сборка на {game}. Скачайте файл для {game}",
            file.game
        )));
    }
    match loader {
        LoaderKind::Forge => Ok(false),
        LoaderKind::Fabric | LoaderKind::Quilt => Ok(true),
        LoaderKind::NeoForge => Err(Error::invalid(
            "OptiFine не работает с NeoForge. Для шейдеров возьмите Oculus или Iris из каталога",
        )),
        LoaderKind::Vanilla => Err(Error::invalid(
            "OptiFine ставится в сборку с Forge или Fabric. Сделайте копию сборки с Forge и добавьте его туда",
        )),
    }
}

/// Свежий файл OptiFine для этой версии игры в папке «Загрузки»: изменён после `since`.
pub fn find_downloaded(game: &str, since: SystemTime) -> Option<PathBuf> {
    find_in(&dirs::download_dir()?, game, since)
}

fn find_in(dir: &Path, game: &str, since: SystemTime) -> Option<PathBuf> {
    // Часы файловой системы бывают грубее секунды: небольшой запас.
    let since = since.checked_sub(Duration::from_secs(2)).unwrap_or(since);
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let file = parse_name(&name)?;
            let modified = e.metadata().ok()?.modified().ok()?;
            (file.game == game && modified >= since && e.path().is_file())
                .then(|| (modified, e.path()))
        })
        .max_by_key(|(m, _)| *m)
        .map(|(_, p)| p)
}

/// Проверить выбранный или найденный файл: имя, содержимое и версию игры.
pub fn check(path: &Path, game: &str, loader: LoaderKind) -> Result<(OptiFineFile, bool)> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file = parse_name(&name).ok_or_else(|| {
        Error::invalid(format!(
            "{name} не похож на файл OptiFine (нужен OptiFine_<версия>_HD_….jar)"
        ))
    })?;
    std::fs::metadata(path).at(path)?;
    if !looks_like_optifine(path) {
        return Err(Error::invalid(format!(
            "{name} назван как OptiFine, но внутри не он. Скачайте файл заново с optifine.net"
        )));
    }
    let optifabric = fits(&file, game, loader)?;
    Ok((file, optifabric))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn jar(path: &Path, entries: &[&str]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for e in entries {
            z.start_file(*e, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"x").unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn names() {
        assert_eq!(
            parse_name("OptiFine_1.20.1_HD_U_I6.jar"),
            Some(OptiFineFile {
                game: "1.20.1".into(),
                edition: "HD U I6".into(),
                preview: false
            })
        );
        let p = parse_name("preview_OptiFine_1.21.4_HD_U_J3_pre9.jar").unwrap();
        assert!(p.preview && p.game == "1.21.4");
        assert_eq!(parse_name("OptiFine_1.12.2_HD_U_G5.zip"), None);
        assert_eq!(parse_name("sodium-fabric-0.5.jar"), None);
    }

    #[test]
    fn found_in_downloads_and_checked() {
        let dir = std::env::temp_dir().join(format!("axel-optifine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let before = SystemTime::now() - Duration::from_secs(60);
        let good = dir.join("OptiFine_1.20.1_HD_U_I6.jar");
        jar(&good, &["net/optifine/Config.class"]);
        jar(
            &dir.join("OptiFine_1.19.2_HD_U_I1.jar"),
            &["net/optifine/Config.class"],
        );
        let fake = dir.join("OptiFine_1.18.2_HD_U_H9.jar");
        jar(&fake, &["evil/Payload.class"]);

        assert_eq!(find_in(&dir, "1.20.1", before), Some(good.clone()));
        assert_eq!(find_in(&dir, "1.21", before), None);
        let later = SystemTime::now() + Duration::from_secs(60);
        assert_eq!(
            find_in(&dir, "1.20.1", later),
            None,
            "старые файлы не берём"
        );

        assert!(!check(&good, "1.20.1", LoaderKind::Forge).unwrap().1);
        assert!(
            check(&good, "1.20.1", LoaderKind::Fabric).unwrap().1,
            "нужен OptiFabric"
        );
        assert!(check(&good, "1.19.2", LoaderKind::Forge).is_err());
        assert!(check(&good, "1.20.1", LoaderKind::NeoForge).is_err());
        assert!(check(&fake, "1.18.2", LoaderKind::Forge).is_err());
        assert_eq!(meta(&good).unwrap().name, "OptiFine");
        assert!(meta(&fake).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
