//! История сборок: рецепт сборки после каждого изменения — версия игры и загрузчика, моды,
//! ресурспаки и шейдеры с источником и точной версией, настройки модов (config), options.txt и
//! параметры сборки. Хранится вечно, даже если сборку удалили: по рецепту её можно вернуть.
//! Файлы без источника (положенные вручную) и конфиги копируются в `history/blobs/<sha1>` —
//! одинаковые хранятся один раз. Решения владельца 26.11.2026, docs/plans/worlds-trash-history.md.
//!
//! Раскладка: `history/<id сборки>/<время>.json` — записи; `history/<id>/hashes.json` — кеш
//! SHA-1 по (путь, размер, время изменения), чтобы не перечитывать сотни мегабайт модов.

use crate::download::{Cancel, Expected, Task, Verify};
use crate::error::{Error, IoContext, Result};
use crate::instance::{Instance, InstanceStore};
use crate::mods::lock::{Layer, LockEntry, PackLock, Source};
use crate::paths::{DataDir, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Папки игры, файлы которых входят в рецепт.
const CONTENT_DIRS: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];
/// Конфиги крупнее этого не копируются (у некоторых модов в config лежат кеши).
const MAX_CONFIG: u64 = 1024 * 1024;

/// Откуда файл и как его скачать снова.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileSource {
    pub source: Source,
    pub project_id: String,
    pub version_id: Option<String>,
    pub version_number: Option<String>,
    pub title: Option<String>,
    #[serde(default = "user_layer")]
    pub layer: Layer,
}

fn user_layer() -> Layer {
    Layer::User
}

/// Мод, ресурспак или шейдер в рецепте.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeFile {
    /// Путь в папке игры через `/`, как есть (выключенный мод — с `.disabled`).
    pub path: String,
    pub sha1: String,
    pub size: u64,
    /// Есть источник — при возврате скачивается; нет — лежит копией в blobs.
    pub from: Option<FileSource>,
}

/// Рецепт сборки на момент времени.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recipe {
    pub at: u64,
    /// Параметры сборки (без времени последнего запуска и внешней папки игры).
    pub instance: Instance,
    pub files: Vec<RecipeFile>,
    /// Настройки: путь → SHA-1 (содержимое — в blobs).
    pub configs: BTreeMap<String, String>,
}

impl Recipe {
    /// Одинаковы ли рецепты, не считая времени записи.
    fn same_as(&self, other: &Recipe) -> bool {
        serde_json::to_value(&self.instance).ok() == serde_json::to_value(&other.instance).ok()
            && self.files == other.files
            && self.configs == other.configs
    }
}

/// Имя копии в blobs — только настоящий SHA-1 (40 шестнадцатеричных символов): файл истории
/// может быть испорчен, путь из него не должен выводить за пределы blobs.
fn is_sha1(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn root(data: &DataDir) -> PathBuf {
    data.root().join("history")
}

fn blobs(data: &DataDir) -> PathBuf {
    root(data).join("blobs")
}

fn dir_of(data: &DataDir, id: &str) -> Result<PathBuf> {
    crate::instance::validate_id(id)?;
    Ok(root(data).join(id))
}

/// Кеш SHA-1: путь → (размер, время изменения в наносекундах, sha1).
type HashCache = BTreeMap<String, (u64, u64, String)>;

fn sha1_cached(cache: &mut HashCache, key: &str, path: &Path) -> Result<(String, u64)> {
    let meta = std::fs::metadata(path).at(path)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        // Наносекунды: файл, переписанный в ту же секунду и того же размера, — тоже изменение.
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    if let Some((size, m, h)) = cache.get(key)
        && *size == meta.len()
        && *m == mtime
    {
        return Ok((h.clone(), *size));
    }
    // Потоком: ресурспак или шейдер на гигабайт не читаем в память целиком.
    let h = crate::download::hash_file::<sha1::Sha1>(path)?;
    cache.insert(key.to_string(), (meta.len(), mtime, h.clone()));
    Ok((h, meta.len()))
}

/// Положить файл в blobs (если такого содержимого ещё нет).
fn keep_blob(data: &DataDir, sha1: &str, path: &Path) -> Result<()> {
    let dest = blobs(data).join(sha1);
    if dest.is_file() {
        return Ok(());
    }
    // Копия потоком через временное имя: на APFS, btrfs и XFS это мгновенная копия без места
    // на диске, в остальных случаях обычная, но без чтения файла в память.
    let parent = dest.parent().unwrap_or(&dest);
    std::fs::create_dir_all(parent).at(parent)?;
    let tmp = crate::paths::unique_sibling(&dest, "tmp");
    std::fs::copy(path, &tmp).at(path)?;
    std::fs::rename(&tmp, &dest).at(&dest).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn walk_configs(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            walk_configs(&p, base, out);
        } else if ft.is_file() && e.metadata().is_ok_and(|m| m.len() <= MAX_CONFIG) {
            let rel = p
                .strip_prefix(base)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            out.push((rel, p));
        }
    }
}

