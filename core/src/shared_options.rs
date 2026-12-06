//! Общие настройки игры между сборками (идея 5, решение владельца 06.12.2026 — живая
//! синхронизация). Игрок отмечает, что общее: управление, звук, язык, ресурспаки. Перед
//! запуском сборка берёт общие значения, после выхода отдаёт то, что в ней поменяли.
//!
//! Как и список серверов, работает через «базу»: что сборка получила при запуске. В общее
//! уходит только отличие от базы, поэтому правки другой сборки, сделанные за это время,
//! не затираются.

use crate::error::{IoContext, Result};
use crate::options;
use crate::paths::{DataDir, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Что может быть общим.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    /// Клавиши и мышь.
    Controls,
    /// Громкость и устройство звука.
    Sound,
    Language,
    /// Список включённых ресурспаков (и сами файлы паков).
    Resourcepacks,
}

const BASE: &str = ".shared-options-base.json";
const PACKS: &[&str] = &["resourcePacks", "incompatibleResourcePacks"];
const CONTROLS: &[&str] = &[
    "mouseSensitivity",
    "invertYMouse",
    "toggleCrouch",
    "toggleSprint",
    "autoJump",
    "rawMouseInput",
    "mouseWheelSensitivity",
    "discrete_mouse_scroll",
];

pub fn part_of(key: &str) -> Option<Part> {
    if key.starts_with("key_") || CONTROLS.contains(&key) {
        Some(Part::Controls)
    } else if key.starts_with("soundCategory_") || key == "soundDevice" {
        Some(Part::Sound)
    } else if key == "lang" {
        Some(Part::Language)
    } else if PACKS.contains(&key) {
        Some(Part::Resourcepacks)
    } else {
        None
    }
}

fn dir(data: &DataDir) -> PathBuf {
    data.root().join("shared-options")
}

fn load_map(path: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_map(path: &Path, map: &BTreeMap<String, String>) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).at(p)?;
    }
    write_atomic(
        path,
        serde_json::to_string_pretty(map)
            .unwrap_or_default()
            .as_bytes(),
    )
}

/// Клавиши до 1.13 записаны числами, с 1.13 — именами (`key.keyboard.space`). Значение
/// другого вида игра не поймёт, такие не переносим.
fn named_keys(game_version: &str) -> bool {
    let mut it = game_version.split('.');
    match (it.next(), it.next().and_then(|m| m.parse::<u32>().ok())) {
        (Some("1"), Some(minor)) => minor >= 13,
        _ => true,
    }
}

fn fits(key: &str, value: &str, named: bool) -> bool {
    if !key.starts_with("key_") {
        return true;
    }
    value.starts_with("key.") == named
}

/// Файлы паков из значения `resourcePacks` (`["vanilla","file/x.zip"]`). Только простые имена.
fn pack_files(value: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(value)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.strip_prefix("file/").map(str::to_string))
        .filter(|n| !n.is_empty() && !n.contains(['/', '\\']) && n != ".." && n != ".")
        .collect()
}

/// Положить пак рядом: жёсткой ссылкой (места не занимает), иначе копией. Паки-папки не трогаем.
fn link_pack(from: &Path, to: &Path) -> Result<()> {
    if !from.is_file() || to.exists() {
        return Ok(());
    }
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p).at(p)?;
    }
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to).at(to)?;
    }
    Ok(())
}

fn mine(game_dir: &Path, parts: &[Part]) -> Result<BTreeMap<String, String>> {
    Ok(options::read(game_dir)?
        .into_iter()
        .filter(|(k, _)| part_of(k).is_some_and(|p| parts.contains(&p)))
        .collect())
}

