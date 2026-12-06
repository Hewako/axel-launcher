//! Forge: список версий из Maven Forge. Установка — тем же исполнителем установщика, что у
//! NeoForge (`neoforge::FORGE`): формат `install_profile.json` (spec 0 и 1) и процессоры у них
//! общие. Сверено по установщикам 26.3-66.1.9 и 1.20.1-47.4.28 (21.11.2026).
//!
//! Версия Forge в профиле хранится короткой (`47.4.28`, как в `.mrpack` и у Prism), а в Maven
//! она полная: `1.20.1-47.4.28`.

use crate::error::Result;
use std::collections::HashMap;

use super::LoaderVersion;

const METADATA: &str =
    "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
const PROMOTIONS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";

/// Версии игры, для которых у Forge установщик нового формата (`install_profile.json` + отдельный
/// `version.json`, как у NeoForge): 1.14 и новее, 1.13.2 (только бета-версии Forge) и 1.12.2.
/// У 1.12.2 процессоров нет: Forge лежит внутри установщика, игра идёт через launchwrapper
/// (`minecraftArguments` с `--tweakClass`). Сверено по установщикам 1.12.2-14.23.5.2860 и
/// 1.13.2-25.0.223 (06.12.2026).
pub fn supported_game(game: &str) -> bool {
    let parts: Vec<u32> = match game.split('.').map(str::parse).collect() {
        Ok(p) => p,
        Err(_) => return false, // снапшоты и пререлизы Forge не выпускает
    };
    match parts.as_slice() {
        [1, 12, 2] | [1, 13, 2] => true,
        [1, minor, ..] => *minor >= 14,
        [year, ..] => *year >= 25,
        _ => false,
    }
}

/// Первая сборка Forge 1.12.2 с установщиком нового формата. В более старых `install_profile.json`
/// старого вида (`install` + `versionInfo`), часть их библиотек в Maven уже не найти.
const FIRST_NEW_1_12_2: &str = "14.23.5.2851";
/// Чем заменить старую сборку 1.12.2 (рекомендованная Forge на 06.12.2026). Все сборки 14.23.5
/// совместимы по модам, так модпаки на старой сборке тоже запускаются.
const FALLBACK_1_12_2: &str = "14.23.5.2859";

/// Ставится ли эта версия Forge установщиком Axel'.
fn installable(game: &str, version: &str) -> bool {
    game != "1.12.2" || version_key(version) >= version_key(FIRST_NEW_1_12_2)
}

/// Версия, которую поставим вместо запрошенной: старая сборка 1.12.2 (модпак, импорт из
/// другого лаунчера) меняется на [`FALLBACK_1_12_2`], остальные — как есть.
pub fn installable_version(game: &str, version: &str) -> String {
    let short = version.strip_prefix(&format!("{game}-")).unwrap_or(version);
    if installable(game, short) {
        short.to_string()
    } else {
        FALLBACK_1_12_2.to_string()
    }
}

/// Полная версия в Maven Forge: `1.20.1` + `47.4.28` → `1.20.1-47.4.28`.
pub fn maven_version(game: &str, version: &str) -> String {
    if version.starts_with(&format!("{game}-")) {
        version.to_string()
    } else {
        format!("{game}-{version}")
    }
}

