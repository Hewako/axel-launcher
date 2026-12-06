//! Модели и текстуры блоков из jar клиента и модов: атлас из плиток 16×16 (кадры анимации —
//! подряд по вертикали), «запечённые» модели состояний блоков, окраска по биомам.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use sha2::Digest;

use crate::error::{Error, Result};

/// Меняется при любом изменении формата сеток: старый кеш карты тогда не подходит.
pub(crate) const FORMAT: u32 = 1;
const T: u32 = 16;
const MAX_TEXTURES: usize = 30_000;
const MAX_FRAMES: usize = 64;
/// Всего байт ресурсов из всех jar: чужой мод не раздует память лаунчера.
const MAX_TOTAL: u64 = 384 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Alpha {
    Opaque,
    Cutout,
    Translucent,
}

#[derive(Clone, Copy)]
pub(crate) struct Tex {
    pub col: u32,
    pub row: u32,
    pub frames: u8,
    pub frametime: u8,
    pub avg: [u8; 3],
    pub alpha: Alpha,
}

const MISSING: Tex = Tex {
    col: 0,
    row: 0,
    frames: 1,
    frametime: 1,
    avg: [128, 128, 128],
    alpha: Alpha::Opaque,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tint {
    Grass,
    Foliage,
    Fixed([u8; 3]),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fluid {
    None,
    Water,
    Lava,
}

/// Стороны: вниз, вверх, север, юг, запад, восток.
pub(crate) const DIRS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

#[derive(Clone)]
pub(crate) struct Quad {
    /// Углы в долях блока: верх-лево, низ-лево, низ-право, верх-право (снаружи).
    pub pos: [[f32; 3]; 4],
    /// Пиксели атласа (кадр 0).
    pub uv: [[f32; 2]; 4],
    pub cull: Option<u8>,
    pub shade: f32,
    pub tint: bool,
    pub translucent: bool,
    pub frames: u8,
    pub frametime: u8,
    /// Средний цвет текстуры грани.
    pub avg: [u8; 3],
}

pub(crate) struct Baked {
    pub name: String,
    pub quads: Vec<Quad>,
    pub air: bool,
    /// Полный непрозрачный куб: закрывает соседей и не пропускает «небо».
    pub opaque_full: bool,
    /// Стекло, листва, лёд: грань между двумя одинаковыми не рисуется.
    pub self_cull: bool,
    pub fluid: Fluid,
    pub waterlogged: bool,
    pub tint: Tint,
    pub top: [u8; 3],
    pub top_tint: bool,
}

pub struct Assets {
    pub(crate) blockstates: HashMap<String, Value>,
    models: HashMap<String, Value>,
    tex: HashMap<String, Tex>,
    cols: u32,
    rows: u32,
    png: Vec<u8>,
    grass: Option<image::RgbaImage>,
    foliage: Option<image::RgbaImage>,
    pub(crate) baked: Mutex<HashMap<String, Arc<Baked>>>,
    /// Отпечаток набора jar: часть ключа кеша сеток.
    pub key: u64,
}

/// Запись jar не больше `limit` байт; `total` — сколько уже прочитано из всех jar.
fn read_entry(
    e: &mut zip::read::ZipFile<'_, std::fs::File>,
    limit: u64,
    total: &mut u64,
) -> Option<Vec<u8>> {
    if e.size() > limit || *total > MAX_TOTAL {
        return None;
    }
    let mut b = Vec::new();
    e.take(limit + 1).read_to_end(&mut b).ok()?;
    *total += b.len() as u64;
    (b.len() as u64 <= limit).then_some(b)
}

fn decode_png(b: &[u8]) -> Option<image::RgbaImage> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(b));
    r.set_format(image::ImageFormat::Png);
    let mut l = image::Limits::default();
    l.max_image_width = Some(1024);
    l.max_image_height = Some(1024 * MAX_FRAMES as u32);
    l.max_alloc = Some(64 << 20);
    r.limits(l);
    Some(r.decode().ok()?.to_rgba8())
}

