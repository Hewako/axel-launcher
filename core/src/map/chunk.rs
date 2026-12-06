//! Разбор NBT чанка: только секции с палитрой блоков и биомов, остальное пропускается
//! не читая (сущности, свет, карты высот). Форматы 1.13–1.17 (`Level.Sections`) и 1.18+
//! (`sections`); чанки до 1.13 (числовые id) не показываются.

pub(crate) struct Section {
    pub y: i32,
    /// Ключи состояний: `minecraft:oak_stairs[facing=north,half=bottom]`.
    pub palette: Vec<String>,
    /// 4096 индексов в палитре (y·256 + z·16 + x); пусто — весь кусок из `palette[0]`.
    pub data: Vec<u16>,
    pub biomes: Vec<String>,
    /// 64 индекса (4×4×4); пусто — весь кусок из `biomes[0]`.
    pub biome_data: Vec<u8>,
}

impl Section {
    pub fn block(&self, x: usize, y: usize, z: usize) -> u16 {
        if self.data.is_empty() {
            0
        } else {
            self.data[(y << 8) | (z << 4) | x]
        }
    }
    pub fn biome(&self, x: usize, y: usize, z: usize) -> Option<&str> {
        let i = if self.biome_data.is_empty() {
            0
        } else {
            self.biome_data[((y >> 2) << 4) | ((z >> 2) << 2) | (x >> 2)] as usize
        };
        self.biomes.get(i).map(String::as_str)
    }
}

pub(crate) struct Chunk {
    /// По возрастанию `y`.
    pub sections: Vec<Section>,
}

/// Недогенерированные чанки на краю мира: в них ещё нет поверхности.
const RAW_STATUS: &[&str] = &[
    "empty",
    "structure_starts",
    "structure_references",
    "biomes",
    "noise",
];

pub(crate) fn parse(bytes: &[u8]) -> Option<Chunk> {
    let mut r = Reader { d: bytes, p: 0 };
    if r.u8()? != 10 {
        return None;
    }
    let n = r.u16()? as usize;
    r.take(n)?;
    let mut st = State::default();
    r.root(&mut st, false)?;
    if let Some(s) = &st.status
        && RAW_STATUS.contains(&s.trim_start_matches("minecraft:"))
    {
        return None;
    }
    let mut sections = st.sections;
    sections.retain(|s| !s.palette.is_empty());
    sections.sort_by_key(|s| s.y);
    (!sections.is_empty()).then_some(Chunk { sections })
}

