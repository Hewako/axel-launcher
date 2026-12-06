//! Машинный перевод модов на русский на компьютере игрока, без внешних сервисов.
//!
//! Движок — `llama-server` из официальных выпусков llama.cpp, модель — Hy-MT2-1.8B (Tencent,
//! Apache 2.0). Оба файла скачиваются один раз по согласию игрока в `<данные>/ai/`, версии и
//! SHA-256 закреплены здесь. Сервер слушает только 127.0.0.1 со случайным портом и одноразовым
//! ключом и работает только на время перевода.
//!
//! Перевод ложится в ресурспак сборки `Axel' машинный перевод`: `assets/<ns>/lang/ru_ru.json`
//! (или `.lang` для старых версий). Подстановки (`%s`, `§a`, `{0}`, переносы строк) перед
//! переводом заменяются метками `{1}`, `{2}`…; если модель потеряла метку, строка остаётся
//! английской. Уже переведённые строки берутся из кэша пака.

use crate::download::{self, Cancel, Expected, ProgressFn, Task, Verify};
use crate::error::{Error, IoContext, Result};
use crate::metadata::rules::{Arch, Os};
use crate::paths::DataDir;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Выпуск llama.cpp, из которого берётся `llama-server`.
const LLAMA_BUILD: &str = "b13032";

struct Remote {
    name: &'static str,
    url: &'static str,
    sha256: &'static str,
    size: u64,
}

/// Сборка llama.cpp для этой системы. Windows — с Vulkan (без видеокарты сама работает на
/// процессоре), Linux — только процессор: Vulkan там есть не у всех.
fn llama_asset() -> Option<Remote> {
    macro_rules! asset {
        ($file:literal, $sha:literal, $size:literal) => {
            Some(Remote {
                name: $file,
                url: concat!(
                    "https://github.com/ggml-org/llama.cpp/releases/download/b13032/",
                    $file
                ),
                sha256: $sha,
                size: $size,
            })
        };
    }
    match (Os::current(), Arch::current()) {
        (Os::Osx, Arch::Arm64) => asset!(
            "llama-b13032-bin-macos-arm64.tar.gz",
            "bd78aa4350c940dbc9b9819acbef32737b8b6b4f6c5364d798f96355828e8cac",
            17_195_580
        ),
        (Os::Osx, Arch::X86_64) => asset!(
            "llama-b13032-bin-macos-x64.tar.gz",
            "2595a0c93043eb9ad56e842d8341d691eae0195dd14f19a14f958ee90664957c",
            12_803_066
        ),
        (Os::Windows, Arch::X86_64) => asset!(
            "llama-b13032-bin-win-vulkan-x64.zip",
            "38e7b2b7f670672fa0e5175dcf4f1f9f5ed70a99f7e75f40d6c00731c5788319",
            38_682_418
        ),
        (Os::Windows, Arch::Arm64) => asset!(
            "llama-b13032-bin-win-cpu-arm64.zip",
            "04afd350e31be7eaeb2e23f066f3787818a557f77e7c05ec4551f70eb75349f8",
            13_560_426
        ),
        (Os::Linux, Arch::X86_64) => asset!(
            "llama-b13032-bin-ubuntu-x64.tar.gz",
            "97539080fca98323d9deb1400531edcfaa600955f908894715dbfb0d07ac900d",
            23_818_450
        ),
        (Os::Linux, Arch::Arm64) => asset!(
            "llama-b13032-bin-ubuntu-arm64.tar.gz",
            "0864d77262aeff04d414c3ad5a8fe17f4ba4a02fc73887e349aebb9847ebf93d",
            19_359_969
        ),
        _ => None,
    }
}

/// Модель-переводчик: ревизия репозитория закреплена, файл сверяется по SHA-256.
const MODEL: Remote = Remote {
    name: "Hy-MT2-1.8B-Q3_K_M.gguf",
    url: "https://huggingface.co/unsloth/Hy-MT2-1.8B-GGUF/resolve/0378cc2780f462f0fd397d0cdd244d2f769de40e/Hy-MT2-1.8B-Q3_K_M.gguf",
    sha256: "d843f052e1adb61197156f534099cf9fb58353af7cc30999a2f1f717819936b8",
    size: 951_022_560,
};