/// Номер версии Forge по частям: `36.2.34` → [36, 2, 34]. Нечисловые части — как 0.
fn version_key(v: &str) -> Vec<u64> {
    v.split(['.', '-'])
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// Версии Forge для версии игры из `maven-metadata.xml`, новые первыми. Порядок в файле не
/// гарантирован (у 1.16.5 он перемешан), поэтому сортируем по номеру. Если у Forge есть
/// «рекомендованная» версия, более новые помечены нестабильными — по умолчанию выбирается
/// рекомендованная, как в установщике Forge.
fn parse_versions(xml: &str, game: &str, recommended: Option<&str>) -> Vec<LoaderVersion> {
    let prefix = format!("{game}-");
    let mut out: Vec<String> = xml
        .split("<version>")
        .skip(1)
        .filter_map(|s| s.split_once("</version>").map(|(v, _)| v.trim()))
        .filter_map(|v| v.strip_prefix(&prefix))
        // Старые ветки вида `10.13.4.1614-1.7.10` — не наш формат.
        .filter(|v| !v.contains('-') && installable(game, v))
        .map(str::to_string)
        .collect();
    out.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
    out.dedup();
    let rec = recommended
        .filter(|r| out.iter().any(|v| v == r))
        .map(version_key);
    out.into_iter()
        .map(|v| LoaderVersion {
            stable: rec.as_ref().is_none_or(|r| version_key(&v) <= *r),
            version: v,
        })
        .collect()
}

pub async fn versions(game: &str) -> Result<Vec<LoaderVersion>> {
    if !supported_game(game) {
        return Ok(Vec::new());
    }
    let xml = crate::net::get_text(METADATA).await?;
    #[derive(serde::Deserialize)]
    struct Promos {
        promos: HashMap<String, String>,
    }
    // Без списка рекомендованных версий всё равно можно выбрать версию — просто без подсказки.
    let promos = crate::net::get_json::<Promos>(PROMOTIONS).await.ok();
    let recommended = promos
        .as_ref()
        .and_then(|p| p.promos.get(&format!("{game}-recommended")))
        .map(String::as_str);
    Ok(parse_versions(&xml, game, recommended))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_games() {
        assert!(supported_game("1.20.1"));
        assert!(supported_game("1.17"));
        assert!(supported_game("26.3"));
        assert!(supported_game("26.1.2"));
        assert!(supported_game("1.16.5"));
        assert!(supported_game("1.14.4"));
        assert!(supported_game("1.13.2"));
        assert!(supported_game("1.12.2"));
        assert!(!supported_game("1.13"));
        assert!(!supported_game("1.12.1"));
        assert!(!supported_game("1.7.10"));
        assert!(!supported_game("26.4-snapshot-2"));
        assert!(!supported_game("b1.7.3"));
    }

    #[test]
    fn maven_versions() {
        assert_eq!(maven_version("1.20.1", "47.4.28"), "1.20.1-47.4.28");
        assert_eq!(maven_version("1.20.1", "1.20.1-47.4.28"), "1.20.1-47.4.28");
        assert_eq!(maven_version("26.3", "66.1.9"), "26.3-66.1.9");
        // Старые сборки 1.12.2 — со старым установщиком: берём рекомендованную.
        assert_eq!(
            installable_version("1.12.2", "14.23.5.2860"),
            "14.23.5.2860"
        );
        assert_eq!(
            installable_version("1.12.2", "14.23.5.2847"),
            "14.23.5.2859"
        );
        assert_eq!(
            installable_version("1.12.2", "1.12.2-14.23.4.2705"),
            "14.23.5.2859"
        );
        assert_eq!(installable_version("1.20.1", "47.4.28"), "47.4.28");
    }

    #[test]
    fn versions_from_metadata() {
        let xml = "<metadata><versioning><versions>\
            <version>1.20.1-47.4.27</version><version>1.20.1-47.4.28</version>\
            <version>1.20.1-47.4.29</version><version>1.20.10-1.0.0</version>\
            <version>1.7.10-10.13.4.1614-1.7.10</version><version>26.3-66.1.9</version>\
            </versions></versioning></metadata>";
        let v = parse_versions(xml, "1.20.1", Some("47.4.28"));
        let got: Vec<(&str, bool)> = v.iter().map(|x| (x.version.as_str(), x.stable)).collect();
        assert_eq!(
            got,
            [("47.4.29", false), ("47.4.28", true), ("47.4.27", true)],
            "новые первыми, новее рекомендованной, нестабильные, чужие версии игры не попали"
        );
        // Порядок в файле перемешан (как у 1.16.5) — всё равно новые первыми.
        let mixed = "<version>1.16.5-36.0.0</version><version>1.16.5-36.2.34</version>\
            <version>1.16.5-36.0.22</version><version>1.16.5-36.2.42</version>";
        let got: Vec<(String, bool)> = parse_versions(mixed, "1.16.5", Some("36.2.34"))
            .into_iter()
            .map(|x| (x.version, x.stable))
            .collect();
        assert_eq!(
            got,
            [
                ("36.2.42".into(), false),
                ("36.2.34".into(), true),
                ("36.0.22".into(), true),
                ("36.0.0".into(), true)
            ]
        );
        // Без рекомендованной все версии стабильные.
        assert!(parse_versions(xml, "26.3", None).iter().all(|x| x.stable));
        assert!(parse_versions(xml, "1.7.10", None).is_empty());
        let old = "<version>1.12.2-14.23.5.2860</version><version>1.12.2-14.23.5.2851</version>\
            <version>1.12.2-14.23.5.2847</version>";
        let got: Vec<String> = parse_versions(old, "1.12.2", None)
            .into_iter()
            .map(|x| x.version)
            .collect();
        assert_eq!(
            got,
            ["14.23.5.2860", "14.23.5.2851"],
            "старый установщик не предлагаем"
        );
    }
}