/// Собрать рецепт сборки сейчас (и сложить нужные копии в blobs).
pub fn build(store: &InstanceStore, id: &str) -> Result<Recipe> {
    let data = store.data();
    let mut inst = store.get(id)?;
    inst.last_launch = None;
    let game = store.game_dir(id)?;
    let lock = PackLock::load(&store.dir(id)?).unwrap_or_default();
    let cache_path = dir_of(data, id)?.join("hashes.json");
    let mut cache: HashCache = std::fs::read_to_string(&cache_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();

    let mut files = Vec::new();
    for folder in CONTENT_DIRS {
        let Ok(rd) = std::fs::read_dir(game.join(folder)) else {
            continue;
        };
        let mut entries: Vec<_> = rd.flatten().filter(|e| e.path().is_file()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let rel = format!("{folder}/{}", e.file_name().to_string_lossy());
            let (sha1, size) = sha1_cached(&mut cache, &rel, &e.path())?;
            // Источник — из pack.lock (по пути без «.disabled» или по хэшу).
            let plain = rel.trim_end_matches(".disabled");
            let from = lock
                .files
                .iter()
                .find(|l| l.path == plain || l.path == rel || l.sha1.eq_ignore_ascii_case(&sha1))
                .filter(|l| matches!(l.source, Source::Modrinth | Source::CurseForge))
                .and_then(|l| {
                    Some(FileSource {
                        source: l.source,
                        project_id: l.project_id.clone()?,
                        version_id: l.version_id.clone(),
                        version_number: l.version_number.clone(),
                        title: l.title.clone(),
                        layer: l.layer,
                    })
                });
            if from.is_none() {
                keep_blob(data, &sha1, &e.path())?;
            }
            files.push(RecipeFile {
                path: rel,
                sha1,
                size,
                from,
            });
        }
    }

    let mut configs = BTreeMap::new();
    let mut cfg = Vec::new();
    walk_configs(&game.join("config"), &game, &mut cfg);
    if let Ok(rd) = std::fs::read_dir(&game) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("options") && name.ends_with(".txt") && e.path().is_file() {
                cfg.push((name, e.path()));
            }
        }
    }
    for (rel, path) in cfg {
        let (sha1, _) = sha1_cached(&mut cache, &rel, &path)?;
        keep_blob(data, &sha1, &path)?;
        configs.insert(rel, sha1);
    }
    let _ = write_atomic(
        &cache_path,
        serde_json::to_string(&cache).unwrap_or_default().as_bytes(),
    );
    Ok(Recipe {
        at: crate::instance::now(),
        instance: inst,
        files,
        configs,
    })
}

/// Записи истории сборки (время), старые первыми.
pub fn entries(data: &DataDir, id: &str) -> Vec<u64> {
    let Ok(dir) = dir_of(data, id) else {
        return Vec::new();
    };
    let mut out: Vec<u64> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .strip_suffix(".json")?
                        .parse()
                        .ok()
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_unstable();
    out
}

pub fn read(data: &DataDir, id: &str, at: u64) -> Result<Recipe> {
    let path = dir_of(data, id)?.join(format!("{at}.json"));
    serde_json::from_str(&std::fs::read_to_string(&path).at(&path)?)
        .map_err(|e| Error::parse("запись истории", e))
}