/// Имя ресурспака с машинным переводом в `resourcepacks/`.
pub const PACK_NAME: &str = "Axel' машинный перевод"; // не текст интерфейса
/// Кэш переводов внутри пака: SHA-1 английской строки → перевод.
const CACHE_FILE: &str = "axel-cache.json";
/// Сколько строк переводится одновременно.
const PARALLEL: usize = 4;

fn ai_dir(data: &DataDir) -> PathBuf {
    data.root().join("ai")
}
fn model_path(data: &DataDir) -> PathBuf {
    ai_dir(data).join("models").join(MODEL.name)
}
fn llama_dir(data: &DataDir) -> PathBuf {
    ai_dir(data).join(format!("llama-{LLAMA_BUILD}"))
}

/// Найти `llama-server` в распакованной сборке (в архивах он лежит в подпапке или в корне).
fn server_binary(dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if e.file_name() == name {
                return Some(p);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// Переводчик скачан и готов.
    pub installed: bool,
    /// Сколько байт осталось скачать.
    pub download_bytes: u64,
    /// Для этой системы нет сборки llama.cpp.
    pub unsupported: bool,
}

pub fn status(data: &DataDir) -> Status {
    let Some(asset) = llama_asset() else {
        return Status {
            installed: false,
            download_bytes: 0,
            unsupported: true,
        };
    };
    let model_ok = std::fs::metadata(model_path(data)).is_ok_and(|m| m.len() == MODEL.size);
    let llama_ok = server_binary(&llama_dir(data)).is_some();
    Status {
        installed: model_ok && llama_ok,
        download_bytes: if model_ok { 0 } else { MODEL.size }
            + if llama_ok { 0 } else { asset.size },
        unsupported: false,
    }
}

/// Скачать движок и модель (только то, чего нет). Архив движка распаковывается во временную
/// папку рядом и переносится целиком — недораспакованный движок не окажется на месте.
pub async fn install(
    data: &DataDir,
    on_progress: Option<ProgressFn>,
    cancel: &Cancel,
) -> Result<()> {
    let asset = llama_asset().ok_or_else(|| {
        Error::invalid("Машинный перевод для этой системы пока не поддерживается")
    })?;
    let mut tasks = Vec::new();
    let model = model_path(data);
    if !std::fs::metadata(&model).is_ok_and(|m| m.len() == MODEL.size) {
        tasks.push(Task {
            url: MODEL.url.into(),
            dest: model.clone(),
            expected: Expected::Sha256(MODEL.sha256.into()),
            size: Some(MODEL.size),
        });
    }
    let dir = llama_dir(data);
    let archive = data.tmp().join(asset.name);
    let need_llama = server_binary(&dir).is_none();
    if need_llama {
        tasks.push(Task {
            url: asset.url.into(),
            dest: archive.clone(),
            expected: Expected::Sha256(asset.sha256.into()),
            size: Some(asset.size),
        });
    }
    download::download_all(tasks, 2, Verify::Full, on_progress, cancel).await?;
    if !need_llama {
        return Ok(());
    }
    let staging = crate::paths::unique_sibling(&dir, "staging");
    let (a, s) = (archive.clone(), staging.clone());
    tokio::task::spawn_blocking(move || {
        if a.extension().is_some_and(|e| e == "zip") {
            crate::archive::extract_zip(&a, &s)
        } else {
            crate::archive::extract_tar_gz(&a, &s)
        }
    })
    .await
    .map_err(|e| Error::invalid(format!("Распаковка переводчика прервана: {e}")))??;
    let _ = std::fs::remove_file(&archive);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).at(&dir)?;
    }
    std::fs::rename(&staging, &dir).at(&dir)?;
    if server_binary(&dir).is_none() {
        return Err(Error::invalid("В архиве llama.cpp нет llama-server"));
    }
    Ok(())
}

/// Клиент только для локального сервера: общий `net::client()` ходит лишь по HTTPS,
/// а сервер слушает HTTP на 127.0.0.1. Прокси не используется.
fn local_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("HTTP-клиент с настройками по умолчанию собирается всегда")
    })
}

/// Запущенный на время перевода `llama-server`. Закрывается вместе с объектом.
struct Server {
    _child: tokio::process::Child,
    url: String,
    key: String,
}

