//! Настройки запуска и их наследование: профиль → сборка → глобальные → умолчание.
//! У каждого итогового значения известен источник (показывается в интерфейсе).

use crate::error::{Error, Result};
use crate::paths::{DataDir, write_atomic};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Переопределения на одном уровне. `None` — «наследовать».
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_memory_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_memory_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jvm_args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<(u32, u32)>,
    /// Дополнительные аргументы игры (после аргументов версии).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_args: Option<Vec<String>>,
    /// Переменные окружения для процесса игры.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Profile,
    Pack,
    Global,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Resolved<T> {
    pub value: T,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedLaunch {
    pub max_memory_mb: Resolved<u32>,
    pub min_memory_mb: Resolved<u32>,
    pub java_path: Resolved<Option<PathBuf>>,
    pub jvm_args: Resolved<Vec<String>>,
    pub resolution: Resolved<Option<(u32, u32)>>,
    pub game_args: Resolved<Vec<String>>,
    pub env: Resolved<std::collections::BTreeMap<String, String>>,
}

pub const DEFAULT_MAX_MEMORY_MB: u32 = 4096;

fn pick<T: Clone>(
    profile: Option<&T>,
    pack: Option<&T>,
    global: Option<&T>,
    default: T,
) -> Resolved<T> {
    if let Some(v) = profile {
        return Resolved {
            value: v.clone(),
            source: Source::Profile,
        };
    }
    if let Some(v) = pack {
        return Resolved {
            value: v.clone(),
            source: Source::Pack,
        };
    }
    if let Some(v) = global {
        return Resolved {
            value: v.clone(),
            source: Source::Global,
        };
    }
    Resolved {
        value: default,
        source: Source::Default,
    }
}

pub fn resolve(
    profile: &LaunchOverrides,
    pack: &LaunchOverrides,
    global: &LaunchOverrides,
) -> ResolvedLaunch {
    let max = pick(
        profile.max_memory_mb.as_ref(),
        pack.max_memory_mb.as_ref(),
        global.max_memory_mb.as_ref(),
        DEFAULT_MAX_MEMORY_MB,
    );
    // Xms по умолчанию равен Xmx: куча не перевыделяется посреди игры.
    let min = pick(
        profile.min_memory_mb.as_ref(),
        pack.min_memory_mb.as_ref(),
        global.min_memory_mb.as_ref(),
        max.value,
    );
    let min = Resolved {
        value: min.value.min(max.value),
        source: min.source,
    };
    ResolvedLaunch {
        max_memory_mb: max,
        min_memory_mb: min,
        java_path: pick(
            profile.java_path.as_ref().map(|p| Some(p.clone())).as_ref(),
            pack.java_path.as_ref().map(|p| Some(p.clone())).as_ref(),
            global.java_path.as_ref().map(|p| Some(p.clone())).as_ref(),
            None,
        ),
        jvm_args: pick(
            profile.jvm_args.as_ref(),
            pack.jvm_args.as_ref(),
            global.jvm_args.as_ref(),
            Vec::new(),
        ),
        resolution: pick(
            profile.resolution.map(Some).as_ref(),
            pack.resolution.map(Some).as_ref(),
            global.resolution.map(Some).as_ref(),
            None,
        ),
        game_args: pick(
            profile.game_args.as_ref(),
            pack.game_args.as_ref(),
            global.game_args.as_ref(),
            Vec::new(),
        ),
        env: pick(
            profile.env.as_ref(),
            pack.env.as_ref(),
            global.env.as_ref(),
            Default::default(),
        ),
    }
}

/// Аргументы игры, которые задаёт сам лаунчер: их подмена сломала бы вход или изоляцию.
const MANAGED_GAME_ARGS: [&str; 9] = [
    "--accessToken",
    "--uuid",
    "--username",
    "--userType",
    "--xuid",
    "--clientId",
    "--gameDir",
    "--assetsDir",
    "--version",
];

/// Переменные окружения, через которые в Java или процесс можно подгрузить чужой код.
fn env_forbidden(name: &str) -> bool {
    // В Windows имена переменных не различают регистр: java_tool_options = JAVA_TOOL_OPTIONS.
    let name = name.to_ascii_uppercase();
    let name = name.as_str();
    matches!(
        name,
        "JAVA_TOOL_OPTIONS" | "_JAVA_OPTIONS" | "JDK_JAVA_OPTIONS" | "CLASSPATH" | "JAVA_HOME"
    ) || name.starts_with("LD_")
        || name.starts_with("DYLD_")
}

/// Аргументы JVM, через которые можно выполнить команду или загрузить чужой код в обход
/// лаунчера. Для них — пояснение, почему нельзя.
pub fn jvm_arg_forbidden(a: &str) -> Option<&'static str> {
    if a.starts_with("-javaagent") || a.starts_with("-agentpath") || a.starts_with("-agentlib") {
        Some("агенты подключает только лаунчер (authlib-injector для Ely.by)")
    } else if a.starts_with("-XX:OnError") || a.starts_with("-XX:OnOutOfMemoryError") {
        Some("этот аргумент запускает команду, для своих команд есть «Команды до и после запуска»")
    } else if a.starts_with("-Xbootclasspath") || a.starts_with("-Djava.system.class.loader") {
        Some("подмена системных классов Java запрещена")
    } else if [
        "-Djava.library.path",
        "-Dorg.lwjgl.librarypath",
        "-Djna.library.path",
        "-Dfabric.addMods",
        "-Dfabric.loadMods",
    ]
    .iter()
    .any(|p| a.starts_with(p))
    {
        Some("подгрузка библиотек и модов из чужой папки запрещена, моды ставятся через лаунчер")
    } else if a.starts_with('@') || a.starts_with("-XX:Flags") || a.starts_with("-XX:VMOptionsFile")
    {
        // Java читает из такого файла любые аргументы, в том числе запрещённые выше.
        Some("аргументы из файла не принимаются, впишите их сами")
    } else {
        None
    }
}

