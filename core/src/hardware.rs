//! Видеокарта компьютера: подбор графики игры под железо и проверка шейдеров.
//!
//! Видеокарта определяется системными средствами без сторонних программ: macOS —
//! `system_profiler`, Windows — PowerShell (CIM), Linux — `/sys/class/drm` и `lspci`.
//! Ничего не отправляется в сеть.

use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

/// Насколько мощный компьютер для Minecraft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gpu {
    pub name: String,
    /// Видеопамять, МБ; `None` — система не сообщила (у встроенных её нет).
    pub vram_mb: Option<u64>,
    /// Встроенная в процессор (у Apple Silicon тоже `true`).
    pub integrated: bool,
    pub tier: Tier,
}

#[derive(Debug, Clone, Serialize)]
pub struct Hardware {
    /// Самая мощная видеокарта; `None` — определить не удалось.
    pub gpu: Option<Gpu>,
    pub memory_mb: Option<u64>,
    pub tier: Tier,
}

/// Железо компьютера. Определяется один раз за запуск лаунчера (до секунды на macOS).
pub fn detect() -> &'static Hardware {
    static CACHE: std::sync::OnceLock<Hardware> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        let gpus = detect_gpus()
            .into_iter()
            .map(|(name, vram)| classify(&name, vram))
            .collect();
        build(gpus, crate::settings::total_memory_mb())
    })
}

fn build(gpus: Vec<Gpu>, memory_mb: Option<u64>) -> Hardware {
    let gpu = gpus
        .into_iter()
        .max_by_key(|g| (g.tier, !g.integrated, g.vram_mb));
    let mut tier = gpu.as_ref().map_or(Tier::Medium, |g| g.tier);
    // Мало памяти — игра с модами упрётся в неё раньше, чем в видеокарту.
    match memory_mb {
        Some(m) if m < 6 * 1024 => tier = Tier::Low,
        Some(m) if m < 8 * 1024 => tier = tier.min(Tier::Medium),
        _ => {}
    }
    Hardware {
        gpu,
        memory_mb,
        tier,
    }
}

/// Класс видеокарты по названию и видеопамяти.
fn classify(name: &str, vram_mb: Option<u64>) -> Gpu {
    let n = name.to_lowercase();
    let has = |s: &str| n.contains(s);
    let software = [
        "llvmpipe",
        "softpipe",
        "basic render",
        "vmware",
        "virtualbox",
        "parallels",
    ]
    .iter()
    .any(|s| has(s));
    let (integrated, tier) = if software {
        (true, Tier::Low)
    } else if has("apple") {
        let big = ["pro", "max", "ultra"].iter().any(|s| has(s));
        (true, if big { Tier::High } else { Tier::Medium })
    } else if has("nvidia") || has("geforce") || has("quadro") || has("rtx") || has("gtx") {
        if has(" mx") {
            (false, Tier::Low)
        } else {
            (false, discrete_tier(vram_mb, has("rtx")))
        }
    } else if has("intel") {
        // Arc A/B-серии — отдельные видеокарты, «Arc Graphics» — встроенная.
        let discrete = regex::Regex::new(r"arc\S*\s+[ab]\d{3}")
            .map(|r| r.is_match(&n))
            .unwrap_or(false);
        if discrete {
            (false, discrete_tier(vram_mb, true))
        } else {
            (true, if has("arc") { Tier::Medium } else { Tier::Low })
        }
    } else if has("amd") || has("radeon") || has("ati ") {
        let discrete =
            (has("rx ") || has("radeon pro") || has("firepro")) && !n.ends_with("graphics");
        if discrete {
            (
                false,
                discrete_tier(vram_mb, has("rx 6") || has("rx 7") || has("rx 9")),
            )
        } else {
            // Новые встроенные Radeon 680M/780M/880M/890M тянут игру не хуже слабых отдельных.
            let strong = ["680m", "760m", "780m", "880m", "890m", "8060s"]
                .iter()
                .any(|s| has(s));
            (true, if strong { Tier::Medium } else { Tier::Low })
        }
    } else {
        (false, discrete_tier(vram_mb, false))
    };
    Gpu {
        name: name.trim().to_string(),
        vram_mb,
        integrated,
        tier,
    }
}

fn discrete_tier(vram_mb: Option<u64>, modern: bool) -> Tier {
    match vram_mb {
        // Win32_VideoController отдаёт не больше 4 ГБ: 4095+ значит «4 ГБ и больше».
        Some(v) if v >= 6 * 1024 => Tier::High,
        Some(v) if v >= 4095 && modern => Tier::High,
        Some(v) if v < 2 * 1024 => Tier::Low,
        Some(_) => Tier::Medium,
        None if modern => Tier::High,
        None => Tier::Medium,
    }
}