/// Записать рецепт, если сборка изменилась с прошлой записи. `Some(время)` — новая запись.
pub fn record(store: &InstanceStore, id: &str) -> Result<Option<u64>> {
    let data = store.data();
    let recipe = build(store, id)?;
    if let Some(last) = entries(data, id).last()
        && let Ok(prev) = read(data, id, *last)
        && prev.same_as(&recipe)
    {
        return Ok(None);
    }
    let mut at = recipe.at;
    // Две записи в одну секунду — вторая на секунду позже.
    while dir_of(data, id)?.join(format!("{at}.json")).exists() {
        at += 1;
    }
    let recipe = Recipe { at, ..recipe };
    let path = dir_of(data, id)?.join(format!("{at}.json"));
    write_atomic(
        &path,
        serde_json::to_string_pretty(&recipe)
            .map_err(|e| Error::parse("запись истории", e))?
            .as_bytes(),
    )?;
    Ok(Some(at))
}

// ── Что изменилось ──────────────────────────────────────────────────────────────────────

/// Одно изменение между соседними записями — для карты истории.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// Сборка появилась в истории (первая запись).
    Created {
        files: usize,
    },
    Added {
        folder: String,
        title: String,
        version: Option<String>,
    },
    Removed {
        folder: String,
        title: String,
    },
    Updated {
        folder: String,
        title: String,
        from: Option<String>,
        to: Option<String>,
    },
    Enabled {
        title: String,
    },
    Disabled {
        title: String,
    },
    Configs {
        changed: usize,
    },
    Game {
        from: String,
        to: String,
    },
    Loader {
        from: String,
        to: String,
    },
    Renamed {
        from: String,
        to: String,
    },
    Settings,
}

/// Чем файл узнаётся между записями: проект источника или имя без «.disabled».
fn identity(f: &RecipeFile) -> String {
    let folder = f.path.split('/').next().unwrap_or("");
    match &f.from {
        Some(s) => format!("{folder}/{}", s.project_id),
        None => f.path.trim_end_matches(".disabled").to_string(),
    }
}

fn title(f: &RecipeFile) -> String {
    f.from
        .as_ref()
        .and_then(|s| s.title.clone())
        .unwrap_or_else(|| {
            f.path
                .rsplit('/')
                .next()
                .unwrap_or(&f.path)
                .trim_end_matches(".disabled")
                .to_string()
        })
}

fn version_of(f: &RecipeFile) -> Option<String> {
    f.from.as_ref().and_then(|s| s.version_number.clone())
}

fn folder_of(f: &RecipeFile) -> String {
    f.path.split('/').next().unwrap_or("").to_string()
}

pub fn diff(prev: Option<&Recipe>, cur: &Recipe) -> Vec<Change> {
    let Some(prev) = prev else {
        return vec![Change::Created {
            files: cur.files.len(),
        }];
    };
    let mut out = Vec::new();
    let (a, b) = (&prev.instance, &cur.instance);
    if a.name != b.name {
        out.push(Change::Renamed {
            from: a.name.clone(),
            to: b.name.clone(),
        });
    }
    if a.game_version != b.game_version {
        out.push(Change::Game {
            from: a.game_version.clone(),
            to: b.game_version.clone(),
        });
    }
    let loader = |i: &Instance| {
        format!(
            "{:?} {}",
            i.loader,
            i.loader_version.clone().unwrap_or_default()
        )
    };
    if a.loader != b.loader || a.loader_version != b.loader_version {
        out.push(Change::Loader {
            from: loader(a).trim().to_string(),
            to: loader(b).trim().to_string(),
        });
    }
    let old: BTreeMap<String, &RecipeFile> = prev.files.iter().map(|f| (identity(f), f)).collect();
    let new: BTreeMap<String, &RecipeFile> = cur.files.iter().map(|f| (identity(f), f)).collect();
    for (k, f) in &new {
        match old.get(k) {
            None => out.push(Change::Added {
                folder: folder_of(f),
                title: title(f),
                version: version_of(f),
            }),
            Some(o) => {
                if o.sha1 != f.sha1 {
                    out.push(Change::Updated {
                        folder: folder_of(f),
                        title: title(f),
                        from: version_of(o),
                        to: version_of(f),
                    });
                } else if o.path.ends_with(".disabled") != f.path.ends_with(".disabled") {
                    out.push(if f.path.ends_with(".disabled") {
                        Change::Disabled { title: title(f) }
                    } else {
                        Change::Enabled { title: title(f) }
                    });
                }
            }
        }
    }
    for (k, f) in &old {
        if !new.contains_key(k) {
            out.push(Change::Removed {
                folder: folder_of(f),
                title: title(f),
            });
        }
    }
    let changed = prev
        .configs
        .iter()
        .filter(|(p, h)| cur.configs.get(*p) != Some(*h))
        .count()
        + cur
            .configs
            .keys()
            .filter(|p| !prev.configs.contains_key(*p))
            .count();
    if changed > 0 {
        out.push(Change::Configs { changed });
    }
    // Прочие параметры сборки (память, Java, вход, заметка…).
    let rest = |i: &Instance| {
        let mut i = i.clone();
        i.name = String::new();
        i.game_version = String::new();
        i.loader_version = None;
        serde_json::to_value(i).ok()
    };
    if a.loader == b.loader && rest(a) != rest(b) {
        out.push(Change::Settings);
    }
    out
}