/// Итоговые настройки перед запуском: то же, что `validate`, но для значений из всех слоёв
/// (сборка, модпак, общие). Туда могли попасть значения в обход интерфейса: импорт чужого
/// инстанса, ручная правка файла. Плюс память не больше, чем есть у компьютера.
pub fn check_resolved(r: &ResolvedLaunch, total_mb: Option<u64>) -> Result<()> {
    let o = LaunchOverrides {
        max_memory_mb: Some(r.max_memory_mb.value),
        min_memory_mb: Some(r.min_memory_mb.value),
        java_path: None,
        jvm_args: Some(r.jvm_args.value.clone()),
        resolution: r.resolution.value,
        game_args: Some(r.game_args.value.clone()),
        env: Some(r.env.value.clone()),
    };
    validate(&o).map_err(|e| {
        Error::invalid(format!(
            "{e}. Исправьте на вкладке «Игра → Запуск и память» или в «Настройках»"
        ))
    })?;
    if let Some(total) = total_mb
        && u64::from(r.max_memory_mb.value) > total
    {
        return Err(Error::invalid(format!(
            "Игре отдано {} МБ памяти, а у компьютера всего {total} МБ. Уменьшите память на вкладке «Игра → Запуск и память»",
            r.max_memory_mb.value
        )));
    }
    Ok(())
}

/// Объём ОЗУ компьютера, МБ: macOS — sysctl, Linux — /proc/meminfo, Windows — PowerShell
/// (без окна консоли). Считается один раз за запуск: ОЗУ не меняется.
pub fn total_memory_mb() -> Option<u64> {
    static CACHE: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *CACHE.get_or_init(detect_memory_mb)
}