fn command(program: &str, args: &[&str]) -> Option<String> {
    let mut c = std::process::Command::new(program);
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = c.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Название видеокарты и видеопамять, МБ.
fn detect_gpus() -> Vec<(String, Option<u64>)> {
    if cfg!(target_os = "macos") {
        command("system_profiler", &["SPDisplaysDataType", "-json"])
            .map(|t| parse_mac(&t))
            .unwrap_or_default()
    } else if cfg!(windows) {
        command(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM | ConvertTo-Json",
            ],
        )
        .map(|t| parse_windows(&t))
        .unwrap_or_default()
    } else {
        linux_gpus()
    }
}

fn parse_mac(text: &str) -> Vec<(String, Option<u64>)> {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    v["SPDisplaysDataType"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let name = g["sppci_model"].as_str().or(g["_name"].as_str())?;
            let vram = g["spdisplays_vram"]
                .as_str()
                .or(g["spdisplays_vram_shared"].as_str())
                .and_then(parse_size_mb);
            Some((name.to_string(), vram))
        })
        .collect()
}

/// «8 GB», «1536 MB» → МБ.
fn parse_size_mb(s: &str) -> Option<u64> {
    let mut it = s.split_whitespace();
    let n: u64 = it.next()?.parse().ok()?;
    match it.next()?.to_ascii_uppercase().as_str() {
        "GB" => Some(n * 1024),
        "MB" => Some(n),
        _ => None,
    }
}

fn parse_windows(text: &str) -> Vec<(String, Option<u64>)> {
    let v: serde_json::Value = serde_json::from_str(text.trim()).unwrap_or_default();
    // Одна видеокарта приходит объектом, несколько — массивом.
    let items = match v {
        serde_json::Value::Array(a) => a,
        o @ serde_json::Value::Object(_) => vec![o],
        _ => Vec::new(),
    };
    items
        .iter()
        .filter_map(|g| {
            let name = g["Name"].as_str()?.to_string();
            let vram = g["AdapterRAM"]
                .as_u64()
                .filter(|&b| b > 0)
                .map(|b| b / 1_048_576);
            Some((name, vram))
        })
        .collect()
}

fn linux_gpus() -> Vec<(String, Option<u64>)> {
    let Some(text) = command("lspci", &["-mm"]) else {
        return Vec::new();
    };
    // Видеопамять AMD видна в sysfs; у NVIDIA без драйверных утилит её не узнать.
    let amd_vram = std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("device/mem_info_vram_total")).ok())
        .filter_map(|s| s.trim().parse::<u64>().ok())
        .max()
        .map(|b| b / 1_048_576);
    parse_lspci(&text)
        .into_iter()
        .map(|name| {
            let vram = if name.to_lowercase().contains("amd") {
                amd_vram
            } else {
                None
            };
            (name, vram)
        })
        .collect()
}

/// Строки `lspci -mm`: `00:02.0 "VGA compatible controller" "Intel Corporation" "UHD Graphics 620" …`.
fn parse_lspci(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let parts: Vec<&str> = l.split('"').collect();
            let class = parts.get(1)?;
            if !(class.contains("VGA") || class.contains("3D") || class.contains("Display")) {
                return None;
            }
            Some(format!("{} {}", parts.get(3)?, parts.get(5)?))
        })
        .collect()
}

