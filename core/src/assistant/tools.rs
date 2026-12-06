//! Инструменты помощника: чтение сборки (сразу) и предложения изменений (только после «Да»).

use super::items::Items;
use super::{clip, datapack};
use crate::download::Cancel;
use crate::error::{Error, Result};
use crate::instance::InstanceStore;
use crate::mods::manage;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Что предложено изменить. Данные проверены при создании и проверяются ещё раз при применении.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    SetModEnabled {
        file_name: String,
        enabled: bool,
    },
    RemoveMod {
        file_name: String,
    },
    InstallMod {
        project: String,
    },
    UpdateMod {
        file_name: String,
    },
    EditConfig {
        path: String,
        find: String,
        replace: String,
    },
    SetMemory {
        max_mb: u32,
    },
    SetJvmArgs {
        args: Vec<String>,
    },
    ResetJava,
    DatapackFile {
        path: String,
        content: String,
    },
}

/// Предложение помощника. `title` пишет лаунчер по `action` — модель не может подменить, что
/// увидит игрок; `reason` — объяснение модели.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub action: Action,
    pub title: String,
    pub reason: String,
}

pub(super) enum Outcome {
    Text(String),
    Proposal(Proposal),
    Refused(String),
}

fn title(a: &Action) -> String {
    match a {
        Action::SetModEnabled {
            file_name,
            enabled: true,
        } => format!("Включить мод {file_name}"),
        Action::SetModEnabled { file_name, .. } => format!("Выключить мод {file_name}"),
        Action::RemoveMod { file_name } => format!("Удалить мод {file_name}"),
        Action::InstallMod { project } => {
            format!("Поставить мод {project} с Modrinth вместе с зависимостями")
        }
        Action::UpdateMod { file_name } => format!("Обновить мод {file_name}"),
        Action::EditConfig {
            path,
            find,
            replace,
        } => format!(
            "Изменить {path}: «{}» на «{}»",
            clip(find, 80),
            clip(replace, 80)
        ),
        Action::SetMemory { max_mb } => format!("Дать игре {max_mb} МБ памяти"),
        Action::SetJvmArgs { args } if args.is_empty() => "Убрать свои аргументы Java".into(),
        Action::SetJvmArgs { args } => format!("Аргументы Java: {}", clip(&args.join(" "), 160)),
        Action::ResetJava => "Выбирать Java автоматически".into(),
        Action::DatapackFile { path, content } => {
            match datapack::describe(path, content, &|_| None) {
                Some(d) => d,
                None => format!("Добавить в датапак сборки {path} (во все миры)"),
            }
        }
    }
}

// ── Сведения о сборке ────────────────────────────────────────────────────────────────

/// Сведения о сборке для каждого вопроса: параметры, Mod Doctor, моды, последний вылет.
pub(super) fn facts(store: &InstanceStore, id: &str) -> Result<String> {
    let inst = store.get(id)?;
    let game = store.game_dir(id)?;
    let files = crate::mods::inventory(&game, &store.dir(id)?)?;
    let mut s = String::new();
    s.push_str(&format!(
        "Build: «{}», Minecraft {}, loader {} {}\n",
        inst.name,
        inst.game_version,
        inst.loader.display(),
        inst.loader_version.as_deref().unwrap_or("")
    ));
    let mem = inst
        .settings
        .max_memory_mb
        .or(inst.pack_settings.max_memory_mb);
    s.push_str(&format!(
        "Memory for the game: {}; computer RAM: {} MB\n",
        mem.map_or("launcher default".into(), |m| format!("{m} MB")),
        crate::hardware::detect()
            .memory_mb
            .map_or("unknown".into(), |m| m.to_string())
    ));
    if let Some(a) = &inst.settings.jvm_args {
        s.push_str(&format!("Custom Java arguments: {}\n", a.join(" ")));
    }
    if let Some(j) = &inst.settings.java_path {
        s.push_str(&format!("Custom Java: {}\n", j.display()));
    }
    let report = crate::mods::doctor::check(
        &files,
        inst.loader,
        &inst.game_version,
        inst.loader_version.as_deref(),
    );
    s.push_str(&format!(
        "\n## Mod Doctor: {} mods, {} problems block launch, {} warnings\n",
        report.total, report.blocked, report.warnings
    ));
    for f in report.findings.iter().take(30) {
        s.push_str(&format!(
            "- [{:?}] {}: {} (files: {})\n",
            f.severity,
            f.title,
            f.detail,
            f.files.join(", ")
        ));
    }
    s.push_str("\n## Mods (file | id | version | on/off)\n");
    for f in files.iter().take(400) {
        let m = f.mods.first();
        s.push_str(&format!(
            "{} | {} | {} | {}\n",
            f.file_name,
            m.map_or("?", |m| m.id.as_str()),
            m.map_or("?", |m| m.version.as_str()),
            if f.enabled { "on" } else { "off" }
        ));
    }
    if files.len() > 400 {
        s.push_str(&format!("…and {} more\n", files.len() - 400));
    }
    if let Some(c) = crate::diagnostics::crash_reports(&game).first() {
        s.push_str(&format!(
            "\n## Last crash report: {} ({}): {}\nUse read_crash_report for details.\n",
            c.file, c.when, c.description
        ));
    }
    Ok(clip(&s, 24_000))
}

