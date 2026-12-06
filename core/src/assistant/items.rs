//! Словарь предметов сборки для помощника: id, русское и английское название.
//!
//! Маленькая модель плохо помнит id предметов и путает русские слова («палки» — не доски),
//! поэтому названия берутся из языковых файлов самой игры и модов: модель ищет предмет по словам
//! игрока, а лаунчер сам превращает «палка» в `minecraft:stick` и пишет понятную карточку.

use crate::instance::InstanceStore;
use crate::paths::DataDir;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// Языковой файл не больше 16 МБ (у крупных модов — около 2 МБ).
const LANG_MAX: u64 = 16 * 1024 * 1024;
/// Сколько модов просматривать: больше в сборках почти не бывает.
const MODS_MAX: usize = 600;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub ru: String,
    pub en: String,
}

#[derive(Debug, Default)]
pub struct Items {
    list: Vec<Item>,
    /// Известные id предметов и теги игры (`#minecraft:…`).
    known: HashSet<String>,
    /// Пространства имён, о которых что-то известно (игра и моды с языковыми файлами).
    namespaces: HashSet<String>,
}

fn read_zip_text(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let bytes = crate::mods::meta::read_limited(zip.by_name(name).ok()?, LANG_MAX)?;
    let s = String::from_utf8(bytes).ok()?;
    Some(s.trim_start_matches('\u{feff}').to_string())
}

