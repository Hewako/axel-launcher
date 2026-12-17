//! «Следить за плавностью игры»: крошечный Java-агент Axel' пишет раз в секунду FPS, кучу
//! и время сборки мусора; после игры из этого и из замеров памяти процесса собирается отчёт
//! с графиком, подтормаживаниями и подсказками. Агент не кладётся в `mods/` и не виден
//! в списке модов: он подключается флагом `-javaagent` и работает на любом загрузчике.

use crate::error::Result;
use crate::paths::DataDir;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Собран из `agent/` скриптом `agent/build.sh`; CI проверяет, что файл совпадает с исходником.
const AGENT: &[u8] = include_bytes!("../../assets/axel-agent.jar");
/// Сколько отчётов хранить на сборку.
const KEEP: usize = 10;
/// Сколько точек на графике (длинные сессии сжимаются).
const MAX_POINTS: usize = 600;
/// Первые секунды игры — загрузка, FPS там не показателен.
const WARMUP_SECS: u64 = 30;

/// Файл агента в кэше: имя зависит от содержимого, поэтому новая версия не путается со старой.
/// Без файла JVM не стартует вовсе, поэтому файл проверяется чтением после записи.
pub fn ensure_agent(data: &DataDir) -> Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let hash = hex::encode(Sha256::digest(AGENT));
    let path = data
        .cache()
        .join("agent")
        .join(format!("axel-agent-{}.jar", &hash[..12]));
    if std::fs::read(&path).is_ok_and(|b| b == AGENT) {
        return Ok(path);
    }
    crate::paths::write_atomic(&path, AGENT)?;
    if std::fs::read(&path).map_err(|e| crate::error::Error::io(&path, e))? != AGENT {
        return Err(crate::error::Error::invalid(
            "Файл агента записался с ошибкой",
        ));
    }
    Ok(path)
}

/// Куда агент пишет замеры этой игры.
pub fn samples_path(data: &DataDir, instance_id: &str) -> PathBuf {
    data.cache()
        .join("agent")
        .join(format!("{instance_id}-{}.csv", std::process::id()))
}

/// Аргумент JVM для агента. `None`, если в пути к агенту есть «=»: Java режет аргумент по
/// первому «=», и игра не запустилась бы. Тогда играем без замеров.
pub fn jvm_arg(agent: &Path, samples: &Path) -> Option<String> {
    let agent = agent.display().to_string();
    (!agent.contains('=')).then(|| format!("-javaagent:{agent}={}", samples.display()))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Секунда от старта игры.
    pub t: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    /// Занято в куче Java, МБ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap: Option<u32>,
    /// Память процесса целиком, МБ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram: Option<u32>,
    /// Процессор, % (100 — одно ядро целиком).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// Долгая сборка мусора.
    Gc,
    /// Куча почти заполнена.
    Memory,
    /// Процессор занят под завязку.
    Cpu,
    /// Причина не видна по замерам (подгрузка чанков, тяжёлые моды).
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stutter {
    pub t: u64,
    pub fps: u32,
    pub cause: Cause,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Время начала запуска (как `at` у записи о запуске).
    pub at: u64,
    pub secs: u64,
    pub points: Vec<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps_avg: Option<u32>,
    /// FPS в худший 1 % секунд.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps_low: Option<u32>,
    /// Сколько памяти было выделено игре (максимум кучи), МБ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap_max_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap_peak_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_peak_mb: Option<u32>,
    pub stutters: Vec<Stutter>,
    /// Подсказки по-русски (переводятся в интерфейсе).
    pub hints: Vec<String>,
}

/// Строка CSV агента: `t,fps,heap,heapmax,gc`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    t: u64,
    fps: Option<u32>,
    heap: u32,
    heap_max: u32,
    gc_ms: u32,
}