/// Запись истории для карты: время и что изменилось по сравнению с предыдущей.
#[derive(Debug, Clone, Serialize)]
pub struct Point {
    pub at: u64,
    pub changes: Vec<Change>,
    pub mods: usize,
    /// Отметка о падении игры: тогда `changes` — что изменилось до следующего удачного запуска.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crash: Option<Crash>,
}

/// Падение игры на карте истории (1.2.0).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Crash {
    /// Причина из разбора краша.
    pub title: String,
    /// Сколько раз подряд падала до удачного запуска.
    pub count: usize,
    /// Когда игра снова запустилась без падения; `None` — ещё не запускалась удачно.
    pub fixed_at: Option<u64>,
}

/// Вся история сборки для карты: изменения и падения игры по времени.
pub fn timeline(data: &DataDir, id: &str) -> Vec<Point> {
    let mut prev: Option<Recipe> = None;
    let mut out = Vec::new();
    let mut recipes: Vec<(u64, Recipe)> = Vec::new();
    for at in entries(data, id) {
        let Ok(r) = read(data, id, at) else { continue };
        out.push(Point {
            at,
            changes: diff(prev.as_ref(), &r),
            mods: mods_in(&r),
            crash: None,
        });
        prev = Some(r.clone());
        recipes.push((at, r));
    }
    out.extend(crash_points(&sessions(data, id), &recipes));
    out.sort_by_key(|p| p.at);
    out
}

fn mods_in(r: &Recipe) -> usize {
    r.files
        .iter()
        .filter(|f| f.path.starts_with("mods/"))
        .count()
}

/// Сборка какой была в момент `at`: последняя запись не позже.
fn recipe_at(recipes: &[(u64, Recipe)], at: u64) -> Option<&Recipe> {
    recipes.iter().rev().find(|(t, _)| *t <= at).map(|(_, r)| r)
}

