//! Сборки других лаунчеров: Prism/MultiMC, CurseForge App, ATLauncher, Technic и FTB App.
//! Лаунчер узнаётся по файлам в папке сборки, папка игры копируется (оригинал не меняется).
//!
//! Форматы (читаются бережно, неизвестные поля пропускаются):
//! - CurseForge App — `minecraftinstance.json`: `gameVersion`, `baseModLoader.name` вида
//!   `forge-47.2.0` или `fabric-0.15.7-1.20.1`, `allocatedMemory` (МБ);
//! - ATLauncher — `instance.json` с объектом `launcher`: `id` — версия игры,
//!   `launcher.loaderVersion.{type,version}`, `launcher.maximumMemory` (МБ);
//! - FTB App — `instance.json` с `mcVersion` и `modLoader` вида `1.19.2-forge-43.2.8`,
//!   `memory` (МБ);
//! - Technic — `bin/version.json` (или он же внутри `bin/modpack.jar`): версия игры из
//!   `inheritsFrom`/`id`, загрузчик из `libraries[].name`.

use crate::error::{Error, IoContext, Result};
use crate::import::{DetectedPack, ImportResult};
use crate::instance::InstanceStore;
use crate::loader::LoaderKind;
use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Launcher {
    Prism,
    CurseForge,
    ATLauncher,
    Technic,
    Ftb,
}

impl Launcher {
    pub fn display(self) -> &'static str {
        match self {
            Self::Prism => "Prism Launcher / MultiMC",
            Self::CurseForge => "CurseForge App",
            Self::ATLauncher => "ATLauncher",
            Self::Technic => "Technic Launcher",
            Self::Ftb => "FTB App",
        }
    }
}

/// Что узнали о папке сборки другого лаунчера.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    pub launcher: Launcher,
    pub pack: DetectedPack,
    /// Память из настроек того лаунчера, МБ (если была задана).
    pub memory_mb: Option<u32>,
}

/// Найденная на компьютере сборка (для списка «Нашли на этом компьютере»).
#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub path: PathBuf,
    pub launcher: Launcher,
    pub name: String,
}

/// Файлы и папки самого лаунчера: в папку игры Axel' их не копируем.
const SKIP: &[&str] = &[
    "instance.json",
    "minecraftinstance.json",
    "mmc-pack.json",
    "instance.cfg",
    ".ftbapp",
    "bin",
    "natives",
    "libraries",
    "versions",
    "assets",
    "logs",
    "crash-reports",
];

fn read_json(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path).at(path)?;
    serde_json::from_str(&text).map_err(|e| Error::parse(path.display().to_string(), e))
}

fn folder_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn loader_kind(name: &str) -> Option<LoaderKind> {
    Some(match name.to_ascii_lowercase().as_str() {
        "forge" | "minecraftforge" => LoaderKind::Forge,
        "neoforge" | "neoforged" => LoaderKind::NeoForge,
        "fabric" => LoaderKind::Fabric,
        "quilt" => LoaderKind::Quilt,
        _ => return None,
    })
}

/// Убрать версию игры по краям версии загрузчика: `1.20.1-47.2.0` и `0.15.7-1.20.1` → своя часть.
fn trim_game(v: &str, game: &str) -> String {
    let v = v.strip_prefix(&format!("{game}-")).unwrap_or(v);
    v.strip_suffix(&format!("-{game}")).unwrap_or(v).to_string()
}