// ── Описание инструментов для модели ─────────────────────────────────────────────────

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {"type": "object", "properties": props, "required": required},
        }
    })
}

pub(super) fn schema() -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let reason = s("Why, in simple words for the player");
    Value::Array(vec![
        tool(
            "list_configs",
            "List text config files of the build.",
            json!({}),
            &[],
        ),
        tool(
            "search_configs",
            "Find lines in config files containing the text.",
            json!({"query": s("Text to find")}),
            &["query"],
        ),
        tool(
            "read_config",
            "Read a config file (path from list_configs, like config/sodium-options.json).",
            json!({"path": s("Config path")}),
            &["path"],
        ),
        tool(
            "read_crash_report",
            "Read the newest crash report of the game.",
            json!({}),
            &[],
        ),
        tool(
            "read_game_log",
            "Read the end of the last game log (logs/latest.log).",
            json!({}),
            &[],
        ),
        tool(
            "find_item",
            "Find Minecraft items of this build (game and mods) by the player's words in any language or by id. Returns item ids with Russian and English names. Use it before propose_recipe or propose_item_tag when unsure which item the player means.",
            json!({"name": s("Item name or words in any language, or an id")}),
            &["name"],
        ),
        tool(
            "search_modrinth",
            "Search mods on Modrinth that fit this build's game version and loader.",
            json!({"query": s("What to search")}),
            &["query"],
        ),
        tool(
            "propose_set_mod_enabled",
            "Suggest turning a mod off or on (file stays).",
            json!({"file_name": s("Mod file name from the list"), "enabled": {"type": "boolean"}, "reason": reason}),
            &["file_name", "enabled", "reason"],
        ),
        tool(
            "propose_remove_mod",
            "Suggest deleting a mod file.",
            json!({"file_name": s("Mod file name from the list"), "reason": reason}),
            &["file_name", "reason"],
        ),
        tool(
            "propose_install_mod",
            "Suggest installing a mod from Modrinth (with its required dependencies).",
            json!({"project": s("Modrinth project slug from search_modrinth"), "reason": reason}),
            &["project", "reason"],
        ),
        tool(
            "propose_update_mod",
            "Suggest updating a mod to the newest version for this build.",
            json!({"file_name": s("Mod file name from the list"), "reason": reason}),
            &["file_name", "reason"],
        ),
        tool(
            "propose_edit_config",
            "Suggest replacing exact text in a config file (find must occur in the file).",
            json!({"path": s("Config path"), "find": s("Exact current text"), "replace": s("New text"), "reason": reason}),
            &["path", "find", "replace", "reason"],
        ),
        tool(
            "propose_set_memory",
            "Suggest how much memory (MB) to give the game.",
            json!({"max_mb": {"type": "integer"}, "reason": reason}),
            &["max_mb", "reason"],
        ),
        tool(
            "propose_set_java_args",
            "Suggest custom Java arguments (empty list removes them).",
            json!({"args": {"type": "array", "items": {"type": "string"}}, "reason": reason}),
            &["args", "reason"],
        ),
        tool(
            "propose_reset_java",
            "Suggest letting the launcher pick the right Java automatically.",
            json!({"reason": reason}),
            &["reason"],
        ),
        tool(
            "propose_recipe",
            "Suggest a new crafting table recipe (added to every world of the build). Give items by id like minecraft:dirt; #minecraft:planks means any item of that tag. Shapeless: give ingredients and leave pattern empty. Shaped: pattern of 1-3 rows of up to 3 symbols (space = empty slot) and key mapping each symbol to an item.",
            json!({
                "ingredients": {"type": "array", "items": {"type": "string"}, "description": "Shapeless recipe: one entry per item (2 dirt = two entries)"},
                "pattern": {"type": "array", "items": {"type": "string"}, "description": "Shaped recipe rows, like [\"##\", \"##\"]"},
                "key": {"type": "object", "additionalProperties": {"type": "string"}, "description": "Shaped recipe: symbol to item, like {\"#\": \"minecraft:oak_planks\"}"},
                "result": s("Item id of the result"),
                "count": {"type": "integer", "description": "How many result items the craft gives, 1-64, default 1. \"9 coal give a diamond\" means count 1."},
                "reason": reason,
            }),
            &["result", "reason"],
        ),
        tool(
            "propose_item_tag",
            "Suggest adding items to an item tag (in every world of the build), so recipes of other mods accept them.",
            json!({"tag": s("Tag like c:ingots/copper"), "items": {"type": "array", "items": {"type": "string"}}, "reason": reason}),
            &["tag", "items", "reason"],
        ),
    ])
}

