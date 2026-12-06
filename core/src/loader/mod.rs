//! Загрузчики модов. Каждый — отдельный адаптер со своей схемой установки, без «универсальной
//! магии». Fabric и Quilt описывают установку профилем JSON поверх ванили (без запуска
//! установщика). NeoForge и Forge — профиль из установщика плюс процессоры (см. `neoforge`);
//! Forge — для Minecraft 1.12.2, 1.13.2 и 1.14 и новее (`forge::supported_game`).

pub mod forge;
pub mod neoforge;

use crate::error::{Error, Result};
use crate::metadata::{self, VersionJson};
use crate::paths::DataDir;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Vanilla,
    Fabric,
    Quilt,
    NeoForge,
    Forge,
}

impl LoaderKind {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "vanilla" | "" => Ok(Self::Vanilla),
            "fabric" => Ok(Self::Fabric),
            "quilt" => Ok(Self::Quilt),
            "neoforge" => Ok(Self::NeoForge),
            "forge" => Ok(Self::Forge),
            other => Err(Error::invalid(format!("Неизвестный загрузчик: {other}"))),
        }
    }
    pub fn display(self) -> &'static str {
        match self {
            Self::Vanilla => "Vanilla",
            Self::Fabric => "Fabric",
            Self::Quilt => "Quilt",
            Self::NeoForge => "NeoForge",
            Self::Forge => "Forge",
        }
    }
    /// Можно ли поставить этот загрузчик на эту версию игры (Forge — только 1.17 и новее).
    pub fn supports(self, game: &str) -> bool {
        self.is_supported() && (self != Self::Forge || forge::supported_game(game))
    }
    pub fn is_supported(self) -> bool {
        matches!(
            self,
            Self::Vanilla | Self::Fabric | Self::Quilt | Self::NeoForge | Self::Forge
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoaderVersion {
    pub version: String,
    pub stable: bool,
}

/// Версии загрузчика для версии игры (новые первыми). Пустой список — загрузчик эту версию
/// игры не поддерживает.
pub async fn versions(kind: LoaderKind, game: &str) -> Result<Vec<LoaderVersion>> {
    metadata::file_safe(game)?;
    match kind {
        LoaderKind::Vanilla => Ok(Vec::new()),
        LoaderKind::Fabric => fabric::versions(game).await,
        LoaderKind::Quilt => quilt::versions(game).await,
        LoaderKind::NeoForge => neoforge::versions(game).await,
        LoaderKind::Forge => forge::versions(game).await,
    }
}

/// Сравнение версий загрузчиков: `0.29.2` > `0.25.0-beta.1` > `0.24.0`; пред-релиз
/// (`-beta.N`) младше релиза с теми же числами. Для версий игры не используется —
/// там порядок берётся из манифеста.
pub fn compare_loader_versions(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(v: &str) -> (Vec<u64>, Option<Vec<u64>>) {
        let (main, pre) = match v.split_once('-') {
            Some((m, p)) => (m, Some(p)),
            None => (v, None),
        };
        let nums = |s: &str| -> Vec<u64> {
            s.split(|c: char| !c.is_ascii_digit())
                .filter(|p| !p.is_empty())
                .filter_map(|p| p.parse().ok())
                .collect()
        };
        (nums(main), pre.map(nums))
    }
    let (am, ap) = split(a);
    let (bm, bp) = split(b);
    am.cmp(&bm).then_with(|| match (ap, bp) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(x), Some(y)) => x.cmp(&y),
    })
}

/// Версия загрузчика по умолчанию — последняя стабильная, иначе последняя.
pub fn default_version(list: &[LoaderVersion]) -> Option<&LoaderVersion> {
    list.iter().find(|v| v.stable).or_else(|| list.first())
}

/// Загрузчики, которые ставятся своим установщиком с процессорами.
pub fn installer_flavor(kind: LoaderKind) -> Option<&'static neoforge::Flavor> {
    match kind {
        LoaderKind::NeoForge => Some(&neoforge::NEOFORGE),
        LoaderKind::Forge => Some(&neoforge::FORGE),
        _ => None,
    }
}

/// Проверить совместимость и выбрать версию загрузчика — до скачивания чего-либо.
pub async fn resolve_version(
    kind: LoaderKind,
    game: &str,
    requested: Option<&str>,
) -> Result<Option<String>> {
    if kind == LoaderKind::Vanilla {
        return Ok(None);
    }
    // Старая сборка Forge 1.12.2 из модпака или другого лаунчера — на совместимую новую.
    let upgraded = (kind == LoaderKind::Forge)
        .then(|| requested.map(|v| forge::installable_version(game, v)))
        .flatten();
    let requested = upgraded.as_deref().or(requested);
    let list = versions(kind, game).await?;
    if list.is_empty() {
        return Err(Error::invalid(format!(
            "{} не поддерживает Minecraft {game}. Выберите другую версию игры или загрузчик.",
            kind.display()
        )));
    }
    match requested {
        Some(v) if list.iter().any(|l| l.version == v) => Ok(Some(v.to_string())),
        Some(v) => Err(Error::invalid(format!(
            "{} {v} нет для Minecraft {game}",
            kind.display()
        ))),
        None => Ok(default_version(&list).map(|v| v.version.clone())),
    }
}