impl Server {
    async fn start(data: &DataDir, cancel: &Cancel) -> Result<Server> {
        let bin = server_binary(&llama_dir(data))
            .ok_or_else(|| Error::invalid("Переводчик не скачан"))?;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .map_err(|e| Error::invalid(format!("Нет свободного порта для переводчика: {e}")))?;
        let key = hex::encode(rand::random::<[u8; 16]>());
        let mut cmd = tokio::process::Command::new(&bin);
        cmd.arg("-m")
            .arg(model_path(data))
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args([
                "-c",
                &(4096 * PARALLEL).to_string(),
                "-np",
                &PARALLEL.to_string(),
            ])
            .args(["--jinja", "--api-key", &key])
            .current_dir(bin.parent().unwrap_or(Path::new(".")))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let child = cmd.spawn().at(&bin)?;
        let server = Server {
            _child: child,
            url: format!("http://127.0.0.1:{port}"),
            key,
        };
        // Модель грузится несколько секунд; ждём /health не дольше 3 минут.
        for _ in 0..360 {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let ok = local_client()
                .get(format!("{}/health", server.url))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success());
            if ok {
                return Ok(server);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Err(Error::invalid("Переводчик не запустился за 3 минуты"))
    }

    async fn translate(&self, text: &str, terms: &[(String, String)]) -> Result<String> {
        let mut prompt = String::new();
        if !terms.is_empty() {
            prompt.push_str("Reference the following translations:\n");
            for (en, ru) in terms {
                prompt.push_str(&format!("{en} translates to {ru}\n"));
            }
            prompt.push('\n');
        }
        prompt.push_str("Translate the following text from a Minecraft mod into Russian. ");
        if text.contains("{1}") {
            prompt.push_str("Keep markers like {1}, {2} exactly as they are. ");
        }
        prompt.push_str(
            "Note that you should only output the translated result without any additional explanation:\n\n",
        );
        prompt.push_str(text);
        let body = serde_json::json!({
            "model": "m",
            "temperature": 0,
            "max_tokens": 512,
            "messages": [{"role": "user", "content": prompt}],
        });
        let url = format!("{}/v1/chat/completions", self.url);
        let resp = local_client()
            .post(&url)
            .bearer_auth(&self.key)
            .json(&body)
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|e| crate::net::network_error(&url, e))?;
        let v: serde_json::Value = crate::net::check_status(&url, resp)
            .await?
            .json()
            .await
            .map_err(|e| crate::net::network_error(&url, e))?;
        Ok(v["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string())
    }
}

/// Подстановки, которые нельзя переводить: `%s`, `%1$s`, `%d`, `§a`, `{0}`, перенос строки.
fn placeholders(text: &str) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let end = match b[i] {
            b'\n' => Some(i + 1),
            b'%' => {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j > i + 1 && j < b.len() && b[j] == b'$' {
                    j += 1;
                }
                (j < b.len() && matches!(b[j], b's' | b'd' | b'f')).then_some(j + 1)
            }
            b'{' => {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                (j < b.len() && b[j] == b'}').then_some(j + 1)
            }
            _ if text[i..].starts_with('§') => {
                let after = i + '§'.len_utf8();
                text[after..].chars().next().map(|c| after + c.len_utf8())
            }
            _ => None,
        };
        match end {
            Some(e) => {
                out.push((start, e));
                i = e;
            }
            None => i += text[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

/// Заменить подстановки метками `{1}`, `{2}`…
fn mask(text: &str) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut found = Vec::new();
    let mut last = 0;
    for (s, e) in placeholders(text) {
        out.push_str(&text[last..s]);
        found.push(text[s..e].to_string());
        out.push_str(&format!("{{{}}}", found.len()));
        last = e;
    }
    out.push_str(&text[last..]);
    (out, found)
}

/// Сколько в строке фигурных меток вида `{число}`.
fn marks(text: &str) -> usize {
    placeholders(text)
        .iter()
        .filter(|(s, _)| text[*s..].starts_with('{'))
        .count()
}

/// Вернуть подстановки на место. `None` — модель потеряла, размножила или выдумала метку.
fn unmask(text: &str, found: &[String]) -> Option<String> {
    if marks(text) != found.len() {
        return None;
    }
    let mut out = text.to_string();
    for (n, f) in found.iter().enumerate() {
        let mark = format!("{{{}}}", n + 1);
        if out.matches(&mark).count() != 1 {
            return None;
        }
        out = out.replacen(&mark, f, 1);
    }
    Some(out)
}

/// Перевести текст построчно: переносы строк и отступы остаются как в оригинале,
/// подстановки защищены метками. `None` — хотя бы одна строка не удалась.
async fn translate_text(
    server: &Server,
    glossary: &Glossary,
    text: &str,
) -> Result<Option<String>> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let body = line.trim();
        if !translatable(body) {
            out.push(line.to_string());
            continue;
        }
        let (masked, found) = mask(body);
        let ru = server.translate(&masked, &glossary.find(body)).await?;
        let Some(ru) = unmask(ru.trim(), &found).filter(|r| !r.is_empty() && !r.contains('\n'))
        else {
            return Ok(None);
        };
        let lead = &line[..line.len() - line.trim_start().len()];
        let tail = &line[line.trim_end().len()..];
        out.push(format!("{lead}{ru}{tail}"));
    }
    Ok(Some(out.join("\n")))
}

/// Словарь из официального перевода самой игры: короткие названия (до 4 слов) en → ru.
#[derive(Default)]
struct Glossary {
    /// (английский в нижнем регистре, английский, русский), длинные первыми.
    terms: Vec<(String, String, String)>,
}

impl Glossary {
    fn new(en: &BTreeMap<String, String>, ru: &BTreeMap<String, String>) -> Self {
        let mut seen = BTreeSet::new();
        let mut terms: Vec<(String, String, String)> = en
            .iter()
            .filter_map(|(k, v)| {
                let r = ru.get(k)?;
                let words = v.split_whitespace().count();
                (words > 0 && words <= 4 && v != r && placeholders(v).is_empty())
                    .then(|| (v.to_lowercase(), v.clone(), r.clone()))
            })
            .filter(|(l, _, _)| seen.insert(l.clone()))
            .collect();
        terms.sort_by_key(|(l, _, _)| std::cmp::Reverse(l.len()));
        Glossary { terms }
    }

