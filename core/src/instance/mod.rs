//! Профили (инстансы): изолированные папки игры, `instance.toml`, корзина вместо удаления.

use crate::error::{Error, IoContext, Result};
use crate::loader::LoaderKind;
use crate::paths::{DataDir, write_atomic};
use crate::settings::LaunchOverrides;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub mod history;
pub mod migrate;
pub mod ops;
use std::time::{SystemTime, UNIX_EPOCH};

pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchOutcome {
    Success,
    Crashed,
    Killed,
    FailedToStart,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastLaunch {
    /// Unix-время начала запуска.
    pub at: u64,
    pub outcome: LaunchOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub duration_secs: u64,
    /// Короткое объяснение (для краша — что известно о причине).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_file: Option<PathBuf>,
    /// Подготовка до старта игры, секунды.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prepare_secs: Option<u64>,
    /// Пик памяти игры, МБ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_ram_mb: Option<u64>,
    /// Загрузка процессора в среднем, % (100 — одно ядро целиком).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<u32>,
}

/// Как профиль входит в игру.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    /// Microsoft-аккаунт (официальные серверы).
    #[default]
    Microsoft,
    /// Ely.by через authlib-injector — только совместимые серверы.
    ElyBy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    #[serde(default = "format_version")]
    pub format: u32,
    pub id: String,
    pub name: String,
    pub game_version: String,
    #[serde(default = "vanilla")]
    pub loader: LoaderKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loader_version: Option<String>,
    #[serde(default)]
    pub created_at: u64,
    /// Папка для порядка в списке (не уровень настроек).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Короткая заметка о профиле и цвет значка.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Картинка значка (см. `cover`): пусто — последний скриншот, `off`, `shot:<файл>`, `custom`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
    /// В архиве: скрыт из основного списка, файлы на месте.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// Сборка не берёт общие настройки игры (у неё всё своё).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_options: bool,
    #[serde(default)]
    pub auth_mode: AuthMode,
    /// Аккаунт профиля (`провайдер:uuid`); пусто — аккаунт по умолчанию.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Настройки профиля (переопределяют сборку и глобальные).
    #[serde(default)]
    pub settings: LaunchOverrides,
    /// Рекомендации автора сборки (заполняются при импорте .mrpack).
    #[serde(default)]
    pub pack_settings: LaunchOverrides,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_launch: Option<LastLaunch>,
    /// Папка игры вне Axel' (подключённая `.minecraft` без копирования). Корзина её не трогает.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_game_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<PackRef>,
    /// Свои команды до/после запуска; выполняются только с подтверждением игрока.
    #[serde(default, skip_serializing_if = "crate::launch::hooks::Hooks::is_empty")]
    pub hooks: crate::launch::hooks::Hooks,
    /// Копия сборки хозяина комнаты: по ней предлагается «Обновить как у хозяина».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_from: Option<SharedFrom>,
}

fn format_version() -> u32 {
    FORMAT
}
fn vanilla() -> LoaderKind {
    LoaderKind::Vanilla
}

/// Формат до версии 0.1 (`profile.toml`).
#[derive(Debug, Deserialize)]
struct LegacyProfile {
    id: String,
    name: String,
    mc_version: String,
    #[serde(default)]
    loader: Option<String>,
}

/// Откуда скопирована сборка: комната (закреплённый код хозяина) и ID сборки у хозяина.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFrom {
    pub room: String,
    pub host_id: String,
}

/// Сборка, из которой сделан профиль: по ней предлагается обновление.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackRef {
    pub name: String,
    pub version: String,
    /// Проект и версия на Modrinth (если сборка из каталога).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
    /// Какие версии сборки предлагать: стабильные, бета, любые.
    #[serde(default)]
    pub channel: crate::catalog::Channel,
    /// Версия закреплена: обновления не предлагаются.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

/// Профиль, который не удалось прочитать — показывается в списке с причиной.
#[derive(Debug, Clone, Serialize)]
pub struct BrokenInstance {
    pub dir: PathBuf,
    pub reason: String,
}