fn parse_csv(text: &str) -> Vec<Sample> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let mut it = l.split(',').map(|x| x.trim().parse::<i64>().ok());
            let (t, fps, heap, heap_max, gc) = (
                it.next()??,
                it.next()??,
                it.next()??,
                it.next()??,
                it.next()??,
            );
            (t >= 0 && heap >= 0).then_some(Sample {
                t: t as u64,
                fps: (fps >= 0).then_some(fps.min(10_000) as u32),
                heap: heap.min(u32::MAX as i64) as u32,
                heap_max: heap_max.clamp(0, u32::MAX as i64) as u32,
                gc_ms: gc.clamp(0, 60_000) as u32,
            })
        })
        .collect()
}

fn median(mut v: Vec<u32>) -> Option<u32> {
    v.sort_unstable();
    v.get(v.len() / 2).copied()
}

/// Отчёт по замерам агента (`csv`, может не быть) и памяти процесса `(секунда, МБ, %)`.
pub fn build(at: u64, secs: u64, csv: Option<&str>, usage: &[(u64, u64, u32)]) -> Report {
    let samples = csv.map(parse_csv).unwrap_or_default();
    let usage_at = |t: u64| usage.iter().rev().find(|u| u.0 <= t).or(usage.first());
    let mut points: Vec<Point> = if samples.is_empty() {
        usage
            .iter()
            .map(|&(t, mb, cpu)| Point {
                t,
                ram: Some(mb as u32),
                cpu: Some(cpu),
                ..Point::default()
            })
            .collect()
    } else {
        samples
            .iter()
            .map(|s| {
                let u = usage_at(s.t);
                Point {
                    t: s.t,
                    fps: s.fps,
                    heap: Some(s.heap),
                    ram: u.map(|u| u.1 as u32),
                    cpu: u.map(|u| u.2),
                }
            })
            .collect()
    };

    let played: Vec<&Sample> = samples.iter().filter(|s| s.t >= WARMUP_SECS).collect();
    let fps: Vec<u32> = played.iter().filter_map(|s| s.fps).collect();
    let fps_avg = (!fps.is_empty())
        .then(|| (fps.iter().map(|&f| f as u64).sum::<u64>() / fps.len() as u64) as u32);
    let fps_low = {
        let mut f = fps.clone();
        f.sort_unstable();
        f.get(f.len() / 100).copied()
    };
    let heap_max_mb = samples.iter().map(|s| s.heap_max).filter(|m| *m > 0).max();
    let heap_peak_mb = samples.iter().map(|s| s.heap).max();
    let ram_peak_mb = usage.iter().map(|u| u.1 as u32).max();

    // Подтормаживание — секунда, когда FPS упал ниже половины обычного (и не выше 10 при низком
    // обычном). Подряд идущие секунды считаются одним случаем.
    let mut stutters: Vec<Stutter> = Vec::new();
    if let Some(base) = median(fps.clone()) {
        let limit = (base / 2).max(10);
        for s in &played {
            let Some(f) = s.fps.filter(|f| *f < limit) else {
                continue;
            };
            if stutters.last().is_some_and(|l| s.t <= l.t + 2) {
                continue;
            }
            let full = s.heap_max > 0 && s.heap as u64 * 10 >= s.heap_max as u64 * 9;
            let cpu_busy = usage_at(s.t).is_some_and(|u| u.2 >= 95 * cpu_cores());
            let cause = if s.gc_ms >= 100 {
                Cause::Gc
            } else if full {
                Cause::Memory
            } else if cpu_busy {
                Cause::Cpu
            } else {
                Cause::Other
            };
            stutters.push(Stutter {
                t: s.t,
                fps: f,
                cause,
            });
        }
    }
    let hints = hints(&stutters, heap_max_mb, heap_peak_mb, !samples.is_empty());

    if points.len() > MAX_POINTS {
        let k = points.len().div_ceil(MAX_POINTS);
        // В окне берётся худший FPS: так провалы остаются на графике.
        points = points
            .chunks(k)
            .map(|c| Point {
                t: c[0].t,
                fps: c.iter().filter_map(|p| p.fps).min(),
                heap: c.iter().filter_map(|p| p.heap).max(),
                ram: c.iter().filter_map(|p| p.ram).max(),
                cpu: c.iter().filter_map(|p| p.cpu).max(),
            })
            .collect();
    }
    Report {
        at,
        secs,
        points,
        fps_avg,
        fps_low,
        heap_max_mb,
        heap_peak_mb,
        ram_peak_mb,
        stutters,
        hints,
    }
}