fn parse(text: Option<String>) -> BTreeMap<String, String> {
    text.and_then(|t| serde_json::from_str::<BTreeMap<String, serde_json::Value>>(&t).ok())
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// `item.create.cogwheel` / `block.minecraft.dirt` → `create:cogwheel` / `minecraft:dirt`.
fn key_id(key: &str) -> Option<String> {
    let rest = key
        .strip_prefix("item.")
        .or_else(|| key.strip_prefix("block."))?;
    let (ns, name) = rest.split_once('.')?;
    (!name.contains('.') && !ns.is_empty() && !name.is_empty()).then(|| format!("{ns}:{name}"))
}

/// Русский файл игры из скачанных ассетов (в клиенте его нет).
async fn vanilla_ru(data: &DataDir, game_version: &str) -> Option<String> {
    let v = crate::metadata::vanilla_version(data, game_version)
        .await
        .ok()?;
    let id = v.asset_index?.id;
    crate::metadata::file_safe(&id).ok()?;
    let index: serde_json::Value = serde_json::from_slice(
        &std::fs::read(data.assets().join("indexes").join(format!("{id}.json"))).ok()?,
    )
    .ok()?;
    let hash = index["objects"]["minecraft/lang/ru_ru.json"]["hash"].as_str()?;
    if hash.len() < 2 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    std::fs::read_to_string(data.assets().join("objects").join(&hash[..2]).join(hash)).ok()
}

impl Items {
    /// Собрать словарь сборки: игра (клиент и ассеты) и включённые моды.
    pub async fn load(store: &InstanceStore, id: &str) -> Items {
        let mut items = Items::default();
        let Ok(inst) = store.get(id) else {
            return items;
        };
        let version = &inst.game_version;
        let jar = store
            .data()
            .versions()
            .join(version)
            .join(format!("{version}.jar"));
        let ru = vanilla_ru(store.data(), version).await;
        if let Ok(f) = std::fs::File::open(&jar)
            && let Ok(mut zip) = zip::ZipArchive::new(f)
        {
            items.known = vanilla_ids(&mut zip);
            let en = read_zip_text(&mut zip, "assets/minecraft/lang/en_us.json");
            let known = items.known.clone();
            items.add(parse(en), parse(ru), |id| known.contains(id));
            if !items.known.is_empty() {
                items.namespaces.insert("minecraft".into());
            }
        }
        if let Ok(game) = store.game_dir(id)
            && let Ok(dir) = std::fs::read_dir(game.join("mods"))
        {
            let mut jars: Vec<_> = dir
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "jar"))
                .collect();
            jars.sort();
            for p in jars.into_iter().take(MODS_MAX) {
                items.add_mod(&p);
            }
        }
        items
    }

    fn add(
        &mut self,
        en: BTreeMap<String, String>,
        ru: BTreeMap<String, String>,
        keep: impl Fn(&str) -> bool,
    ) {
        for (key, en_name) in &en {
            let Some(id) = key_id(key) else { continue };
            if !keep(&id) || self.list.iter().any(|i| i.id == id) {
                continue;
            }
            self.list.push(Item {
                ru: ru.get(key).cloned().unwrap_or_default(),
                en: en_name.clone(),
                id,
            });
        }
    }

    fn add_mod(&mut self, jar: &Path) {
        let Ok(f) = std::fs::File::open(jar) else {
            return;
        };
        let Ok(mut zip) = zip::ZipArchive::new(f) else {
            return;
        };
        let langs: Vec<String> = zip
            .file_names()
            .flatten()
            .filter(|n| n.starts_with("assets/") && n.ends_with("/lang/en_us.json"))
            .map(|n| n.to_string())
            .collect();
        for en_path in langs {
            let ns = en_path.split('/').nth(1).unwrap_or_default().to_string();
            if ns == "minecraft" {
                continue;
            }
            let ru_path = en_path.replace("/en_us.json", "/ru_ru.json");
            let en = parse(read_zip_text(&mut zip, &en_path));
            let ru = parse(read_zip_text(&mut zip, &ru_path));
            let before = self.list.len();
            self.add(en, ru, |id| id.starts_with(&format!("{ns}:")));
            for i in &self.list[before..] {
                self.known.insert(i.id.clone());
            }
            self.namespaces.insert(ns);
        }
    }

    /// Название предмета для игрока на его языке.
    pub fn name(&self, id: &str, english: bool) -> Option<String> {
        let i = self.list.iter().find(|i| i.id == id)?;
        let n = if english || i.ru.is_empty() {
            &i.en
        } else {
            &i.ru
        };
        (!n.is_empty()).then(|| n.clone())
    }

    /// Найти предметы по словам игрока или по id, лучшие первыми.
    pub fn find(&self, query: &str) -> Vec<&Item> {
        let q = norm(query);
        let qs = stems(&q);
        if q.is_empty() {
            return Vec::new();
        }
        let mut scored: Vec<(u8, usize, &Item)> = self
            .list
            .iter()
            .filter_map(|i| {
                let names = [norm(&i.ru), norm(&i.en)];
                let score = if names.contains(&q) || i.id == q {
                    4
                } else if names.iter().any(|n| !n.is_empty() && stems(n) == qs) {
                    3
                } else if names.iter().any(|n| {
                    qs.iter()
                        .all(|s| stems(n).iter().any(|w| w.starts_with(s.as_str())))
                }) {
                    2
                } else if i.id.contains(&q.replace(' ', "_")) {
                    1
                } else {
                    return None;
                };
                Some((score, i.en.len(), i))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.id.cmp(&b.2.id)));
        scored.into_iter().map(|(_, _, i)| i).take(10).collect()
    }

    /// Превратить то, что дала модель (id, тег или название), в id предмета или тега.
    pub fn resolve(&self, raw: &str) -> Result<String, String> {
        let s = raw.trim();
        if s.is_empty() {
            return Err("empty item".into());
        }
        let id_like = s
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-./:#".contains(c));
        if id_like {
            let id = super::datapack::item_id(s)?;
            if self.known.is_empty() {
                return Ok(id);
            }
            let ns = id
                .trim_start_matches('#')
                .split(':')
                .next()
                .unwrap_or_default();
            if self.known.contains(&id) || (id.starts_with('#') && ns != "minecraft") {
                return Ok(id);
            }
            if !id.starts_with('#') && !self.namespaces.contains(ns) {
                return Err(format!("{id}: no mod with namespace {ns} in this build"));
            }
            if !id.starts_with('#') && ns != "minecraft" && !self.known.contains(&id) {
                // Не у каждого блока мода есть строка в языковом файле: доверяем моду.
                return Ok(id);
            }
        }
        let hits = self.find(s.trim_start_matches('#'));
        let q = norm(s);
        let exact: Vec<&&Item> = hits
            .iter()
            .filter(|i| {
                let names = [norm(&i.ru), norm(&i.en)];
                names.contains(&q) || names.iter().any(|n| !n.is_empty() && stems(n) == stems(&q))
            })
            .collect();
        if exact.len() == 1 || (!exact.is_empty() && exact.iter().all(|i| i.id == exact[0].id)) {
            return Ok(exact[0].id.clone());
        }
        let list = if exact.is_empty() {
            hits.iter().collect()
        } else {
            exact
        };
        let mut hint: Vec<String> = list
            .iter()
            .take(6)
            .map(|i| format!("{} ({} / {})", i.id, i.ru, i.en))
            .collect();
        let tag = format!(
            "#minecraft:{}",
            s.trim_start_matches('#').trim_start_matches("minecraft:")
        );
        if self.known.contains(&tag) {
            hint.insert(0, format!("{tag} (any of them)"));
        }
        Err(if hint.is_empty() {
            format!("no item called {s}; call find_item to search")
        } else {
            format!(
                "{s} is unclear or unknown; did you mean: {}",
                hint.join(", ")
            )
        })
    }
}

