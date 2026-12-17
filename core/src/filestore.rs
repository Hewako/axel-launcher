//! Общее хранилище файлов сборок (1.1.0): моды, ресурспаки и шейдеры лежат на диске один раз,
//! в `<данные>/files/<2 знака>/<sha1>`, а в папках сборок — жёсткие ссылки на них. Две сборки с
//! одним Sodium занимают место одного файла, а уже скачанный файл не качается второй раз.
//!
//! Жёсткая ссылка — тот же файл под вторым именем: удалить его из хранилища безопасно, копия в
//! сборке останется (поэтому чистка хранилища ничего не может сломать). Где ссылки не работают
//! (другой диск, FAT/exFAT), файл просто остаётся обычной копией, как раньше.

use crate::download::{self, Cancel, Expected, ProgressFn, Summary, Task, Verify};
use crate::error::{IoContext, Result};
use crate::instance::InstanceStore;
use crate::paths::DataDir;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Папки сборки, файлы которых идут в хранилище.
pub const SHARED_DIRS: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];

pub fn dir(data: &DataDir) -> PathBuf {
    data.root().join("files")
}

fn is_sha1(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Путь файла в хранилище; `None` — строка не похожа на SHA-1 (в путь её не подставляем).
pub fn path_of(data: &DataDir, sha1: &str) -> Option<PathBuf> {
    let h = sha1.to_ascii_lowercase();
    is_sha1(&h).then(|| dir(data).join(&h[..2]).join(&h))
}

/// Один ли это файл на диске (две жёсткие ссылки). На Windows узнать нельзя без лишней
/// зависимости — считаем, что разные, и просто ставим ссылку заново (это дёшево).
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino();
        }
    }
    let _ = (a, b);
    false
}