/// Кадры текстуры по `.mcmeta`: порядок, время кадра (в тиках).
fn frames_of(img: &image::RgbaImage, meta: Option<&Value>) -> (Vec<image::RgbaImage>, u8) {
    let w = img.width().max(1);
    let anim = meta.and_then(|m| m.get("animation"));
    let count = if anim.is_some() {
        (img.height() / w).max(1) as usize
    } else {
        1
    };
    let fh = if anim.is_some() {
        w
    } else {
        img.height().min(w)
    };
    let frame = |i: usize| {
        let y = (i as u32 * fh).min(img.height().saturating_sub(fh));
        let f = image::imageops::crop_imm(img, 0, y, w, fh.max(1)).to_image();
        if f.width() == T && f.height() == T {
            f
        } else {
            image::imageops::resize(&f, T, T, image::imageops::FilterType::Nearest)
        }
    };
    let mut order: Vec<usize> = anim
        .and_then(|a| a.get("frames"))
        .and_then(Value::as_array)
        .map(|fs| {
            fs.iter()
                .filter_map(|f| f.as_u64().or_else(|| f.get("index")?.as_u64()))
                .map(|i| i as usize)
                .filter(|i| *i < count)
                .collect()
        })
        .unwrap_or_else(|| (0..count).collect());
    if order.is_empty() {
        order.push(0);
    }
    order.truncate(MAX_FRAMES);
    let time = anim
        .and_then(|a| a.get("frametime"))
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 255) as u8;
    (order.into_iter().map(frame).collect(), time)
}

fn stats(f: &image::RgbaImage) -> ([u8; 3], Alpha) {
    let (mut sum, mut wsum, mut semi, mut holes) = ([0f64; 3], 0f64, 0u32, 0u32);
    for p in f.pixels() {
        let a = p[3] as f64;
        for c in 0..3 {
            sum[c] += p[c] as f64 * a;
        }
        wsum += a;
        match p[3] {
            0 => holes += 1,
            255 => {}
            _ => semi += 1,
        }
    }
    let n = f.pixels().len() as u32;
    let avg = if wsum > 0.0 {
        [0, 1, 2].map(|c| (sum[c] / wsum) as u8)
    } else {
        [128; 3]
    };
    let alpha = if semi * 8 > n {
        Alpha::Translucent
    } else if holes > 0 || semi > 0 {
        Alpha::Cutout
    } else {
        Alpha::Opaque
    };
    (avg, alpha)
}