/// Дата для названия копии сборки: «26.11.2026».
pub fn date_label(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    // Перевод дней с 1970-01-01 в дату (алгоритм Хиннанта).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d:02}.{m:02}.{y}")
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct InstanceStore {
    data: DataDir,
}

impl InstanceStore {
    pub fn new(data: DataDir) -> Self {
        Self { data }
    }

    pub fn data(&self) -> &DataDir {
        &self.data
    }

    pub fn dir(&self, id: &str) -> Result<PathBuf> {
        validate_id(id)?;
        Ok(self.data.instances().join(id))
    }
    pub fn game_dir(&self, id: &str) -> Result<PathBuf> {
        let dir = self.dir(id)?;
        // Подключённая внешняя папка (без копирования) хранится в instance.toml.
        if let Ok(text) = std::fs::read_to_string(dir.join("instance.toml"))
            && let Ok(inst) = toml::from_str::<Instance>(&text)
            && let Some(ext) = inst.external_game_dir
        {
            return Ok(ext);
        }
        Ok(dir.join("game"))
    }
    pub fn logs_dir(&self, id: &str) -> Result<PathBuf> {
        Ok(self.dir(id)?.join("logs"))
    }

    /// Все профили. Битые не ломают список, а возвращаются отдельно с причиной.
    pub fn list(&self) -> Result<(Vec<Instance>, Vec<BrokenInstance>)> {
        let root = self.data.instances();
        let mut ok = Vec::new();
        let mut broken = Vec::new();
        let entries = match std::fs::read_dir(&root) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((ok, broken)),
            Err(e) => return Err(Error::io(&root, e)),
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let Some(id) = dir.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            if validate_id(&id).is_err() {
                continue;
            }
            match self.get(&id) {
                Ok(i) => ok.push(i),
                Err(Error::NotFound(_)) => {}
                Err(e) => broken.push(BrokenInstance {
                    dir,
                    reason: e.to_string(),
                }),
            }
        }
        ok.sort_by(|a, b| {
            let la = a.last_launch.as_ref().map(|l| l.at).unwrap_or(0);
            let lb = b.last_launch.as_ref().map(|l| l.at).unwrap_or(0);
            lb.cmp(&la)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok((ok, broken))
    }

    pub fn get(&self, id: &str) -> Result<Instance> {
        let dir = self.dir(id)?;
        let path = dir.join("instance.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                // Подробности разбора TOML игроку ни к чему: говорим, какой файл и что делать.
                let mut inst: Instance = toml::from_str(&text).map_err(|_| {
                    Error::invalid(format!(
                        "Файл настроек сборки повреждён: {}. Верните сборку из «Истории» или удалите её",
                        path.display()
                    ))
                })?;
                // ID — это имя папки; содержимое файла его не переопределяет.
                inst.id = id.to_string();
                Ok(inst)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.read_legacy(id),
            Err(e) => Err(Error::io(&path, e)),
        }
    }

    /// Профиль старого формата: читаем и сохраняем в новом, старый файл не трогаем.
    fn read_legacy(&self, id: &str) -> Result<Instance> {
        let dir = self.dir(id)?;
        let path = dir.join("profile.toml");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::NotFound(format!("Сборка «{id}» не найдена")));
            }
            Err(e) => return Err(Error::io(&path, e)),
        };
        let old: LegacyProfile =
            toml::from_str(&text).map_err(|e| Error::parse(format!("{}", path.display()), e))?;
        let _ = old.id;
        let inst = Instance {
            format: FORMAT,
            id: id.to_string(),
            name: old.name,
            game_version: old.mc_version,
            loader: match old.loader.as_deref() {
                Some(l) => LoaderKind::parse(l)?,
                None => LoaderKind::Vanilla,
            },
            loader_version: None,
            created_at: 0,
            group: None,
            description: None,
            color: None,
            cover: None,
            favorite: false,
            archived: false,
            own_options: false,
            auth_mode: AuthMode::Microsoft,
            account: None,
            settings: LaunchOverrides::default(),
            pack_settings: LaunchOverrides::default(),
            last_launch: None,
            external_game_dir: None,
            pack: None,
            hooks: Default::default(),
            shared_from: None,
        };
        self.save(&inst)?;
        Ok(inst)
    }

    /// Миры и скриншоты всех сборок — в общем хранилище (см. `worlds::ensure_store`).
    /// При старте лаунчера: переносит миры старых сборок и чинит ссылки после смены папки данных.
    pub fn ensure_stores(&self) {
        let Ok((list, _)) = self.list() else { return };
        for inst in list {
            if let Ok(game) = self.game_dir(&inst.id) {
                crate::worlds::ensure_store(
                    &self.data,
                    &inst.id,
                    &game,
                    inst.external_game_dir.is_some(),
                    &inst.name,
                );
            }
        }
    }

    pub fn save(&self, inst: &Instance) -> Result<()> {
        crate::settings::validate(&inst.settings)?;
        let dir = self.dir(&inst.id)?;
        let text = toml::to_string_pretty(inst).map_err(|e| Error::parse("instance.toml", e))?;
        write_atomic(&dir.join("instance.toml"), text.as_bytes())
    }

    pub fn create(
        &self,
        name: &str,
        game_version: &str,
        loader: LoaderKind,
        loader_version: Option<String>,
    ) -> Result<Instance> {
        let name = clean_name(name)?;
        let name = name.as_str();
        crate::metadata::file_safe(game_version)?;
        if !loader.supports(game_version) {
            return Err(Error::invalid(format!(
                "{} для Minecraft {game_version} пока не поддерживается",
                loader.display()
            )));
        }
        // Название из одних эмодзи или знаков: папке нужно имя — берём общее.
        let base = Some(slugify(name))
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "build".into());
        let mut id = base.clone();
        let mut n = 2;
        // id, под которым в хранилище остались миры удалённой сборки, не занимаем: иначе новая
        // сборка с тем же названием подхватила бы чужие миры.
        // «blobs» — служебная папка истории сборок.
        while id == "blobs"
            || self.data.instances().join(&id).exists()
            || std::fs::read_dir(crate::worlds::store_dir(&self.data, &id))
                .is_ok_and(|mut r| r.next().is_some())
        {
            id = format!("{base}-{n}");
            n += 1;
        }
        validate_id(&id)?;
        let dir = self.data.instances().join(&id);
        std::fs::create_dir_all(dir.join("game")).at(&dir)?;
        let inst = Instance {
            format: FORMAT,
            id,
            name: name.to_string(),
            game_version: game_version.to_string(),
            loader,
            loader_version,
            created_at: now(),
            group: None,
            description: None,
            color: None,
            cover: None,
            favorite: false,
            archived: false,
            own_options: false,
            auth_mode: AuthMode::Microsoft,
            account: None,
            settings: LaunchOverrides::default(),
            pack_settings: LaunchOverrides::default(),
            last_launch: None,
            external_game_dir: None,
            pack: None,
            hooks: Default::default(),
            shared_from: None,
        };
        self.save(&inst)?;
        crate::worlds::ensure_store(&self.data, &inst.id, &dir.join("game"), false, &inst.name);
        Ok(inst)
    }

    /// Убрать профиль в корзину (`trash/<id>-<время>`) вместе с мирами. Ничего не удаляется:
    /// восстановить можно, вернув папку в `instances/`.
    pub fn trash(&self, id: &str) -> Result<PathBuf> {
        let dir = self.dir(id)?;
        if !dir.is_dir() {
            return Err(Error::NotFound(format!("Сборка «{id}» не найдена")));
        }
        let trash = self.data.trash();
        std::fs::create_dir_all(&trash).at(&trash)?;
        let target = trash.join(format!("{id}-{}", now()));
        std::fs::rename(&dir, &target).at(&dir)?;
        Ok(target)
    }
}