// ── Выполнение ───────────────────────────────────────────────────────────────────────

fn arg<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or_default().trim()
}

/// Конец последнего лога игры.
fn game_log_tail(game: &std::path::Path) -> String {
    let p = game.join("logs/latest.log");
    let Ok(f) = std::fs::File::open(&p) else {
        return "No game log yet".into();
    };
    let mut s = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::Read::take(f, 8 * 1024 * 1024), &mut s);
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(150)..].join("\n")
}

/// Словарь предметов собирается один раз за вопрос и только если он понадобился.
async fn items<'a>(store: &InstanceStore, id: &str, cache: &'a mut Option<Items>) -> &'a Items {
    if cache.is_none() {
        *cache = Some(Items::load(store, id).await);
    }
    cache.as_ref().expect("заполнено выше")
}

pub(super) async fn run(
    store: &InstanceStore,
    id: &str,
    name: &str,
    args: &Value,
    cache: &mut Option<Items>,
    english: bool,
) -> Outcome {
    if name == "find_item" {
        let found = items(store, id, cache).await.find(arg(args, "name"));
        return Outcome::Text(if found.is_empty() {
            "Nothing found. Try other words, English or the item id.".into()
        } else {
            found
                .iter()
                .map(|i| format!("{} — {} / {}", i.id, i.ru, i.en))
                .collect::<Vec<_>>()
                .join("\n")
        });
    }
    match read_tool(store, id, name, args).await {
        Ok(Some(text)) => return Outcome::Text(text),
        Err(e) => return Outcome::Refused(e.to_string()),
        Ok(None) => {}
    }
    let action = match name {
        "propose_set_mod_enabled" => Action::SetModEnabled {
            file_name: arg(args, "file_name").into(),
            enabled: args["enabled"].as_bool().unwrap_or(false),
        },
        "propose_remove_mod" => Action::RemoveMod {
            file_name: arg(args, "file_name").into(),
        },
        "propose_install_mod" => Action::InstallMod {
            project: arg(args, "project").into(),
        },
        "propose_update_mod" => Action::UpdateMod {
            file_name: arg(args, "file_name").into(),
        },
        "propose_edit_config" => Action::EditConfig {
            path: arg(args, "path").into(),
            find: args["find"].as_str().unwrap_or_default().into(),
            replace: args["replace"].as_str().unwrap_or_default().into(),
        },
        "propose_set_memory" => Action::SetMemory {
            max_mb: args["max_mb"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32,
        },
        "propose_set_java_args" => Action::SetJvmArgs {
            args: args["args"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        },
        "propose_reset_java" => Action::ResetJava,
        "propose_recipe" | "propose_item_tag" => {
            let list = |k: &str| -> Vec<String> {
                args[k]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let version = match store.get(id) {
                Ok(inst) => inst.game_version,
                Err(e) => return Outcome::Refused(e.to_string()),
            };
            let dict = items(store, id, cache).await;
            let resolve = |v: Vec<String>| -> std::result::Result<Vec<String>, String> {
                v.iter().map(|x| dict.resolve(x)).collect()
            };
            let built = (|| {
                if name == "propose_item_tag" {
                    return datapack::item_tag(
                        &version,
                        arg(args, "tag"),
                        &resolve(list("items"))?,
                    );
                }
                let mut keys = Vec::new();
                for (k, v) in args["key"].as_object().into_iter().flatten() {
                    let mut c = k.chars();
                    if let (Some(c), None, Some(v)) = (c.next(), c.next(), v.as_str()) {
                        keys.push((c, dict.resolve(v)?));
                    }
                }
                let count = args["count"].as_u64().unwrap_or(1).min(u32::MAX as u64) as u32;
                datapack::recipe(
                    &version,
                    &resolve(list("ingredients"))?,
                    &list("pattern"),
                    &keys,
                    &dict.resolve(arg(args, "result"))?,
                    count,
                )
            })();
            match built {
                Ok(b) => Action::DatapackFile {
                    path: b.path,
                    content: b.content,
                },
                Err(why) => return Outcome::Refused(why),
            }
        }
        other => return Outcome::Refused(format!("unknown tool {other}")),
    };
    let mut card = title(&action);
    if let Action::DatapackFile { path, content } = &action {
        // Названия предметов на языке игрока, чтобы ошибку модели было видно сразу.
        let dict = items(store, id, cache).await;
        if let Some(d) = datapack::describe(path, content, &|i| dict.name(i, english)) {
            card = d;
        }
    }
    match validate(store, id, &action) {
        Ok(()) => Outcome::Proposal(Proposal {
            title: card,
            reason: clip(arg(args, "reason"), 600),
            action,
        }),
        Err(e) => Outcome::Refused(e.to_string()),
    }
}

/// Инструменты чтения: `Ok(None)` — это не инструмент чтения.
async fn read_tool(
    store: &InstanceStore,
    id: &str,
    name: &str,
    args: &Value,
) -> Result<Option<String>> {
    let game = store.game_dir(id)?;
    let text = match name {
        "list_configs" => crate::configs::list(&game, &store.dir(id)?)
            .iter()
            .take(300)
            .map(|c| c.path.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        "search_configs" => crate::configs::search(&game, arg(args, "query"))
            .iter()
            .take(40)
            .map(|h| format!("{}:{}: {}", h.path, h.line, clip(&h.text, 200)))
            .collect::<Vec<_>>()
            .join("\n"),
        "read_config" => crate::configs::read(&game, arg(args, "path"))?,
        "read_crash_report" => match crate::diagnostics::crash_reports(&game).first() {
            Some(c) => {
                crate::mods::crash::read_crash_report(&game.join("crash-reports").join(&c.file))
                    .iter()
                    .take(200)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            None => "No crash reports".into(),
        },
        "read_game_log" => game_log_tail(&game),
        "search_modrinth" => {
            let inst = store.get(id)?;
            let found = crate::catalog::search(
                arg(args, "query"),
                crate::catalog::ProjectType::Mod,
                &crate::catalog::loaders_for(inst.loader),
                &inst.game_version,
                0,
                &crate::catalog::Filters::default(),
            )
            .await?;
            found
                .hits
                .iter()
                .take(8)
                .map(|h| format!("{} — {}: {}", h.slug, h.title, clip(&h.description, 160)))
                .collect::<Vec<_>>()
                .join("\n")
        }
        _ => return Ok(None),
    };
    Ok(Some(if text.is_empty() {
        "Nothing found".into()
    } else {
        text
    }))
}

fn mod_exists(store: &InstanceStore, id: &str, file_name: &str) -> Result<()> {
    let files = crate::mods::inventory(&store.game_dir(id)?, &store.dir(id)?)?;
    if files.iter().any(|f| f.file_name == file_name) {
        Ok(())
    } else {
        Err(Error::NotFound(format!("Мод {file_name} не найден")))
    }
}

/// Проверить предложение: файл существует, путь безопасен, значения разумны.
fn validate(store: &InstanceStore, id: &str, a: &Action) -> Result<()> {
    match a {
        Action::SetModEnabled { file_name, .. }
        | Action::RemoveMod { file_name }
        | Action::UpdateMod { file_name } => mod_exists(store, id, file_name),
        Action::InstallMod { project } => {
            let ok = !project.is_empty()
                && project.len() <= 64
                && project
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
            if ok {
                Ok(())
            } else {
                Err(Error::invalid(format!(
                    "Непонятный проект Modrinth: {project}"
                )))
            }
        }
        Action::EditConfig {
            path,
            find,
            replace,
        } => {
            let text = crate::configs::read(&store.game_dir(id)?, path)?;
            if find.is_empty() || !text.contains(find.as_str()) {
                return Err(Error::invalid(format!(
                    "В {path} нет такого текста, сначала прочитайте файл"
                )));
            }
            crate::configs::validate(path, &text.replacen(find.as_str(), replace, 1))
                .map_err(Error::invalid)
        }
        Action::SetMemory { max_mb } => {
            let ram = crate::hardware::detect().memory_mb.unwrap_or(16_384) as u32;
            if (1024..=ram.saturating_sub(1024).max(2048)).contains(max_mb) {
                Ok(())
            } else {
                Err(Error::invalid(format!(
                    "Столько памяти дать нельзя: {max_mb} МБ при {ram} МБ на компьютере"
                )))
            }
        }
        Action::SetJvmArgs { args } => {
            // Память задаётся отдельно; путь к агентам и библиотекам — способ запустить чужой код.
            let bad = args.iter().find(|a| {
                let l = a.to_ascii_lowercase();
                l.starts_with("-javaagent")
                    || l.starts_with("-agentpath")
                    || l.starts_with("-agentlib")
                    || l.starts_with("-xbootclasspath")
                    || l.starts_with("-xmx")
                    || l.starts_with("-xms")
                    || l.starts_with("-cp")
                    || l.starts_with("-classpath")
                    || l.starts_with("@")
            });
            if args.len() > 40 {
                return Err(Error::invalid("Слишком много аргументов"));
            }
            match bad {
                Some(b) => Err(Error::invalid(format!(
                    "Такой аргумент помощник не ставит: {b}"
                ))),
                None => Ok(()),
            }
        }
        Action::ResetJava => Ok(()),
        Action::DatapackFile { path, content } => {
            datapack::check_path(path).map_err(Error::invalid)?;
            serde_json::from_str::<Value>(content)
                .map(|_| ())
                .map_err(|e| Error::parse("файл датапака", e))
        }
    }
}

/// Формат датапаков версии игры сборки (из скачанного клиента).
fn data_pack_format(store: &InstanceStore, version: &str) -> Option<i64> {
    let jar = store
        .data()
        .versions()
        .join(version)
        .join(format!("{version}.jar"));
    crate::worlds::game_jar_info(&jar).ok()?.data_pack_format
}

/// Применить предложение после «Да» игрока. Перед изменением — снимок сборки и запись истории,
/// после — запись в журнал и историю. Возвращает итог простыми словами.
pub async fn apply(
    store: &InstanceStore,
    id: &str,
    p: &Proposal,
    game_running: bool,
    cancel: &Cancel,
) -> Result<String> {
    if game_running {
        return Err(Error::invalid(
            "Игра запущена: закройте её, и тогда помощник применит изменение",
        ));
    }
    validate(store, id, &p.action)?;
    let title = title(&p.action);
    let why = format!("Помощник Mod Doctor: {}", p.reason);
    let game = store.game_dir(id)?;
    let dir = store.dir(id)?;
    let _ = crate::history::record(store, id);
    let snapshot = |reason: &str| crate::snapshot::create(&dir, &game, reason, true);
    let done = match &p.action {
        Action::SetModEnabled { file_name, enabled } => {
            snapshot(&title)?;
            manage::toggle(store, id, file_name, *enabled, &why)?;
            title.clone()
        }
        Action::RemoveMod { file_name } => {
            manage::remove(store, id, file_name, &why)?;
            title.clone()
        }
        Action::InstallMod { project } => {
            let plan =
                manage::plan_install(store, id, project, crate::catalog::Channel::Auto).await?;
            let n = plan.changes.len();
            manage::apply(store, id, plan, &why, cancel).await?;
            format!("Поставлено модов: {n}")
        }
        Action::UpdateMod { file_name } => {
            let mut plan = manage::check_updates(store, id).await?;
            plan.changes
                .retain(|c| c.old_file.as_deref() == Some(file_name.as_str()));
            if plan.changes.is_empty() {
                return Err(Error::invalid(format!(
                    "Для {file_name} нет новой версии под эту сборку"
                )));
            }
            manage::apply(store, id, plan, &why, cancel).await?;
            title.clone()
        }
        Action::EditConfig {
            path,
            find,
            replace,
        } => {
            snapshot(&title)?;
            let text = crate::configs::read(&game, path)?;
            let new = text.replacen(find.as_str(), replace, 1);
            crate::configs::save(&game, &dir, path, &new)?;
            journal(&dir, "Изменено", path, &why)?;
            title.clone()
        }
        Action::SetMemory { max_mb } => {
            let mut inst = store.get(id)?;
            inst.settings.max_memory_mb = Some(*max_mb);
            store.save(&inst)?;
            journal(&dir, "Изменено", &title, &why)?;
            title.clone()
        }
        Action::SetJvmArgs { args } => {
            let mut inst = store.get(id)?;
            inst.settings.jvm_args = (!args.is_empty()).then(|| args.clone());
            store.save(&inst)?;
            journal(&dir, "Изменено", &title, &why)?;
            title.clone()
        }
        Action::ResetJava => {
            let mut inst = store.get(id)?;
            inst.settings.java_path = None;
            store.save(&inst)?;
            journal(&dir, "Изменено", &title, &why)?;
            title.clone()
        }
        Action::DatapackFile { path, content } => {
            snapshot(&title)?;
            datapack::write(&game, path, content)?;
            let inst = store.get(id)?;
            let n = datapack::sync(&game, data_pack_format(store, &inst.game_version))?;
            journal(&dir, "Добавлено", path, &why)?;
            format!("{title}: миров с датапаком {n}")
        }
    };
    let _ = crate::history::record(store, id);
    Ok(done)
}

fn journal(dir: &std::path::Path, action: &str, what: &str, reason: &str) -> Result<()> {
    manage::journal_append(
        dir,
        &manage::JournalEntry {
            at: crate::instance::now(),
            action: action.into(),
            what: what.into(),
            reason: reason.into(),
            snapshot: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::LoaderKind;
    use crate::paths::DataDir;

    fn store(name: &str) -> (InstanceStore, String, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("axel-asst-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = InstanceStore::new(DataDir::new(root.clone()));
        let inst = store
            .create("Тест", "1.21.1", LoaderKind::Fabric, Some("0.16.10".into()))
            .unwrap();
        let game = store.game_dir(&inst.id).unwrap();
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(game.join("mods/a.jar"), b"PK").unwrap();
        std::fs::write(game.join("config/a.toml"), "speed = 1\n").unwrap();
        (store, inst.id, root)
    }

    #[tokio::test]
    async fn proposals_change_nothing_until_applied() {
        let (store, id, root) = store("prop");
        let game = store.game_dir(&id).unwrap();
        let Outcome::Proposal(p) = run(
            &store,
            &id,
            "propose_set_mod_enabled",
            &json!({"file_name": "a.jar", "enabled": false, "reason": "конфликт"}),
            &mut None,
            false,
        )
        .await
        else {
            panic!("ожидалось предложение")
        };
        assert_eq!(p.title, "Выключить мод a.jar");
        assert!(
            game.join("mods/a.jar").is_file(),
            "предложение ничего не меняет"
        );
        apply(&store, &id, &p, false, &Cancel::new()).await.unwrap();
        assert!(game.join("mods/a.jar.disabled").is_file());
        assert!(
            !crate::snapshot::list(&store.dir(&id).unwrap())
                .unwrap()
                .is_empty()
        );
        // Пока игра запущена — нельзя.
        assert!(apply(&store, &id, &p, true, &Cancel::new()).await.is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn hostile_tool_calls_are_refused() {
        let (store, id, root) = store("evil");
        for (name, args) in [
            (
                "propose_remove_mod",
                json!({"file_name": "../../launcher.toml"}),
            ),
            (
                "propose_set_mod_enabled",
                json!({"file_name": "нет.jar", "enabled": true}),
            ),
            (
                "propose_edit_config",
                json!({"path": "../instance.toml", "find": "a", "replace": "b"}),
            ),
            (
                "propose_edit_config",
                json!({"path": "config/a.toml", "find": "нет такого", "replace": "x"}),
            ),
            (
                "propose_edit_config",
                json!({"path": "config/a.toml", "find": "speed = 1", "replace": "speed = ["}),
            ),
            ("propose_set_memory", json!({"max_mb": 999_999})),
            (
                "propose_set_java_args",
                json!({"args": ["-javaagent:/tmp/x.jar"]}),
            ),
            ("propose_install_mod", json!({"project": "../../x"})),
            (
                "propose_recipe",
                json!({"ingredients": ["../../x"], "result": "stick", "count": 1}),
            ),
            (
                "propose_recipe",
                json!({"pattern": ["AB"], "key": {"A": "dirt"}, "result": "stick", "count": 1}),
            ),
            ("propose_item_tag", json!({"tag": "c:x", "items": []})),
            ("read_config", json!({"path": "../../../etc/passwd"})),
            ("delete_everything", json!({})),
        ] {
            assert!(
                matches!(
                    run(&store, &id, name, &args, &mut None, false).await,
                    Outcome::Refused(_)
                ),
                "{name} {args}"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn config_and_settings_are_applied_and_journaled() {
        let (store, id, root) = store("cfg");
        let game = store.game_dir(&id).unwrap();
        for (name, args) in [
            (
                "propose_edit_config",
                json!({"path": "config/a.toml", "find": "speed = 1", "replace": "speed = 2", "reason": "r"}),
            ),
            ("propose_set_memory", json!({"max_mb": 2048, "reason": "r"})),
            (
                "propose_set_java_args",
                json!({"args": ["-XX:+UseG1GC"], "reason": "r"}),
            ),
        ] {
            let Outcome::Proposal(p) = run(&store, &id, name, &args, &mut None, false).await else {
                panic!("{name}")
            };
            apply(&store, &id, &p, false, &Cancel::new()).await.unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(game.join("config/a.toml")).unwrap(),
            "speed = 2\n"
        );
        let inst = store.get(&id).unwrap();
        assert_eq!(inst.settings.max_memory_mb, Some(2048));
        assert_eq!(
            inst.settings.jvm_args,
            Some(vec!["-XX:+UseG1GC".to_string()])
        );
        assert!(manage::journal(&store.dir(&id).unwrap()).len() >= 3);
        assert!(crate::history::entries(store.data(), &id).len() >= 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