impl Assets {
    /// Прочитать модели и текстуры из jar по порядку (поздние перекрывают ранние).
    pub fn load(jars: &[PathBuf]) -> Result<Assets> {
        let mut blockstates = HashMap::new();
        let mut models = HashMap::new();
        let mut pngs: HashMap<String, Vec<u8>> = HashMap::new();
        let mut metas: HashMap<String, Value> = HashMap::new();
        let mut h = sha2::Sha256::new();
        h.update(FORMAT.to_le_bytes());
        let mut total = 0u64;
        for jar in jars {
            let Ok(f) = std::fs::File::open(jar) else {
                continue;
            };
            if let Ok(m) = f.metadata() {
                h.update(jar.to_string_lossy().as_bytes());
                h.update(m.len().to_le_bytes());
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                h.update(t.map(|d| d.as_nanos()).unwrap_or(0).to_le_bytes());
            }
            let Ok(mut z) = zip::ZipArchive::new(f) else {
                continue;
            };
            for i in 0..z.len() {
                let Ok(mut e) = z.by_index(i) else { continue };
                let Ok(name) = e.name().map(|n| n.to_string()) else {
                    continue;
                };
                let Some((ns, rest)) = name.strip_prefix("assets/").and_then(|r| r.split_once('/'))
                else {
                    continue;
                };
                if let Some(p) = rest
                    .strip_prefix("blockstates/")
                    .and_then(|p| p.strip_suffix(".json"))
                {
                    if let Some(v) = read_entry(&mut e, 1 << 20, &mut total)
                        .and_then(|b| serde_json::from_slice(&b).ok())
                    {
                        blockstates.insert(format!("{ns}:{p}"), v);
                    }
                } else if let Some(p) = rest
                    .strip_prefix("models/")
                    .and_then(|p| p.strip_suffix(".json"))
                {
                    if p.starts_with("item/") {
                        continue;
                    }
                    if let Some(v) = read_entry(&mut e, 1 << 20, &mut total)
                        .and_then(|b| serde_json::from_slice(&b).ok())
                    {
                        models.insert(format!("{ns}:{p}"), v);
                    }
                } else if let Some(p) = rest.strip_prefix("textures/") {
                    let block = p.starts_with("block/")
                        || p.starts_with("blocks/")
                        || p.starts_with("colormap/");
                    if !block {
                        continue;
                    }
                    if let Some(id) = p.strip_suffix(".png.mcmeta") {
                        if let Some(v) = read_entry(&mut e, 64 << 10, &mut total)
                            .and_then(|b| serde_json::from_slice(&b).ok())
                        {
                            metas.insert(format!("{ns}:{id}"), v);
                        }
                    } else if let Some(id) = p.strip_suffix(".png") {
                        if pngs.len() >= MAX_TEXTURES {
                            continue;
                        }
                        if let Some(b) = read_entry(&mut e, 4 << 20, &mut total) {
                            pngs.insert(format!("{ns}:{id}"), b);
                        }
                    }
                }
            }
        }
        if blockstates.is_empty() {
            return Err(Error::invalid("В файлах игры нет моделей блоков"));
        }
        let grass = pngs
            .remove("minecraft:colormap/grass")
            .and_then(|b| decode_png(&b));
        let foliage = pngs
            .remove("minecraft:colormap/foliage")
            .and_then(|b| decode_png(&b));
        pngs.retain(|k, _| !k.contains(":colormap/"));

        // Кадры всех текстур, затем раскладка столбцами: кадры одной текстуры — подряд вниз.
        let mut items: Vec<(String, Vec<image::RgbaImage>, u8)> = pngs
            .into_iter()
            .filter_map(|(id, b)| {
                let img = decode_png(&b)?;
                let (fr, time) = frames_of(&img, metas.get(&id));
                Some((id, fr, time))
            })
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        let rows = items
            .iter()
            .map(|i| i.1.len() as u32)
            .max()
            .unwrap_or(1)
            .max(64);
        let (mut col, mut row) = (0u32, 1u32); // плитка (0, 0) — «нет текстуры»
        let mut place = Vec::with_capacity(items.len());
        for it in &items {
            let n = it.1.len() as u32;
            if row + n > rows {
                col += 1;
                row = 0;
            }
            place.push((col, row));
            row += n;
        }
        let cols = col + 1;
        let mut atlas = image::RgbaImage::from_pixel(cols * T, rows * T, image::Rgba([0, 0, 0, 0]));
        for y in 0..T {
            for x in 0..T {
                atlas.put_pixel(x, y, image::Rgba([128, 128, 128, 255]));
            }
        }
        let mut tex = HashMap::with_capacity(items.len());
        for ((id, frames, time), (c, r)) in items.into_iter().zip(place) {
            let (avg, alpha) = stats(&frames[0]);
            for (i, f) in frames.iter().enumerate() {
                image::imageops::replace(
                    &mut atlas,
                    f,
                    (c * T) as i64,
                    ((r + i as u32) * T) as i64,
                );
            }
            tex.insert(
                id,
                Tex {
                    col: c,
                    row: r,
                    frames: frames.len() as u8,
                    frametime: time,
                    avg,
                    alpha,
                },
            );
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(atlas)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| Error::parse("атлас текстур", e))?;
        let d = h.finalize();
        Ok(Assets {
            blockstates,
            models,
            tex,
            cols,
            rows,
            png,
            grass,
            foliage,
            baked: Mutex::new(HashMap::new()),
            key: u64::from_le_bytes(d[..8].try_into().expect("8 байт")),
        })
    }

    pub fn atlas_png(&self) -> &[u8] {
        &self.png
    }

    /// Размер атласа в пикселях.
    pub fn atlas_size(&self) -> (u32, u32) {
        (self.cols * T, self.rows * T)
    }

    pub(crate) fn texture(&self, id: &str) -> Tex {
        self.tex.get(&norm(id)).copied().unwrap_or(MISSING)
    }

    pub(crate) fn bake(&self, key: &str) -> Arc<Baked> {
        if let Some(b) = self.baked.lock().expect("кеш моделей").get(key) {
            return b.clone();
        }
        let b = Arc::new(self.bake_new(key));
        self.baked
            .lock()
            .expect("кеш моделей")
            .insert(key.to_string(), b.clone());
        b
    }

