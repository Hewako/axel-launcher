//! Датапак сборки: крафты и теги, которые предложил помощник и одобрил игрок.
//!
//! В Minecraft датапак действует только в одном мире, поэтому исходник лежит в сборке, в
//! `config/axel/datapack/` (снимки и история сборки его сохраняют, откат его возвращает), а перед
//! запуском игры копируется в `datapacks/axel-assistant` каждого мира. Исходника нет — копия из
//! миров убирается.

use crate::error::{Error, IoContext, Result};
use crate::paths::{safe_join, write_atomic};
use std::path::{Path, PathBuf};

/// Исходник датапака в папке игры.
pub const SOURCE: &str = "config/axel/datapack";
/// Папка датапака в мире.
const IN_WORLD: &str = "axel-assistant";
/// Файл датапака не больше 64 КБ: рецепт или тег — сотни байт.
const FILE_MAX: usize = 64 * 1024;

fn source(game_dir: &Path) -> PathBuf {
    game_dir.join(SOURCE)
}

/// Проверить путь файла датапака: только `data/<пространство>/<recipe|recipes|tags|…>/….json`,
/// без выхода из папки.
pub fn check_path(rel: &str) -> std::result::Result<(), &'static str> {
    let parts: Vec<&str> = rel.split('/').collect();
    let plain = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.".contains(c))
            && p != "."
            && p != ".."
    };
    if parts.len() < 4 || parts[0] != "data" || !parts.iter().all(|p| plain(p)) {
        return Err("path must look like data/<namespace>/recipe/<name>.json");
    }
    if !rel.ends_with(".json") {
        return Err("only .json files");
    }
    let kinds = [
        "recipe",
        "recipes",
        "tags",
        "loot_table",
        "loot_tables",
        "advancement",
        "advancements",
    ];
    if !kinds.contains(&parts[2]) {
        return Err("only recipes, tags, loot tables and advancements");
    }
    Ok(())
}

/// Записать файл в исходник датапака (путь и JSON уже проверены вызывающим или проверяются здесь).
pub fn write(game_dir: &Path, rel: &str, content: &str) -> Result<()> {
    check_path(rel).map_err(Error::invalid)?;
    if content.len() > FILE_MAX {
        return Err(Error::invalid("Файл датапака слишком большой"));
    }
    serde_json::from_str::<serde_json::Value>(content)
        .map_err(|e| Error::parse("файл датапака", e))?;
    let target = safe_join(&source(game_dir), rel)
        .ok_or_else(|| Error::invalid(format!("Недопустимый путь в датапаке: {rel}")))?;
    if let Some(p) = target.parent() {
        std::fs::create_dir_all(p).at(p)?;
    }
    write_atomic(&target, content.as_bytes())
}

fn mcmeta(format: Option<i64>) -> String {
    let f = format.unwrap_or(15);
    // pack_format — для всех версий; supported_formats (1.20.2+) и min/max_format (1.21.9+)
    // говорят новым версиям, что пак сделан именно для них.
    serde_json::json!({
        "pack": {
            "description": "Axel' Mod Doctor",
            "pack_format": f,
            "supported_formats": [f, f],
            "min_format": f,
            "max_format": f,
        }
    })
    .to_string()
}

/// Разложить датапак по всем мирам сборки. `format` — формат датапаков версии игры.
/// Возвращает, в скольких мирах он теперь лежит.
pub fn sync(game_dir: &Path, format: Option<i64>) -> Result<usize> {
    let src = source(game_dir);
    let has = src.join("data").is_dir();
    let Ok(worlds) = std::fs::read_dir(game_dir.join("saves")) else {
        return Ok(0);
    };
    let mut n = 0;
    for w in worlds.flatten() {
        let world = w.path();
        if !world.join("level.dat").is_file() {
            continue;
        }
        let dst = world.join("datapacks").join(IN_WORLD);
        if dst.exists() {
            std::fs::remove_dir_all(&dst).at(&dst)?;
        }
        if !has {
            continue;
        }
        crate::paths::copy_dir(&src.join("data"), &dst.join("data"))?;
        write_atomic(&dst.join("pack.mcmeta"), mcmeta(format).as_bytes())?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_checked() {
        assert!(check_path("data/axel/recipe/stick.json").is_ok());
        assert!(check_path("data/minecraft/tags/item/planks.json").is_ok());
        for bad in [
            "data/../x/recipe/a.json",
            "/data/a/recipe/a.json",
            "data/a/recipe/a.mcfunction",
            "data/a/functions/a.json",
            "data/A/recipe/a.json",
            "config/x.json",
            "data/a/recipe",
            "data/a/recipe/a\\..\\b.json",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn copied_into_every_world_and_removed_with_source() {
        let game = std::env::temp_dir().join(format!("axel-dp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&game);
        for w in ["World A", "Мир Б"] {
            let d = game.join("saves").join(w);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("level.dat"), b"x").unwrap();
        }
        std::fs::create_dir_all(game.join("saves/not-a-world")).unwrap();
        let recipe = r#"{"type":"minecraft:crafting_shapeless","ingredients":["minecraft:dirt"],"result":{"id":"minecraft:stick"}}"#;
        write(&game, "data/axel/recipe/dirt_stick.json", recipe).unwrap();
        assert!(write(&game, "data/axel/recipe/bad.json", "{oops").is_err());
        assert_eq!(sync(&game, Some(71)).unwrap(), 2);
        let pack = game.join("saves/Мир Б/datapacks").join(IN_WORLD);
        assert!(pack.join("data/axel/recipe/dirt_stick.json").is_file());
        let meta: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(pack.join("pack.mcmeta")).unwrap())
                .unwrap();
        assert_eq!(meta["pack"]["pack_format"], 71);
        assert!(!game.join("saves/not-a-world/datapacks").exists());
        // Откат убрал исходник — из миров датапак тоже уходит.
        std::fs::remove_dir_all(game.join(SOURCE)).unwrap();
        assert_eq!(sync(&game, Some(71)).unwrap(), 0);
        assert!(!pack.exists());
        std::fs::remove_dir_all(&game).unwrap();
    }
}
