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

// ── Рецепты и теги ─────────────────────────────────────────────────────────────────
// Маленькая модель путает формат JSON рецептов (он менялся в 1.20.5, 1.21 и 1.21.2), поэтому
// она называет только предметы, а файл под версию игры собирает лаунчер.

/// Версия игры как (major, minor, patch); снимки и непонятные строки — как самая новая.
fn version(v: &str) -> (u32, u32, u32) {
    let mut it = v.split('.').map(|p| p.parse::<u32>());
    match (it.next(), it.next(), it.next()) {
        (Some(Ok(a)), Some(Ok(b)), c) => (a, b, c.and_then(|c| c.ok()).unwrap_or(0)),
        _ => (u32::MAX, 0, 0),
    }
}

/// Предмет `пространство:имя` или тег `#пространство:имя`.
fn item_id(s: &str) -> std::result::Result<String, String> {
    let s = s.trim();
    let (tag, body) = s.strip_prefix('#').map_or((false, s), |b| (true, b));
    let body = if body.contains(':') {
        body.to_string()
    } else {
        format!("minecraft:{body}")
    };
    let ok = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-./".contains(c))
            && !p.split('/').any(|x| x.is_empty() || x == "." || x == "..")
    };
    match body.split_once(':') {
        Some((ns, name)) if ok(ns) && !ns.contains('/') && ok(name) && body.len() <= 120 => {
            Ok(if tag { format!("#{body}") } else { body })
        }
        _ => Err(format!("not an item id: {s} (use like minecraft:stick)")),
    }
}

fn ingredient(id: &str, newest: bool) -> serde_json::Value {
    match (id.strip_prefix('#'), newest) {
        (_, true) => serde_json::json!(id),
        (Some(t), false) => serde_json::json!({"tag": t}),
        (None, false) => serde_json::json!({"item": id}),
    }
}

/// Готовый файл датапака: путь и JSON.
pub struct Built {
    pub path: String,
    pub content: String,
}

/// Собрать рецепт верстака. `pattern` пустой — бесформенный рецепт из `items`; иначе форменный:
/// до 3 строк по 3 знака, `keys` — что значит каждый знак.
pub fn recipe(
    game_version: &str,
    items: &[String],
    pattern: &[String],
    keys: &[(char, String)],
    result: &str,
    count: u32,
) -> std::result::Result<Built, String> {
    let v = version(game_version);
    if v < (1, 13, 0) {
        return Err("data packs need Minecraft 1.13 or newer".into());
    }
    let newest = v >= (1, 21, 2);
    let result = item_id(result)?;
    if result.starts_with('#') {
        return Err("the result must be an item, not a tag".into());
    }
    if !(1..=64).contains(&count) {
        return Err("count must be 1 to 64".into());
    }
    let mut json = serde_json::Map::new();
    if pattern.is_empty() {
        if items.is_empty() || items.len() > 9 {
            return Err("give 1 to 9 ingredients".into());
        }
        let list = items
            .iter()
            .map(|i| item_id(i).map(|i| ingredient(&i, newest)))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        json.insert("type".into(), "minecraft:crafting_shapeless".into());
        json.insert("ingredients".into(), list.into());
    } else {
        let rows: Vec<&str> = pattern.iter().map(|r| r.as_str()).collect();
        if rows.len() > 3 || rows.iter().any(|r| r.is_empty() || r.chars().count() > 3) {
            return Err("pattern is 1 to 3 rows of 1 to 3 symbols".into());
        }
        let width = rows[0].chars().count();
        if rows.iter().any(|r| r.chars().count() != width) {
            return Err("all pattern rows must have the same length".into());
        }
        let mut key = serde_json::Map::new();
        for c in rows.iter().flat_map(|r| r.chars()).filter(|c| *c != ' ') {
            if key.contains_key(&c.to_string()) {
                continue;
            }
            let Some((_, id)) = keys.iter().find(|(k, _)| *k == c) else {
                return Err(format!("symbol {c} in pattern has no item in key"));
            };
            key.insert(c.to_string(), ingredient(&item_id(id)?, newest));
        }
        if key.is_empty() {
            return Err("pattern is empty".into());
        }
        json.insert("type".into(), "minecraft:crafting_shaped".into());
        json.insert("pattern".into(), serde_json::json!(rows));
        json.insert("key".into(), key.into());
    }
    let res = if v >= (1, 20, 5) {
        serde_json::json!({"id": result, "count": count})
    } else {
        serde_json::json!({"item": result, "count": count})
    };
    json.insert("result".into(), res);
    let folder = if v >= (1, 21, 0) { "recipe" } else { "recipes" };
    let first = items
        .first()
        .cloned()
        .or_else(|| keys.first().map(|k| k.1.clone()))
        .unwrap_or_default();
    let short = |id: &str| -> String { id.rsplit([':', '/']).next().unwrap_or("x").to_string() };
    let name = format!("{}_from_{}", short(&result), short(&first));
    Ok(Built {
        path: format!("data/axel/{folder}/{name}.json"),
        content: serde_json::to_string_pretty(&json).unwrap_or_default(),
    })
}