    fn bake_new(&self, key: &str) -> Baked {
        let (name, props) = match key.split_once('[') {
            Some((n, p)) => (
                n,
                p.trim_end_matches(']')
                    .split(',')
                    .filter_map(|kv| kv.split_once('='))
                    .collect::<HashMap<_, _>>(),
            ),
            None => (key, HashMap::new()),
        };
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        let mut b = Baked {
            name: name.to_string(),
            quads: Vec::new(),
            air: false,
            opaque_full: false,
            self_cull: false,
            fluid: Fluid::None,
            waterlogged: props.get("waterlogged") == Some(&"true")
                || matches!(
                    short,
                    "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column"
                ),
            tint: tint_for(short),
            top: [128; 3],
            top_tint: false,
        };
        match short {
            "air" | "cave_air" | "void_air" | "barrier" | "light" | "structure_void"
            | "bubble_column" => {
                b.air = true;
                return b;
            }
            "water" => {
                b.fluid = Fluid::Water;
                b.top = self.texture("block/water_still").avg;
                return b;
            }
            "lava" => {
                b.fluid = Fluid::Lava;
                b.top = self.texture("block/lava_still").avg;
                return b;
            }
            _ => {}
        }
        let Some(bs) = self.blockstates.get(name) else {
            // Неизвестный блок (мод без ресурсов): серый куб.
            b.quads = cube_quads(&MISSING);
            b.opaque_full = true;
            return b;
        };
        let mut parts = Vec::new();
        if let Some(vars) = bs.get("variants").and_then(Value::as_object) {
            if let Some((_, v)) = vars.iter().find(|(k, _)| variant_matches(k, &props)) {
                parts.push(first(v));
            }
        } else if let Some(mp) = bs.get("multipart").and_then(Value::as_array) {
            for p in mp {
                if p.get("when").is_none_or(|w| when_matches(w, &props))
                    && let Some(a) = p.get("apply")
                {
                    parts.push(first(a));
                }
            }
        }
        let mut full_cube = false;
        let single = parts.len() == 1;
        for part in parts {
            let Some(model) = part.get("model").and_then(Value::as_str) else {
                continue;
            };
            let rx = part.get("x").and_then(Value::as_i64).unwrap_or(0);
            let ry = part.get("y").and_then(Value::as_i64).unwrap_or(0);
            let (textures, elements) = self.resolve(model);
            let resolve_tex = |r: &str| -> Option<Tex> {
                let mut r = r.to_string();
                for _ in 0..8 {
                    match r.strip_prefix('#') {
                        Some(k) => r = textures.get(k)?.clone(),
                        None => return Some(self.texture(&r)),
                    }
                }
                None
            };
            let Some(elements) = elements else {
                // Сундуки, кровати, таблички: рисуются игрой отдельно; здесь — коробка.
                if single && let Some(t) = resolve_tex("#particle") {
                    let mut q = cube_quads(&t);
                    for q in &mut q {
                        for p in &mut q.pos {
                            for c in p.iter_mut() {
                                *c = 1.0 / 16.0 + *c * 14.0 / 16.0;
                            }
                        }
                        q.cull = None;
                    }
                    b.quads.extend(q);
                }
                continue;
            };
            for el in elements.iter() {
                let (Some(from), Some(to)) = (arr3(el.get("from")), arr3(el.get("to"))) else {
                    continue;
                };
                let Some(faces) = el.get("faces").and_then(Value::as_object) else {
                    continue;
                };
                let rot = el.get("rotation");
                let mut all_opaque = faces.len() == 6;
                for (fname, face) in faces {
                    let Some(dir) = dir_index(fname) else {
                        continue;
                    };
                    let Some(t) = face
                        .get("texture")
                        .and_then(Value::as_str)
                        .and_then(resolve_tex)
                    else {
                        all_opaque = false;
                        continue;
                    };
                    if t.alpha != Alpha::Opaque {
                        all_opaque = false;
                    }
                    let mut pos = face_corners(dir, from, to);
                    if let Some(r) = rot {
                        rotate_element(&mut pos, r);
                    }
                    let mut cull = face
                        .get("cullface")
                        .and_then(Value::as_str)
                        .and_then(dir_index)
                        .map(|d| DIRS[d as usize]);
                    for p in &mut pos {
                        *p = rotate_variant(*p, rx, ry);
                    }
                    if let Some(c) = &mut cull {
                        let v = rotate_variant(
                            [8.0 + c[0] as f32, 8.0 + c[1] as f32, 8.0 + c[2] as f32],
                            rx,
                            ry,
                        );
                        *c = [
                            (v[0] - 8.0).round() as i32,
                            (v[1] - 8.0).round() as i32,
                            (v[2] - 8.0).round() as i32,
                        ];
                    }
                    let uv = arr4(face.get("uv")).unwrap_or_else(|| default_uv(dir, from, to));
                    let mut corners = [
                        [uv[0], uv[1]],
                        [uv[0], uv[3]],
                        [uv[2], uv[3]],
                        [uv[2], uv[1]],
                    ];
                    let k = (face
                        .get("rotation")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .rem_euclid(360)
                        / 90) as usize;
                    corners.rotate_left(k);
                    let (ox, oy) = ((t.col * T) as f32, (t.row * T) as f32);
                    let uv =
                        corners.map(|[u, v]| [ox + u.clamp(0.0, 16.0), oy + v.clamp(0.0, 16.0)]);
                    let shade = if el.get("shade").and_then(Value::as_bool) == Some(false) {
                        1.0
                    } else {
                        shade_of(&pos)
                    };
                    b.quads.push(Quad {
                        pos: pos.map(|p| p.map(|c| c / 16.0)),
                        uv,
                        cull: cull
                            .and_then(|c| DIRS.iter().position(|d| *d == c))
                            .map(|i| i as u8),
                        shade,
                        tint: face.get("tintindex").is_some(),
                        translucent: t.alpha == Alpha::Translucent,
                        frames: t.frames,
                        frametime: t.frametime,
                        avg: t.avg,
                    });
                }
                let cube = from == [0.0; 3] && to == [16.0; 3] && rot.is_none() && faces.len() == 6;
                if cube {
                    full_cube = true;
                    if all_opaque {
                        b.opaque_full = true;
                    }
                }
            }
        }
        b.self_cull = full_cube && !b.opaque_full;
        // Цвет сверху для дальней карты: самая верхняя грань, смотрящая вверх.
        let up = b
            .quads
            .iter()
            .filter(|q| normal(&q.pos)[1] > 0.7)
            .max_by(|a, c| a.pos[0][1].total_cmp(&c.pos[0][1]))
            .or(b.quads.first());
        if let Some(q) = up {
            b.top = q.avg;
            b.top_tint = q.tint;
        }
        b
    }