#[derive(Default)]
struct State {
    status: Option<String>,
    sections: Vec<Section>,
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.p.checked_add(n)?;
        let s = self.d.get(self.p..end)?;
        self.p = end;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        let b = self.take(2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }
    fn i32(&mut self) -> Option<i32> {
        let b = self.take(4)?;
        Some(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn len(&mut self) -> Option<usize> {
        let n = self.i32()?;
        (n >= 0 && (n as usize) <= self.d.len()).then_some(n as usize)
    }
    fn string(&mut self) -> Option<String> {
        let n = self.u16()? as usize;
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn longs(&mut self) -> Option<Vec<u64>> {
        let n = self.len()?;
        let b = self.take(n.checked_mul(8)?)?;
        Some(
            b.as_chunks::<8>()
                .0
                .iter()
                .map(|c| u64::from_be_bytes(*c))
                .collect(),
        )
    }
    fn int_any(&mut self, id: u8) -> Option<i64> {
        Some(match id {
            1 => self.u8()? as i8 as i64,
            2 => self.u16()? as i16 as i64,
            3 => self.i32()? as i64,
            _ => {
                self.skip(id, 0)?;
                return None;
            }
        })
    }

    fn skip(&mut self, id: u8, depth: u32) -> Option<()> {
        if depth > 64 {
            return None;
        }
        match id {
            1 => drop(self.take(1)?),
            2 => drop(self.take(2)?),
            3 | 5 => drop(self.take(4)?),
            4 | 6 => drop(self.take(8)?),
            7 => {
                let n = self.len()?;
                self.take(n)?;
            }
            8 => {
                let n = self.u16()? as usize;
                self.take(n)?;
            }
            9 => {
                let item = self.u8()?;
                let n = self.len()?;
                if item == 0 {
                    return Some(());
                }
                for _ in 0..n {
                    self.skip(item, depth + 1)?;
                }
            }
            10 => loop {
                let t = self.u8()?;
                if t == 0 {
                    break;
                }
                let n = self.u16()? as usize;
                self.take(n)?;
                self.skip(t, depth + 1)?;
            },
            11 => {
                let n = self.len()?;
                self.take(n.checked_mul(4)?)?;
            }
            12 => {
                let n = self.len()?;
                self.take(n.checked_mul(8)?)?;
            }
            _ => return None,
        }
        Some(())
    }

    /// Корень (или `Level` в старом формате).
    fn root(&mut self, st: &mut State, level: bool) -> Option<()> {
        loop {
            let t = self.u8()?;
            if t == 0 {
                return Some(());
            }
            let key = self.string()?;
            match (key.as_str(), t) {
                ("Status", 8) => st.status = Some(self.string()?),
                ("Level", 10) if !level => self.root(st, true)?,
                ("sections" | "Sections", 9) => {
                    let item = self.u8()?;
                    let n = self.len()?;
                    if item != 10 {
                        if n > 0 {
                            return None;
                        }
                        continue;
                    }
                    if n > 64 {
                        return None;
                    }
                    for _ in 0..n {
                        if let Some(s) = self.section()? {
                            st.sections.push(s);
                        }
                    }
                }
                _ => self.skip(t, 1)?,
            }
        }
    }

    fn section(&mut self) -> Option<Option<Section>> {
        let mut y = None;
        let (mut pal, mut data) = (Vec::new(), Vec::new());
        let (mut bpal, mut bdata) = (Vec::new(), Vec::new());
        loop {
            let t = self.u8()?;
            if t == 0 {
                break;
            }
            let key = self.string()?;
            match (key.as_str(), t) {
                ("Y", _) => y = self.int_any(t),
                ("block_states", 10) => loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    match (self.string()?.as_str(), t) {
                        ("palette", 9) => pal = self.palette()?,
                        ("data", 12) => data = self.longs()?,
                        (_, t) => self.skip(t, 3)?,
                    }
                },
                ("biomes", 10) => loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    match (self.string()?.as_str(), t) {
                        ("palette", 9) => bpal = self.strings()?,
                        ("data", 12) => bdata = self.longs()?,
                        (_, t) => self.skip(t, 3)?,
                    }
                },
                ("Palette", 9) => pal = self.palette()?,
                ("BlockStates", 12) => data = self.longs()?,
                _ => self.skip(t, 2)?,
            }
        }
        let Some(y) = y else { return Some(None) };
        if pal.is_empty() || !(-64..64).contains(&y) {
            return Some(None);
        }
        let data = if pal.len() == 1 {
            Vec::new()
        } else {
            match unpack(&data, pal.len(), 4096, 4) {
                Some(d) => d,
                None => return Some(None),
            }
        };
        let biome_data = if bpal.len() > 1 {
            unpack(&bdata, bpal.len(), 64, 1)
                .map(|v| v.into_iter().map(|i| i as u8).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Some(Some(Section {
            y: y as i32,
            palette: pal,
            data,
            biomes: bpal,
            biome_data,
        }))
    }

    fn palette(&mut self) -> Option<Vec<String>> {
        let item = self.u8()?;
        let n = self.len()?;
        if item != 10 {
            return (n == 0).then(Vec::new);
        }
        if n > 4096 {
            return None;
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let (mut name, mut props) = (String::new(), Vec::new());
            loop {
                let t = self.u8()?;
                if t == 0 {
                    break;
                }
                match (self.string()?.as_str(), t) {
                    ("Name", 8) => name = self.string()?,
                    ("Properties", 10) => loop {
                        let t = self.u8()?;
                        if t == 0 {
                            break;
                        }
                        let k = self.string()?;
                        if t == 8 {
                            props.push(format!("{k}={}", self.string()?));
                        } else {
                            self.skip(t, 4)?;
                        }
                    },
                    (_, t) => self.skip(t, 4)?,
                }
            }
            out.push(state_key(&name, props));
        }
        Some(out)
    }

    fn strings(&mut self) -> Option<Vec<String>> {
        let item = self.u8()?;
        let n = self.len()?;
        if item != 8 {
            return (n == 0).then(Vec::new);
        }
        if n > 4096 {
            return None;
        }
        (0..n).map(|_| self.string()).collect()
    }
}

/// Ключ состояния с отсортированными свойствами.
pub(crate) fn state_key(name: &str, mut props: Vec<String>) -> String {
    let name = if name.contains(':') {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    };
    if props.is_empty() {
        return name;
    }
    props.sort();
    format!("{name}[{}]", props.join(","))
}

/// Упакованные индексы: `bits` на значение (не меньше `min_bits`). С 1.16 значение не
/// переходит через границу long, до 1.16 — переходит; различаем по длине массива.
fn unpack(longs: &[u64], palette: usize, count: usize, min_bits: usize) -> Option<Vec<u16>> {
    let need = (usize::BITS - (palette - 1).leading_zeros()) as usize;
    let bits = need.max(min_bits);
    if bits > 16 {
        return None;
    }
    let mask = (1u64 << bits) - 1;
    let per = 64 / bits;
    let mut out = Vec::with_capacity(count);
    if longs.len() == count.div_ceil(per) {
        for i in 0..count {
            let v = (longs[i / per] >> ((i % per) * bits)) & mask;
            out.push(v as u16);
        }
    } else if longs.len() * 64 == count * bits {
        for i in 0..count {
            let bit = i * bits;
            let (w, o) = (bit / 64, bit % 64);
            let mut v = longs[w] >> o;
            if o + bits > 64 {
                v |= longs[w + 1] << (64 - o);
            }
            out.push((v & mask) as u16);
        }
    } else {
        return None;
    }
    // Индекс за пределами палитры — испорченные данные.
    out.iter().all(|&i| (i as usize) < palette).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_packings_unpack() {
        // 5 бит: 12 значений в long без переноса.
        let vals: Vec<u64> = (0..4096).map(|i| (i % 17) as u64).collect();
        let mut nospan = vec![0u64; 4096usize.div_ceil(12)];
        for (i, v) in vals.iter().enumerate() {
            nospan[i / 12] |= v << ((i % 12) * 5);
        }
        let mut span = vec![0u64; 4096 * 5 / 64];
        for (i, v) in vals.iter().enumerate() {
            let bit = i * 5;
            span[bit / 64] |= v << (bit % 64);
            if bit % 64 + 5 > 64 {
                span[bit / 64 + 1] |= v >> (64 - bit % 64);
            }
        }
        let want: Vec<u16> = vals.iter().map(|v| *v as u16).collect();
        assert_eq!(unpack(&nospan, 17, 4096, 4).unwrap(), want);
        assert_eq!(unpack(&span, 17, 4096, 4).unwrap(), want);
        assert!(unpack(&span[1..], 17, 4096, 4).is_none());
    }
}