/// Падения подряд — одна отметка; «что помогло» — изменения до следующего удачного запуска.
fn crash_points(sessions: &[Session], recipes: &[(u64, Recipe)]) -> Vec<Point> {
    use crate::instance::LaunchOutcome;
    let mut out = Vec::new();
    let mut i = 0;
    while i < sessions.len() {
        if sessions[i].outcome != LaunchOutcome::Crashed {
            i += 1;
            continue;
        }
        let first = &sessions[i];
        let mut j = i;
        while j + 1 < sessions.len() && sessions[j + 1].outcome != LaunchOutcome::Success {
            j += 1;
        }
        let count = sessions[i..=j]
            .iter()
            .filter(|s| s.outcome == LaunchOutcome::Crashed)
            .count();
        let fixed = sessions.get(j + 1).map(|s| s.at);
        let at_crash = recipe_at(recipes, sessions[j].at);
        let changes = match (fixed, at_crash) {
            (Some(ok), Some(before)) => match recipe_at(recipes, ok) {
                Some(after) if after.at != before.at => diff(Some(before), after),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        out.push(Point {
            at: first.at,
            changes,
            mods: at_crash.map(mods_in).unwrap_or(0),
            crash: Some(Crash {
                title: first
                    .message
                    .clone()
                    .unwrap_or_else(|| "игра завершилась аварийно".into()),
                count,
                fixed_at: fixed,
            }),
        });
        i = j + 1;
    }
    out
}

/// Что отличается между двумя любыми записями истории (`a` — раньше, `b` — позже).
pub fn compare(data: &DataDir, id: &str, a: u64, b: u64) -> Result<Vec<Change>> {
    let (a, b) = (a.min(b), a.max(b));
    let older = read(data, id, a)?;
    let newer = read(data, id, b)?;
    let mut out = diff(Some(&older), &newer);
    // Сравнение не «появление сборки», а разница: у одинаковых записей её просто нет.
    out.retain(|c| !matches!(c, Change::Created { .. }));
    Ok(out)
}

// ── Игровые сессии (1.2.0): статистика и падения ──────────────────────────────────────────
//
// `history/<id>/sessions.jsonl` — по строке на запуск, хранится вечно, как и история (журнал
// запусков в папке сборки держит только 20 последних — для логов).

/// Один запуск игры.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub at: u64,
    pub secs: u64,
    pub outcome: crate::instance::LaunchOutcome,
    /// Причина падения или ошибки запуска.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Название мира, в который играли (по времени последней игры в `level.dat`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
}

const SESSIONS: &str = "sessions.jsonl";

/// Сессии сборки, старые первыми.
pub fn sessions(data: &DataDir, id: &str) -> Vec<Session> {
    let Ok(dir) = dir_of(data, id) else {
        return Vec::new();
    };
    std::fs::read_to_string(dir.join(SESSIONS))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Дописать сессию. Первая запись переносит запуски из журнала сборки, чтобы статистика
/// не начиналась с нуля у тех, кто играл до 1.2.0.
pub fn record_session(store: &InstanceStore, id: &str, s: &Session) -> Result<()> {
    use std::io::Write;
    let dir = dir_of(store.data(), id)?;
    std::fs::create_dir_all(&dir).at(&dir)?;
    let path = dir.join(SESSIONS);
    let mut lines = String::new();
    if !path.exists() {
        let mut old = store.launches(id).unwrap_or_default();
        old.reverse();
        for l in old.into_iter().filter(|l| l.at != s.at) {
            let past = Session {
                at: l.at,
                secs: l.duration_secs,
                outcome: l.outcome,
                message: l.message,
                world: None,
            };
            lines.push_str(&serde_json::to_string(&past).unwrap_or_default());
            lines.push('\n');
        }
    }
    lines.push_str(&serde_json::to_string(s).map_err(|e| Error::invalid(e.to_string()))?);
    lines.push('\n');
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .at(&path)?;
    f.write_all(lines.as_bytes()).at(&path)
}

/// Статистика сборки.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stats {
    /// Сыграно всего, секунды.
    pub secs: u64,
    pub sessions: usize,
    pub crashes: usize,
    pub first_at: Option<u64>,
    pub last_at: Option<u64>,
    /// Миры по времени игры, больше первыми: (название, секунды).
    pub worlds: Vec<(String, u64)>,
}

pub fn stats(data: &DataDir, id: &str) -> Stats {
    use crate::instance::LaunchOutcome;
    let all = sessions(data, id);
    let mut worlds: BTreeMap<String, u64> = BTreeMap::new();
    let mut st = Stats::default();
    for s in &all {
        if s.outcome == LaunchOutcome::FailedToStart {
            continue;
        }
        st.secs += s.secs;
        st.sessions += 1;
        if s.outcome == LaunchOutcome::Crashed {
            st.crashes += 1;
        }
        st.first_at = Some(st.first_at.map_or(s.at, |f| f.min(s.at)));
        st.last_at = Some(st.last_at.map_or(s.at, |l| l.max(s.at)));
        if let Some(w) = &s.world {
            *worlds.entry(w.clone()).or_default() += s.secs;
        }
    }
    st.worlds = worlds.into_iter().collect();
    st.worlds.sort_by_key(|w| std::cmp::Reverse(w.1));
    st
}

/// Сборка в истории — для фильтра «История» на вкладке «Сборки».
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub game_version: String,
    pub loader: crate::loader::LoaderKind,
    pub entries: usize,
    pub last_at: u64,
    /// Сборка есть сейчас (не удалена).
    pub alive: bool,
}

