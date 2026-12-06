//! Карта мира (1.2.0, по образцу BlueMap): чтение регионов без игры и без сервера, модели и
//! текстуры блоков из jar этой сборки, сетки для 3D-окна лаунчера и их кеш на диске.

mod assets;
mod chunk;
mod mesh;
mod region;

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::Digest;

pub use assets::Assets;

use crate::error::{Error, Result};
use crate::nbt::Tag;

/// Регионов в одном измерении больше не показываем (это миллионы блоков в каждую сторону).
const MAX_REGIONS: usize = 20_000;

#[derive(Debug, Clone, Serialize)]
pub struct Dimension {
    /// `minecraft:overworld`, `minecraft:the_nether`, `minecraft:the_end` или из модов.
    pub id: String,
    pub regions: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Marker {
    /// `player`, `spawn`, `death`.
    pub kind: String,
    pub dim: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Папка регионов измерения: старая раскладка (`region`, `DIM-1`, `DIM1`) и новая
/// (`dimensions/<ns>/<имя>/region`, с 26.1).
fn region_dir(world: &Path, id: &str) -> Option<PathBuf> {
    let (ns, name) = id.split_once(':')?;
    if !crate::paths::is_plain_file_name(ns) || !crate::paths::is_plain_file_name(name) {
        return None;
    }
    let new = world.join("dimensions").join(ns).join(name).join("region");
    if new.is_dir() {
        return Some(new);
    }
    let old = match id {
        "minecraft:overworld" => world.join("region"),
        "minecraft:the_nether" => world.join("DIM-1").join("region"),
        "minecraft:the_end" => world.join("DIM1").join("region"),
        _ => return None,
    };
    old.is_dir().then_some(old)
}

fn regions_in(dir: &Path) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.is_file() && m.len() >= 8192))
        .filter_map(|e| region::parse_name(&e.file_name().to_string_lossy()))
        .take(MAX_REGIONS)
        .collect();
    v.sort();
    v
}