/// Полный JSON версии с загрузчиком (профиль загрузчика наложен на ваниль).
pub async fn resolve_profile(
    data: &DataDir,
    kind: LoaderKind,
    game: &str,
    loader_version: Option<&str>,
) -> Result<VersionJson> {
    let vanilla = metadata::vanilla_version(data, game).await?;
    let (child, cache_name) = match kind {
        LoaderKind::Vanilla => return Ok(vanilla),
        LoaderKind::Fabric | LoaderKind::Quilt => {
            let lv =
                loader_version.ok_or_else(|| Error::invalid("Не указана версия загрузчика"))?;
            metadata::file_safe(lv)?;
            let name = format!("{}-{lv}-{game}", kind.display().to_ascii_lowercase());
            let url = match kind {
                LoaderKind::Fabric => fabric::profile_url(game, lv),
                _ => quilt::profile_url(game, lv),
            };
            let text = match crate::net::get_text(&url).await {
                Ok(t) => {
                    metadata::cache_json(data, "loaders", &name, &t)?;
                    t
                }
                Err(e) => metadata::read_cached_json(data, "loaders", &name).ok_or(e)?,
            };
            (VersionJson::parse(&text)?, name)
        }
        LoaderKind::NeoForge | LoaderKind::Forge => {
            let f = installer_flavor(kind).expect("NeoForge и Forge ставятся установщиком");
            let lv = loader_version
                .ok_or_else(|| Error::invalid(format!("Не указана версия {}", f.name)))?;
            (
                neoforge::profile(data, f, game, lv).await?,
                format!(
                    "{}-{lv}",
                    if kind == LoaderKind::Forge {
                        "forge"
                    } else {
                        "neoforge"
                    }
                ),
            )
        }
    };
    if child.inherits_from.as_deref() != Some(game) {
        return Err(Error::invalid(format!(
            "Профиль {cache_name} наследует {:?}, а не {game}",
            child.inherits_from
        )));
    }
    Ok(child.merged_onto(vanilla))
}

#[derive(Debug, Clone, Deserialize)]
struct LoaderInfo {
    version: String,
    #[serde(default)]
    stable: Option<bool>,
}

/// Общие списки загрузчиков (одинаковые для всех версий игры) — запоминаем на 15 минут, чтобы
/// переключение версии игры и загрузчика в «Новом профиле» не ходило в сеть каждый раз.
/// Раньше брали список «для этой версии игры»: 600–730 КБ, на медленной сети он обрывался.
async fn cached_json<T: serde::de::DeserializeOwned + Clone + Send + 'static>(
    url: &str,
) -> Result<T> {
    use std::any::Any;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    type Entry = (Instant, Box<dyn Any + Send>);
    static CACHE: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);
    const TTL: Duration = Duration::from_secs(15 * 60);
    if let Some((at, v)) = CACHE
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .get(url)
        && at.elapsed() < TTL
        && let Some(v) = v.downcast_ref::<T>()
    {
        return Ok(v.clone());
    }
    let v: T = crate::net::get_json(url).await?;
    CACHE
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(url.to_string(), (Instant::now(), Box::new(v.clone())));
    Ok(v)
}

#[derive(Debug, Clone, Deserialize)]
struct GameEntry {
    version: String,
}

mod fabric {
    use super::*;
    const META: &str = "https://meta.fabricmc.net/v2";

    pub fn profile_url(game: &str, loader: &str) -> String {
        format!(
            "{META}/versions/loader/{}/{}/profile/json",
            urlencoding::encode(game),
            urlencoding::encode(loader)
        )
    }

    pub async fn versions(game: &str) -> Result<Vec<LoaderVersion>> {
        // Версия игры поддерживается, если для неё есть intermediary (ответ — сотня байт).
        let url = format!("{META}/versions/intermediary/{}", urlencoding::encode(game));
        let intermediary: Vec<serde_json::Value> = cached_json(&url).await?;
        if intermediary.is_empty() {
            return Ok(Vec::new());
        }
        let list: Vec<LoaderInfo> = cached_json(&format!("{META}/versions/loader")).await?;
        Ok(list
            .into_iter()
            .map(|l| LoaderVersion {
                stable: l.stable.unwrap_or(false),
                version: l.version,
            })
            .collect())
    }
}

