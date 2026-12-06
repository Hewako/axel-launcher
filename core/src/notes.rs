//! Заметка к миру и свои точки на карте (1.2.0). Хранятся в `<данные>/notes/<сборка>/<мир>.json`,
//! не в папке мира: мир можно отдать другу или вернуть из бэкапа, а заметки останутся.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::paths::DataDir;

const MAX_TEXT: usize = 20_000;
const MAX_POINTS: usize = 500;
const MAX_NAME: usize = 80;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub name: String,
    pub dim: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// `#rrggbb`.
    #[serde(default)]
    pub color: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct WorldNotes {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub points: Vec<Point>,
}

fn file(data: &DataDir, id: &str, world: &str) -> Result<PathBuf> {
    crate::instance::validate_id(id)?;
    if !crate::paths::is_plain_file_name(world) {
        return Err(Error::invalid("Недопустимое имя мира"));
    }
    Ok(data
        .root()
        .join("notes")
        .join(id)
        .join(format!("{world}.json")))
}

pub fn load(data: &DataDir, id: &str, world: &str) -> Result<WorldNotes> {
    let p = file(data, id, world)?;
    match std::fs::read(&p) {
        Ok(b) => Ok(serde_json::from_slice(&b).unwrap_or_default()),
        Err(_) => Ok(WorldNotes::default()),
    }
}

/// Сохранить, обрезав слишком длинное и отбросив точки с неверными координатами.
pub fn save(data: &DataDir, id: &str, world: &str, mut n: WorldNotes) -> Result<WorldNotes> {
    let p = file(data, id, world)?;
    n.text = n.text.chars().take(MAX_TEXT).collect();
    n.points.retain(|p| {
        [p.x, p.y, p.z]
            .iter()
            .all(|c| c.is_finite() && c.abs() < 3.0e7)
    });
    n.points.truncate(MAX_POINTS);
    for p in &mut n.points {
        p.name = p.name.trim().chars().take(MAX_NAME).collect();
        p.dim = p.dim.chars().take(120).collect();
        let ok = p.color.len() == 7
            && p.color.starts_with('#')
            && p.color[1..].chars().all(|c| c.is_ascii_hexdigit());
        if !ok {
            p.color.clear();
        }
    }
    if n == WorldNotes::default() {
        let _ = std::fs::remove_file(&p);
        return Ok(n);
    }
    let b = serde_json::to_vec_pretty(&n).map_err(|e| Error::parse("заметки", e))?;
    crate::paths::write_atomic(&p, &b)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_roundtrip_and_limits() {
        let root = std::env::temp_dir().join(format!("axel-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = DataDir::new(&root);
        assert_eq!(load(&data, "abc", "w").unwrap(), WorldNotes::default());
        let n = WorldNotes {
            text: "Дом у реки".into(),
            points: vec![
                Point {
                    name: " База ".into(),
                    dim: "minecraft:overworld".into(),
                    x: 1.0,
                    y: 64.0,
                    z: -3.0,
                    color: "#52d6a0".into(),
                },
                Point {
                    name: "плохая".into(),
                    dim: "x".into(),
                    x: f64::NAN,
                    y: 0.0,
                    z: 0.0,
                    color: "red".into(),
                },
            ],
        };
        let saved = save(&data, "abc", "w", n).unwrap();
        assert_eq!(saved.points.len(), 1);
        assert_eq!(saved.points[0].name, "База");
        assert_eq!(load(&data, "abc", "w").unwrap(), saved);
        assert!(save(&data, "abc", "../w", WorldNotes::default()).is_err());
        assert!(save(&data, "../x", "w", WorldNotes::default()).is_err());
        save(&data, "abc", "w", WorldNotes::default()).unwrap();
        assert!(!root.join("notes/abc/w.json").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