fn detect_memory_mb() -> Option<u64> {
    if cfg!(target_os = "macos") {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u64>()
            .ok()
            .map(|b| b / 1_048_576)
    } else if cfg!(target_os = "linux") {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kb: u64 = text
            .lines()
            .find(|l| l.starts_with("MemTotal:"))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()?;
        Some(kb / 1024)
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("powershell");
        c.args([
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let out = c.output().ok()?;
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u64>()
            .ok()
            .map(|b| b / 1_048_576)
    } else {
        None
    }
}

/// Память для модпака на этом компьютере: рекомендация, но не больше трёх четвертей ОЗУ
/// (кратно 512 МБ). `None` — ОЗУ неизвестно или его меньше, чем нужно для 2 ГБ игре.
pub fn fit_memory_mb(suggested: u32, total_mb: Option<u64>) -> Option<u32> {
    let cap = (total_mb? * 3 / 4 / 512 * 512).min(u64::from(u32::MAX)) as u32;
    let mb = suggested.min(cap);
    (mb >= 2048).then_some(mb)
}

/// Диапазон памяти, при котором `memory_advice` молчит: не меньше 2 ГБ и рекомендации сборки,
/// не больше 16 ГБ и трёх четвертей ОЗУ. `None` — если такого диапазона нет (мало ОЗУ).
pub fn memory_range(total_mb: Option<u64>, pack_mb: Option<u32>) -> Option<(u32, u32)> {
    let lo = pack_mb.unwrap_or(0).max(2048);
    let hi = total_mb.map_or(16_384, |t| (t * 3 / 4).min(16_384) as u32);
    (lo <= hi).then_some((lo, hi))
}

/// Советы по памяти: доля от ОЗУ компьютера, рекомендация сборки, крайние значения.
pub fn memory_advice(max_mb: u32, total_mb: Option<u64>, pack_mb: Option<u32>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(total) = total_mb
        && u64::from(max_mb) * 4 > total * 3
    {
        out.push(format!(
            "Отдано {} из {} ГБ памяти компьютера, системе и браузеру может не хватить, игра начнёт тормозить",
            max_mb / 1024,
            total / 1024
        ));
    }
    if let Some(p) = pack_mb
        && max_mb < p
    {
        out.push(format!("Модпак рекомендует не меньше {p} МБ"));
    }
    if max_mb < 2048 {
        out.push(
            "Меньше 2 ГБ слишком мало для современных версий: возможны вылеты из-за нехватки памяти"
                .into(),
        );
    }
    if max_mb > 16_384 {
        out.push(
            "Больше 16 ГБ почти никогда не нужно: длинные паузы сборщика мусора дают подлагивания"
                .into(),
        );
    }
    out
}

/// Проверка значений, введённых пользователем.
pub fn validate(o: &LaunchOverrides) -> Result<()> {
    if let Some(m) = o.max_memory_mb
        && !(512..=262_144).contains(&m)
    {
        return Err(Error::invalid("Память: от 512 МБ до 256 ГБ"));
    }
    if let (Some(min), Some(max)) = (o.min_memory_mb, o.max_memory_mb)
        && min > max
    {
        return Err(Error::invalid(
            "Начальная память (Xms) больше максимальной (Xmx)",
        ));
    }
    if let Some(args) = &o.jvm_args {
        for a in args {
            if a.starts_with("-Xmx") || a.starts_with("-Xms") {
                return Err(Error::invalid(
                    "Память задаётся ползунком, а не аргументами -Xmx/-Xms",
                ));
            }
            if let Some(why) = jvm_arg_forbidden(a) {
                return Err(Error::invalid(format!("{a}: {why}")));
            }
        }
    }
    if let Some(args) = &o.game_args
        && let Some(a) = args
            .iter()
            .find(|a| MANAGED_GAME_ARGS.contains(&a.as_str()))
    {
        return Err(Error::invalid(format!(
            "Аргумент {a} задаёт сам лаунчер, его нельзя менять"
        )));
    }
    if let Some(env) = &o.env {
        for name in env.keys() {
            let valid = name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !valid {
                return Err(Error::invalid(format!(
                    "Имя переменной {name:?}: только латинские буквы, цифры и _, не с цифры"
                )));
            }
            if env_forbidden(name) {
                return Err(Error::invalid(format!(
                    "Переменную {name} задавать нельзя: через неё в игру можно подгрузить посторонний код"
                )));
            }
        }
    }
    if let Some((w, h)) = o.resolution
        && (w < 320 || h < 240)
    {
        return Err(Error::invalid("Разрешение окна меньше 320×240"));
    }
    if let Some((w, h)) = o.resolution
        && (w > 16_384 || h > 16_384)
    {
        return Err(Error::invalid("Разрешение окна больше 16384×16384"));
    }
    Ok(())
}

/// Глобальные настройки лаунчера (`launcher.toml`). Токенов здесь нет.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalSettings {
    #[serde(default)]
    pub launch: LaunchOverrides,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub streamer_mode: bool,
    /// Аккаунт по умолчанию: `провайдер:uuid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_account: Option<String>,
    /// Язык интерфейса: `ru` или `en`.
    #[serde(default = "default_language")]
    pub language: String,
    /// Акцентный цвет интерфейса (CSS-цвет) и масштаб (проценты).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(default = "default_scale")]
    pub ui_scale: u32,
    /// Компактный режим: меньше отступов.
    #[serde(default)]
    pub compact: bool,
    /// Шрифт интерфейса: `system`, `readable` или `serif`.
    #[serde(default = "default_font")]
    pub font: String,
    /// Мастер первого запуска пройден.
    #[serde(default)]
    pub first_run_done: bool,
    /// Бэкап последнего мира перед «рискованным» запуском (моды менялись после прошлой игры).
    #[serde(default = "yes")]
    pub backup_before_risky_launch: bool,
    /// Бэкап последнего мира после выхода из игры.
    #[serde(default)]
    pub backup_after_exit: bool,
    /// Бэкап по расписанию: раз в N дней перед запуском, если в мир играли. 0 — выключено.
    #[serde(default)]
    pub backup_every_days: u32,
    /// Копировать бэкапы миров в свою папку (например, папку облака): каждый N-й, 0 — не
    /// копировать (1.2.0, решение владельца 06.12.2026).
    #[serde(default = "one")]
    pub backup_copy_every: u32,
    /// Куда копировать; пусто — лаунчер спросит при первом бэкапе.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_copy_dir: Option<std::path::PathBuf>,
    /// Ограничение скорости загрузок, КБ/с; 0 — без ограничения.
    #[serde(default)]
    pub download_limit_kbps: u32,
    /// Проверять, вышла ли новая версия Axel' (страница релизов GitHub).
    #[serde(default = "yes")]
    pub check_launcher_updates: bool,
    /// Раз в сутки проверять обновления модов во всех сборках и сообщать о новых.
    #[serde(default = "yes")]
    pub check_mod_updates: bool,
    /// Раз в неделю тихо обновлять Java, которую скачал Axel' (в пределах той же версии).
    #[serde(default = "yes")]
    pub update_java: bool,
    /// «Следить за плавностью игры»: агент пишет FPS, память и сборку мусора, после игры — график.
    #[serde(default = "yes")]
    pub watch_smoothness: bool,
    /// Экономия трафика: выключена, на мобильном интернете (по умолчанию) или всегда.
    #[serde(default)]
    pub traffic_saver: crate::metered::TrafficSaver,
    /// Что из настроек игры общее для всех сборок (пусто — у каждой сборки всё своё).
    #[serde(default)]
    pub shared_options: Vec<crate::shared_options::Part>,
    /// Сколько дней удалённая сборка лежит в корзине целиком (1–60, по умолчанию 30). Потом её
    /// папка удаляется, а рецепт остаётся в истории.
    #[serde(default = "default_trash_days")]
    pub trash_days: u32,
    /// Уведомления системы, когда окно Axel' не на виду: «игра скачана», «игра упала» (идея 44).
    #[serde(default = "yes")]
    pub system_notifications: bool,
    /// Звук у этих уведомлений (идея 64).
    #[serde(default = "yes")]
    pub notification_sound: bool,
    /// Что делать с окном, когда игра запустилась: `ask` (спросить), `minimize`, `tray`, `keep`.
    #[serde(default = "default_on_game_start")]
    pub on_game_start: String,
    /// Канал обновлений: `stable` или `beta` (с предрелизами).
    #[serde(default = "default_channel")]
    pub update_channel: String,
    /// Код комнаты хозяина: закреплён и не меняется после перезапуска (1.1.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_code: Option<String>,
    /// Последняя комната, куда заходили гостем: код подставляется сам.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_room_code: Option<String>,
    /// «Показывать друзьям, где я играю» (1.1.1): по умолчанию включено.
    #[serde(default = "yes")]
    pub show_presence: bool,
}

fn default_channel() -> String {
    "stable".into()
}

fn default_on_game_start() -> String {
    "ask".into()
}

fn default_trash_days() -> u32 {
    30
}

fn default_theme() -> String {
    "dark".into()
}
fn default_language() -> String {
    "ru".into()
}
fn default_font() -> String {
    "system".into()
}
fn default_scale() -> u32 {
    100
}
fn one() -> u32 {
    1
}

fn yes() -> bool {
    true
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            launch: LaunchOverrides::default(),
            theme: default_theme(),
            streamer_mode: false,
            default_account: None,
            language: default_language(),
            accent: None,
            ui_scale: default_scale(),
            compact: false,
            font: default_font(),
            first_run_done: false,
            backup_before_risky_launch: true,
            backup_after_exit: false,
            backup_every_days: 0,
            backup_copy_every: 1,
            backup_copy_dir: None,
            download_limit_kbps: 0,
            check_launcher_updates: true,
            check_mod_updates: true,
            update_java: true,
            watch_smoothness: true,
            traffic_saver: crate::metered::TrafficSaver::Auto,
            shared_options: Vec::new(),
            trash_days: default_trash_days(),
            system_notifications: true,
            notification_sound: true,
            on_game_start: default_on_game_start(),
            update_channel: default_channel(),
            room_code: None,
            last_room_code: None,
            show_presence: true,
        }
    }
}

