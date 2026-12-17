//! Русификация модов: поиск готовых переводов-ресурспаков на Modrinth.
//! Есть ли у мода русский язык, решает `mods::Russian` по языковым файлам.

use crate::catalog::{self, Filters, ProjectType, SearchHit};
use crate::error::Result;

/// Слова, по которым ресурспак похож на русский перевод.
const RUSSIAN_MARKS: [&str; 5] = [
    "рус", // не текст интерфейса
    "russian",
    "ru_ru",
    "перевод", // не текст интерфейса
    "russif",
];

/// Похож ли ресурспак на перевод этого мода: упоминает мод и русский язык.
fn relevant(hit: &SearchHit, needles: &[String]) -> bool {
    let text = format!("{} {}", hit.title, hit.description).to_lowercase();
    needles.iter().any(|n| text.contains(n.as_str()))
        && RUSSIAN_MARKS.iter().any(|m| text.contains(m))
}

/// Готовые русификаторы мода для версии игры, самые скачиваемые первыми (не больше 8).
/// `name` — название мода, `mod_id` — его идентификатор (`create`, `sodium`).
pub async fn find_packs(name: &str, mod_id: &str, game_version: &str) -> Result<Vec<SearchHit>> {
    let needles: Vec<String> = [name, mod_id]
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| s.chars().count() >= 3)
        .collect();
    let filters = Filters::default();
    let mut hits: Vec<SearchHit> = Vec::new();
    for query in [
        format!("{name} russian"),
        format!("{name} русский"), // не текст интерфейса
    ] {
        let found = catalog::search(
            &query,
            ProjectType::Resourcepack,
            &[],
            game_version,
            0,
            &filters,
        )
        .await?;
        for h in found.hits {
            if relevant(&h, &needles) && !hits.iter().any(|x| x.project_id == h.project_id) {
                hits.push(h);
            }
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.downloads));
    hits.truncate(8);
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(title: &str, description: &str) -> SearchHit {
        SearchHit {
            project_id: title.into(),
            slug: title.into(),
            title: title.into(),
            description: description.into(),
            categories: vec![],
            client_side: String::new(),
            server_side: String::new(),
            downloads: 0,
            icon_url: None,
            author: String::new(),
        }
    }

    #[test]
    fn picks_russian_packs_of_this_mod() {
        let n = vec!["create".to_string()];
        assert!(relevant(&hit("Create: Russified", "Переводит аддоны"), &n));
        assert!(relevant(&hit("RLT for Create", "Russian translation"), &n));
        // Перевод другого мода и не перевод вовсе — мимо.
        assert!(!relevant(&hit("Sodium Russian", "перевод"), &n));
        assert!(!relevant(&hit("Create Textures", "HD textures"), &n));
    }

    /// Сеть: для Create под 1.20.1 находится хотя бы один русификатор.
    #[tokio::test]
    #[ignore = "нужна сеть: Modrinth"]
    async fn finds_create_translation() {
        let hits = find_packs("Create", "create", "1.20.1").await.unwrap();
        assert!(!hits.is_empty());
    }
}