const WINDOWS_RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// ID профиля = имя папки. Допустимы буквы (в том числе кириллица), цифры, `-` и `_`;
/// не длиннее 48 символов (пути на Windows); не зарезервированные имена Windows.
pub fn validate_id(id: &str) -> Result<()> {
    let ok = !id.is_empty()
        && id.chars().count() <= 48
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        && !WINDOWS_RESERVED.contains(&id.to_lowercase().as_str());
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!("Недопустимый ID сборки: {id:?}")))
    }
}

/// Название сборки для показа: управляющие символы (табуляция, перевод строки) — пробелами,
/// повторные пробелы — одним, не длиннее 64 символов (название из модпака бывает любым).
pub fn clean_name(name: &str) -> Result<String> {
    let mut out = String::new();
    for c in name.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if !(c == ' ' && (out.is_empty() || out.ends_with(' '))) {
            out.push(c);
        }
    }
    let out: String = out.trim_end().chars().take(64).collect();
    let out = out.trim_end().to_string();
    if out.is_empty() {
        return Err(Error::invalid("Название сборки не может быть пустым"));
    }
    Ok(out)
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in name.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.chars().count() >= 40 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if WINDOWS_RESERVED.contains(&out.as_str()) {
        out.push_str("-profile");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_labels() {
        assert_eq!(date_label(0), "01.01.1970");
        assert_eq!(date_label(1_795_651_200), "26.11.2026");
    }

    fn store(name: &str) -> (InstanceStore, PathBuf) {
        let root = std::env::temp_dir().join(format!("axel-inst-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        (InstanceStore::new(DataDir::open(&root).unwrap()), root)
    }

    #[test]
    fn names_are_cleaned_and_emoji_names_get_a_folder() {
        assert_eq!(
            clean_name("  tab\there\nnew  line ").unwrap(),
            "tab here new line"
        );
        assert_eq!(clean_name(&"Я".repeat(300)).unwrap().chars().count(), 64);
        assert!(clean_name(" \t\n ").is_err());
        let root = std::env::temp_dir().join(format!("axel-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = InstanceStore::new(DataDir::open(&root).unwrap());
        let a = store
            .create("😀🔥", "1.20.1", LoaderKind::Vanilla, None)
            .unwrap();
        assert_eq!((a.id.as_str(), a.name.as_str()), ("build", "😀🔥"));
        let b = store
            .create("🎮", "1.20.1", LoaderKind::Vanilla, None)
            .unwrap();
        assert_eq!(b.id, "build-2");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn slugs() {
        assert_eq!(slugify("My Survival"), "my-survival");
        assert_eq!(slugify("  Test 123  "), "test-123");
        assert_eq!(slugify("Русский мир"), "русский-мир");
        assert_eq!(slugify("!!!"), "");
        assert_eq!(slugify("CON"), "con-profile");
        assert!(slugify(&"a".repeat(100)).chars().count() <= 40);
    }

    #[test]
    fn ids_reject_traversal_and_reserved() {
        for bad in [
            "", "..", "../etc", "foo/bar", "foo\\bar", "nul", "COM1", "a.b",
        ] {
            assert!(validate_id(bad).is_err(), "{bad}");
        }
        for good in ["my-profile", "test_123", "тест"] {
            assert!(validate_id(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn create_list_and_duplicates() {
        let (s, root) = store("create");
        let a = s
            .create(
                "Технология+",
                "26.3",
                LoaderKind::Fabric,
                Some("0.20.1".into()),
            )
            .unwrap();
        let b = s
            .create("Технология+", "26.3", LoaderKind::Vanilla, None)
            .unwrap();
        assert_eq!(a.id, "технология");
        assert_eq!(b.id, "технология-2");
        assert!(s.game_dir(&a.id).unwrap().is_dir());
        let (list, broken) = s.list().unwrap();
        assert_eq!(list.len(), 2);
        assert!(broken.is_empty());
        assert!(
            s.create("x", "1.7.10", LoaderKind::Forge, None).is_err(),
            "старый Forge, нет"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn broken_profile_does_not_break_list() {
        let (s, root) = store("broken");
        s.create("Good", "26.3", LoaderKind::Vanilla, None).unwrap();
        let bad = s.data().instances().join("bad");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("instance.toml"), "id = [broken").unwrap();
        let (list, broken) = s.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(broken.len(), 1);
        assert!(broken[0].reason.contains("instance.toml"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn legacy_profile_is_converted_without_deleting_it() {
        let (s, root) = store("legacy");
        let dir = s.data().instances().join("fabric-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("profile.toml"),
            "id = \"fabric-test\"\nname = \"Fabric test\"\nmc_version = \"26.3\"\nloader = \"fabric\"\n",
        )
        .unwrap();
        let i = s.get("fabric-test").unwrap();
        assert_eq!(i.loader, LoaderKind::Fabric);
        assert_eq!(i.game_version, "26.3");
        assert!(dir.join("instance.toml").exists());
        assert!(dir.join("profile.toml").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn trash_keeps_worlds() {
        let (s, root) = store("trash");
        let i = s
            .create("Worlds", "1.20.1", LoaderKind::Vanilla, None)
            .unwrap();
        let save = s.game_dir(&i.id).unwrap().join("saves/World1/level.dat");
        std::fs::create_dir_all(save.parent().unwrap()).unwrap();
        std::fs::write(&save, b"x").unwrap();
        let moved = s.trash(&i.id).unwrap();
        assert!(moved.join("game/saves/World1/level.dat").exists());
        assert!(matches!(s.get(&i.id), Err(Error::NotFound(_))));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn invalid_settings_are_not_saved() {
        let (s, root) = store("settings");
        let mut i = s.create("S", "26.3", LoaderKind::Vanilla, None).unwrap();
        i.settings.max_memory_mb = Some(10);
        assert!(s.save(&i).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