/// Собрать тег предметов: `tag` вида `c:ingots/iron`, предметы добавляются к уже имеющимся.
pub fn item_tag(
    game_version: &str,
    tag: &str,
    items: &[String],
) -> std::result::Result<Built, String> {
    let v = version(game_version);
    if v < (1, 13, 0) {
        return Err("data packs need Minecraft 1.13 or newer".into());
    }
    let tag = item_id(tag.trim_start_matches('#'))?;
    if items.is_empty() || items.len() > 64 {
        return Err("give 1 to 64 items".into());
    }
    let values = items
        .iter()
        .map(|i| item_id(i))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let (ns, name) = tag.split_once(':').unwrap_or(("minecraft", &tag));
    let folder = if v >= (1, 21, 0) { "item" } else { "items" };
    Ok(Built {
        path: format!("data/{ns}/tags/{folder}/{name}.json"),
        content: serde_json::to_string_pretty(
            &serde_json::json!({"replace": false, "values": values}),
        )
        .unwrap_or_default(),
    })
}

/// Предметы и теги предметов самой игры из её клиента: `minecraft:имя` и `#minecraft:имя`.
pub fn vanilla_ids(client_jar: &Path) -> Option<std::collections::HashSet<String>> {
    let zip = zip::ZipArchive::new(std::fs::File::open(client_jar).ok()?).ok()?;
    let mut ids = std::collections::HashSet::new();
    for name in zip.file_names().flatten() {
        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };
        // 1.21.4+ — assets/minecraft/items, раньше — модели предметов.
        if let Some(i) = stem
            .strip_prefix("assets/minecraft/items/")
            .or_else(|| stem.strip_prefix("assets/minecraft/models/item/"))
        {
            ids.insert(format!("minecraft:{i}"));
        } else if let Some(t) = stem
            .strip_prefix("data/minecraft/tags/item/")
            .or_else(|| stem.strip_prefix("data/minecraft/tags/items/"))
        {
            ids.insert(format!("#minecraft:{t}"));
        }
    }
    (ids.len() > 100).then_some(ids)
}

/// Проверить, что предметы и теги `minecraft:` существуют в игре; иначе подсказать похожие.
pub fn check_vanilla(
    raw: &[String],
    known: &std::collections::HashSet<String>,
) -> std::result::Result<(), String> {
    for r in raw {
        let Ok(id) = item_id(r) else { continue };
        let vanilla = id.trim_start_matches('#').starts_with("minecraft:");
        if !vanilla || known.contains(&id) {
            continue;
        }
        let word = id.rsplit(':').next().unwrap_or_default();
        let mut like: Vec<&String> = known
            .iter()
            .filter(|k| !k.starts_with('#') && k.ends_with(&format!("_{word}")))
            .collect();
        like.sort();
        like.truncate(5);
        let tag = format!("#minecraft:{word}");
        let mut hint: Vec<String> = like.iter().map(|s| s.to_string()).collect();
        if known.contains(&tag) {
            hint.insert(0, format!("{tag} (any of them)"));
        }
        return Err(if hint.is_empty() {
            format!("{id} does not exist in this game version")
        } else {
            format!("{id} does not exist; maybe {}", hint.join(", "))
        });
    }
    Ok(())
}