fn cpu_cores() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

fn hints(stutters: &[Stutter], max: Option<u32>, peak: Option<u32>, agent: bool) -> Vec<String> {
    let mut out = Vec::new();
    let count = |c: Cause| stutters.iter().filter(|s| s.cause == c).count();
    let tight = matches!((max, peak), (Some(m), Some(p)) if m > 0 && p as u64 * 10 >= m as u64 * 9);
    if tight || count(Cause::Memory) > 0 {
        out.push("Игре не хватало памяти: прибавьте ей 1–2 ГБ во вкладке «Запуск и память»".into());
    } else if count(Cause::Gc) > 0 {
        out.push(
            "Были паузы на уборку памяти. Обычно помогает дать игре чуть больше памяти".into(),
        );
    } else if let (Some(m), Some(p)) = (max, peak)
        && m >= 6144
        && p * 2 < m
    {
        out.push("Памяти выделено с большим запасом: игра использовала меньше половины, её можно уменьшить".into());
    }
    if count(Cause::Cpu) > 0 {
        out.push("Процессор был загружен полностью: закройте лишние программы или уменьшите дальность прорисовки".into());
    }
    if count(Cause::Other) > 0 {
        out.push("Часть подтормаживаний без явной причины: так бывает при подгрузке новых мест или из-за тяжёлых модов".into());
    }
    if agent && stutters.is_empty() {
        out.push("Игра шла плавно".into());
    }
    out
}

fn dir(instance_dir: &Path) -> PathBuf {
    instance_dir.join("smoothness")
}

/// Сохраняет отчёт в папку сборки и оставляет только последние [`KEEP`].
pub fn save(instance_dir: &Path, report: &Report) -> Result<()> {
    let d = dir(instance_dir);
    let json =
        serde_json::to_vec(report).map_err(|e| crate::error::Error::invalid(e.to_string()))?;
    crate::paths::write_atomic(&d.join(format!("{}.json", report.at)), &json)?;
    let mut all = list(instance_dir);
    all.sort_unstable_by(|a, b| b.cmp(a));
    for old in all.into_iter().skip(KEEP) {
        let _ = std::fs::remove_file(d.join(format!("{old}.json")));
    }
    Ok(())
}