/// Значения графики под класс компьютера. Меняются только ключи, которые уже есть в
/// options.txt этой версии игры, и только если формат значения совпадает (число или строка в
/// кавычках): в разных версиях Minecraft названия и форматы настроек отличаются.
pub fn graphics_for(tier: Tier, entries: &[(String, String)]) -> BTreeMap<String, String> {
    let (render, sim, fancy, shadows, particles, mipmap, blend, clouds) = match tier {
        Tier::Low => (8, 6, false, false, 1, 2, 0, "fast"),
        Tier::Medium => (12, 8, true, true, 0, 4, 2, "fast"),
        Tier::High => (16, 12, true, true, 0, 4, 3, "true"),
    };
    let wanted: [(&str, String); 9] = [
        ("renderDistance", render.to_string()),
        ("simulationDistance", sim.to_string()),
        // 0 — быстрая, 1 — детальная. «Сверхдетальная» (2) ломает шейдеры Iris, её не ставим.
        ("graphicsMode", u8::from(fancy).to_string()),
        ("fancyGraphics", fancy.to_string()),
        ("entityShadows", shadows.to_string()),
        ("particles", particles.to_string()),
        ("mipmapLevels", mipmap.to_string()),
        ("biomeBlendRadius", blend.to_string()),
        ("renderClouds", format!("\"{clouds}\"")),
    ];
    let current: BTreeMap<&str, &str> = entries
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    wanted
        .into_iter()
        .filter(|(k, v)| {
            current
                .get(k)
                .is_some_and(|old| same_format(old, v) && *old != v.as_str())
        })
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

fn same_format(old: &str, new: &str) -> bool {
    let kind = |s: &str| {
        if s.parse::<f64>().is_ok() {
            0
        } else if s == "true" || s == "false" {
            1
        } else if s.starts_with('"') {
            2
        } else {
            3
        }
    };
    kind(old) == kind(new) && kind(new) != 3
}

/// Шейдеру нужен OpenGL новее 4.1: вычислительные шейдеры (`.csh`) или `#version 420+`.
/// macOS даёт играм только OpenGL 4.1, такой шейдер там может не запуститься.
pub fn shader_needs_new_gl(pack: &Path) -> bool {
    let check = |name: &str, text: &str| {
        let lower = name.to_ascii_lowercase();
        if !lower.contains("shaders/") && !lower.starts_with("shaders") {
            return false;
        }
        if lower.ends_with(".csh") {
            return true;
        }
        let shader = [".fsh", ".vsh", ".gsh", ".tcs", ".tes", ".glsl"]
            .iter()
            .any(|e| lower.ends_with(e));
        shader
            && text.lines().take(40).any(|l| {
                l.trim_start()
                    .strip_prefix("#version")
                    .and_then(|r| r.split_whitespace().next())
                    .and_then(|v| v.parse::<u32>().ok())
                    .is_some_and(|v| v >= 420)
            })
    };
    if pack.is_dir() {
        return walkdir_any(pack, pack, &check);
    }
    let Ok(file) = std::fs::File::open(pack) else {
        return false;
    };
    let Ok(mut zip) = zip::ZipArchive::new(file) else {
        return false;
    };
    for i in 0..zip.len().min(20_000) {
        let Ok(mut f) = zip.by_index(i) else { continue };
        let Ok(name) = f.name().map(|n| n.replace('\\', "/")) else {
            continue;
        };
        if name.to_ascii_lowercase().ends_with(".csh") && check(&name, "") {
            return true;
        }
        // Достаточно начала файла: `#version` стоит в первых строках.
        let mut head = vec![0u8; 4096];
        let n = f.read(&mut head).unwrap_or(0);
        if check(&name, &String::from_utf8_lossy(&head[..n])) {
            return true;
        }
    }
    false
}

fn walkdir_any(root: &Path, dir: &Path, check: &dyn Fn(&str, &str) -> bool) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for e in rd.flatten() {
        let path = e.path();
        // Ссылки не обходим: папка шейдера могла прийти откуда угодно.
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if walkdir_any(root, &path, check) {
                return true;
            }
        } else if ft.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let mut head = vec![0u8; 4096];
            let n = std::fs::File::open(&path)
                .and_then(|mut f| f.read(&mut head))
                .unwrap_or(0);
            if check(&rel, &String::from_utf8_lossy(&head[..n])) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_gpus() {
        let t = |n: &str, v: Option<u64>| classify(n, v).tier;
        assert_eq!(t("Apple M4", None), Tier::Medium);
        assert_eq!(t("Apple M3 Max", None), Tier::High);
        assert_eq!(t("Intel(R) UHD Graphics 620", Some(1024)), Tier::Low);
        assert_eq!(t("Intel(R) Arc(TM) A770 Graphics", Some(4095)), Tier::High);
        assert_eq!(t("Intel(R) Arc(TM) Graphics", Some(128)), Tier::Medium);
        assert_eq!(t("NVIDIA GeForce RTX 3060", Some(4095)), Tier::High);
        assert_eq!(t("NVIDIA GeForce GTX 1050", Some(2048)), Tier::Medium);
        assert_eq!(t("NVIDIA GeForce MX350", Some(2048)), Tier::Low);
        assert_eq!(t("AMD Radeon(TM) Graphics", Some(512)), Tier::Low);
        assert_eq!(t("AMD Radeon 780M Graphics", Some(512)), Tier::Medium);
        assert_eq!(t("AMD Radeon RX 6600", Some(8192)), Tier::High);
        assert_eq!(t("llvmpipe (LLVM 15.0.7, 256 bits)", None), Tier::Low);
        assert!(classify("AMD Radeon RX Vega 11 Graphics", None).integrated);
    }

    #[test]
    fn best_gpu_and_memory_limit() {
        let hw = build(
            vec![
                classify("Intel(R) UHD Graphics 630", None),
                classify("NVIDIA GeForce RTX 4070", Some(4095)),
            ],
            Some(16 * 1024),
        );
        assert_eq!(hw.gpu.unwrap().name, "NVIDIA GeForce RTX 4070");
        assert_eq!(hw.tier, Tier::High);
        let hw = build(
            vec![classify("NVIDIA GeForce RTX 4070", Some(4095))],
            Some(7 * 1024),
        );
        assert_eq!(hw.tier, Tier::Medium);
        assert_eq!(build(Vec::new(), Some(4096)).tier, Tier::Low);
    }

    #[test]
    fn parses_system_outputs() {
        let mac = r#"{"SPDisplaysDataType":[{"_name":"Apple M4","sppci_model":"Apple M4"},
            {"sppci_model":"AMD Radeon Pro 5500M","spdisplays_vram":"8 GB"}]}"#;
        assert_eq!(
            parse_mac(mac),
            vec![
                ("Apple M4".into(), None),
                ("AMD Radeon Pro 5500M".into(), Some(8192))
            ]
        );
        let win_one = r#"{"Name":"NVIDIA GeForce RTX 3060","AdapterRAM":4293918720}"#;
        assert_eq!(
            parse_windows(win_one),
            vec![("NVIDIA GeForce RTX 3060".into(), Some(4095))]
        );
        let win_many = r#"[{"Name":"Intel(R) UHD Graphics","AdapterRAM":1073741824},{"Name":"Meta Virtual Monitor","AdapterRAM":null}]"#;
        assert_eq!(parse_windows(win_many).len(), 2);
        let lspci = "00:02.0 \"VGA compatible controller\" \"Intel Corporation\" \"UHD Graphics 620\" -r07 \"Lenovo\" \"ThinkPad\"\n\
                     00:1f.3 \"Audio device\" \"Intel Corporation\" \"Sunrise Point\"\n";
        assert_eq!(
            parse_lspci(lspci),
            vec!["Intel Corporation UHD Graphics 620".to_string()]
        );
    }

    #[test]
    fn graphics_only_known_keys_and_formats() {
        let entries: Vec<(String, String)> = [
            ("renderDistance", "32"),
            ("graphicsMode", "2"),
            ("entityShadows", "true"),
            ("renderClouds", "\"true\""),
            ("particles", "0"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let low = graphics_for(Tier::Low, &entries);
        assert_eq!(low["renderDistance"], "8");
        assert_eq!(low["graphicsMode"], "0");
        assert_eq!(low["entityShadows"], "false");
        assert_eq!(low["renderClouds"], "\"fast\"");
        assert_eq!(low["particles"], "1");
        assert!(
            !low.contains_key("simulationDistance"),
            "ключа нет в файле — не добавляем"
        );
        // Значение в другом формате (новая версия игры) не трогаем.
        let odd = vec![("graphicsMode".to_string(), "\"fancy\"".to_string())];
        assert!(graphics_for(Tier::Low, &odd).is_empty());
        // Уже совпадающие значения не попадают в изменения.
        let high = graphics_for(Tier::High, &entries);
        assert!(!high.contains_key("renderClouds") && !high.contains_key("particles"));
    }

    #[test]
    fn shader_gl_version() {
        let root = std::env::temp_dir().join(format!("axel-hw-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let old = root.join("old.zip");
        let new = root.join("new.zip");
        for (path, files) in [
            (
                &old,
                vec![("shaders/gbuffers_basic.fsh", "#version 120\nvoid main(){}")],
            ),
            (
                &new,
                vec![
                    ("shaders/gbuffers_basic.fsh", "#version 120\n"),
                    (
                        "shaders/world0/composite.fsh",
                        "\n#version 430 compatibility\n",
                    ),
                ],
            ),
        ] {
            let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
            for (n, body) in files {
                z.start_file(n, zip::write::SimpleFileOptions::default())
                    .unwrap();
                std::io::Write::write_all(&mut z, body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        assert!(!shader_needs_new_gl(&old));
        assert!(shader_needs_new_gl(&new));
        let folder = root.join("pack/shaders");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("setup.csh"), "").unwrap();
        assert!(shader_needs_new_gl(&root.join("pack")));
        std::fs::remove_dir_all(&root).ok();
    }
}

#[cfg(test)]
mod real {
    /// Ручная проверка на этом компьютере: `cargo test -p axel-core --lib hardware::real -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn print_this_computer() {
        println!("{:#?}", super::detect());
    }
}