fn looks_like_version(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// Строка вида `1.19.2-forge-43.2.8`, `forge-47.2.0`, `fabric-loader-0.14.21-1.20.1`:
/// первое известное имя загрузчика, затем первая «версия», которая не версия игры.
fn parse_loader_string(s: &str, game: &str) -> Option<(LoaderKind, Option<String>)> {
    let parts: Vec<&str> = s.split('-').collect();
    let (i, kind) = parts
        .iter()
        .enumerate()
        .find_map(|(i, p)| loader_kind(p).map(|k| (i, k)))?;
    let version = parts[i + 1..]
        .iter()
        .find(|p| looks_like_version(p) && **p != game)
        .map(|p| p.to_string());
    Some((kind, version))
}

fn memory(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_u64)
        .and_then(|m| u32::try_from(m).ok())
        // Память вне границ лаунчера (0, «миллион») не переносим.
        .filter(|m| (512..=262_144).contains(m))
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(v, |v, k| v.get(*k))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn detect_curseforge(dir: &Path) -> Result<Detected> {
    let j = read_json(&dir.join("minecraftinstance.json"))?;
    let game = str_at(&j, &["gameVersion"])
        .or_else(|| str_at(&j, &["baseModLoader", "minecraftVersion"]))
        .ok_or_else(|| Error::invalid("В minecraftinstance.json нет версии Minecraft"))?
        .to_string();
    let (loader, loader_version) = match str_at(&j, &["baseModLoader", "name"]) {
        Some(n) => {
            let (k, v) = n
                .split_once('-')
                .and_then(|(k, v)| Some((loader_kind(k)?, v)))
                .ok_or_else(|| Error::invalid(format!("Неизвестный загрузчик «{n}»")))?;
            (k, Some(trim_game(v, &game)))
        }
        None => (LoaderKind::Vanilla, None),
    };
    Ok(Detected {
        launcher: Launcher::CurseForge,
        pack: DetectedPack {
            name: str_at(&j, &["name"])
                .map(str::to_string)
                .unwrap_or_else(|| folder_name(dir)),
            game_version: game,
            loader,
            loader_version,
        },
        memory_mb: memory(j.get("allocatedMemory")),
    })
}

fn detect_atlauncher(dir: &Path, j: &Value) -> Result<Detected> {
    let game = str_at(j, &["id"])
        .or_else(|| str_at(j, &["launcher", "minecraftVersion"]))
        .ok_or_else(|| Error::invalid("В instance.json нет версии Minecraft"))?
        .to_string();
    let (loader, loader_version) = match str_at(j, &["launcher", "loaderVersion", "type"]) {
        Some(t) => (
            loader_kind(t).ok_or_else(|| Error::invalid(format!("Неизвестный загрузчик «{t}»")))?,
            str_at(j, &["launcher", "loaderVersion", "version"]).map(|v| trim_game(v, &game)),
        ),
        None => (LoaderKind::Vanilla, None),
    };
    Ok(Detected {
        launcher: Launcher::ATLauncher,
        pack: DetectedPack {
            name: str_at(j, &["launcher", "name"])
                .map(str::to_string)
                .unwrap_or_else(|| folder_name(dir)),
            game_version: game,
            loader,
            loader_version,
        },
        memory_mb: memory(j.pointer("/launcher/maximumMemory")),
    })
}

fn detect_ftb(dir: &Path, j: &Value) -> Result<Detected> {
    let game = str_at(j, &["mcVersion"])
        .ok_or_else(|| Error::invalid("В instance.json нет версии Minecraft"))?
        .to_string();
    let (loader, loader_version) = match str_at(j, &["modLoader"]) {
        Some(s) => parse_loader_string(s, &game)
            .ok_or_else(|| Error::invalid(format!("Неизвестный загрузчик «{s}»")))?,
        None => (LoaderKind::Vanilla, None),
    };
    Ok(Detected {
        launcher: Launcher::Ftb,
        pack: DetectedPack {
            name: str_at(j, &["name"])
                .map(str::to_string)
                .unwrap_or_else(|| folder_name(dir)),
            game_version: game,
            loader,
            loader_version,
        },
        memory_mb: memory(j.get("memory")),
    })
}

/// `version.json` сборки Technic: из `bin/`, а если его нет — из `bin/modpack.jar`.
fn technic_version_json(dir: &Path) -> Result<Value> {
    let plain = dir.join("bin/version.json");
    if plain.is_file() {
        return read_json(&plain);
    }
    let jar = dir.join("bin/modpack.jar");
    let f = std::fs::File::open(&jar).at(&jar)?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| Error::parse("modpack.jar", e))?;
    let entry = z
        .by_name("version.json")
        .map_err(|e| Error::parse("modpack.jar", e))?;
    let mut text = String::new();
    // Файл маленький; ограничение — от подменённого архива.
    entry
        .take(4 * 1024 * 1024)
        .read_to_string(&mut text)
        .at(&jar)?;
    serde_json::from_str(&text).map_err(|e| Error::parse("version.json", e))
}