/// Время запусков, для которых есть отчёт.
pub fn list(instance_dir: &Path) -> Vec<u64> {
    std::fs::read_dir(dir(instance_dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json")?.parse().ok())
        .collect()
}

pub fn get(instance_dir: &Path, at: u64) -> Option<Report> {
    let text = std::fs::read_to_string(dir(instance_dir).join(format!("{at}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

/// Сколько памяти советовать игре, МБ: по числу модов и ОЗУ компьютера; если в прошлой игре
/// куча была почти полной — на 2 ГБ больше. Не больше половины ОЗУ.
pub fn suggest_memory_mb(
    mods: usize,
    vanilla: bool,
    total_ram_mb: Option<u64>,
    last: Option<&Report>,
) -> u32 {
    let mut mb = if vanilla {
        2048
    } else {
        crate::import::suggested_memory_mb(mods)
    };
    if let Some(r) = last
        && let (Some(m), Some(p)) = (r.heap_max_mb, r.heap_peak_mb)
        && m > 0
        && p as u64 * 10 >= m as u64 * 9
    {
        mb = mb.max(m + 2048);
    }
    if let Some(total) = total_ram_mb {
        let cap = ((total / 2) / 512 * 512).max(1024) as u32;
        mb = mb.min(cap);
    }
    mb
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("axel-smooth-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn csv(rows: &[(u64, i64, u32, u32, u32)]) -> String {
        let mut s = String::from("t,fps,heap,heapmax,gc\n");
        for r in rows {
            s += &format!("{},{},{},{},{}\n", r.0, r.1, r.2, r.3, r.4);
        }
        s
    }

    #[test]
    fn finds_gc_stutter_and_memory_hint() {
        let mut rows: Vec<_> = (0..120).map(|t| (t, 120, 2000, 4096, 0)).collect();
        rows[60] = (60, 20, 3900, 4096, 400);
        let r = build(
            7,
            120,
            Some(&csv(&rows)),
            &[(0, 3000, 100), (60, 4500, 120)],
        );
        assert_eq!(r.fps_avg, Some(118));
        assert_eq!(
            r.stutters,
            vec![Stutter {
                t: 60,
                fps: 20,
                cause: Cause::Gc
            }]
        );
        assert!(r.hints[0].contains("не хватало памяти"));
        assert_eq!(r.points[60].ram, Some(4500));
        assert_eq!(r.ram_peak_mb, Some(4500));
    }

    #[test]
    fn smooth_game_and_warmup_ignored() {
        let rows: Vec<_> = (0..100)
            .map(|t| (t, if t < 20 { 5 } else { 90 }, 1000, 8192, 0))
            .collect();
        let r = build(1, 100, Some(&csv(&rows)), &[]);
        assert!(r.stutters.is_empty());
        assert!(r.hints.iter().any(|h| h == "Игра шла плавно"));
        assert!(r.hints.iter().any(|h| h.contains("большим запасом")));
    }

    #[test]
    fn vanilla_without_agent_has_memory_only() {
        let r = build(1, 10, None, &[(0, 500, 50), (5, 800, 70)]);
        assert_eq!(r.points.len(), 2);
        assert_eq!(r.points[1].fps, None);
        assert!(r.hints.is_empty());
    }

    #[test]
    fn long_session_is_compressed_keeping_dips() {
        let mut rows: Vec<_> = (0..3000).map(|t| (t, 100, 1000, 4096, 0)).collect();
        rows[1501] = (1501, 3, 1000, 4096, 0);
        let r = build(1, 3000, Some(&csv(&rows)), &[]);
        assert!(r.points.len() <= MAX_POINTS);
        assert!(r.points.iter().any(|p| p.fps == Some(3)));
    }

    #[test]
    fn bad_lines_are_skipped() {
        let s = parse_csv("t,fps,heap,heapmax,gc\n1,-1,10,20,0\nmusor\n2,60,x,20,0\n");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].fps, None);
    }

    #[test]
    fn reports_keep_last_ten() {
        let d = TempDir::new("reports");
        for at in 0..12 {
            save(
                d.path(),
                &Report {
                    at,
                    ..Report::default()
                },
            )
            .unwrap();
        }
        let mut l = list(d.path());
        l.sort_unstable();
        assert_eq!(l, (2..12).collect::<Vec<_>>());
        assert_eq!(get(d.path(), 11).unwrap().at, 11);
    }

    #[test]
    fn memory_suggestion() {
        assert_eq!(suggest_memory_mb(0, true, Some(16384), None), 2048);
        assert_eq!(suggest_memory_mb(200, false, Some(8192), None), 4096);
        let tight = Report {
            heap_max_mb: Some(4096),
            heap_peak_mb: Some(4000),
            ..Report::default()
        };
        assert_eq!(
            suggest_memory_mb(10, false, Some(32768), Some(&tight)),
            6144
        );
    }

    #[test]
    fn agent_file_is_written_once() {
        let d = TempDir::new("agent");
        let data = DataDir::new(d.path().to_path_buf());
        let a = ensure_agent(&data).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), AGENT);
        assert_eq!(ensure_agent(&data).unwrap(), a);
    }
}