impl GlobalSettings {
    /// Прочитать настройки. Битый файл не ломает запуск: берутся умолчания, а файл
    /// сохраняется рядом как `launcher.toml.broken-…`.
    pub fn load(data: &DataDir) -> Result<Self> {
        let path = data.launcher_toml();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(Error::io(&path, e)),
        };
        match toml::from_str(&text) {
            Ok(s) => Ok(s),
            Err(_) => {
                let aside = crate::paths::unique_sibling(&path, "broken");
                let _ = std::fs::rename(&path, aside);
                Ok(Self::default())
            }
        }
    }

    pub fn save(&self, data: &DataDir) -> Result<()> {
        validate(&self.launch)?;
        let text = toml::to_string_pretty(self).map_err(|e| Error::parse("launcher.toml", e))?;
        write_atomic(&data.launcher_toml(), text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_read_from_files_are_forbidden() {
        for a in [
            "@/tmp/args.txt",
            "@config/args",
            "-XX:Flags=/tmp/f",
            "-XX:VMOptionsFile=/tmp/v",
            "-Djava.system.class.loader=evil.Loader",
            "-Dorg.lwjgl.librarypath=/tmp/evil",
            "-Djava.library.path=/tmp/evil",
            "-Dfabric.addMods=/tmp/evil.jar",
        ] {
            assert!(jvm_arg_forbidden(a).is_some(), "{a}");
        }
        assert!(jvm_arg_forbidden("-XX:+UseG1GC").is_none());
        assert!(jvm_arg_forbidden("-Dfml.ignorePatchDiscrepancies=true").is_none());
        assert!(env_forbidden("java_tool_options"));
        assert!(env_forbidden("Classpath"));
        assert!(!env_forbidden("MESA_GL_VERSION_OVERRIDE"));
    }

    #[test]
    fn launch_rejects_values_that_bypassed_the_interface() {
        let ok = LaunchOverrides::default();
        let with = |o: LaunchOverrides| check_resolved(&resolve(&o, &ok, &ok), Some(16_384));
        assert!(with(LaunchOverrides::default()).is_ok());
        for bad in [
            LaunchOverrides {
                max_memory_mb: Some(0),
                ..Default::default()
            },
            LaunchOverrides {
                max_memory_mb: Some(u32::MAX),
                ..Default::default()
            },
            LaunchOverrides {
                max_memory_mb: Some(32_768),
                ..Default::default()
            },
            LaunchOverrides {
                resolution: Some((0, 0)),
                ..Default::default()
            },
            LaunchOverrides {
                resolution: Some((100_000, 100_000)),
                ..Default::default()
            },
            LaunchOverrides {
                game_args: Some(vec!["--username".into(), "Hacker".into()]),
                ..Default::default()
            },
            LaunchOverrides {
                jvm_args: Some(vec!["@/tmp/a".into()]),
                ..Default::default()
            },
        ] {
            assert!(with(bad.clone()).is_err(), "{bad:?}");
        }
        // 32 ГБ при 16 ГБ ОЗУ — нельзя; если ОЗУ неизвестно — только общие границы.
        let big = LaunchOverrides {
            max_memory_mb: Some(32_768),
            ..Default::default()
        };
        assert!(check_resolved(&resolve(&big, &ok, &ok), None).is_ok());
    }

    #[test]
    fn pack_memory_fits_the_computer() {
        assert_eq!(fit_memory_mb(6144, Some(16_384)), Some(6144));
        assert_eq!(
            fit_memory_mb(8192, Some(8192)),
            Some(6144),
            "не больше 3/4 ОЗУ"
        );
        assert_eq!(fit_memory_mb(4096, Some(2048)), None, "слишком мало ОЗУ");
        assert_eq!(fit_memory_mb(4096, None), None);
    }

    #[test]
    fn nearest_level_wins_and_source_is_known() {
        let profile = LaunchOverrides {
            max_memory_mb: Some(8192),
            ..Default::default()
        };
        let pack = LaunchOverrides {
            max_memory_mb: Some(6144),
            jvm_args: Some(vec!["-XX:+UseG1GC".into()]),
            ..Default::default()
        };
        let global = LaunchOverrides {
            java_path: Some("/opt/java".into()),
            jvm_args: Some(vec!["-Dglobal".into()]),
            ..Default::default()
        };
        let r = resolve(&profile, &pack, &global);
        assert_eq!(
            r.max_memory_mb,
            Resolved {
                value: 8192,
                source: Source::Profile
            }
        );
        assert_eq!(r.jvm_args.source, Source::Pack);
        assert_eq!(
            r.java_path.value.as_deref(),
            Some(std::path::Path::new("/opt/java"))
        );
        assert_eq!(r.java_path.source, Source::Global);
        assert_eq!(r.resolution.source, Source::Default);
        assert_eq!(r.min_memory_mb.value, 8192, "Xms = Xmx по умолчанию");
    }

    #[test]
    fn defaults_without_overrides() {
        let r = resolve(
            &Default::default(),
            &Default::default(),
            &Default::default(),
        );
        assert_eq!(r.max_memory_mb.value, DEFAULT_MAX_MEMORY_MB);
        assert_eq!(r.max_memory_mb.source, Source::Default);
        assert!(r.jvm_args.value.is_empty());
    }

    #[test]
    fn validation() {
        assert!(
            validate(&LaunchOverrides {
                max_memory_mb: Some(100),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            validate(&LaunchOverrides {
                min_memory_mb: Some(4096),
                max_memory_mb: Some(2048),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            validate(&LaunchOverrides {
                jvm_args: Some(vec!["-Xmx2G".into()]),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            validate(&LaunchOverrides {
                jvm_args: Some(vec!["-javaagent:x.jar".into()]),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            validate(&LaunchOverrides {
                jvm_args: Some(vec!["-XX:+UseZGC".into()]),
                ..Default::default()
            })
            .is_ok()
        );
    }

    #[test]
    fn broken_settings_file_is_kept_aside() {
        let root = std::env::temp_dir().join(format!("axel-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let data = DataDir::new(&root);
        std::fs::write(data.launcher_toml(), "not = [valid").unwrap();
        let s = GlobalSettings::load(&data).unwrap();
        assert_eq!(s.theme, "dark");
        assert!(
            std::fs::read_dir(&root)
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().contains("broken"))
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn game_args_and_env_are_checked() {
        let ok = LaunchOverrides {
            game_args: Some(vec!["--fullscreen".into()]),
            env: Some([("MESA_GL_VERSION_OVERRIDE".to_string(), "4.5".to_string())].into()),
            ..Default::default()
        };
        assert!(validate(&ok).is_ok());
        for bad in ["--accessToken", "--uuid", "--gameDir", "--username"] {
            let o = LaunchOverrides {
                game_args: Some(vec![bad.into(), "x".into()]),
                ..Default::default()
            };
            assert!(validate(&o).is_err(), "{bad}");
        }
        for bad in [
            "JAVA_TOOL_OPTIONS",
            "_JAVA_OPTIONS",
            "JDK_JAVA_OPTIONS",
            "LD_PRELOAD",
            "DYLD_INSERT_LIBRARIES",
            "1BAD",
            "A B",
        ] {
            let o = LaunchOverrides {
                env: Some([(bad.to_string(), "x".to_string())].into()),
                ..Default::default()
            };
            assert!(validate(&o).is_err(), "{bad}");
        }
    }

    #[test]
    fn memory_range_matches_advice() {
        for (total, pack) in [
            (Some(16_384), None),
            (Some(8192), Some(4096)),
            (None, Some(6144)),
            (Some(65_536), None),
        ] {
            let (lo, hi) = memory_range(total, pack).unwrap();
            for mb in [lo, (lo + hi) / 2, hi] {
                assert!(
                    memory_advice(mb, total, pack).is_empty(),
                    "{mb} МБ при {total:?}/{pack:?}"
                );
            }
            assert!(!memory_advice(hi + 512, total, pack).is_empty());
        }
        assert_eq!(memory_range(Some(2048), None), None);
    }

    #[test]
    fn memory_advice_warns_on_extremes() {
        // Почти вся память компьютера.
        assert!(
            memory_advice(15_000, Some(16_384), None)
                .iter()
                .any(|w| w.contains("системе"))
        );
        // Сборка рекомендует больше.
        assert!(
            memory_advice(4096, Some(32_768), Some(8192))
                .iter()
                .any(|w| w.contains("8192"))
        );
        // Слишком мало для современной игры.
        assert!(
            memory_advice(1024, Some(16_384), None)
                .iter()
                .any(|w| w.contains("мало"))
        );
        // Очень много — паузы сборщика мусора.
        assert!(
            memory_advice(24_576, Some(65_536), None)
                .iter()
                .any(|w| w.contains("16 ГБ"))
        );
        assert!(memory_advice(6144, Some(16_384), None).is_empty());
    }

    #[test]
    fn jvm_args_cannot_run_or_load_foreign_code() {
        for bad in [
            "-XX:OnOutOfMemoryError=calc",
            "-XX:OnError=sh x",
            "-agentpath:/tmp/a.so",
            "-agentlib:jdwp=x",
            "-javaagent:x.jar",
            "-Xbootclasspath/a:x.jar",
        ] {
            let o = LaunchOverrides {
                jvm_args: Some(vec![bad.into()]),
                ..Default::default()
            };
            assert!(validate(&o).is_err(), "{bad}");
        }
        let ok = LaunchOverrides {
            jvm_args: Some(vec!["-XX:+UseG1GC".into(), "-Dfoo=bar".into()]),
            ..Default::default()
        };
        assert!(validate(&ok).is_ok());
    }
}