fn detect_technic(dir: &Path) -> Result<Detected> {
    let j = technic_version_json(dir)?;
    let libs: Vec<&str> = j
        .get("libraries")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|l| l.get("name").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    let game = str_at(&j, &["inheritsFrom"])
        .map(str::to_string)
        .or_else(|| {
            // `1.12.2-forge1.12.2-14.23.5.2860` → `1.12.2`.
            str_at(&j, &["id"]).map(|id| id.split('-').next().unwrap_or(id).to_string())
        })
        .filter(|g| looks_like_version(g))
        .ok_or_else(|| Error::invalid("В version.json нет версии Minecraft"))?;
    let lib_version = |prefix: &str| {
        libs.iter()
            .find_map(|n| n.strip_prefix(prefix))
            .map(|v| v.split(':').next().unwrap_or(v))
            .map(|v| trim_game(v, &game))
    };
    let (loader, loader_version) = [
        ("net.neoforged:neoforge:", LoaderKind::NeoForge),
        ("net.minecraftforge:forge:", LoaderKind::Forge),
        ("net.minecraftforge:minecraftforge:", LoaderKind::Forge),
        ("net.fabricmc:fabric-loader:", LoaderKind::Fabric),
        ("org.quiltmc:quilt-loader:", LoaderKind::Quilt),
    ]
    .into_iter()
    .find_map(|(p, k)| lib_version(p).map(|v| (k, Some(v))))
    .unwrap_or((LoaderKind::Vanilla, None));
    Ok(Detected {
        launcher: Launcher::Technic,
        pack: DetectedPack {
            name: folder_name(dir),
            game_version: game,
            loader,
            loader_version,
        },
        memory_mb: None,
    })
}

/// Узнать лаунчер по файлам в папке сборки.
pub fn detect(dir: &Path) -> Result<Detected> {
    if dir.join("mmc-pack.json").is_file() {
        return Ok(Detected {
            launcher: Launcher::Prism,
            pack: crate::import::detect_mmc(dir)?,
            memory_mb: None,
        });
    }
    if dir.join("minecraftinstance.json").is_file() {
        return detect_curseforge(dir);
    }
    let instance = dir.join("instance.json");
    if instance.is_file() {
        let j = read_json(&instance)?;
        if j.get("launcher").is_some() {
            return detect_atlauncher(dir, &j);
        }
        if j.get("mcVersion").is_some() {
            return detect_ftb(dir, &j);
        }
    }
    if dir.join("bin/version.json").is_file() || dir.join("bin/modpack.jar").is_file() {
        return detect_technic(dir);
    }
    Err(Error::invalid(
        "Это не папка сборки Prism, MultiMC, CurseForge App, ATLauncher, Technic или FTB App",
    ))
}

/// Где эти лаунчеры держат сборки на этой ОС.
fn roots() -> Vec<PathBuf> {
    let mut r = Vec::new();
    let data = dirs::data_dir();
    let local = dirs::data_local_dir();
    let home = dirs::home_dir();
    if let Some(d) = &data {
        r.push(d.join("PrismLauncher/instances"));
        r.push(d.join("MultiMC/instances"));
        r.push(d.join("ATLauncher/instances"));
        r.push(d.join(".technic/modpacks"));
        r.push(d.join("technic/modpacks"));
        r.push(d.join(".ftba/instances"));
    }
    if let Some(d) = &local {
        r.push(d.join(".ftba/instances"));
    }
    if let Some(h) = &home {
        r.push(h.join(".local/share/PrismLauncher/instances"));
        r.push(h.join("curseforge/minecraft/Instances"));
        r.push(h.join("Documents/curseforge/minecraft/Instances"));
        r.push(h.join("ATLauncher/instances"));
        r.push(h.join(".technic/modpacks"));
        r.push(h.join(".ftba/instances"));
    }
    r.sort();
    r.dedup();
    r
}

/// Сборки других лаунчеров на этом компьютере.
pub fn find_all() -> Vec<Found> {
    let mut out = Vec::new();
    for root in roots() {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            if let Ok(d) = detect(&p) {
                let name = format!(
                    "{} ({} · {})",
                    d.pack.name,
                    d.pack.game_version,
                    d.pack.loader.display()
                );
                out.push(Found {
                    path: p,
                    launcher: d.launcher,
                    name,
                });
            }
        }
    }
    out.sort_by_key(|f| f.name.to_lowercase());
    out
}

