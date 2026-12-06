//! Перенос сборки на другую версию игры: копия сборки, моды подобраны под новую версию.
//! Старая сборка не меняется (решение владельца 06.12.2026).

use super::ops::{CloneParts, clone_instance};
use super::{Instance, InstanceStore};
use crate::catalog::{self, Channel, Version};
use crate::curseforge::{self, CfFile};
use crate::download::Cancel;
use crate::error::{Error, Result};
use crate::mods::lock::Source;
use crate::mods::manage::{self, Change, ChangeKind, Plan};
use crate::mods::{ModFile, inventory, set_enabled};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Мод, для которого нет версии под новую игру (или его не проверить).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Stuck {
    pub file_name: String,
    pub title: String,
}

/// Что станет с модами при переносе.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigratePlan {
    pub game_version: String,
    pub loader_version: Option<String>,
    /// Моды, которые заменятся версией для новой игры.
    pub updates: Plan,
    /// Подходят как есть (тот же файл поддерживает новую версию).
    pub same: Vec<String>,
    /// Версии для новой игры нет.
    pub missing: Vec<Stuck>,
    /// Не из Modrinth и не из CurseForge: проверить нельзя.
    pub unknown: Vec<Stuck>,
}

/// Разобрать включённые моды по ответам Modrinth и CurseForge. Без сети, для тестов.
/// `known` — хэши, которые Modrinth знает; `updates` — версия под новую игру по хэшу;
/// `cf` — файлы CurseForge под новую игру по имени файла мода.
fn classify(
    files: &[ModFile],
    known: &BTreeMap<String, Version>,
    updates: &BTreeMap<String, Version>,
    cf: &BTreeMap<String, Vec<CfFile>>,
) -> (Vec<Change>, Vec<String>, Vec<Stuck>, Vec<Stuck>) {
    let (mut changes, mut same, mut missing, mut unknown) = (vec![], vec![], vec![], vec![]);
    let stuck = |f: &ModFile| Stuck {
        file_name: f.file_name.clone(),
        title: f.display_name(),
    };
    let old_file = |f: &ModFile| Some(f.rel_path.trim_start_matches("mods/").to_string());
    let old_version = |f: &ModFile| {
        f.primary()
            .map(|m| m.version.clone())
            .or_else(|| f.source.as_ref().and_then(|s| s.version_number.clone()))
    };
    for f in files.iter().filter(|f| f.enabled) {
        if let Some(list) = cf.get(&f.file_name) {
            let current = f.source.as_ref().and_then(|s| s.version_id.clone());
            match curseforge::pick(list, Channel::Auto).filter(|n| n.trusted_url().is_some()) {
                Some(n) if current.as_deref() == Some(n.id.to_string().as_str()) => {
                    same.push(f.display_name())
                }
                Some(n) => changes.push(Change {
                    kind: ChangeKind::Update,
                    title: f.display_name(),
                    file_name: Some(n.file_name.clone()),
                    old_file: old_file(f),
                    old_version: old_version(f),
                    new_version: Some(n.display_name.clone()),
                    reason: "версия для новой игры (CurseForge)".into(),
                    size: n.file_length,
                    version: None,
                    cf_file: Some(n.clone()),
                }),
                None => missing.push(stuck(f)),
            }
            continue;
        }
        if !known.contains_key(&f.sha1) {
            unknown.push(stuck(f));
            continue;
        }
        let Some((v, file)) = updates
            .get(&f.sha1)
            .and_then(|v| v.primary_file().map(|file| (v, file)))
        else {
            missing.push(stuck(f));
            continue;
        };
        if file
            .hashes
            .get("sha1")
            .is_some_and(|h| h.eq_ignore_ascii_case(&f.sha1))
        {
            same.push(f.display_name());
            continue;
        }
        changes.push(Change {
            kind: ChangeKind::Update,
            title: f.display_name(),
            file_name: Some(file.filename.clone()),
            old_file: old_file(f),
            old_version: old_version(f),
            new_version: Some(v.version_number.clone()),
            reason: if v.version_type == "release" {
                "версия для новой игры".into()
            } else {
                format!("версия для новой игры ({})", v.version_type)
            },
            size: file.size,
            version: Some(v.clone()),
            cf_file: None,
        });
    }
    (changes, same, missing, unknown)
}