/// Заголовок карточки для файла датапака: «Крафт: … → 4 × minecraft:stick (во всех мирах сборки)».
pub fn describe(path: &str, content: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(content).ok()?;
    let name = |x: &serde_json::Value| -> String {
        x.as_str()
            .or_else(|| x["item"].as_str())
            .map(str::to_string)
            .or_else(|| x["tag"].as_str().map(|t| format!("#{t}")))
            .unwrap_or_else(|| "?".into())
    };
    if path.contains("/tags/") {
        let vals: Vec<String> = v["values"].as_array()?.iter().map(name).collect();
        let tag = path.split('/').skip(4).collect::<Vec<_>>().join("/");
        let tag = format!(
            "{}:{}",
            path.split('/').nth(1)?,
            tag.trim_end_matches(".json")
        );
        return Some(format!(
            "Тег {tag}: добавить {} (во всех мирах сборки)",
            vals.join(", ")
        ));
    }
    let res = &v["result"];
    let out = format!(
        "{} × {}",
        res["count"].as_u64().unwrap_or(1),
        res["id"].as_str().or_else(|| res["item"].as_str())?
    );
    let mut input: Vec<String> = Vec::new();
    if let Some(list) = v["ingredients"].as_array() {
        input = list.iter().map(name).collect();
    } else if let (Some(rows), Some(key)) = (v["pattern"].as_array(), v["key"].as_object()) {
        for c in rows
            .iter()
            .filter_map(|r| r.as_str())
            .flat_map(|r| r.chars())
        {
            if let Some(k) = key.get(&c.to_string()) {
                input.push(name(k));
            }
        }
    }
    let mut counted: Vec<(String, usize)> = Vec::new();
    for i in input {
        match counted.iter_mut().find(|(n, _)| *n == i) {
            Some(e) => e.1 += 1,
            None => counted.push((i, 1)),
        }
    }
    let input: Vec<String> = counted.iter().map(|(n, k)| format!("{k} × {n}")).collect();
    Some(format!(
        "Крафт: {} → {out} (во всех мирах сборки)",
        input.join(" + ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_vanilla_items_get_a_hint() {
        let known: std::collections::HashSet<String> = [
            "minecraft:stick",
            "minecraft:dirt",
            "minecraft:oak_planks",
            "minecraft:birch_planks",
            "#minecraft:planks",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert!(
            check_vanilla(
                &["dirt".into(), "stick".into(), "create:gear".into()],
                &known
            )
            .is_ok()
        );
        let e = check_vanilla(&["minecraft:planks".into()], &known).unwrap_err();
        assert!(
            e.contains("#minecraft:planks") && e.contains("minecraft:oak_planks"),
            "{e}"
        );
        assert!(check_vanilla(&["#minecraft:nope".into()], &known).is_err());
    }

    #[test]
    fn recipes_follow_the_game_version() {
        let dirt = vec!["dirt".to_string()];
        let new = recipe("1.21.4", &dirt, &[], &[], "minecraft:stick", 4).unwrap();
        assert_eq!(new.path, "data/axel/recipe/stick_from_dirt.json");
        let v: serde_json::Value = serde_json::from_str(&new.content).unwrap();
        assert_eq!(v["type"], "minecraft:crafting_shapeless");
        assert_eq!(v["ingredients"][0], "minecraft:dirt");
        assert_eq!(
            v["result"],
            serde_json::json!({"id": "minecraft:stick", "count": 4})
        );
        assert_eq!(
            describe(&new.path, &new.content).unwrap(),
            "Крафт: 1 × minecraft:dirt → 4 × minecraft:stick (во всех мирах сборки)"
        );

        let old = recipe("1.20.1", &dirt, &[], &[], "stick", 4).unwrap();
        assert_eq!(old.path, "data/axel/recipes/stick_from_dirt.json");
        let v: serde_json::Value = serde_json::from_str(&old.content).unwrap();
        assert_eq!(
            v["ingredients"][0],
            serde_json::json!({"item": "minecraft:dirt"})
        );
        assert_eq!(
            v["result"],
            serde_json::json!({"item": "minecraft:stick", "count": 4})
        );

        let mid = recipe("1.21.1", &dirt, &[], &[], "stick", 1).unwrap();
        let v: serde_json::Value = serde_json::from_str(&mid.content).unwrap();
        assert_eq!(
            v["ingredients"][0],
            serde_json::json!({"item": "minecraft:dirt"})
        );
        assert_eq!(v["result"]["id"], "minecraft:stick");

        let shaped = recipe(
            "1.21.4",
            &[],
            &["##".into(), "##".into()],
            &[('#', "#minecraft:planks".into())],
            "crafting_table",
            1,
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&shaped.content).unwrap();
        assert_eq!(v["key"]["#"], "#minecraft:planks");
        assert_eq!(
            describe(&shaped.path, &shaped.content).unwrap(),
            "Крафт: 4 × #minecraft:planks → 1 × minecraft:crafting_table (во всех мирах сборки)"
        );
        assert!(check_path(&shaped.path).is_ok());

        for bad in [
            recipe("1.12.2", &dirt, &[], &[], "stick", 1),
            recipe("1.21", &dirt, &[], &[], "#minecraft:logs", 1),
            recipe("1.21", &dirt, &[], &[], "stick", 0),
            recipe("1.21", &["../x".into()], &[], &[], "stick", 1),
            recipe(
                "1.21",
                &[],
                &["AB".into()],
                &[('A', "dirt".into())],
                "stick",
                1,
            ),
            recipe(
                "1.21",
                &[],
                &["AAAA".into()],
                &[('A', "dirt".into())],
                "stick",
                1,
            ),
        ] {
            assert!(bad.is_err());
        }
    }

    #[test]
    fn tags_follow_the_game_version() {
        let t = item_tag("1.21.1", "c:ingots/copper", &["copper_ingot".into()]).unwrap();
        assert_eq!(t.path, "data/c/tags/item/ingots/copper.json");
        assert!(check_path(&t.path).is_ok());
        assert_eq!(
            describe(&t.path, &t.content).unwrap(),
            "Тег c:ingots/copper: добавить minecraft:copper_ingot (во всех мирах сборки)"
        );
        let old = item_tag("1.19.2", "#forge:ingots/copper", &["copper_ingot".into()]).unwrap();
        assert_eq!(old.path, "data/forge/tags/items/ingots/copper.json");
        assert!(item_tag("1.21", "c:x", &[]).is_err());
    }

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