    /// Текстуры (с родителями) и элементы модели.
    fn resolve(&self, model: &str) -> (HashMap<String, String>, Option<Arc<Vec<Value>>>) {
        let mut textures = HashMap::new();
        let mut elements = None;
        let mut id = norm(model);
        for _ in 0..32 {
            let Some(m) = self.models.get(&id) else { break };
            if let Some(t) = m.get("textures").and_then(Value::as_object) {
                for (k, v) in t {
                    if let Some(s) = v.as_str() {
                        textures.entry(k.clone()).or_insert_with(|| s.to_string());
                    }
                }
            }
            if elements.is_none()
                && let Some(e) = m.get("elements").and_then(Value::as_array)
            {
                elements = Some(Arc::new(e.clone()));
            }
            match m.get("parent").and_then(Value::as_str) {
                Some(p) => id = norm(p),
                None => break,
            }
        }
        (textures, elements)
    }

    pub(crate) fn tint_color(&self, t: Tint, biome: Option<&str>) -> [u8; 3] {
        let b = biome.unwrap_or("minecraft:plains");
        let b = b.strip_prefix("minecraft:").unwrap_or(b);
        match t {
            Tint::Fixed(c) => c,
            Tint::Grass => match b {
                "swamp" | "mangrove_swamp" => [0x6a, 0x70, 0x39],
                "badlands" | "eroded_badlands" | "wooded_badlands" => [0x90, 0x81, 0x4d],
                "pale_garden" => [0x77, 0x82, 0x72],
                _ => {
                    let c = colormap(self.grass.as_ref(), b, [0x91, 0xbd, 0x59]);
                    if b == "dark_forest" {
                        let v = u32::from_be_bytes([0, c[0], c[1], c[2]]);
                        let v = ((v & 0xfe_fefe) + 0x28_340a) >> 1;
                        [(v >> 16) as u8, (v >> 8) as u8, v as u8]
                    } else {
                        c
                    }
                }
            },
            Tint::Foliage => match b {
                "swamp" => [0x6a, 0x70, 0x39],
                "mangrove_swamp" => [0x8d, 0xb1, 0x27],
                "badlands" | "eroded_badlands" | "wooded_badlands" => [0x9e, 0x81, 0x4d],
                "pale_garden" => [0x87, 0x8d, 0x76],
                _ => colormap(self.foliage.as_ref(), b, [0x77, 0xab, 0x2f]),
            },
        }
    }
}

