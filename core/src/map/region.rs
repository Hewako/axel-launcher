//! Файл региона `.mca`: 32×32 чанка, заголовок со смещениями, каждый чанк сжат отдельно.
//! Регион — чужие данные (мир от друга), поэтому размеры и распаковка ограничены.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Больше распакованный чанк не бывает даже с большими сундуками; больше — не читаем.
pub(crate) const MAX_CHUNK: usize = 8 << 20;

pub(crate) struct Region {
    f: File,
    loc: Vec<u32>,
}

impl Region {
    /// Пустой, обрезанный или отсутствующий файл — `None`.
    pub(crate) fn open(p: &Path) -> Option<Region> {
        let mut f = File::open(p).ok()?;
        let mut head = vec![0u8; 4096];
        f.read_exact(&mut head).ok()?;
        let loc = head
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_be_bytes(*b))
            .collect();
        Some(Region { f, loc })
    }

    /// Есть ли чанк (по заголовку, без чтения).
    pub(crate) fn has(&self, cx: usize, cz: usize) -> bool {
        self.loc[(cx & 31) + (cz & 31) * 32] != 0
    }

    /// Распакованный NBT чанка `(cx, cz)` внутри региона (0..32).
    pub(crate) fn chunk(&mut self, cx: usize, cz: usize) -> Option<Vec<u8>> {
        let l = self.loc[(cx & 31) + (cz & 31) * 32];
        let (off, sectors) = (u64::from(l >> 8) * 4096, (l & 0xff) as usize);
        if off < 8192 || sectors == 0 {
            return None;
        }
        self.f.seek(SeekFrom::Start(off)).ok()?;
        let mut h = [0u8; 5];
        self.f.read_exact(&mut h).ok()?;
        let len = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
        if len < 2 || len - 1 > sectors * 4096 {
            return None;
        }
        let mut raw = vec![0u8; len - 1];
        self.f.read_exact(&mut raw).ok()?;
        // 128 — чанк вынесен в отдельный .mcc (очень большой): такие пропускаем.
        let mut out = Vec::new();
        let limit = MAX_CHUNK as u64 + 1;
        let ok = match h[4] {
            1 => flate2::read::GzDecoder::new(&raw[..])
                .take(limit)
                .read_to_end(&mut out)
                .is_ok(),
            2 => flate2::read::ZlibDecoder::new(&raw[..])
                .take(limit)
                .read_to_end(&mut out)
                .is_ok(),
            3 => {
                out = raw;
                true
            }
            _ => false,
        };
        (ok && out.len() <= MAX_CHUNK).then_some(out)
    }
}

/// Координаты региона из имени `r.<x>.<z>.mca`.
pub(crate) fn parse_name(name: &str) -> Option<(i32, i32)> {
    let mut it = name.strip_prefix("r.")?.strip_suffix(".mca")?.split('.');
    let x = it.next()?.parse().ok()?;
    let z = it.next()?.parse().ok()?;
    it.next().is_none().then_some((x, z))
}