    /// Термины, которые встречаются в строке целым словом (не больше 8).
    fn find(&self, text: &str) -> Vec<(String, String)> {
        let low = text.to_lowercase();
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        self.terms
            .iter()
            .filter(|(l, _, _)| {
                low.match_indices(l.as_str()).any(|(i, m)| {
                    !word(low[..i].chars().next_back()) && !word(low[i + m.len()..].chars().next())
                })
            })
            .take(8)
            .map(|(_, en, ru)| (en.clone(), ru.clone()))
            .collect()
    }
}

/// Перевод игры из кеша Axel': `en_us` из клиента, `ru_ru` из ассетов. Нет файлов — пустой словарь.
async fn vanilla_glossary(data: &DataDir, game_version: &str) -> Glossary {
    let jar = data
        .versions()
        .join(game_version)
        .join(format!("{game_version}.jar"));
    let en = read_zip_text(&jar, "assets/minecraft/lang/en_us.json")
        .and_then(|t| serde_json::from_str(&t).ok());
    let ru = async {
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
        let path = data.assets().join("objects").join(&hash[..2]).join(hash);
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }
    .await;
    match (en, ru) {
        (Some(en), Some(ru)) => Glossary::new(&en, &ru),
        _ => Glossary::default(),
    }
}

/// Самый большой языковой файл мода, который читаем (у крупных модов — около 2 МБ).
const LANG_MAX: u64 = 16 * 1024 * 1024;

fn read_zip_text(jar: &Path, name: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(jar).ok()?).ok()?;
    let bytes = crate::mods::meta::read_limited(zip.by_name(name).ok()?, LANG_MAX)?;
    let s = String::from_utf8(bytes).ok()?;
    Some(s.trim_start_matches('\u{feff}').to_string())
}

/// Языковой файл мода: JSON (1.13+) или `.lang` (`ключ=значение`, до 1.13).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LangFormat {
    Json,
    Lang,
}