/// Импорт сборки любого из этих лаунчеров: копия папки игры и память.
pub fn import(store: &InstanceStore, dir: &Path) -> Result<ImportResult> {
    let d = detect(dir)?;
    if d.launcher == Launcher::Prism {
        return crate::import::import_mmc(store, dir);
    }
    let p = &d.pack;
    if !p.loader.supports(&p.game_version) {
        return Err(Error::invalid(format!(
            "{} для Minecraft {} пока не поддерживается, такую сборку импортировать нельзя",
            p.loader.display(),
            p.game_version
        )));
    }
    let mut inst = store.create(&p.name, &p.game_version, p.loader, p.loader_version.clone())?;
    let id = inst.id.clone();
    let r = (|| -> Result<ImportResult> {
        let game_dir = store.game_dir(&id)?;
        std::fs::create_dir_all(&game_dir).at(&game_dir)?;
        let mut n = 0;
        for e in std::fs::read_dir(dir).at(dir)?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if SKIP.contains(&name.as_str()) {
                continue;
            }
            let (src, dst) = (e.path(), game_dir.join(&name));
            let ft = e.file_type().at(&src)?;
            if ft.is_dir() {
                n += crate::paths::copy_dir(&src, &dst)?;
            } else if ft.is_file() {
                std::fs::copy(&src, &dst).at(&dst)?;
                n += 1;
            }
        }
        if d.memory_mb.is_some() {
            inst.settings.max_memory_mb = d.memory_mb;
        }
        store.save(&inst)?;
        crate::import::mark_imported(&store.dir(&id)?, &game_dir)?;
        Ok(ImportResult {
            instance: inst.clone(),
            manual: Vec::new(),
            notes: vec![
                format!("Из {}", d.launcher.display()),
                format!("Скопировано файлов: {n} (оригинал не изменён)"),
            ],
        })
    })();
    crate::import::cleanup_on_error(store, &id, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("axel-launchers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn loader_strings() {
        assert_eq!(
            parse_loader_string("1.19.2-forge-43.2.8", "1.19.2"),
            Some((LoaderKind::Forge, Some("43.2.8".into())))
        );
        assert_eq!(
            parse_loader_string("fabric-loader-0.14.21-1.20.1", "1.20.1"),
            Some((LoaderKind::Fabric, Some("0.14.21".into())))
        );
        assert_eq!(
            parse_loader_string("neoforge-21.1.77", "1.21.1"),
            Some((LoaderKind::NeoForge, Some("21.1.77".into())))
        );
        assert_eq!(parse_loader_string("vanilla", "1.21"), None);
        assert_eq!(trim_game("1.20.1-47.2.0", "1.20.1"), "47.2.0");
        assert_eq!(trim_game("0.15.7-1.20.1", "1.20.1"), "0.15.7");
    }

    #[test]
    fn each_launcher_is_recognised() {
        let t = tmp("detect");
        let cf = t.join("cf");
        write(
            &cf,
            "minecraftinstance.json",
            r#"{"name":"All the Mods","gameVersion":"1.20.1","allocatedMemory":8192,
                "baseModLoader":{"name":"fabric-0.15.7-1.20.1","minecraftVersion":"1.20.1"}}"#,
        );
        let d = detect(&cf).unwrap();
        assert_eq!(d.launcher, Launcher::CurseForge);
        assert_eq!(d.pack.loader, LoaderKind::Fabric);
        assert_eq!(d.pack.loader_version.as_deref(), Some("0.15.7"));
        assert_eq!(d.memory_mb, Some(8192));

        let atl = t.join("atl");
        write(
            &atl,
            "instance.json",
            r#"{"id":"1.20.1","launcher":{"name":"Vanilla Plus",
                "loaderVersion":{"type":"Forge","version":"1.20.1-47.2.0"},"maximumMemory":4096}}"#,
        );
        let d = detect(&atl).unwrap();
        assert_eq!(d.launcher, Launcher::ATLauncher);
        assert_eq!(d.pack.name, "Vanilla Plus");
        assert_eq!(d.pack.loader, LoaderKind::Forge);
        assert_eq!(d.pack.loader_version.as_deref(), Some("47.2.0"));

        let ftb = t.join("ftb");
        write(
            &ftb,
            "instance.json",
            r#"{"name":"FTB Skies","mcVersion":"1.19.2","modLoader":"1.19.2-forge-43.2.8","memory":6144}"#,
        );
        let d = detect(&ftb).unwrap();
        assert_eq!(d.launcher, Launcher::Ftb);
        assert_eq!(d.pack.loader_version.as_deref(), Some("43.2.8"));
        assert_eq!(d.memory_mb, Some(6144));

        let tech = t.join("tekkit");
        write(
            &tech,
            "bin/version.json",
            r#"{"id":"1.12.2-forge1.12.2-14.23.5.2860",
                "libraries":[{"name":"net.minecraftforge:forge:1.12.2-14.23.5.2860"},{"name":"org.ow2.asm:asm:5.2"}]}"#,
        );
        let d = detect(&tech).unwrap();
        assert_eq!(d.launcher, Launcher::Technic);
        assert_eq!(d.pack.name, "tekkit");
        assert_eq!(d.pack.game_version, "1.12.2");
        assert_eq!(d.pack.loader, LoaderKind::Forge);
        assert_eq!(d.pack.loader_version.as_deref(), Some("14.23.5.2860"));

        assert!(detect(&t).is_err());
    }

    #[test]
    fn copy_skips_launcher_files_and_keeps_source() {
        let t = tmp("copy");
        let src = t.join("Pack");
        write(
            &src,
            "instance.json",
            r#"{"name":"Pack","mcVersion":"1.21.1","modLoader":"1.21.1-fabric-0.16.10"}"#,
        );
        write(&src, "mods/a.jar", "jar");
        write(&src, "config/a.toml", "x=1");
        write(&src, "logs/latest.log", "log");
        let store = InstanceStore::new(crate::paths::DataDir::new(t.join("data")));
        let r = import(&store, &src).unwrap();
        let game = store.game_dir(&r.instance.id).unwrap();
        assert!(game.join("mods/a.jar").is_file());
        assert!(game.join("config/a.toml").is_file());
        assert!(!game.join("instance.json").exists());
        assert!(!game.join("logs").exists());
        assert!(src.join("mods/a.jar").is_file());
        assert_eq!(r.instance.loader, LoaderKind::Fabric);
    }

    /// Злые данные из чужой папки: путь в названии, мусор в версиях и памяти,
    /// ссылка на чужие файлы — ничего из этого не выходит за папку сборки.
    #[test]
    fn hostile_instance_folder_stays_inside() {
        let t = tmp("hostile");
        let secret = t.join("secret");
        write(&secret, "passwords.txt", "top");
        let src = t.join("Evil");
        write(
            &src,
            "instance.json",
            r#"{"name":"../../../../etc/<script>alert(1)</script>","mcVersion":"1.21.1",
                "modLoader":"1.21.1-fabric-../../x","memory":999999999}"#,
        );
        let d = detect(&src).unwrap();
        assert_eq!(d.memory_mb, None, "память вне 512 МБ..256 ГБ отбрасывается");
        assert_eq!(d.pack.loader_version, None, "версия с путём отбрасывается");
        let store = InstanceStore::new(crate::paths::DataDir::new(t.join("data")));

        write(
            &src,
            "instance.json",
            r#"{"name":"../../../../etc/<b>x</b>","mcVersion":"1.21.1","modLoader":"1.21.1-fabric-0.16.10"}"#,
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink(&secret, src.join("config")).unwrap();
        let r = import(&store, &src).unwrap();
        let game = store.game_dir(&r.instance.id).unwrap();
        assert!(game.starts_with(t.join("data")));
        assert!(!r.instance.id.contains(".."));
        assert!(!game.join("config/passwords.txt").exists());
        assert!(!t.join("etc").exists());
        assert!(!t.join("data/etc").exists());
    }

    #[test]
    fn broken_and_empty_manifests_are_errors() {
        let t = tmp("broken");
        for (i, text) in ["", "{", "null", "[]", r#"{"name":5}"#, "\u{0}\u{0}"]
            .iter()
            .enumerate()
        {
            let d = t.join(format!("b{i}"));
            write(&d, "instance.json", text);
            assert!(detect(&d).is_err(), "{text:?}");
            write(&d, "minecraftinstance.json", text);
            assert!(detect(&d).is_err(), "{text:?}");
        }
        let d = t.join("jar");
        write(&d, "bin/modpack.jar", "not a zip");
        assert!(detect(&d).is_err());
    }
}
