//! ИИ на компьютере игрока: движок `llama-server` из официальных выпусков llama.cpp и модели
//! в `<данные>/ai/`. Общий для переводчика модов и помощника Mod Doctor.
//!
//! Файлы скачиваются один раз по согласию игрока, версии и SHA-256 закреплены в коде. Сервер
//! слушает только 127.0.0.1 со случайным портом и одноразовым ключом и работает, пока жив объект
//! [`Server`].

use crate::download::{self, Cancel, Expected, ProgressFn, Task, Verify};
use crate::error::{Error, IoContext, Result};
use crate::metadata::rules::{Arch, Os};
use crate::paths::DataDir;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Выпуск llama.cpp, из которого берётся `llama-server`.
pub(crate) const LLAMA_BUILD: &str = "b13032";

pub(crate) struct Remote {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

/// Сборка llama.cpp для этой системы. Windows — с Vulkan (без видеокарты сама работает на
/// процессоре), Linux — только процессор: Vulkan там есть не у всех.
pub(crate) fn llama_asset() -> Option<Remote> {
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

fn ai_dir(data: &DataDir) -> PathBuf {
    data.root().join("ai")
}

/// Где лежит скачанная модель.
pub(crate) fn model_path(data: &DataDir, model: &Remote) -> PathBuf {
    ai_dir(data).join("models").join(model.name)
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

fn model_ok(data: &DataDir, model: &Remote) -> bool {
    std::fs::metadata(model_path(data, model)).is_ok_and(|m| m.len() == model.size)
}

/// Сколько байт осталось скачать для этой модели (движок и модель). `None` — для этой системы
/// нет сборки llama.cpp.
pub(crate) fn missing_bytes(data: &DataDir, model: &Remote) -> Option<u64> {
    let asset = llama_asset()?;
    let llama = if server_binary(&llama_dir(data)).is_some() {
        0
    } else {
        asset.size
    };
    Some(llama + if model_ok(data, model) { 0 } else { model.size })
}

/// Удалить скачанную модель (движок остаётся: он общий).
pub(crate) fn remove_model(data: &DataDir, model: &Remote) -> Result<()> {
    let p = model_path(data, model);
    match std::fs::remove_file(&p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).at(&p),
        _ => Ok(()),
    }
}

/// Скачать движок и модель (только то, чего нет). Архив движка распаковывается во временную
/// папку рядом и переносится целиком — недораспакованный движок не окажется на месте.
pub(crate) async fn install(
    data: &DataDir,
    model: &Remote,
    on_progress: Option<ProgressFn>,
    cancel: &Cancel,
) -> Result<()> {
    let asset = llama_asset().ok_or_else(|| {
        Error::invalid("ИИ на компьютере для этой системы пока не поддерживается")
    })?;
    let mut tasks = Vec::new();
    if !model_ok(data, model) {
        tasks.push(Task {
            url: model.url.into(),
            dest: model_path(data, model),
            expected: Expected::Sha256(model.sha256.into()),
            size: Some(model.size),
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
    .map_err(|e| Error::invalid(format!("Распаковка движка ИИ прервана: {e}")))??;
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

/// Запущенный `llama-server`. Закрывается вместе с объектом.
pub(crate) struct Server {
    _child: tokio::process::Child,
    url: String,
    key: String,
}

impl Server {
    /// Запустить сервер с моделью: `ctx` — контекст на один поток, `parallel` — сколько
    /// запросов обрабатывается одновременно.
    pub(crate) async fn start(
        data: &DataDir,
        model: &Remote,
        ctx: usize,
        parallel: usize,
        cancel: &Cancel,
    ) -> Result<Server> {
        let bin = server_binary(&llama_dir(data))
            .filter(|_| model_ok(data, model))
            .ok_or_else(|| Error::invalid("Модель ИИ не скачана"))?;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .map_err(|e| {
                Error::invalid(format!("Нет свободного порта для ИИ на компьютере: {e}"))
            })?;
        let key = hex::encode(rand::random::<[u8; 16]>());
        let mut cmd = tokio::process::Command::new(&bin);
        cmd.arg("-m")
            .arg(model_path(data, model))
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args([
                "-c",
                &(ctx * parallel).to_string(),
                "-np",
                &parallel.to_string(),
            ])
            .arg("--jinja")
            // Ключ через окружение, а не в командной строке: её видят другие пользователи
            // компьютера в списке процессов.
            .env("LLAMA_API_KEY", &key)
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
        Err(Error::invalid("ИИ на компьютере не запустился за 3 минуты"))
    }

    /// Запрос к `/v1/chat/completions` (формат OpenAI); ответ целиком.
    pub(crate) async fn chat(
        &self,
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value> {
        let url = format!("{}/v1/chat/completions", self.url);
        let resp = local_client()
            .post(&url)
            .bearer_auth(&self.key)
            .json(body)
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| crate::net::network_error(&url, e))?;
        crate::net::check_status(&url, resp)
            .await?
            .json()
            .await
            .map_err(|e| crate::net::network_error(&url, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_platform_pins_a_hash() {
        if let Some(a) = llama_asset() {
            assert_eq!(a.sha256.len(), 64);
            assert!(a.url.contains(LLAMA_BUILD) && a.url.ends_with(a.name));
        }
    }
}
