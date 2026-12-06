//! Сетки карты. Дальняя: для каждого столбца региона высота и цвет верхнего блока (из них
//! окно склеивает крупные плоские блоки). Ближняя: плитка 32×32 блоков, только грани, которые
//! видны с неба (поиск в ширину по воздуху сверху; пещеры глубже 24 блоков под поверхностью
//! не попадают), с текстурами атласа, оттенками биомов и анимацией.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;

use super::assets::{self, Assets, Baked, DIRS, Fluid, Quad, Tex};
use super::chunk::{self, Chunk};
use super::region::Region;

pub(crate) const TILE: i32 = 32;
const W: i32 = TILE + 2;
/// Байт на вершину ближней сетки.
pub(crate) const VERTEX: usize = 24;

struct Table<'a> {
    a: &'a Assets,
    map: HashMap<String, u16>,
    list: Vec<Arc<Baked>>,
}

impl<'a> Table<'a> {
    fn new(a: &'a Assets) -> Self {
        let mut t = Table {
            a,
            map: HashMap::new(),
            list: Vec::new(),
        };
        t.id("minecraft:air");
        t
    }
    fn id(&mut self, key: &str) -> u16 {
        if let Some(&i) = self.map.get(key) {
            return i;
        }
        if self.list.len() >= u16::MAX as usize {
            return 0;
        }
        let i = self.list.len() as u16;
        self.list.push(self.a.bake(key));
        self.map.insert(key.to_string(), i);
        i
    }
    fn ids(&mut self, ch: &Chunk) -> Vec<Vec<u16>> {
        ch.sections
            .iter()
            .map(|s| s.palette.iter().map(|k| self.id(k)).collect())
            .collect()
    }
}

fn wet(b: &Baked) -> bool {
    b.fluid == Fluid::Water || b.waterlogged
}

fn mul(c: [u8; 3], t: [u8; 3]) -> [u8; 3] {
    [0, 1, 2].map(|i| (c[i] as u32 * t[i] as u32 / 255) as u8)
}

fn mix(a: [u8; 3], b: [u8; 3], k: f32) -> [u8; 3] {
    [0, 1, 2].map(|i| (a[i] as f32 * k + b[i] as f32 * (1.0 - k)) as u8)
}