pub fn items(store: &InstanceStore) -> Vec<Item> {
    let data = store.data();
    let Ok(rd) = std::fs::read_dir(root(data)) else {
        return Vec::new();
    };
    let mut out: Vec<Item> = rd
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            if id == "blobs" {
                return None;
            }
            let list = entries(data, &id);
            let last = *list.last()?;
            let r = read(data, &id, last).ok()?;
            Some(Item {
                alive: store.get(&id).is_ok(),
                name: r.instance.name,
                game_version: r.instance.game_version,
                loader: r.instance.loader,
                entries: list.len(),
                last_at: last,
                id,
            })
        })
        .collect();
    out.sort_by_key(|i| (i.alive, std::cmp::Reverse(i.last_at)));
    out
}

/// Статистика всех сборок, где играли, — и живых, и удалённых: (id, название, статистика).
pub fn stats_all(store: &InstanceStore) -> Vec<(String, String, Stats)> {
    let data = store.data();
    let Ok(rd) = std::fs::read_dir(root(data)) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String, Stats)> = rd
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            let st = stats(data, &id);
            if st.sessions == 0 {
                return None;
            }
            let name = store.get(&id).map(|i| i.name).ok().or_else(|| {
                let last = *entries(data, &id).last()?;
                read(data, &id, last).ok().map(|r| r.instance.name)
            })?;
            Some((id, name, st))
        })
        .collect();
    out.sort_by_key(|o| std::cmp::Reverse(o.2.secs));
    out
}

// ── Возврат ─────────────────────────────────────────────────────────────────────────────

/// Итог возврата: новая сборка и чего вернуть не удалось.
#[derive(Debug, Clone, Serialize)]
pub struct Restored {
    pub instance: Instance,
    /// Названия файлов, которых больше нет у источника и нет копии.
    pub missing: Vec<String>,
}

/// Откуда скачать файл рецепта.
pub(crate) async fn url_for(f: &FileSource, sha1: &str) -> Option<String> {
    let version = f.version_id.as_deref()?;
    match f.source {
        Source::Modrinth => {
            let v = crate::catalog::version(version).await.ok()?;
            v.files
                .iter()
                .find(|x| {
                    x.hashes
                        .get("sha1")
                        .is_some_and(|h| h.eq_ignore_ascii_case(sha1))
                })
                .or_else(|| v.primary_file())
                .map(|x| x.url.clone())
        }
        Source::CurseForge => {
            let file =
                crate::curseforge::file_by_id(f.project_id.parse().ok()?, version.parse().ok()?)
                    .await
                    .ok()?;
            file.download_url
        }
        _ => None,
    }
}

/// Запись pack.lock для файла рецепта, скачанного с источника.
pub(crate) fn lock_entry(f: &RecipeFile, src: &FileSource) -> LockEntry {
    LockEntry {
        path: f.path.trim_end_matches(".disabled").to_string(),
        sha1: f.sha1.clone(),
        sha512: None,
        source: src.source,
        project_id: Some(src.project_id.clone()),
        version_id: src.version_id.clone(),
        version_number: src.version_number.clone(),
        title: src.title.clone(),
        layer: src.layer,
        installed_at: crate::instance::now(),
        pinned: false,
    }
}