fn parse_lang(text: &str, format: LangFormat) -> BTreeMap<String, String> {
    match format {
        LangFormat::Json => serde_json::from_str::<BTreeMap<String, serde_json::Value>>(text)
            .map(|m| {
                m.into_iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                    .collect()
            })
            .unwrap_or_default(),
        LangFormat::Lang => text
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.to_string()))
            .collect(),
    }
}

fn write_lang(map: &BTreeMap<String, String>, format: LangFormat) -> Result<String> {
    Ok(match format {
        LangFormat::Json => {
            serde_json::to_string_pretty(map).map_err(|e| Error::parse("перевод", e))?
        }
        LangFormat::Lang => map
            .iter()
            .map(|(k, v)| format!("{k}={}\n", v.replace('\n', "\\n")))
            .collect(),
    })
}

/// Английские языковые файлы мода без русского: (пространство имён, формат, текст).
fn english_without_russian(jar: &Path) -> Result<Vec<(String, LangFormat, String)>> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(jar).at(jar)?)
        .map_err(|e| Error::parse("мод", e))?;
    let names: Vec<String> = zip.file_names().flatten().map(|n| n.into_owned()).collect();
    let low: BTreeSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
    let mut out = Vec::new();
    for n in &names {
        let parts: Vec<&str> = n.split('/').collect();
        let ["assets", ns, "lang", file] = parts[..] else {
            continue;
        };
        let format = match file.to_lowercase().as_str() {
            "en_us.json" => LangFormat::Json,
            "en_us.lang" => LangFormat::Lang,
            _ => continue,
        };
        let has_ru = ["json", "lang"]
            .iter()
            .any(|e| low.contains(&format!("assets/{}/lang/ru_ru.{e}", ns.to_lowercase())));
        if has_ru || !crate::paths::is_plain_file_name(ns) {
            continue;
        }
        // Языковой файл — сотни килобайт; больше — повреждённый или вредный мод, пропускаем.
        let entry = zip.by_name(n).map_err(|e| Error::parse("мод", e))?;
        let Some(s) = crate::mods::meta::read_limited(entry, LANG_MAX)
            .and_then(|b| String::from_utf8(b).ok())
        else {
            continue;
        };
        out.push((
            ns.to_string(),
            format,
            s.trim_start_matches('\u{feff}').to_string(),
        ));
    }
    Ok(out)
}

/// Ход перевода для окна прогресса.
#[derive(Debug, Clone, Serialize)]
pub struct TranslateProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranslateReport {
    /// Строк в моде без русского.
    pub strings: usize,
    /// Переведено сейчас машиной.
    pub translated: usize,
    /// Осталось по-английски: модель испортила подстановки.
    pub kept_english: usize,
}

/// Строка, которую стоит переводить: есть буквы.
fn translatable(s: &str) -> bool {
    s.chars().any(char::is_alphabetic)
}