/// Предметы и теги предметов игры из её клиента.
fn vanilla_ids(zip: &mut zip::ZipArchive<std::fs::File>) -> HashSet<String> {
    let mut ids = HashSet::new();
    for name in zip.file_names().flatten() {
        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };
        // 1.21.4+ — assets/minecraft/items, раньше — модели предметов.
        if let Some(i) = stem
            .strip_prefix("assets/minecraft/items/")
            .or_else(|| stem.strip_prefix("assets/minecraft/models/item/"))
        {
            ids.insert(format!("minecraft:{i}"));
        } else if let Some(t) = stem
            .strip_prefix("data/minecraft/tags/item/")
            .or_else(|| stem.strip_prefix("data/minecraft/tags/items/"))
        {
            ids.insert(format!("#minecraft:{t}"));
        }
    }
    if ids.len() < 100 {
        ids.clear();
    }
    ids
}

fn norm(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .replace('ё', "е") // не текст интерфейса
        .split(|c: char| !c.is_alphanumeric() && c != ':' && c != '_')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Основы слов без окончаний: «палки» и «палка» → «палк», «sticks» → «stick».
fn stems(s: &str) -> Vec<String> {
    // не текст интерфейса: окончания русских и английских слов, длинные первыми
    const ENDS: &str = "ями ами ого его ому ему ых их ов ев ей ах ях ой ий ый ая яя ое ее ые ие ом ем ам ям es s а я"; // не текст интерфейса
    const SHORT: [char; 7] = ['ы', 'и', 'у', 'ю', 'о', 'е', 'ь'];
    s.split(' ')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let n = w.chars().count();
            for e in ENDS.split(' ') {
                if let Some(base) = w.strip_suffix(e)
                    && base.chars().count() >= 3
                    && n > 3
                {
                    return base.to_string();
                }
            }
            match w.strip_suffix(SHORT) {
                Some(base) if base.chars().count() >= 3 => base.to_string(),
                _ => w.to_string(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Items {
        let mut it = Items::default();
        for (id, ru, en) in [
            ("minecraft:stick", "Палка", "Stick"),
            ("minecraft:dirt", "Земля", "Dirt"),
            ("minecraft:oak_planks", "Дубовые доски", "Oak Planks"),
            ("minecraft:birch_planks", "Берёзовые доски", "Birch Planks"),
            ("minecraft:diamond", "Алмаз", "Diamond"),
            ("minecraft:diamond_sword", "Алмазный меч", "Diamond Sword"),
            ("create:cogwheel", "Шестерня", "Cogwheel"),
        ] {
            it.list.push(Item {
                id: id.into(),
                ru: ru.into(),
                en: en.into(),
            });
            it.known.insert(id.into());
        }
        it.known.insert("#minecraft:planks".into());
        it.namespaces
            .extend(["minecraft".to_string(), "create".to_string()]);
        it
    }

    #[test]
    fn russian_words_find_the_right_item() {
        let it = sample();
        assert_eq!(it.resolve("палки").unwrap(), "minecraft:stick");
        assert_eq!(it.resolve("Палка").unwrap(), "minecraft:stick");
        assert_eq!(it.resolve("земли").unwrap(), "minecraft:dirt");
        assert_eq!(it.resolve("sticks").unwrap(), "minecraft:stick");
        assert_eq!(
            it.resolve("березовые доски").unwrap(),
            "minecraft:birch_planks"
        );
        assert_eq!(it.resolve("алмаз").unwrap(), "minecraft:diamond");
        assert_eq!(it.resolve("шестерня").unwrap(), "create:cogwheel");
        assert_eq!(it.resolve("stick").unwrap(), "minecraft:stick");
        assert_eq!(
            it.resolve("#minecraft:planks").unwrap(),
            "#minecraft:planks"
        );
        assert_eq!(it.resolve("#c:ingots/iron").unwrap(), "#c:ingots/iron");
        let e = it.resolve("minecraft:planks").unwrap_err();
        assert!(e.contains("#minecraft:planks"), "{e}");
        let e = it.resolve("доски").unwrap_err();
        assert!(
            e.contains("oak_planks") && e.contains("birch_planks"),
            "{e}"
        );
        assert!(it.resolve("nomod:thing").is_err());
        assert!(it.resolve("единорог").is_err());
        assert_eq!(it.find("алмазн")[0].id, "minecraft:diamond_sword");
        assert_eq!(it.name("minecraft:stick", false).unwrap(), "Палка");
        assert_eq!(it.name("minecraft:stick", true).unwrap(), "Stick");
    }

    #[test]
    fn lang_keys_become_ids() {
        assert_eq!(key_id("item.minecraft.stick").unwrap(), "minecraft:stick");
        assert_eq!(key_id("block.create.cogwheel").unwrap(), "create:cogwheel");
        assert!(key_id("item.minecraft.potion.effect.water").is_none());
        assert!(key_id("gui.done").is_none());
    }
}