/// Измерения мира, в которых есть сохранённые чанки.
pub fn dimensions(world: &Path) -> Vec<Dimension> {
    let mut ids: Vec<String> = [
        "minecraft:overworld",
        "minecraft:the_nether",
        "minecraft:the_end",
    ]
    .map(String::from)
    .to_vec();
    for ns in std::fs::read_dir(world.join("dimensions"))
        .into_iter()
        .flatten()
        .flatten()
    {
        for d in std::fs::read_dir(ns.path()).into_iter().flatten().flatten() {
            let id = format!(
                "{}:{}",
                ns.file_name().to_string_lossy(),
                d.file_name().to_string_lossy()
            );
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids.into_iter()
        .filter_map(|id| {
            let regions = regions_in(&region_dir(world, &id)?);
            (!regions.is_empty()).then_some(Dimension { id, regions })
        })
        .collect()
}

fn dim_of(t: Option<&Tag>) -> String {
    match t {
        Some(Tag::String(s)) => s.clone(),
        Some(t) => match t.as_i64() {
            Some(-1) => "minecraft:the_nether".into(),
            Some(1) => "minecraft:the_end".into(),
            _ => "minecraft:overworld".into(),
        },
        None => "minecraft:overworld".into(),
    }
}

fn int3(t: Option<&Tag>) -> Option<[f64; 3]> {
    match t? {
        Tag::IntArray(v) if v.len() == 3 => Some([v[0] as f64, v[1] as f64, v[2] as f64]),
        _ => None,
    }
}

/// Где игрок, точка возрождения и место последней смерти (из `level.dat` и файла игрока).
pub fn markers(world: &Path) -> Vec<Marker> {
    let mut out = Vec::new();
    let Some(level) = std::fs::read(world.join("level.dat"))
        .ok()
        .and_then(|b| crate::nbt::read(&b).ok())
    else {
        return out;
    };
    let mut push = |kind: &str, dim: String, p: [f64; 3]| {
        if p.iter().all(|c| c.is_finite() && c.abs() < 3.0e7) {
            out.push(Marker {
                kind: kind.into(),
                dim,
                x: p[0],
                y: p[1],
                z: p[2],
            });
        }
    };
    let data = level.get("Data");
    let spawn = data.and_then(|d| d.get("spawn"));
    if let Some(p) = int3(spawn.and_then(|s| s.get("pos"))) {
        push("spawn", dim_of(spawn.and_then(|s| s.get("dimension"))), p);
    } else if let Some(d) = data {
        let g = |k: &str| d.get(k).and_then(Tag::as_i64).map(|v| v as f64);
        if let (Some(x), Some(y), Some(z)) = (g("SpawnX"), g("SpawnY"), g("SpawnZ")) {
            push("spawn", "minecraft:overworld".into(), [x, y, z]);
        }
    }
    // Игрок: в level.dat (одиночная игра) или самый свежий файл в playerdata.
    let player = data.and_then(|d| d.get("Player")).cloned().or_else(|| {
        let dirs = [world.join("playerdata"), world.join("players").join("data")];
        let newest = dirs
            .iter()
            .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".dat"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .max_by_key(|(t, _)| *t)?;
        crate::nbt::read(&std::fs::read(newest.1).ok()?).ok()
    });
    if let Some(p) = player {
        let pos = p.get("Pos").and_then(Tag::as_list).and_then(|l| match l {
            [Tag::Double(x), Tag::Double(y), Tag::Double(z)] => Some([*x, *y, *z]),
            _ => None,
        });
        if let Some(pos) = pos {
            push("player", dim_of(p.get("Dimension")), pos);
        }
        let death = p.get("LastDeathLocation");
        if let Some(d) = int3(death.and_then(|d| d.get("pos"))) {
            push("death", dim_of(death.and_then(|d| d.get("dimension"))), d);
        }
    }
    out
}

/// jar для моделей: клиент этой версии и включённые моды сборки.
pub fn jars(data: &crate::paths::DataDir, game_version: &str, game_dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![
        data.versions()
            .join(game_version)
            .join(format!("{game_version}.jar")),
    ];
    let mut mods: Vec<PathBuf> = std::fs::read_dir(game_dir.join("mods"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jar") && p.is_file())
        .take(1000)
        .collect();
    mods.sort();
    v.extend(mods);
    v
}

fn mtime(p: &Path) -> u128 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

/// Готовая сетка из кеша, если ни регион, ни файлы игры не менялись; иначе строится заново.
fn cached(file: &Path, stamp: [u8; 8], build: impl FnOnce() -> Vec<u8>) -> Vec<u8> {
    if let Ok(b) = std::fs::read(file)
        && b.len() > 8
        && b[..8] == stamp
    {
        let mut out = Vec::new();
        let ok = flate2::read::ZlibDecoder::new(&b[8..])
            .take(64 << 20)
            .read_to_end(&mut out)
            .is_ok();
        if ok {
            return out;
        }
    }
    let out = build();
    let mut z = flate2::write::ZlibEncoder::new(stamp.to_vec(), flate2::Compression::fast());
    if std::io::Write::write_all(&mut z, &out).is_ok()
        && let Ok(b) = z.finish()
    {
        let _ = crate::paths::write_atomic(file, &b);
    }
    out
}

fn stamp(a: &Assets, kind: &str, files: &[PathBuf]) -> [u8; 8] {
    let mut h = sha2::Sha256::new();
    h.update(a.key.to_le_bytes());
    h.update(assets::FORMAT.to_le_bytes());
    h.update(kind.as_bytes());
    for f in files {
        h.update(mtime(f).to_le_bytes());
    }
    h.finalize()[..8].try_into().expect("8 байт")
}

fn dim_cache(cache: &Path, dim: &str) -> PathBuf {
    cache.join(dim.replace([':', '/', '\\'], "_"))
}

fn dir_of(world: &Path, dim: &str) -> Result<PathBuf> {
    region_dir(world, dim).ok_or_else(|| Error::invalid("В мире нет такого измерения"))
}

/// Столбцы региона (дальняя карта), см. `mesh::columns`.
pub fn columns(
    a: &Assets,
    world: &Path,
    dim: &str,
    rx: i32,
    rz: i32,
    cache: &Path,
) -> Result<Vec<u8>> {
    let dir = dir_of(world, dim)?;
    let ceiling = dim == "minecraft:the_nether";
    let file = dir.join(format!("r.{rx}.{rz}.mca"));
    let st = stamp(a, "c", std::slice::from_ref(&file));
    let path = dim_cache(cache, dim).join(format!("c.{rx}.{rz}.bin"));
    Ok(cached(&path, st, || {
        mesh::columns(a, &dir, rx, rz, ceiling)
    }))
}

/// Ближняя сетка плитки 32×32 блоков, см. `mesh::hires`.
pub fn hires(
    a: &Assets,
    world: &Path,
    dim: &str,
    tx: i32,
    tz: i32,
    cache: &Path,
) -> Result<Vec<u8>> {
    let dir = dir_of(world, dim)?;
    let ceiling = dim == "minecraft:the_nether";
    let files: Vec<PathBuf> = mesh::tile_regions(tx, tz)
        .into_iter()
        .map(|(x, z)| dir.join(format!("r.{x}.{z}.mca")))
        .collect();
    let st = stamp(a, "h", &files);
    let path = dim_cache(cache, dim).join(format!("h.{tx}.{tz}.bin"));
    Ok(cached(&path, st, || mesh::hires(a, &dir, tx, tz, ceiling)))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::nbt::Tag;

    fn c(items: Vec<(&str, Tag)>) -> Tag {
        Tag::Compound(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    fn png(rgba: [u8; 4], frames: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(16, 16 * frames, image::Rgba(rgba));
        let mut b = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png)
            .unwrap();
        b
    }

    fn cube(tex: &str, tint: bool) -> String {
        let face = |d: &str| {
            let t = if tint { r#","tintindex":0"# } else { "" };
            format!(r#""{d}":{{"texture":"{tex}","cullface":"{d}"{t}}}"#)
        };
        let faces: Vec<String> = ["down", "up", "north", "south", "west", "east"]
            .map(face)
            .to_vec();
        format!(
            r#"{{"elements":[{{"from":[0,0,0],"to":[16,16,16],"faces":{{{}}}}}]}}"#,
            faces.join(",")
        )
    }

    /// jar с тремя блоками: камень, трава (с оттенком) и анимированная вода.
    fn jar(dir: &Path) -> PathBuf {
        let p = dir.join("client.jar");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        let mut put = |name: &str, b: &[u8]| {
            z.start_file(name, o).unwrap();
            z.write_all(b).unwrap();
        };
        for b in ["stone", "grass_block"] {
            put(
                &format!("assets/minecraft/blockstates/{b}.json"),
                format!(r#"{{"variants":{{"":{{"model":"minecraft:block/{b}"}}}}}}"#).as_bytes(),
            );
        }
        put(
            "assets/minecraft/models/block/stone.json",
            cube("block/stone", false).as_bytes(),
        );
        put(
            "assets/minecraft/models/block/grass_block.json",
            cube("block/grass_top", true).as_bytes(),
        );
        put(
            "assets/minecraft/textures/block/stone.png",
            &png([120, 120, 120, 255], 1),
        );
        put(
            "assets/minecraft/textures/block/grass_top.png",
            &png([200, 200, 200, 255], 1),
        );
        put(
            "assets/minecraft/textures/block/water_still.png",
            &png([200, 200, 255, 170], 2),
        );
        put(
            "assets/minecraft/textures/block/water_still.png.mcmeta",
            br#"{"animation":{"frametime":2}}"#,
        );
        z.finish().unwrap();
        p
    }

    /// Регион с одним чанком (0, 0) в формате 1.18+: слой камня, на западной половине трава,
    /// над камнем в (12, 1, 12) — вода.
    fn world(dir: &Path) -> PathBuf {
        let w = dir.join("w");
        let mut data = vec![0u16; 4096];
        for z in 0..16 {
            for x in 0..16 {
                data[z * 16 + x] = 1;
                if x < 8 {
                    data[256 + z * 16 + x] = 2;
                }
            }
        }
        data[256 + 12 * 16 + 12] = 3;
        // 4 бита на блок, 16 значений в long.
        let longs: Vec<i64> = data
            .chunks(16)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0u64, |a, (i, v)| a | (*v as u64) << (i * 4)) as i64
            })
            .collect();
        let name = |n: &str| c(vec![("Name", Tag::String(n.into()))]);
        let section = c(vec![
            ("Y", Tag::Byte(0)),
            (
                "block_states",
                c(vec![
                    (
                        "palette",
                        Tag::List(vec![
                            name("minecraft:air"),
                            name("minecraft:stone"),
                            name("minecraft:grass_block"),
                            c(vec![
                                ("Name", Tag::String("minecraft:water".into())),
                                ("Properties", c(vec![("level", Tag::String("0".into()))])),
                            ]),
                        ]),
                    ),
                    ("data", Tag::LongArray(longs)),
                ]),
            ),
            (
                "biomes",
                c(vec![(
                    "palette",
                    Tag::List(vec![Tag::String("minecraft:plains".into())]),
                )]),
            ),
            ("SkyLight", Tag::ByteArray(vec![0; 2048])),
        ]);
        let root = c(vec![
            ("DataVersion", Tag::Int(3953)),
            ("Status", Tag::String("minecraft:full".into())),
            ("sections", Tag::List(vec![section])),
            (
                "block_entities",
                Tag::List(vec![c(vec![("id", Tag::String("x".into()))])]),
            ),
        ]);
        let mut zl = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        zl.write_all(&crate::nbt::write(&root)).unwrap();
        let body = zl.finish().unwrap();
        let sectors = (body.len() + 5).div_ceil(4096);
        let mut f = vec![0u8; 8192];
        f[0..4].copy_from_slice(&((2u32 << 8) | sectors as u32).to_be_bytes());
        f.extend_from_slice(&((body.len() + 1) as u32).to_be_bytes());
        f.push(2);
        f.extend_from_slice(&body);
        f.resize(8192 + sectors * 4096, 0);
        std::fs::create_dir_all(w.join("region")).unwrap();
        std::fs::write(w.join("region/r.0.0.mca"), f).unwrap();
        w
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("axel-map-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn map_reads_region_and_builds_both_levels() {
        let d = tmp("levels");
        let a = Assets::load(&[jar(&d)]).unwrap();
        let w = world(&d);
        let dims = dimensions(&w);
        assert_eq!(dims.len(), 1);
        assert_eq!(dims[0].regions, vec![(0, 0)]);

        let cache = d.join("cache");
        let col = columns(&a, &w, "minecraft:overworld", 0, 0, &cache).unwrap();
        assert_eq!(&col[..4], b"AXC1");
        let at = |x: usize, z: usize| {
            let e = &col[4 + (z * 512 + x) * 6..][..6];
            (i16::from_le_bytes([e[0], e[1]]), [e[2], e[3], e[4]], e[5])
        };
        let (h, grass, f) = at(0, 0);
        assert_eq!((h, f), (2, 0));
        assert!(grass[1] > grass[0], "трава окрашена в зелёный: {grass:?}");
        assert_eq!(at(10, 0), (1, [120, 120, 120], 0));
        assert_eq!((at(12, 12).0, at(12, 12).2), (2, 1), "вода сверху");
        assert_eq!(at(20, 0).0, i16::MIN);
        // Второй раз — из кеша, то же самое.
        assert_eq!(
            columns(&a, &w, "minecraft:overworld", 0, 0, &cache).unwrap(),
            col
        );

        let m = hires(&a, &w, "minecraft:overworld", 0, 0, &cache).unwrap();
        assert_eq!(&m[..4], b"AXH1");
        let op = u32::from_le_bytes(m[4..8].try_into().unwrap()) as usize;
        let tr = u32::from_le_bytes(m[8..12].try_into().unwrap()) as usize;
        assert_eq!(m.len(), 12 + (op + tr) * mesh::VERTEX);
        // Видно только сверху: 128 верхов камня, 128 верхов травы, 16 боков травы на восток.
        assert_eq!(op, (128 + 128 + 16) * 4);
        // Вода: верх и четыре бока, дно на камне не рисуется; кадров анимации два.
        assert_eq!(tr, 5 * 4);
        let v = &m[12 + op * mesh::VERTEX..][..mesh::VERTEX];
        assert_eq!((v[20], v[21]), (2, 2));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn broken_region_is_skipped() {
        let d = tmp("broken");
        let a = Assets::load(&[jar(&d)]).unwrap();
        let w = world(&d);
        let p = w.join("region/r.0.0.mca");
        let mut f = std::fs::read(&p).unwrap();
        // Мусор вместо сжатых данных и длина больше сектора.
        for b in &mut f[8197..8300] {
            *b = 0xAB;
        }
        std::fs::write(&p, &f).unwrap();
        let col = mesh::columns(&a, &w.join("region"), 0, 0, false);
        assert_eq!(i16::from_le_bytes([col[4], col[5]]), i16::MIN);
        f[8192..8196].copy_from_slice(&u32::MAX.to_be_bytes());
        std::fs::write(&p, &f).unwrap();
        let m = mesh::hires(&a, &w.join("region"), 0, 0, false);
        assert_eq!(m.len(), 12);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Настоящий мир и jar с этого компьютера: время сборки сеток.
    #[test]
    #[ignore]
    fn real_world_timing() {
        let home = dirs::home_dir()
            .unwrap()
            .join("Library/Application Support/minecraft");
        let t = std::time::Instant::now();
        let a = Assets::load(&[home.join("versions/26.1.2/26.1.2.jar")]).unwrap();
        println!("атлас {:?} за {:?}", a.atlas_size(), t.elapsed());
        let w = home.join("saves/Новый мир (3)");
        for d in dimensions(&w) {
            println!("{} регионов: {}", d.id, d.regions.len());
        }
        println!("{:?}", markers(&w));
        let cache = tmp("real");
        let t = std::time::Instant::now();
        let col = columns(&a, &w, "minecraft:overworld", 0, 0, &cache).unwrap();
        let filled = col[4..]
            .chunks(6)
            .filter(|e| i16::from_le_bytes([e[0], e[1]]) != i16::MIN)
            .count();
        println!("столбцы r.0.0 за {:?}, заполнено {filled}", t.elapsed());
        let t = std::time::Instant::now();
        let m = hires(&a, &w, "minecraft:overworld", 2, 2, &cache).unwrap();
        let op = u32::from_le_bytes(m[4..8].try_into().unwrap());
        let tr = u32::from_le_bytes(m[8..12].try_into().unwrap());
        println!("плитка за {:?}: {op} + {tr} вершин", t.elapsed());
        let unknown: Vec<String> = a
            .baked
            .lock()
            .unwrap()
            .keys()
            .filter(|k| !a.blockstates.contains_key(k.split('[').next().unwrap()))
            .cloned()
            .collect();
        println!("без моделей: {unknown:?}");
        std::fs::write(
            cache.parent().unwrap().join("axel-atlas.png"),
            a.atlas_png(),
        )
        .unwrap();
    }

    /// Выгрузка сеток настоящего мира для превью интерфейса: `AXEL_MAP_DUMP=<папка>`.
    #[test]
    #[ignore]
    fn dump_for_preview() {
        let Ok(out) = std::env::var("AXEL_MAP_DUMP") else {
            return;
        };
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        let home = dirs::home_dir()
            .unwrap()
            .join("Library/Application Support/minecraft");
        let a = Assets::load(&[home.join("versions/26.1.2/26.1.2.jar")]).unwrap();
        let w = home.join("saves/Новый мир (3)");
        std::fs::write(out.join("atlas.png"), a.atlas_png()).unwrap();
        let dims = dimensions(&w);
        let info =
            serde_json::json!({ "dims": dims, "markers": markers(&w), "atlas": a.atlas_size() });
        std::fs::write(out.join("info.json"), info.to_string()).unwrap();
        let cache = tmp("dump");
        for d in &dims {
            for (x, z) in &d.regions {
                let b = columns(&a, &w, &d.id, *x, *z, &cache).unwrap();
                std::fs::write(
                    out.join(format!("c.{}.{x}.{z}.bin", d.id.replace(':', "_"))),
                    b,
                )
                .unwrap();
            }
        }
        for tz in -6..6 {
            for tx in -6..6 {
                let b = hires(&a, &w, "minecraft:overworld", tx, tz, &cache).unwrap();
                std::fs::write(out.join(format!("h.minecraft_overworld.{tx}.{tz}.bin")), b)
                    .unwrap();
            }
        }
    }
}