/// Перед запуском: взять общие значения в сборку. Самый первый раз общего ещё нет — тогда
/// общим становится то, что в этой сборке.
pub fn sync_in(
    data: &DataDir,
    instance_dir: &Path,
    game_dir: &Path,
    game_version: &str,
    parts: &[Part],
) -> Result<()> {
    if parts.is_empty() {
        return Ok(());
    }
    let path = dir(data).join("options.json");
    let mut shared = load_map(&path);
    let own = mine(game_dir, parts)?;
    // Чего в общем ещё нет (часть отметили только что, мод добавил клавишу) — берём из
    // этой сборки. Клавиши старого вида в общее не попадают.
    let mut seeded = false;
    for (k, v) in &own {
        if fits(k, v, true) && !shared.contains_key(k) {
            shared.insert(k.clone(), v.clone());
            seeded = true;
        }
    }
    if seeded {
        save_map(&path, &shared)?;
    }
    let named = named_keys(game_version);
    let changes: BTreeMap<String, String> = shared
        .iter()
        .filter(|(k, v)| {
            part_of(k).is_some_and(|p| parts.contains(&p))
                && fits(k, v, named)
                && own.get(*k) != Some(*v)
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if !changes.is_empty() {
        options::set(game_dir, &changes)?;
    }
    if parts.contains(&Part::Resourcepacks)
        && let Some(list) = shared.get("resourcePacks")
    {
        for name in pack_files(list) {
            link_pack(
                &dir(data).join("resourcepacks").join(&name),
                &game_dir.join("resourcepacks").join(&name),
            )?;
        }
    }
    save_map(&instance_dir.join(BASE), &mine(game_dir, parts)?)
}

/// После выхода из игры (и после правки на вкладке «Настройки игры»): отдать в общее то,
/// что поменяли в этой сборке.
pub fn sync_out(
    data: &DataDir,
    instance_dir: &Path,
    game_dir: &Path,
    parts: &[Part],
) -> Result<()> {
    let base_path = instance_dir.join(BASE);
    if parts.is_empty() || !base_path.exists() {
        return Ok(());
    }
    let base = load_map(&base_path);
    let now = mine(game_dir, parts)?;
    let path = dir(data).join("options.json");
    let mut shared = load_map(&path);
    let mut changed = false;
    for (k, v) in &now {
        // Клавиши старого вида (до 1.13) остаются своими у сборки: новые версии их не поймут.
        if base.get(k) != Some(v) && fits(k, v, true) && shared.get(k) != Some(v) {
            shared.insert(k.clone(), v.clone());
            changed = true;
        }
    }
    if changed {
        save_map(&path, &shared)?;
    }
    if parts.contains(&Part::Resourcepacks)
        && let Some(list) = now.get("resourcePacks")
    {
        for name in pack_files(list) {
            link_pack(
                &game_dir.join("resourcepacks").join(&name),
                &dir(data).join("resourcepacks").join(&name),
            )?;
        }
    }
    save_map(&base_path, &now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(dir: &Path, text: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("options.txt"), text).unwrap();
    }

    fn get(dir: &Path, key: &str) -> Option<String> {
        options::read(dir)
            .unwrap()
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    #[test]
    fn changes_travel_between_builds_and_keep_other_settings() {
        let root = std::env::temp_dir().join(format!("axel-shopt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = DataDir::new(root.join("data"));
        let (a, ag) = (root.join("a"), root.join("a/game"));
        let (b, bg) = (root.join("b"), root.join("b/game"));
        let parts = [Part::Controls, Part::Sound, Part::Resourcepacks];
        opts(
            &ag,
            "key_key.jump:key.keyboard.space\nsoundCategory_master:1.0\nrenderDistance:12\nresourcePacks:[\"vanilla\",\"file/Faithful.zip\"]\n",
        );
        std::fs::create_dir_all(ag.join("resourcepacks")).unwrap();
        std::fs::write(ag.join("resourcepacks/Faithful.zip"), b"pack").unwrap();
        opts(
            &bg,
            "key_key.jump:key.keyboard.j\nsoundCategory_master:0.2\nrenderDistance:4\nlang:de_de\n",
        );

        // A запускается первой: её значения становятся общими.
        sync_in(&data, &a, &ag, "1.21.4", &parts).unwrap();
        // В игре A игрок меняет громкость, выходит.
        options::set(
            &ag,
            &BTreeMap::from([("soundCategory_master".into(), "0.5".into())]),
        )
        .unwrap();
        sync_out(&data, &a, &ag, &parts).unwrap();

        // B получает клавиши, звук и пак, но своя дальность и язык (не отмечен) остаются.
        sync_in(&data, &b, &bg, "26.3", &parts).unwrap();
        assert_eq!(
            get(&bg, "key_key.jump").as_deref(),
            Some("key.keyboard.space")
        );
        assert_eq!(get(&bg, "soundCategory_master").as_deref(), Some("0.5"));
        assert_eq!(get(&bg, "renderDistance").as_deref(), Some("4"));
        assert_eq!(get(&bg, "lang").as_deref(), Some("de_de"));
        assert_eq!(
            std::fs::read(bg.join("resourcepacks/Faithful.zip")).unwrap(),
            b"pack"
        );

        // Старые числовые клавиши не попадают в сборку 1.12.
        let (c, cg) = (root.join("c"), root.join("c/game"));
        opts(&cg, "key_key.jump:57\n");
        sync_in(&data, &c, &cg, "1.12.2", &parts).unwrap();
        assert_eq!(get(&cg, "key_key.jump").as_deref(), Some("57"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pack_names_cannot_leave_the_folder() {
        assert_eq!(
            pack_files(r#"["vanilla","file/ok.zip","file/../x.zip","file/a/b.zip","file/.."]"#),
            ["ok.zip"]
        );
    }
}