/// Перевести мод `jar` и записать перевод в ресурспак `PACK_NAME` папки игры.
/// Возвращает отчёт; ресурспак включает вызывающий (`resources::set_enabled`).
pub async fn translate_mod(
    data: &DataDir,
    game_dir: &Path,
    jar: &Path,
    game_version: &str,
    pack_format: Option<i64>,
    on_progress: Arc<dyn Fn(TranslateProgress) + Send + Sync>,
    cancel: &Cancel,
) -> Result<TranslateReport> {
    let files = english_without_russian(jar)?;
    if files.is_empty() {
        return Err(Error::invalid(
            "В этом моде нечего переводить: русский уже есть или текстов нет",
        ));
    }
    let pack = game_dir.join("resourcepacks").join(PACK_NAME);
    let cache_path = pack.join(CACHE_FILE);
    let mut cache: BTreeMap<String, String> = std::fs::read(&cache_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let sha = |s: &str| crate::metadata::sha1_hex(s.as_bytes());

    // Что переводить: уникальные строки с буквами, которых нет в кэше.
    let mut todo: Vec<String> = files
        .iter()
        .flat_map(|(_, f, t)| parse_lang(t, *f).into_values())
        .filter(|s| translatable(s) && !cache.contains_key(&sha(s)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let strings: usize = files.iter().map(|(_, f, t)| parse_lang(t, *f).len()).sum();
    let total = todo.len();
    let mut translated = 0;
    let mut kept_english = 0;
    if !todo.is_empty() {
        let glossary = Arc::new(vanilla_glossary(data, game_version).await);
        let server = Arc::new(Server::start(data, cancel).await?);
        let done = Arc::new(AtomicUsize::new(0));
        on_progress(TranslateProgress { done: 0, total });
        let mut results: Vec<(String, Option<String>)> = Vec::new();
        while !todo.is_empty() {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let batch: Vec<String> = todo.drain(..todo.len().min(PARALLEL)).collect();
            let mut set = tokio::task::JoinSet::new();
            for en in batch {
                let (server, glossary, done, on_progress) = (
                    server.clone(),
                    glossary.clone(),
                    done.clone(),
                    on_progress.clone(),
                );
                set.spawn(async move {
                    let r = translate_text(&server, &glossary, &en).await;
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(TranslateProgress { done: n, total });
                    (en, r)
                });
            }
            while let Some(r) = set.join_next().await {
                let (en, r) = r.map_err(|e| Error::invalid(format!("Перевод прерван: {e}")))?;
                results.push((en, r?));
            }
        }
        for (en, ru) in results {
            match ru.filter(|r| !r.trim().is_empty()) {
                Some(r) => {
                    cache.insert(sha(&en), r);
                    translated += 1;
                }
                None => kept_english += 1,
            }
        }
    }

    // Запись пака: переводы каждого пространства имён сливаются с уже лежащими там.
    std::fs::create_dir_all(&pack).at(&pack)?;
    let format = pack_format.unwrap_or(1);
    let mcmeta = serde_json::json!({"pack": {
        "description": "Машинный перевод модов (Axel')", // не текст интерфейса
        "pack_format": format,
        "min_format": format,
        "max_format": format,
    }});
    write_file(
        &pack.join("pack.mcmeta"),
        &serde_json::to_string_pretty(&mcmeta).unwrap_or_default(),
    )?;
    for (ns, f, text) in &files {
        let en = parse_lang(text, *f);
        let lang_dir = pack.join("assets").join(ns).join("lang");
        let file = lang_dir.join(match f {
            LangFormat::Json => "ru_ru.json",
            LangFormat::Lang => "ru_ru.lang",
        });
        let mut out = std::fs::read_to_string(&file)
            .map(|t| parse_lang(&t, *f))
            .unwrap_or_default();
        for (k, v) in en {
            let ru = cache.get(&sha(&v)).cloned();
            out.insert(k, ru.unwrap_or(v));
        }
        std::fs::create_dir_all(&lang_dir).at(&lang_dir)?;
        write_file(&file, &write_lang(&out, *f)?)?;
    }
    write_file(
        &cache_path,
        &serde_json::to_string(&cache).map_err(|e| Error::parse("кэш перевода", e))?,
    )?;
    Ok(TranslateReport {
        strings,
        translated,
        kept_english,
    })
}

fn write_file(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).at(&tmp)?;
    std::fs::rename(&tmp, path).at(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_round_trip() {
        let src = "§5Hold §o%s§r\n§6 - Move %1$d of {0}, 100% sure";
        let (m, found) = mask(src);
        assert_eq!(m, "{1}Hold {2}{3}{4}{5}{6} - Move {7} of {8}, 100% sure");
        assert_eq!(found.len(), 8);
        assert_eq!(unmask(&m, &found).as_deref(), Some(src));
        // Модель потеряла метку или повторила её — строка не годится.
        assert_eq!(
            unmask("{1} {2}", &["%s".into(), "%d".into(), "§a".into()]),
            None
        );
        assert_eq!(unmask("{1} {1}", &["%s".into()]), None);
        // Метки, которых не было в оригинале, модель выдумала.
        assert_eq!(unmask("Пример {1}, {2}", &[]), None);
        assert_eq!(
            unmask("Перевод {1}", &["%s".into()]).as_deref(),
            Some("Перевод %s")
        );
    }

    #[test]
    fn glossary_whole_words() {
        let m = |v: &[(&str, &str)]| -> BTreeMap<String, String> {
            v.iter()
                .enumerate()
                .map(|(i, (_, s))| (i.to_string(), s.to_string()))
                .collect()
        };
        let en = m(&[
            ("", "Crafting Table"),
            ("", "Jungle"),
            ("", "Oak"),
            ("", "Give %s"),
        ]);
        let ru = m(&[
            ("", "Верстак"),
            ("", "Тропическое дерево"),
            ("", "Дуб"),
            ("", "Дать %s"),
        ]);
        let g = Glossary::new(&en, &ru);
        assert_eq!(g.terms.len(), 3, "строки с подстановками не берутся");
        let f = g.find("Show button in crafting table and Jungle gate, not Oaky");
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].1, "Верстак");
    }

    #[test]
    fn lang_files_parse_and_write() {
        let lang = "# comment\nitem.x.name=Big Thing\ntip=a=b\n";
        let m = parse_lang(lang, LangFormat::Lang);
        assert_eq!(m["item.x.name"], "Big Thing");
        assert_eq!(m["tip"], "a=b");
        assert_eq!(
            write_lang(&m, LangFormat::Lang).unwrap(),
            "item.x.name=Big Thing\ntip=a=b\n"
        );
        let j = parse_lang(r#"{"a": "A", "n": 5}"#, LangFormat::Json);
        assert_eq!(j.len(), 1);
    }

    #[test]
    fn finds_english_without_russian() {
        let d = std::env::temp_dir().join(format!("axel-tr-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let jar = d.join("m.jar");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        for (n, t) in [
            ("assets/a/lang/en_us.json", "{\"k\":\"Hi\"}"),
            ("assets/a/lang/ru_ru.json", "{\"k\":\"Привет\"}"),
            ("assets/b/lang/en_us.json", "{\"k\":\"Bye\"}"),
            ("assets/c/lang/en_US.lang", "k=Old"),
        ] {
            z.start_file(n, zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut z, t.as_bytes()).unwrap();
        }
        // «Бомба»: в архиве килобайты, а распакованный файл больше предела — пропускается.
        z.start_file(
            "assets/d/lang/en_us.json",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        let chunk = vec![b' '; 1024 * 1024];
        for _ in 0..=LANG_MAX / chunk.len() as u64 {
            std::io::Write::write_all(&mut z, &chunk).unwrap();
        }
        z.finish().unwrap();
        assert!(std::fs::metadata(&jar).unwrap().len() < 1024 * 1024);
        let f = english_without_russian(&jar).unwrap();
        let names: Vec<&str> = f.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(names, ["b", "c"]);
        assert!(f[1].1 == LangFormat::Lang);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn every_platform_pins_a_hash() {
        assert_eq!(MODEL.sha256.len(), 64);
        if let Some(a) = llama_asset() {
            assert_eq!(a.sha256.len(), 64);
            assert!(a.url.contains(LLAMA_BUILD) && a.url.ends_with(a.name));
        }
    }

    /// Сеть и ~1 ГБ: скачать переводчик и перевести настоящий мод.
    /// `AXEL_TR_DATA=<папка> AXEL_TR_JAR=<мод.jar> cargo test -p axel-core --lib real_translation -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn real_translation() {
        let root = PathBuf::from(std::env::var("AXEL_TR_DATA").unwrap());
        let jar = PathBuf::from(std::env::var("AXEL_TR_JAR").unwrap());
        let data = DataDir::new(root.clone());
        let cancel = Cancel::new();
        let t = std::time::Instant::now();
        install(&data, None, &cancel).await.unwrap();
        assert!(status(&data).installed);
        println!("скачано за {:?}", t.elapsed());
        let game = root.join("game");
        let t = std::time::Instant::now();
        let report = translate_mod(
            &data,
            &game,
            &jar,
            "26.1.2",
            Some(75),
            Arc::new(|_| {}),
            &cancel,
        )
        .await
        .unwrap();
        println!("{report:?} за {:?}", t.elapsed());
        assert!(report.translated > 0);
        // Второй раз всё берётся из кэша, сервер не запускается.
        let again = translate_mod(
            &data,
            &game,
            &jar,
            "26.1.2",
            Some(75),
            Arc::new(|_| {}),
            &cancel,
        )
        .await
        .unwrap();
        assert_eq!(again.translated, 0);
    }
}