/// Проверить, что будет с модами на версии `game_version`. Ничего не меняет.
pub async fn plan(store: &InstanceStore, id: &str, game_version: &str) -> Result<MigratePlan> {
    let inst = store.get(id)?;
    if inst.game_version == game_version {
        return Err(Error::invalid("Сборка уже на этой версии игры"));
    }
    // Загрузчик должен существовать для новой версии — иначе переносить некуда.
    let loader_version = crate::loader::resolve_version(inst.loader, game_version, None).await?;
    let files = inventory(&store.game_dir(id)?, &store.dir(id)?)?;
    let loaders = catalog::loaders_for(inst.loader);
    let mut cf = BTreeMap::new();
    let mut hashes = Vec::new();
    for f in files.iter().filter(|f| f.enabled) {
        let cf_id = f
            .source
            .as_ref()
            .filter(|s| s.source == Source::CurseForge && curseforge::api_key().is_some())
            .and_then(|s| s.project_id.as_deref()?.parse::<u64>().ok());
        match cf_id {
            Some(mod_id) => {
                let list = curseforge::files(mod_id, inst.loader, game_version).await?;
                cf.insert(f.file_name.clone(), list);
            }
            None => hashes.push(f.sha1.clone()),
        }
    }
    let (known, updates) = if loaders.is_empty() || hashes.is_empty() {
        (BTreeMap::new(), BTreeMap::new())
    } else {
        (
            catalog::versions_by_hash(&hashes).await?,
            catalog::updates_by_hash(&hashes, &loaders, game_version).await?,
        )
    };
    let (changes, same, missing, unknown) = classify(&files, &known, &updates, &cf);
    let mut notes = Vec::new();
    let off = files.iter().filter(|f| !f.enabled).count();
    if off > 0 {
        notes.push(format!(
            "Выключенные моды перенесутся как есть, выключенными: {off}"
        ));
    }
    Ok(MigratePlan {
        game_version: game_version.to_string(),
        loader_version,
        updates: Plan { changes, notes },
        same,
        missing,
        unknown,
    })
}

/// Создать копию сборки на новой версии: моды из `plan.updates` заменятся, моды из
/// `disable` выключатся. Миры копируются, если `worlds` (их нельзя открыть в старой версии
/// после игры в новой, поэтому именно копия).
pub async fn apply(
    store: &InstanceStore,
    id: &str,
    plan: MigratePlan,
    name: &str,
    disable: &[String],
    worlds: bool,
    cancel: &Cancel,
) -> Result<Instance> {
    // План пришёл из интерфейса: версию загрузчика сверяем заново, как при создании сборки.
    let src = store.get(id)?;
    let loader_version = crate::loader::resolve_version(
        src.loader,
        &plan.game_version,
        plan.loader_version.as_deref(),
    )
    .await?;
    let parts = CloneParts {
        mods: true,
        configs: true,
        resources: true,
        worlds,
    };
    let mut inst = clone_instance(store, id, name, parts)?;
    inst.game_version = plan.game_version.clone();
    inst.loader_version = loader_version;
    store.save(&inst)?;
    // Копия уже создана: если дальше что-то сорвётся, она остаётся — её видно и можно удалить.
    if !plan.updates.changes.is_empty() {
        let reason = format!("Перенос на Minecraft {}", plan.game_version);
        manage::apply(store, &inst.id, plan.updates, &reason, cancel).await?;
    }
    let game = store.game_dir(&inst.id)?;
    for f in disable {
        // Имя пришло из интерфейса: выключаем только то, что правда лежит в mods/ копии.
        if plan
            .missing
            .iter()
            .chain(&plan.unknown)
            .any(|s| &s.file_name == f)
        {
            set_enabled(&game, f, false)?;
        }
    }
    store.get(&inst.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, sha1: &str, enabled: bool) -> ModFile {
        ModFile {
            file_name: name.into(),
            rel_path: format!("mods/{name}"),
            enabled,
            size: 1,
            sha1: sha1.into(),
            mods: vec![],
            russian: crate::mods::Russian::NoText,
            read_error: None,
            source: None,
            world_content: false,
            icon: None,
        }
    }

    fn version(num: &str, sha1: &str, kind: &str) -> Version {
        serde_json::from_value(serde_json::json!({
            "id": num, "project_id": "p", "name": num, "version_number": num,
            "version_type": kind,
            "files": [{ "url": "https://cdn.modrinth.com/x.jar", "filename": format!("{num}.jar"),
                        "primary": true, "size": 5, "hashes": { "sha1": sha1 } }]
        }))
        .unwrap()
    }

    #[test]
    fn mods_are_sorted_into_update_same_missing_unknown() {
        let files = vec![
            file("a.jar", "aa", true),
            file("b.jar", "bb", true),
            file("c.jar", "cc", true),
            file("d.jar", "dd", true),
            file("off.jar", "ee", false),
        ];
        let known: BTreeMap<_, _> = ["aa", "bb", "cc", "ee"]
            .iter()
            .map(|h| (h.to_string(), version("old", h, "release")))
            .collect();
        let mut updates = BTreeMap::new();
        updates.insert("aa".to_string(), version("2.0", "new-aa", "beta"));
        updates.insert("bb".to_string(), version("1.0", "BB", "release"));
        let (changes, same, missing, unknown) =
            classify(&files, &known, &updates, &BTreeMap::new());

        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].file_name.as_deref(), Some("2.0.jar"));
        assert_eq!(changes[0].old_file.as_deref(), Some("a.jar"));
        assert!(changes[0].reason.contains("beta"));
        assert_eq!(same, vec!["b.jar".to_string()]);
        assert_eq!(
            missing
                .iter()
                .map(|s| s.file_name.as_str())
                .collect::<Vec<_>>(),
            ["c.jar"]
        );
        assert_eq!(
            unknown
                .iter()
                .map(|s| s.file_name.as_str())
                .collect::<Vec<_>>(),
            ["d.jar"]
        );
    }
}