pub(crate) fn water_color(biome: Option<&str>) -> [u8; 3] {
    let b = biome.unwrap_or("");
    let c: u32 = match b.strip_prefix("minecraft:").unwrap_or(b) {
        "warm_ocean" => 0x43d5ee,
        "lukewarm_ocean" | "deep_lukewarm_ocean" => 0x45adf2,
        "cold_ocean" | "deep_cold_ocean" | "snowy_taiga" | "snowy_beach" => 0x3d57d6,
        "frozen_ocean" | "deep_frozen_ocean" | "frozen_river" => 0x3938c9,
        "swamp" => 0x617b64,
        "mangrove_swamp" => 0x3a7a6a,
        "meadow" => 0x0e4ecf,
        "cherry_grove" => 0x5db7ef,
        "pale_garden" => 0x76889d,
        _ => 0x3f76e4,
    };
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// Температура и влажность биома для палитры травы и листвы.
fn climate(b: &str) -> (f32, f32) {
    match b {
        "desert" | "savanna" | "savanna_plateau" | "windswept_savanna" | "badlands"
        | "eroded_badlands" | "wooded_badlands" | "nether_wastes" | "soul_sand_valley"
        | "crimson_forest" | "warped_forest" | "basalt_deltas" => (2.0, 0.0),
        "snowy_plains" | "ice_spikes" | "frozen_river" | "frozen_ocean" => (0.0, 0.5),
        "swamp" | "mangrove_swamp" => (0.8, 0.9),
        "forest" | "flower_forest" | "dark_forest" | "pale_garden" => (0.7, 0.8),
        "birch_forest" | "old_growth_birch_forest" => (0.6, 0.6),
        "taiga" | "old_growth_spruce_taiga" => (0.25, 0.8),
        "old_growth_pine_taiga" => (0.3, 0.8),
        "snowy_taiga" => (-0.5, 0.4),
        "windswept_hills" | "windswept_gravelly_hills" | "windswept_forest" | "stony_shore" => {
            (0.2, 0.3)
        }
        "jungle" | "bamboo_jungle" => (0.95, 0.9),
        "sparse_jungle" => (0.95, 0.8),
        "meadow" | "cherry_grove" => (0.5, 0.8),
        "grove" => (-0.2, 0.8),
        "snowy_slopes" => (-0.3, 0.9),
        "frozen_peaks" | "jagged_peaks" => (-0.7, 0.9),
        "stony_peaks" => (1.0, 0.3),
        "snowy_beach" => (0.05, 0.3),
        "mushroom_fields" => (0.9, 1.0),
        "river"
        | "ocean"
        | "deep_ocean"
        | "warm_ocean"
        | "lukewarm_ocean"
        | "deep_lukewarm_ocean"
        | "cold_ocean"
        | "deep_cold_ocean"
        | "deep_frozen_ocean"
        | "lush_caves"
        | "the_end"
        | "end_highlands"
        | "end_midlands"
        | "small_end_islands"
        | "end_barrens" => (0.5, 0.5),
        _ => (0.8, 0.4),
    }
}

fn colormap(map: Option<&image::RgbaImage>, biome: &str, fallback: [u8; 3]) -> [u8; 3] {
    let Some(m) = map.filter(|m| m.width() >= 256 && m.height() >= 256) else {
        return fallback;
    };
    let (t, d) = climate(biome);
    let t = t.clamp(0.0, 1.0);
    let d = d.clamp(0.0, 1.0) * t;
    let (x, y) = (((1.0 - t) * 255.0) as u32, ((1.0 - d) * 255.0) as u32);
    let p = m.get_pixel(x, y);
    [p[0], p[1], p[2]]
}

fn tint_for(short: &str) -> Tint {
    match short {
        "spruce_leaves" => Tint::Fixed([0x61, 0x99, 0x61]),
        "birch_leaves" => Tint::Fixed([0x80, 0xa7, 0x55]),
        "lily_pad" => Tint::Fixed([0x20, 0x80, 0x30]),
        "redstone_wire" => Tint::Fixed([0x9c, 0x10, 0x08]),
        "pumpkin_stem" | "melon_stem" | "attached_pumpkin_stem" | "attached_melon_stem" => {
            Tint::Fixed([0xa0, 0xb8, 0x30])
        }
        s if s.contains("leaves") || s == "vine" => Tint::Foliage,
        _ => Tint::Grass,
    }
}

fn norm(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}

fn first(v: &Value) -> &Value {
    v.as_array().and_then(|a| a.first()).unwrap_or(v)
}

fn val_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn variant_matches(key: &str, props: &HashMap<&str, &str>) -> bool {
    key.is_empty()
        || key == "normal"
        || key.split(',').all(|kv| match kv.split_once('=') {
            Some((k, v)) => props.get(k) == Some(&v),
            None => false,
        })
}

fn when_matches(w: &Value, props: &HashMap<&str, &str>) -> bool {
    let Some(o) = w.as_object() else { return false };
    if let Some(any) = o.get("OR").and_then(Value::as_array) {
        return any.iter().any(|c| when_matches(c, props));
    }
    if let Some(all) = o.get("AND").and_then(Value::as_array) {
        return all.iter().all(|c| when_matches(c, props));
    }
    o.iter().all(|(k, v)| {
        let want = val_str(v);
        let (neg, want) = match want.strip_prefix('!') {
            Some(w) => (true, w.to_string()),
            None => (false, want),
        };
        let hit = props
            .get(k.as_str())
            .is_some_and(|p| want.split('|').any(|x| x == *p));
        hit != neg
    })
}

fn arr3(v: Option<&Value>) -> Option<[f32; 3]> {
    let a = v?.as_array()?;
    Some([
        a.first()?.as_f64()? as f32,
        a.get(1)?.as_f64()? as f32,
        a.get(2)?.as_f64()? as f32,
    ])
}

fn arr4(v: Option<&Value>) -> Option<[f32; 4]> {
    let a = v?.as_array()?;
    let g = |i: usize| a.get(i).and_then(Value::as_f64).map(|x| x as f32);
    Some([g(0)?, g(1)?, g(2)?, g(3)?])
}

fn dir_index(s: &str) -> Option<u8> {
    Some(match s {
        "down" | "bottom" => 0,
        "up" => 1,
        "north" => 2,
        "south" => 3,
        "west" => 4,
        "east" => 5,
        _ => return None,
    })
}

pub(crate) fn face_corners(d: u8, f: [f32; 3], t: [f32; 3]) -> [[f32; 3]; 4] {
    let ([x1, y1, z1], [x2, y2, z2]) = (f, t);
    match d {
        0 => [[x1, y1, z2], [x1, y1, z1], [x2, y1, z1], [x2, y1, z2]],
        1 => [[x1, y2, z1], [x1, y2, z2], [x2, y2, z2], [x2, y2, z1]],
        2 => [[x2, y2, z1], [x2, y1, z1], [x1, y1, z1], [x1, y2, z1]],
        3 => [[x1, y2, z2], [x1, y1, z2], [x2, y1, z2], [x2, y2, z2]],
        4 => [[x1, y2, z1], [x1, y1, z1], [x1, y1, z2], [x1, y2, z2]],
        _ => [[x2, y2, z2], [x2, y1, z2], [x2, y1, z1], [x2, y2, z1]],
    }
}

fn default_uv(d: u8, f: [f32; 3], t: [f32; 3]) -> [f32; 4] {
    let ([x1, y1, z1], [x2, y2, z2]) = (f, t);
    match d {
        0 => [x1, 16.0 - z2, x2, 16.0 - z1],
        1 => [x1, z1, x2, z2],
        2 => [16.0 - x2, 16.0 - y2, 16.0 - x1, 16.0 - y1],
        3 => [x1, 16.0 - y2, x2, 16.0 - y1],
        4 => [z1, 16.0 - y2, z2, 16.0 - y1],
        _ => [16.0 - z2, 16.0 - y2, 16.0 - z1, 16.0 - y1],
    }
}

fn rotate_element(pos: &mut [[f32; 3]; 4], r: &Value) {
    let Some(o) = arr3(r.get("origin")) else {
        return;
    };
    let angle = r.get("angle").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let (a, b) = match r.get("axis").and_then(Value::as_str) {
        Some("x") => (1, 2),
        Some("y") => (2, 0),
        Some("z") => (0, 1),
        _ => return,
    };
    let (s, c) = angle.to_radians().sin_cos();
    let scale = if r.get("rescale").and_then(Value::as_bool) == Some(true) && c.abs() > 0.01 {
        1.0 / c
    } else {
        1.0
    };
    for p in pos.iter_mut() {
        let (pa, pb) = (p[a] - o[a], p[b] - o[b]);
        p[a] = o[a] + (pa * c - pb * s) * scale;
        p[b] = o[b] + (pa * s + pb * c) * scale;
    }
}

/// Поворот варианта: сначала `x`, потом `y`, шагами по 90° вокруг центра блока.
fn rotate_variant(p: [f32; 3], rx: i64, ry: i64) -> [f32; 3] {
    let [mut x, mut y, mut z] = [p[0] - 8.0, p[1] - 8.0, p[2] - 8.0];
    for _ in 0..(rx.rem_euclid(360) / 90) {
        (y, z) = (z, -y);
    }
    for _ in 0..(ry.rem_euclid(360) / 90) {
        (x, z) = (-z, x);
    }
    [x + 8.0, y + 8.0, z + 8.0]
}

pub(crate) fn normal(p: &[[f32; 3]; 4]) -> [f32; 3] {
    let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let v = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
    n.map(|c| c / l)
}

/// Освещение грани как в игре: верх ярче, низ темнее, бока между ними.
pub(crate) fn shade_of(p: &[[f32; 3]; 4]) -> f32 {
    let n = normal(p);
    let up = if n[1] > 0.0 { 1.0 } else { 0.5 };
    (n[0] * n[0] * 0.6 + n[2] * n[2] * 0.8 + n[1] * n[1] * up).min(1.0)
}

pub(crate) fn cube_quads(t: &Tex) -> Vec<Quad> {
    (0..6u8)
        .map(|d| {
            let pos = face_corners(d, [0.0; 3], [16.0; 3]);
            let (ox, oy) = ((t.col * T) as f32, (t.row * T) as f32);
            Quad {
                shade: shade_of(&pos),
                pos: pos.map(|p| p.map(|c| c / 16.0)),
                uv: [
                    [ox, oy],
                    [ox, oy + 16.0],
                    [ox + 16.0, oy + 16.0],
                    [ox + 16.0, oy],
                ],
                cull: Some(d),
                tint: false,
                translucent: t.alpha == Alpha::Translucent,
                frames: t.frames,
                frametime: t.frametime,
                avg: t.avg,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_rotation_turns_north_to_east_and_up_to_north() {
        assert_eq!(rotate_variant([8.0, 8.0, 0.0], 0, 90), [16.0, 8.0, 8.0]);
        assert_eq!(rotate_variant([8.0, 16.0, 8.0], 90, 0), [8.0, 8.0, 0.0]);
    }

    #[test]
    fn multipart_conditions() {
        let p: HashMap<&str, &str> = [("north", "true"), ("east", "false")].into();
        assert!(when_matches(&serde_json::json!({"north": "true"}), &p));
        assert!(when_matches(
            &serde_json::json!({"OR": [{"east": "true"}, {"north": "true|low"}]}),
            &p
        ));
        assert!(!when_matches(
            &serde_json::json!({"north": "true", "east": "true"}),
            &p
        ));
        assert!(variant_matches("north=true", &p) && !variant_matches("north=false", &p));
    }
}