/// Столбцы региона: `AXC1`, затем 512×512 записей по 6 байт: высота (i16, верх блока;
/// `i16::MIN` — пусто), цвет RGB, флаги (1 — вода сверху).
pub(crate) fn columns(a: &Assets, region_dir: &Path, rx: i32, rz: i32, ceiling: bool) -> Vec<u8> {
    let mut cols = vec![[0u8; 6]; 512 * 512];
    let empty = i16::MIN.to_le_bytes();
    for c in cols.iter_mut() {
        c[..2].copy_from_slice(&empty);
    }
    if let Some(mut reg) = Region::open(&region_dir.join(format!("r.{rx}.{rz}.mca"))) {
        let mut t = Table::new(a);
        let water = a.texture("block/water_still").avg;
        for cz in 0..32 {
            for cx in 0..32 {
                if !reg.has(cx, cz) {
                    continue;
                }
                let Some(ch) = reg.chunk(cx, cz).and_then(|b| chunk::parse(&b)) else {
                    continue;
                };
                let ids = t.ids(&ch);
                for lz in 0..16 {
                    for lx in 0..16 {
                        if let Some(c) = column(a, &t, &ch, &ids, lx, lz, ceiling, water) {
                            cols[(cz * 16 + lz) * 512 + cx * 16 + lx] = c;
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(4 + cols.len() * 6);
    out.extend_from_slice(b"AXC1");
    for c in cols {
        out.extend_from_slice(&c);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn column(
    a: &Assets,
    t: &Table,
    ch: &Chunk,
    ids: &[Vec<u16>],
    lx: usize,
    lz: usize,
    ceiling: bool,
    water_avg: [u8; 3],
) -> Option<[u8; 6]> {
    let mut roof = ceiling;
    let mut water: Option<(i32, Option<&str>)> = None;
    let mut depth = 0f32;
    let pack = |h: i32, c: [u8; 3], f: u8| {
        let h = (h.clamp(i16::MIN as i32 + 1, i16::MAX as i32) as i16).to_le_bytes();
        [h[0], h[1], c[0], c[1], c[2], f]
    };
    let water_rgb = |b: Option<&str>| mul(water_avg, assets::water_color(b));
    for (si, sec) in ch.sections.iter().enumerate().rev() {
        for ly in (0..16).rev() {
            let b = &t.list[ids[si][sec.block(lx, ly, lz) as usize] as usize];
            let y = sec.y * 16 + ly as i32;
            if roof {
                // Нижний мир: потолок из коренной породы и незерака снимается до первой пустоты.
                if b.air && !b.waterlogged {
                    roof = false;
                }
                continue;
            }
            if b.air && !b.waterlogged {
                continue;
            }
            if wet(b) && !b.opaque_full {
                if water.is_none() {
                    water = Some((y, sec.biome(lx, ly, lz)));
                }
                depth += 1.0;
                continue;
            }
            let biome = sec.biome(lx, ly, lz);
            let mut c = b.top;
            if b.top_tint {
                c = mul(c, a.tint_color(b.tint, biome));
            }
            return Some(match water {
                Some((wy, wb)) => pack(
                    wy + 1,
                    mix(water_rgb(wb), c, (0.55 + depth * 0.035).min(0.9)),
                    1,
                ),
                None => pack(y + 1, c, 0),
            });
        }
    }
    water.map(|(wy, wb)| pack(wy + 1, water_rgb(wb), 1))
}

struct Loader<'a> {
    dir: &'a Path,
    regions: HashMap<(i32, i32), Option<Region>>,
}

impl Loader<'_> {
    fn chunk(&mut self, cx: i32, cz: i32) -> Option<Chunk> {
        let (rx, rz) = (cx.div_euclid(32), cz.div_euclid(32));
        let dir = self.dir;
        let r = self
            .regions
            .entry((rx, rz))
            .or_insert_with(|| Region::open(&dir.join(format!("r.{rx}.{rz}.mca"))));
        let b = r
            .as_mut()?
            .chunk(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize)?;
        chunk::parse(&b)
    }
}

/// Регионы, из которых читается плитка (с полосой в блок вокруг).
pub(crate) fn tile_regions(tx: i32, tz: i32) -> Vec<(i32, i32)> {
    let (x0, z0) = (tx * TILE - 1, tz * TILE - 1);
    let mut v = Vec::new();
    for rz in z0.div_euclid(512)..=(z0 + W - 1).div_euclid(512) {
        for rx in x0.div_euclid(512)..=(x0 + W - 1).div_euclid(512) {
            v.push((rx, rz));
        }
    }
    v
}

/// Ближняя сетка плитки: `AXH1`, число вершин непрозрачного и полупрозрачного слоя (u32),
/// затем вершины по 24 байта: x, y, z (f32, x и z от угла плитки), u, v (u16 доли атласа),
/// цвет RGBA, число кадров и тики на кадр анимации, 2 байта пусто. Четыре вершины — грань.
pub(crate) fn hires(a: &Assets, region_dir: &Path, tx: i32, tz: i32, ceiling: bool) -> Vec<u8> {
    let (x0, z0) = (tx * TILE - 1, tz * TILE - 1);
    let mut ld = Loader {
        dir: region_dir,
        regions: HashMap::new(),
    };
    let mut chunks: Vec<(i32, i32, Chunk)> = Vec::new();
    for cz in z0.div_euclid(16)..=(z0 + W - 1).div_euclid(16) {
        for cx in x0.div_euclid(16)..=(x0 + W - 1).div_euclid(16) {
            if let Some(c) = ld.chunk(cx, cz) {
                chunks.push((cx, cz, c));
            }
        }
    }
    let mut op = Vec::new();
    let mut tr = Vec::new();
    let (Some(min_s), Some(max_s)) = (
        chunks.iter().map(|c| c.2.sections[0].y).min(),
        chunks
            .iter()
            .filter_map(|c| c.2.sections.last())
            .map(|s| s.y)
            .max(),
    ) else {
        return finish(op, tr);
    };
    let (min_y, h) = (min_s * 16, (max_s - min_s + 1) * 16);
    let idx = |x: i32, y: i32, z: i32| ((y * W + z) * W + x) as usize;
    let mut t = Table::new(a);
    let mut cells = vec![0u16; (W * W * h) as usize];
    let mut loaded = vec![false; (W * W) as usize];
    let mut at = HashMap::new();
    for (n, (cx, cz, ch)) in chunks.iter().enumerate() {
        at.insert((*cx, *cz), n);
        let ids = t.ids(ch);
        for lz in 0..16 {
            let gz = cz * 16 + lz - z0;
            if !(0..W).contains(&gz) {
                continue;
            }
            for lx in 0..16 {
                let gx = cx * 16 + lx - x0;
                if !(0..W).contains(&gx) {
                    continue;
                }
                loaded[(gz * W + gx) as usize] = true;
                for (si, sec) in ch.sections.iter().enumerate() {
                    for ly in 0..16 {
                        let id = ids[si][sec.block(lx as usize, ly, lz as usize) as usize];
                        cells[idx(gx, sec.y * 16 + ly as i32 - min_y, gz)] = id;
                    }
                }
            }
        }
    }
    let list = &t.list;
    let is_air = |c: u16| list[c as usize].air && !list[c as usize].waterlogged;
    // Нижний мир: снять потолок до первой пустоты (не глубже 48 блоков).
    if ceiling {
        for z in 0..W {
            for x in 0..W {
                for y in (0.max(h - 48)..h).rev() {
                    if is_air(cells[idx(x, y, z)]) {
                        break;
                    }
                    cells[idx(x, y, z)] = 0;
                }
            }
        }
    }
    // Нижняя граница поиска: на 24 блока ниже самого верхнего твёрдого блока столбца.
    let mut cap = vec![h; (W * W) as usize];
    for z in 0..W {
        for x in 0..W {
            let c = (z * W + x) as usize;
            if !loaded[c] {
                continue;
            }
            cap[c] = if ceiling {
                0
            } else {
                (0..h)
                    .rev()
                    .find(|&y| {
                        let b = &list[cells[idx(x, y, z)] as usize];
                        !b.air && b.fluid == Fluid::None && !(b.waterlogged && !b.opaque_full)
                    })
                    .map_or(0, |y| (y - 24).max(0))
            };
        }
    }
    let passable = |c: u16| {
        let b = &list[c as usize];
        !b.opaque_full && b.fluid != Fluid::Lava
    };
    let mut reach = vec![false; cells.len()];
    let mut q = VecDeque::new();
    for z in 0..W {
        for x in 0..W {
            let i = idx(x, h - 1, z);
            if h > cap[(z * W + x) as usize] && passable(cells[i]) {
                reach[i] = true;
                q.push_back((x, h - 1, z));
            }
        }
    }
    while let Some((x, y, z)) = q.pop_front() {
        for d in DIRS {
            let (nx, ny, nz) = (x + d[0], y + d[1], z + d[2]);
            if !(0..W).contains(&nx) || !(0..W).contains(&nz) || !(0..h).contains(&ny) {
                continue;
            }
            if ny < cap[(nz * W + nx) as usize] {
                continue;
            }
            let i = idx(nx, ny, nz);
            if !reach[i] && passable(cells[i]) {
                reach[i] = true;
                q.push_back((nx, ny, nz));
            }
        }
    }
    let reach_at = |x: i32, y: i32, z: i32| y >= h || (y >= 0 && reach[idx(x, y, z)]);
    let biome = |x: i32, y: i32, z: i32| -> Option<&str> {
        let (wx, wy, wz) = (x0 + x, min_y + y, z0 + z);
        let ch = &chunks[*at.get(&(wx.div_euclid(16), wz.div_euclid(16)))?].2;
        let s = ch.sections.iter().find(|s| s.y == wy.div_euclid(16))?;
        s.biome(
            wx.rem_euclid(16) as usize,
            wy.rem_euclid(16) as usize,
            wz.rem_euclid(16) as usize,
        )
    };
    let (aw, ah) = a.atlas_size();
    let (aw, ah) = (aw as f32, ah as f32);
    let water_tex = a.texture("block/water_still");
    let lava_tex = a.texture("block/lava_still");
    for y in 0..h {
        for z in 1..W - 1 {
            for x in 1..W - 1 {
                let b = &list[cells[idx(x, y, z)] as usize];
                if b.air && !b.waterlogged {
                    continue;
                }
                let near = reach[idx(x, y, z)]
                    || DIRS.iter().any(|d| reach_at(x + d[0], y + d[1], z + d[2]));
                if !near {
                    continue;
                }
                let neighbor = |d: usize| -> Option<(&Baked, bool)> {
                    let v = DIRS[d];
                    let (nx, ny, nz) = (x + v[0], y + v[1], z + v[2]);
                    if ny >= h {
                        return None;
                    }
                    if ny < 0 {
                        return Some((&list[0], false));
                    }
                    let i = idx(nx, ny, nz);
                    Some((&list[cells[i] as usize], reach[i]))
                };
                let off = [(x - 1) as f32, (y + min_y) as f32, (z - 1) as f32];
                let mut tint = None;
                for qd in &b.quads {
                    if let Some(d) = qd.cull
                        && let Some((nb, r)) = neighbor(d as usize)
                        && (nb.opaque_full || (b.self_cull && nb.name == b.name) || !r)
                    {
                        continue;
                    }
                    let rgb = if qd.tint {
                        *tint.get_or_insert_with(|| a.tint_color(b.tint, biome(x, y, z)))
                    } else {
                        [255; 3]
                    };
                    emit(
                        if qd.translucent { &mut tr } else { &mut op },
                        qd,
                        off,
                        rgb,
                        aw,
                        ah,
                    );
                }
                let lava = b.fluid == Fluid::Lava;
                if wet(b) || lava {
                    let same = |n: &Baked| {
                        if lava {
                            n.fluid == Fluid::Lava
                        } else {
                            wet(n) && !n.opaque_full
                        }
                    };
                    let top = match neighbor(1) {
                        Some((n, _)) if same(n) => 1.0,
                        _ => 0.875,
                    };
                    let (tex, rgb) = if lava {
                        (&lava_tex, [255; 3])
                    } else {
                        (&water_tex, assets::water_color(biome(x, y, z)))
                    };
                    for d in 0..6u8 {
                        if let Some((n, r)) = neighbor(d as usize)
                            && (same(n) || n.opaque_full || (d != 1 && !r))
                        {
                            continue;
                        }
                        let qd = fluid_quad(d, top, tex);
                        emit(if lava { &mut op } else { &mut tr }, &qd, off, rgb, aw, ah);
                    }
                }
            }
        }
    }
    finish(op, tr)
}

fn fluid_quad(d: u8, top: f32, t: &Tex) -> Quad {
    let pos = assets::face_corners(d, [0.0; 3], [16.0, top * 16.0, 16.0]);
    let (ox, oy) = ((t.col * 16) as f32, (t.row * 16) as f32);
    let v0 = if d >= 2 { (1.0 - top) * 16.0 } else { 0.0 };
    Quad {
        shade: assets::shade_of(&pos),
        pos: pos.map(|p| p.map(|c| c / 16.0)),
        uv: [
            [ox, oy + v0],
            [ox, oy + 16.0],
            [ox + 16.0, oy + 16.0],
            [ox + 16.0, oy + v0],
        ],
        cull: Some(d),
        tint: true,
        translucent: true,
        frames: t.frames,
        frametime: t.frametime,
        avg: t.avg,
    }
}

fn emit(out: &mut Vec<u8>, q: &Quad, off: [f32; 3], rgb: [u8; 3], aw: f32, ah: f32) {
    let c = rgb.map(|v| (v as f32 * q.shade) as u8);
    for k in 0..4 {
        for (p, o) in q.pos[k].iter().zip(off) {
            out.extend_from_slice(&(p + o).to_le_bytes());
        }
        let u = (q.uv[k][0] / aw * 65535.0).round().clamp(0.0, 65535.0) as u16;
        let v = (q.uv[k][1] / ah * 65535.0).round().clamp(0.0, 65535.0) as u16;
        out.extend_from_slice(&u.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
        out.extend_from_slice(&[c[0], c[1], c[2], 255, q.frames, q.frametime, 0, 0]);
    }
}

fn finish(op: Vec<u8>, tr: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + op.len() + tr.len());
    out.extend_from_slice(b"AXH1");
    out.extend_from_slice(&((op.len() / VERTEX) as u32).to_le_bytes());
    out.extend_from_slice(&((tr.len() / VERTEX) as u32).to_le_bytes());
    out.extend_from_slice(&op);
    out.extend_from_slice(&tr);
    out
}