mod quilt {
    use super::*;
    const META: &str = "https://meta.quiltmc.org/v3";

    pub fn profile_url(game: &str, loader: &str) -> String {
        format!(
            "{META}/versions/loader/{}/{}/profile/json",
            urlencoding::encode(game),
            urlencoding::encode(loader)
        )
    }

    /// У Quilt нет флага stable: предварительные версии видны по суффиксу (`-beta.9`).
    pub fn is_stable(version: &str) -> bool {
        !version.contains('-')
    }

    pub async fn versions(game: &str) -> Result<Vec<LoaderVersion>> {
        // Поддерживаемые версии игры (25 КБ) и все версии загрузчика (145 КБ) — вместо
        // ответа «для этой версии» на 730 КБ, который на медленной сети обрывался.
        let games: Vec<GameEntry> = cached_json(&format!("{META}/versions/game")).await?;
        if !games.iter().any(|g| g.version == game) {
            return Ok(Vec::new());
        }
        let list: Vec<LoaderInfo> = cached_json(&format!("{META}/versions/loader")).await?;
        // meta.quiltmc.org отдаёт версии не по порядку (проверено 21.10.2026) — сортируем.
        let mut out: Vec<LoaderVersion> = list
            .into_iter()
            .map(|l| LoaderVersion {
                stable: l.stable.unwrap_or_else(|| is_stable(&l.version)),
                version: l.version,
            })
            .collect();
        out.sort_by(|a, b| compare_loader_versions(&b.version, &a.version));
        Ok(out)
    }

    #[cfg(test)]
    #[test]
    fn beta_is_not_stable() {
        assert!(!is_stable("0.20.0-beta.9"));
        assert!(is_stable("0.29.2"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_parse() {
        assert_eq!(LoaderKind::parse("Fabric").unwrap(), LoaderKind::Fabric);
        assert_eq!(LoaderKind::parse("vanilla").unwrap(), LoaderKind::Vanilla);
        assert!(LoaderKind::parse("rift").is_err());
        assert!(LoaderKind::NeoForge.is_supported());
        assert!(LoaderKind::Forge.is_supported());
    }

    #[test]
    fn loader_version_order() {
        let mut v = vec![
            "0.20.0-beta.9",
            "0.24.0",
            "0.25.0-beta.1",
            "0.20.0-beta.10",
            "0.29.2",
            "0.16.1-beta.3",
        ];
        v.sort_by(|a, b| compare_loader_versions(b, a));
        assert_eq!(
            v,
            [
                "0.29.2",
                "0.25.0-beta.1",
                "0.24.0",
                "0.20.0-beta.10",
                "0.20.0-beta.9",
                "0.16.1-beta.3"
            ]
        );
        assert_eq!(
            compare_loader_versions("1.0", "1.0-beta"),
            std::cmp::Ordering::Greater
        );
    }

    #[test]
    fn default_prefers_stable() {
        let list = vec![
            LoaderVersion {
                version: "0.20.1".into(),
                stable: false,
            },
            LoaderVersion {
                version: "0.19.2".into(),
                stable: true,
            },
        ];
        assert_eq!(default_version(&list).unwrap().version, "0.19.2");
        let only_beta = vec![LoaderVersion {
            version: "0.1-beta".into(),
            stable: false,
        }];
        assert_eq!(default_version(&only_beta).unwrap().version, "0.1-beta");
        assert!(default_version(&[]).is_none());
    }

    #[test]
    fn quilt_profile_parses_and_merges() {
        let dir = format!("{}/tests/fixtures/versions", env!("CARGO_MANIFEST_DIR"));
        let child = VersionJson::parse(
            &std::fs::read_to_string(format!("{dir}/quilt-loader-1.21.11.json")).unwrap(),
        )
        .unwrap();
        let parent =
            VersionJson::parse(&std::fs::read_to_string(format!("{dir}/1.21.11.json")).unwrap())
                .unwrap();
        assert_eq!(child.inherits_from.as_deref(), Some("1.21.11"));
        let merged = child.merged_onto(parent);
        assert!(merged.main_class.unwrap().starts_with("org.quiltmc"));
        // У библиотек Quilt хэшей в профиле нет — установщик возьмёт их из Maven.
        assert!(merged.libraries[0].main_artifact().unwrap().sha1.is_none());
    }

    #[tokio::test]
    #[ignore = "сеть: meta.fabricmc.net и meta.quiltmc.org"]
    async fn real_loader_lists() {
        let f = versions(LoaderKind::Fabric, "26.3").await.unwrap();
        assert!(!f.is_empty());
        let q = versions(LoaderKind::Quilt, "1.21.11").await.unwrap();
        assert!(!q.is_empty());
        assert!(
            resolve_version(LoaderKind::Fabric, "rd-132211", None)
                .await
                .is_err()
        );
    }
}