/// Заменить `dest` жёсткой ссылкой на `src` без окна, когда файла нет: ссылка рядом, потом
/// переименование поверх.
fn link_into(src: &Path, dest: &Path) -> std::io::Result<()> {
    let tmp = crate::paths::unique_sibling(dest, "link");
    std::fs::hard_link(src, &tmp)?;
    std::fs::rename(&tmp, dest).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Положить файл сборки в хранилище и сделать его ссылкой на хранилище. `sha1` — уже
/// проверенный хэш содержимого `path`. `Ok(true)` — файл теперь общий.
pub fn adopt(data: &DataDir, path: &Path, sha1: &str) -> Result<bool> {
    let Some(stored) = path_of(data, sha1) else {
        return Ok(false);
    };
    if !path.is_file() {
        return Ok(false);
    }
    if stored.is_file() {
        if same_file(path, &stored) {
            return Ok(true);
        }
        // Файл в хранилище мог испортиться (сбой диска, запись через другую ссылку): тогда
        // проверенный файл сборки заменяет его, а не наоборот.
        if !stored_ok(&stored, sha1) {
            let _ = std::fs::remove_file(&stored);
            return Ok(std::fs::hard_link(path, &stored).is_ok());
        }
        return Ok(link_into(&stored, path).is_ok());
    }
    let parent = stored.parent().expect("в хранилище у файла есть папка");
    std::fs::create_dir_all(parent).at(parent)?;
    // Файла в хранилище ещё нет: сам файл сборки становится им (вторым именем), без копии.
    Ok(std::fs::hard_link(path, &stored).is_ok())
}

/// Содержимое файла хранилища совпадает с его именем (SHA-1).
fn stored_ok(stored: &Path, sha1: &str) -> bool {
    crate::download::hash_file::<sha1::Sha1>(stored).is_ok_and(|h| h.eq_ignore_ascii_case(sha1))
}

/// Задания, файлы которых уже есть в хранилище, ставятся ссылкой сразу; остальные — качать.
/// При полной проверке файл хранилища сверяется по хэшу, испорченный удаляется и качается заново.
fn take_from_store(data: &DataDir, tasks: Vec<Task>, verify: Verify) -> Vec<Task> {
    tasks
        .into_iter()
        .filter(|t| {
            let Expected::Sha1(h) = &t.expected else {
                return true;
            };
            let Some(stored) = path_of(data, h).filter(|p| p.is_file()) else {
                return true;
            };
            if t.dest.is_file() {
                return true; // на месте свой файл — его проверит обычная загрузка
            }
            if verify == Verify::Full && !stored_ok(&stored, h) {
                let _ = std::fs::remove_file(&stored);
                return true;
            }
            if let Some(p) = t.dest.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            link_into(&stored, &t.dest).is_err()
        })
        .collect()
}

/// Скачать файлы сборки через хранилище: что уже есть — ссылкой, скачанное — в хранилище.
pub async fn download(
    data: &DataDir,
    tasks: Vec<Task>,
    concurrency: usize,
    verify: Verify,
    on_progress: Option<ProgressFn>,
    cancel: &Cancel,
) -> Result<Summary> {
    let shared: Vec<(PathBuf, String)> = tasks
        .iter()
        .filter_map(|t| match &t.expected {
            Expected::Sha1(h) => Some((t.dest.clone(), h.clone())),
            _ => None,
        })
        .collect();
    let rest = take_from_store(data, tasks, verify);
    let summary = download::download_all(rest, concurrency, verify, on_progress, cancel).await?;
    for (p, h) in shared {
        let _ = adopt(data, &p, &h);
    }
    Ok(summary)
}

/// Перевести сборку на хранилище (старые сборки, импорт без загрузок): каждый мод, ресурспак и
/// шейдер — в хранилище, в сборке — ссылка. Возвращает, сколько файлов теперь общие.
pub fn adopt_instance(store: &InstanceStore, id: &str) -> Result<usize> {
    let data = store.data();
    let game = store.game_dir(id)?;
    let recipe = crate::history::build(store, id)?;
    let mut n = 0;
    for f in recipe.files {
        let shared = SHARED_DIRS
            .iter()
            .any(|d| f.path.starts_with(&format!("{d}/")));
        if shared && adopt(data, &game.join(&f.path), &f.sha1)? {
            n += 1;
        }
    }
    Ok(n)
}

/// Перевести все сборки один раз (метка `files/.adopted-v1`), в фоне при запуске лаунчера.
pub fn adopt_all_once(store: &InstanceStore) {
    let mark = dir(store.data()).join(".adopted-v1");
    if mark.exists() {
        return;
    }
    let Ok((list, _)) = store.list() else { return };
    for inst in list.iter().filter(|i| i.external_game_dir.is_none()) {
        let _ = adopt_instance(store, &inst.id);
    }
    let _ = std::fs::create_dir_all(dir(store.data()));
    let _ = std::fs::write(mark, b"");
}

/// Убрать из хранилища файлы, которых нет ни в одной сборке. Безопасно: копия в сборке, корзине
/// или где угодно ещё — отдельное имя того же файла и остаётся. Возвращает освобождённые байты.
pub fn gc(store: &InstanceStore) -> Result<u64> {
    let mut used: HashSet<String> = HashSet::new();
    let (list, _) = store.list()?;
    for inst in &list {
        if let Ok(r) = crate::history::build(store, &inst.id) {
            used.extend(r.files.into_iter().map(|f| f.sha1.to_ascii_lowercase()));
        }
    }
    let mut freed = 0;
    let root = dir(store.data());
    let Ok(shards) = std::fs::read_dir(&root) else {
        return Ok(0);
    };
    for shard in shards.flatten().filter(|e| e.path().is_dir()) {
        for f in std::fs::read_dir(shard.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = f.file_name().to_string_lossy().to_ascii_lowercase();
            if is_sha1(&name) && !used.contains(&name) {
                let size = f.metadata().map(|m| m.len()).unwrap_or(0);
                if std::fs::remove_file(f.path()).is_ok() {
                    freed += size;
                }
            }
        }
    }
    Ok(freed)
}

/// Сколько места сберегло хранилище: сумма размеров файлов во всех сборках минус то, что
/// лежит на диске один раз (по SHA-1).
pub fn saved_bytes(store: &InstanceStore) -> u64 {
    let Ok((list, _)) = store.list() else {
        return 0;
    };
    let mut total = 0u64;
    let mut unique: std::collections::HashMap<String, u64> = Default::default();
    for inst in &list {
        let Ok(r) = crate::history::build(store, &inst.id) else {
            continue;
        };
        for f in r.files {
            if SHARED_DIRS
                .iter()
                .any(|d| f.path.starts_with(&format!("{d}/")))
            {
                total += f.size;
                unique.insert(f.sha1, f.size);
            }
        }
    }
    total.saturating_sub(unique.values().sum())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::LoaderKind;

    fn store(tag: &str) -> (InstanceStore, PathBuf) {
        let root = std::env::temp_dir().join(format!("axel-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        (InstanceStore::new(DataDir::open(&root).unwrap()), root)
    }

    fn sha1(bytes: &[u8]) -> String {
        use sha1::{Digest, Sha1};
        hex::encode(Sha1::digest(bytes))
    }

    #[test]
    fn spoiled_store_file_is_replaced_not_spread() {
        let (st, root) = store("spoiled");
        let body = b"good-mod".repeat(100);
        let h = sha1(&body);
        let stored = path_of(st.data(), &h).unwrap();
        std::fs::create_dir_all(stored.parent().unwrap()).unwrap();
        std::fs::write(&stored, b"broken").unwrap();
        let mine = root.join("mine.jar");
        std::fs::write(&mine, &body).unwrap();
        assert!(adopt(st.data(), &mine, &h).unwrap());
        assert_eq!(std::fs::read(&mine).unwrap(), body, "файл сборки цел");
        assert_eq!(
            std::fs::read(&stored).unwrap(),
            body,
            "хранилище исправлено"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn two_builds_share_one_file_and_gc_keeps_copies_safe() {
        let (st, root) = store("share");
        let a = st.create("A", "1.20.1", LoaderKind::Vanilla, None).unwrap();
        let b = st.create("B", "1.20.1", LoaderKind::Vanilla, None).unwrap();
        let body = b"sodium-jar-bytes".repeat(1000);
        for id in [&a.id, &b.id] {
            let mods = st.game_dir(id).unwrap().join("mods");
            std::fs::create_dir_all(&mods).unwrap();
            std::fs::write(mods.join("sodium.jar"), &body).unwrap();
            std::fs::write(mods.join("own.jar"), id.as_bytes()).unwrap();
        }
        assert_eq!(adopt_instance(&st, &a.id).unwrap(), 2);
        assert_eq!(adopt_instance(&st, &b.id).unwrap(), 2);
        let stored = path_of(st.data(), &sha1(&body)).unwrap();
        assert!(stored.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(
                std::fs::metadata(&stored).unwrap().nlink(),
                3,
                "хранилище + две сборки"
            );
        }
        assert_eq!(saved_bytes(&st), body.len() as u64);
        // Сборку удалили — файл в хранилище больше никому не нужен и убирается, у B всё на месте.
        std::fs::remove_dir_all(st.dir(&a.id).unwrap()).unwrap();
        assert!(gc(&st).unwrap() > 0);
        assert!(!path_of(st.data(), &sha1(a.id.as_bytes())).unwrap().exists());
        assert!(stored.is_file(), "Sodium ещё нужен B");
        let b_mod = st.game_dir(&b.id).unwrap().join("mods/sodium.jar");
        assert_eq!(std::fs::read(&b_mod).unwrap(), body);
        // Даже убрав файл из хранилища, сборка B его не теряет.
        std::fs::remove_file(&stored).unwrap();
        assert_eq!(std::fs::read(&b_mod).unwrap(), body);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stored_file_is_placed_without_download() {
        let (st, root) = store("place");
        let body = b"already-downloaded".to_vec();
        let h = sha1(&body);
        let stored = path_of(st.data(), &h).unwrap();
        std::fs::create_dir_all(stored.parent().unwrap()).unwrap();
        std::fs::write(&stored, &body).unwrap();
        let dest = root.join("inst/mods/x.jar");
        // Адрес недостижимый: если бы качали — была бы ошибка сети.
        let t = Task::sha1(
            "https://invalid.example/x.jar",
            &dest,
            &h,
            Some(body.len() as u64),
        );
        let rest = take_from_store(st.data(), vec![t], Verify::Quick);
        assert!(rest.is_empty());
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hash_that_is_not_sha1_never_becomes_a_path() {
        let (st, root) = store("path");
        assert!(path_of(st.data(), "../../etc/passwd").is_none());
        assert!(path_of(st.data(), &"a".repeat(40)).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }
}