/// Вернуть сборку из записи истории. Удалённая сборка возвращается под прежним id (и снова
/// видит свои миры); живая — копией «Название (дата)», текущая не трогается.
pub async fn restore(
    store: &InstanceStore,
    id: &str,
    at: u64,
    cancel: &Cancel,
) -> Result<Restored> {
    let data = store.data();
    let recipe = read(data, id, at)?;
    let mut inst = recipe.instance.clone();
    inst.last_launch = None;
    inst.external_game_dir = None;
    inst.archived = false;
    if data.instances().join(id).exists() {
        let fresh = store.create(
            &format!("{} ({})", inst.name, crate::instance::date_label(at)),
            &inst.game_version,
            inst.loader,
            inst.loader_version.clone(),
        )?;
        inst.id = fresh.id;
        inst.name = fresh.name;
        inst.created_at = fresh.created_at;
    } else {
        std::fs::create_dir_all(data.instances().join(id).join("game"))
            .at(data.instances().join(id))?;
        inst.id = id.to_string();
    }
    store.save(&inst)?;
    let game = store.game_dir(&inst.id)?;
    crate::worlds::ensure_store(data, &inst.id, &game, false, &inst.name);

    let mut tasks = Vec::new();
    let mut lock = PackLock::default();
    let mut missing = Vec::new();
    for f in &recipe.files {
        let dest = crate::paths::safe_join(&game, &f.path)
            .ok_or_else(|| Error::invalid(format!("Недопустимый путь в истории: {}", f.path)))?;
        if !is_sha1(&f.sha1) {
            missing.push(title(f));
            continue;
        }
        let blob = blobs(data).join(&f.sha1);
        if blob.is_file() {
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p).at(p)?;
            }
            std::fs::copy(&blob, &dest).at(&dest)?;
            continue;
        }
        let Some(src) = &f.from else {
            missing.push(title(f));
            continue;
        };
        match url_for(src, &f.sha1).await {
            Some(url) => {
                tasks.push(Task {
                    url,
                    dest,
                    expected: Expected::Sha1(f.sha1.clone()),
                    size: Some(f.size),
                });
                lock.upsert(lock_entry(f, src));
            }
            None => missing.push(title(f)),
        }
    }
    crate::filestore::download(data, tasks, 8, Verify::Quick, None, cancel).await?;
    lock.save(&store.dir(&inst.id)?)?;
    for (rel, sha1) in &recipe.configs {
        if !is_sha1(sha1) {
            continue;
        }
        let blob = blobs(data).join(sha1);
        let Some(dest) = crate::paths::safe_join(&game, rel) else {
            continue;
        };
        if blob.is_file() {
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p).at(p)?;
            }
            std::fs::copy(&blob, &dest).at(&dest)?;
        }
    }
    let _ = record(store, &inst.id);
    Ok(Restored {
        instance: store.get(&inst.id)?,
        missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::LoaderKind;

    fn tmp_store(tag: &str) -> InstanceStore {
        let root = std::env::temp_dir().join(format!("axel-hist-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        InstanceStore::new(DataDir::open(&root).unwrap())
    }

    fn put(store: &InstanceStore, id: &str, rel: &str, body: &[u8]) {
        let p = store.game_dir(id).unwrap().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn session(at: u64, outcome: crate::instance::LaunchOutcome, world: Option<&str>) -> Session {
        Session {
            at,
            secs: 600,
            outcome,
            message: Some("Мод X сломал мир".into()),
            world: world.map(str::to_string),
        }
    }

    #[test]
    fn crashes_show_what_helped_and_stats_count_time() {
        use crate::instance::LaunchOutcome::*;
        let store = tmp_store("crash");
        let a = store
            .create("Падает", "26.3", LoaderKind::Fabric, Some("0.19".into()))
            .unwrap();
        put(&store, &a.id, "mods/bad.jar", b"bad");
        let mut before = build(&store, &a.id).unwrap();
        before.at = 100;
        std::fs::remove_file(store.game_dir(&a.id).unwrap().join("mods/bad.jar")).unwrap();
        let mut after = build(&store, &a.id).unwrap();
        after.at = 300;
        let recipes = vec![(100, before), (300, after)];
        let sessions = vec![
            session(150, Crashed, None),
            session(200, Crashed, None),
            session(400, Success, Some("База")),
            session(500, Crashed, None),
        ];
        let pts = crash_points(&sessions, &recipes);
        assert_eq!(pts.len(), 2, "два падения подряд — одна отметка");
        let c = pts[0].crash.as_ref().unwrap();
        assert_eq!((c.count, c.fixed_at), (2, Some(400)));
        assert!(
            pts[0]
                .changes
                .iter()
                .any(|ch| matches!(ch, Change::Removed { title, .. } if title == "bad.jar")),
            "помогло — убрать bad.jar: {:?}",
            pts[0].changes
        );
        assert_eq!(pts[1].crash.as_ref().unwrap().fixed_at, None);

        for s in &sessions {
            record_session(&store, &a.id, s).unwrap();
        }
        let st = stats(store.data(), &a.id);
        assert_eq!((st.sessions, st.crashes, st.secs), (4, 3, 2400));
        assert_eq!(st.worlds, vec![("База".to_string(), 600)]);
        assert_eq!((st.first_at, st.last_at), (Some(150), Some(500)));
        let _ = std::fs::remove_dir_all(store.data().root());
    }

    #[test]
    fn any_two_entries_compare() {
        let store = tmp_store("cmp");
        let a = store
            .create("Сравнение", "26.3", LoaderKind::Fabric, Some("0.19".into()))
            .unwrap();
        put(&store, &a.id, "mods/one.jar", b"1");
        let t1 = record(&store, &a.id).unwrap().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        put(&store, &a.id, "mods/two.jar", b"2");
        let t2 = record(&store, &a.id).unwrap().unwrap();
        let ch = compare(store.data(), &a.id, t2, t1).unwrap();
        assert!(
            ch.iter()
                .any(|c| matches!(c, Change::Added { title, .. } if title == "two.jar")),
            "{ch:?}"
        );
        assert!(compare(store.data(), &a.id, t1, t1).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(store.data().root());
    }

    #[test]
    fn records_only_real_changes_and_explains_them() {
        let store = tmp_store("rec");
        let a = store
            .create("Моды", "26.3", LoaderKind::Fabric, Some("0.19".into()))
            .unwrap();
        put(&store, &a.id, "mods/own.jar", b"jar-1");
        put(&store, &a.id, "config/x.toml", b"a = 1");
        assert!(record(&store, &a.id).unwrap().is_some());
        assert!(
            record(&store, &a.id).unwrap().is_none(),
            "без изменений — без записи"
        );
        put(&store, &a.id, "mods/own.jar", b"jar-2");
        put(&store, &a.id, "mods/extra.jar", b"jar-3");
        put(&store, &a.id, "config/x.toml", b"a = 2");
        assert!(record(&store, &a.id).unwrap().is_some());
        let t = timeline(store.data(), &a.id);
        assert_eq!(t.len(), 2);
        assert!(matches!(t[0].changes[0], Change::Created { files: 1 }));
        let ch = &t[1].changes;
        assert!(
            ch.iter()
                .any(|c| matches!(c, Change::Added { title, .. } if title == "extra.jar")),
            "{ch:?}"
        );
        assert!(
            ch.iter()
                .any(|c| matches!(c, Change::Updated { title, .. } if title == "own.jar")),
            "{ch:?}"
        );
        assert!(ch.contains(&Change::Configs { changed: 1 }), "{ch:?}");
        let _ = std::fs::remove_dir_all(store.data().root());
    }

    #[tokio::test]
    async fn deleted_build_comes_back_with_files_and_worlds() {
        let store = tmp_store("back");
        let a = store
            .create("Своя", "26.3", LoaderKind::Fabric, Some("0.19".into()))
            .unwrap();
        put(&store, &a.id, "mods/own.jar", b"jar");
        put(&store, &a.id, "mods/off.jar.disabled", b"off");
        put(&store, &a.id, "options.txt", b"fov:80");
        put(&store, &a.id, "saves/W/level.dat", b"lvl");
        let at = record(&store, &a.id).unwrap().unwrap();
        store.trash(&a.id).unwrap();
        // Корзину очистили — сборки на диске нет совсем.
        let key = crate::trash::list(&store)[0].key.clone();
        crate::trash::delete_forever(&store, &key).unwrap();
        assert!(!items(&store)[0].alive);
        let r = restore(&store, &a.id, at, &Cancel::new()).await.unwrap();
        assert_eq!(r.instance.id, a.id, "прежний id — миры снова свои");
        assert!(r.missing.is_empty());
        let game = store.game_dir(&a.id).unwrap();
        assert_eq!(std::fs::read(game.join("mods/own.jar")).unwrap(), b"jar");
        assert!(
            game.join("mods/off.jar.disabled").is_file(),
            "выключенный мод остался выключенным"
        );
        assert_eq!(
            std::fs::read_to_string(game.join("options.txt")).unwrap(),
            "fov:80"
        );
        assert!(game.join("saves/W/level.dat").is_file(), "миры на месте");
        // Живую сборку возвращаем копией, текущую не трогаем.
        let copy = restore(&store, &a.id, at, &Cancel::new()).await.unwrap();
        assert_ne!(copy.instance.id, a.id);
        let _ = std::fs::remove_dir_all(store.data().root());
    }
}
