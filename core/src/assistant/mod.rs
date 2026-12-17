//! Помощник Mod Doctor: ИИ на компьютере игрока отвечает на вопросы о сборке и предлагает
//! исправления.
//!
//! Модель подбирается под железо (`hardware::detect`) и работает через общий движок [`crate::ai`].
//! Читать сборку (моды, конфиги, логи, каталог Modrinth) модель может сама, а менять — нет:
//! инструменты изменений только создают [`Proposal`]. Текст «что будет сделано» пишет лаунчер, а не
//! модель. Применяет предложение только [`apply`], после «Да» игрока; перед изменением — снимок и
//! запись истории, так что всё откатывается во вкладке «Откат». Пока игра запущена, помощник не
//! работает.

pub mod datapack;
mod items;
mod tools;

use crate::ai::{Remote, Server};
use crate::download::{Cancel, ProgressFn};
use crate::error::{Error, Result};
use crate::hardware::Tier;
use crate::instance::InstanceStore;
use crate::paths::DataDir;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub use tools::{Action, Proposal, apply};

/// Модели по железу: одно семейство (Qwen3.5, Apache 2.0), ревизии закреплены.
const MODEL_LOW: Remote = Remote {
    name: "Qwen3.5-2B-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf",
    sha256: "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
    size: 1_280_835_840,
};
const MODEL_MEDIUM: Remote = Remote {
    name: "Qwen3.5-4B-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf",
    sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
    size: 2_740_937_888,
};
const MODEL_HIGH: Remote = Remote {
    name: "Qwen3.5-9B-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/3885219b6810b007914f3a7950a8d1b469d598a5/Qwen3.5-9B-Q4_K_M.gguf",
    sha256: "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
    size: 5_680_522_464,
};

fn model_for(tier: Tier) -> &'static Remote {
    match tier {
        Tier::Low => &MODEL_LOW,
        Tier::Medium => &MODEL_MEDIUM,
        Tier::High => &MODEL_HIGH,
    }
}

fn model() -> &'static Remote {
    model_for(crate::hardware::detect().tier)
}

/// Контекст на разговор: системный текст, сведения о сборке, история и ответы инструментов.
const CTX: usize = 16_384;
/// Сервер без вопросов дольше этого выключается и освобождает память.
const IDLE: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub installed: bool,
    pub download_bytes: u64,
    pub unsupported: bool,
    /// Название модели, подобранной под компьютер.
    pub model: String,
    pub tier: Tier,
}

pub fn status(data: &DataDir) -> Status {
    let m = model();
    let missing = crate::ai::missing_bytes(data, m);
    Status {
        installed: missing == Some(0),
        download_bytes: missing.unwrap_or(0),
        unsupported: missing.is_none(),
        model: m.name.trim_end_matches(".gguf").to_string(),
        tier: crate::hardware::detect().tier,
    }
}

pub async fn install(
    data: &DataDir,
    on_progress: Option<ProgressFn>,
    cancel: &Cancel,
) -> Result<()> {
    crate::ai::install(data, model(), on_progress, cancel).await
}

/// Удалить модель помощника (движок остаётся — он нужен переводчику).
pub async fn remove(data: &DataDir) -> Result<()> {
    stop().await;
    crate::ai::remove_model(data, model())
}

// ── Сервер на время разговора ────────────────────────────────────────────────────────

struct Running {
    server: Server,
    last: Instant,
}

fn session() -> &'static tokio::sync::Mutex<Option<Running>> {
    static S: std::sync::OnceLock<tokio::sync::Mutex<Option<Running>>> = std::sync::OnceLock::new();
    S.get_or_init(|| tokio::sync::Mutex::new(None))
}

/// Остановить сервер помощника (запуск игры, удаление модели, выход).
pub async fn stop() {
    session().lock().await.take();
}

/// Следить за простоем: один сторож на процесс.
fn watch_idle() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        tokio::spawn(async {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let mut s = session().lock().await;
                if s.as_ref().is_some_and(|r| r.last.elapsed() > IDLE) {
                    s.take();
                }
            }
        });
    });
}

// ── Разговор ─────────────────────────────────────────────────────────────────────────

/// Сообщение разговора (как его хранит интерфейс).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Msg {
    /// `user` или `assistant`.
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Reply {
    pub text: String,
    pub proposals: Vec<Proposal>,
}

/// Сколько раз модель может вызвать инструменты за один ответ.
const MAX_ROUNDS: usize = 6;

fn system_prompt(english: bool) -> String {
    let (lang, yes, no) = if english {
        ("Answer in English.", "Yes, do it", "No")
    } else {
        ("Отвечай по-русски.", "Да, сделать", "Нет") // не текст интерфейса
    };
    format!(
        "You are the Mod Doctor helper inside the Axel' Minecraft launcher. You help one player with one \
modpack (build). {lang} Write simply and briefly, like a friendly person, without jargon; explain any \
term you must use. Base every claim on the build facts below or on tool results; if you are not sure, \
say so and suggest how to check. Never invent mods, versions or config keys.\n\
You cannot change anything yourself. To fix something, call one of the propose_* tools in this same \
reply: never write that you will suggest something without calling the tool. The player then sees \
your suggestion as a card with the buttons «{yes}» and «{no}», and nothing changes until they press \
«{yes}», so never say that it is already done. Explain in your answer what the suggestion does and why. Every change can be rolled back in \
the Rollback tab.\n\
New crafting recipes: propose_recipe. Items in tags: propose_item_tag. Name items in the player's own \
words in any language or by id: the launcher finds the real item; use find_item when unsure, and if a \
tool says an item is unclear, pick from its list. A custom recipe the player asks for is their choice: \
make it as asked, do not argue that it is not in vanilla and never list vanilla recipes from memory. They go into a data pack copied \
into every world of the build; never edit mod files for this.\n"
    )
}

/// Похоже, что модель пообещала предложение, но инструмент не вызвала.
fn promised(text: &str) -> bool {
    let t = text.to_lowercase();
    [
        "нажмите",   // не текст интерфейса
        "предлагаю", // не текст интерфейса
        "предложу",  // не текст интерфейса
        "press ",
        "i suggest",
        "i will suggest",
        "i'll suggest",
    ]
    .iter()
    .any(|w| t.contains(w))
}

/// Задать вопрос о сборке. `history` — прошлые сообщения этого разговора (без системного).
pub async fn ask(
    store: &InstanceStore,
    id: &str,
    english: bool,
    game_running: bool,
    history: &[Msg],
    question: &str,
    cancel: &Cancel,
) -> Result<Reply> {
    if game_running {
        return Err(Error::invalid(
            "Пока игра запущена, помощник отдыхает, чтобы не отнимать FPS. Закройте игру и спросите снова",
        ));
    }
    let question = question.trim();
    if question.is_empty() {
        return Err(Error::invalid("Напишите вопрос"));
    }
    let facts = tools::facts(store, id)?;
    let mut messages = vec![serde_json::json!({
        "role": "system",
        "content": format!("{}\n\n# Build facts\n{facts}", system_prompt(english)),
    })];
    // Старые сообщения обрезаются, чтобы разговор помещался в контекст.
    let mut budget = 6_000usize;
    let mut kept = Vec::new();
    for m in history.iter().rev() {
        let len = m.content.chars().count();
        if len > budget || !matches!(m.role.as_str(), "user" | "assistant") {
            break;
        }
        budget -= len;
        kept.push(serde_json::json!({"role": m.role, "content": m.content}));
    }
    messages.extend(kept.into_iter().rev());
    messages.push(serde_json::json!({"role": "user", "content": clip(question, 2_000)}));

    let data = store.data();
    let mut guard = session().lock().await;
    if guard.is_none() {
        let server = Server::start(data, model(), CTX, 1, cancel).await?;
        *guard = Some(Running {
            server,
            last: Instant::now(),
        });
        watch_idle();
    }
    let mut proposals = Vec::new();
    let mut nudged = false;
    let mut items = None;
    for _ in 0..MAX_ROUNDS {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let running = guard.as_mut().expect("сервер запущен выше");
        running.last = Instant::now();
        let body = serde_json::json!({
            "model": "m",
            "temperature": 0.3,
            "max_tokens": 1024,
            "messages": messages,
            "tools": tools::schema(),
            // Рассуждения модели («thinking») долги на слабом железе и не нужны игроку.
            "chat_template_kwargs": {"enable_thinking": false},
        });
        let v = running.server.chat(&body, Duration::from_secs(600)).await?;
        let msg = &v["choices"][0]["message"];
        let calls = msg["tool_calls"].as_array().cloned().unwrap_or_default();
        let text = msg["content"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string();
        if calls.is_empty() && proposals.is_empty() && !nudged && promised(&text) {
            // Маленькая модель любит писать «Нажмите Да», забыв вызвать инструмент: один раз
            // напоминаем, иначе игрок ждёт кнопку, которой нет.
            nudged = true;
            messages.push(serde_json::json!({"role": "assistant", "content": text}));
            messages.push(serde_json::json!({
                "role": "user",
                "content": "You described a change but did not call a propose_* tool, so the player sees no button. Call the right propose_* tool now. If no change is needed, answer again without asking to press anything.",
            }));
            continue;
        }
        if calls.is_empty() {
            return Ok(Reply {
                text: strip_think(&text),
                proposals,
            });
        }
        messages.push(serde_json::json!({
            "role": "assistant",
            "content": text,
            "tool_calls": calls,
        }));
        for call in calls {
            let name = call["function"]["name"].as_str().unwrap_or_default();
            let args: serde_json::Value = call["function"]["arguments"]
                .as_str()
                .and_then(|a| serde_json::from_str(a).ok())
                .unwrap_or_else(|| call["function"]["arguments"].clone());
            let result = match tools::run(store, id, name, &args, &mut items, english).await {
                tools::Outcome::Text(t) => t,
                tools::Outcome::Proposal(p) => {
                    let t = format!(
                        "Suggestion shown to the player, waiting for Yes/No: {}",
                        p.title
                    );
                    proposals.push(p);
                    t
                }
                tools::Outcome::Refused(why) => format!("Not possible: {why}"),
            };
            messages.push(serde_json::json!({
                "role": "tool",
                "tool_call_id": call["id"],
                "content": clip(&result, 6_000),
            }));
        }
    }
    Ok(Reply {
        text: if english {
            "I could not finish the answer. Try asking more specifically.".into()
        } else {
            "Не получилось закончить ответ. Попробуйте спросить конкретнее.".into()
        },
        proposals,
    })
}

/// Убрать блок рассуждений `<think>…</think>`, если модель его всё же написала.
fn strip_think(s: &str) -> String {
    match (s.find("<think>"), s.find("</think>")) {
        (Some(a), Some(b)) if b > a => format!("{}{}", &s[..a], &s[b + 8..]).trim().to_string(),
        _ => s.to_string(),
    }
}

/// Обрезать текст до `n` символов.
pub(crate) fn clip(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_pin_hashes_and_grow_with_hardware() {
        let all = [&MODEL_LOW, &MODEL_MEDIUM, &MODEL_HIGH];
        for m in all {
            assert_eq!(m.sha256.len(), 64);
            assert!(m.url.ends_with(m.name) && m.url.contains("/resolve/"));
        }
        const { assert!(MODEL_LOW.size < MODEL_MEDIUM.size && MODEL_MEDIUM.size < MODEL_HIGH.size) };
        assert_eq!(model_for(Tier::Low).name, MODEL_LOW.name);
    }

    #[test]
    fn promise_without_tool_is_noticed() {
        assert!(promised("Нажмите **Да**, чтобы я выключил мод."));
        assert!(promised("I will suggest turning it off."));
        assert!(!promised(
            "Игра вылетает из-за нехватки памяти, это видно в логе."
        ));
    }

    #[test]
    fn think_block_is_removed() {
        assert_eq!(strip_think("<think>hmm</think>\nОтвет"), "Ответ");
        assert_eq!(strip_think("Ответ"), "Ответ");
        assert_eq!(clip("абвгд", 3), "абв…");
    }

    /// Сеть и ~2,7 ГБ: скачать помощника и задать настоящие вопросы о сборке со сломанным модом.
    /// `AXEL_AI_DATA=<папка> cargo test -p axel-core --lib real_assistant -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "нужна скачанная модель ИИ"]
    async fn real_assistant() {
        use crate::loader::LoaderKind;
        let root = std::path::PathBuf::from(std::env::var("AXEL_AI_DATA").unwrap());
        let data = DataDir::new(root.clone());
        let cancel = Cancel::new();
        install(&data, None, &cancel).await.unwrap();
        assert!(status(&data).installed);
        let store = InstanceStore::new(data);
        let inst = store
            .create(
                "Проверка помощника",
                "1.21.11",
                LoaderKind::Fabric,
                Some("0.16.10".into()),
            )
            .unwrap();
        let game = store.game_dir(&inst.id).unwrap();
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::create_dir_all(game.join("crash-reports")).unwrap();
        for (file, id) in [
            ("sodium-0.6.jar", "sodium"),
            ("iris-1.8.jar", "iris"),
            ("optifabric-1.14.jar", "optifabric"),
        ] {
            let mut z =
                zip::ZipWriter::new(std::fs::File::create(game.join("mods").join(file)).unwrap());
            z.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(
                &mut z,
                format!(r#"{{"schemaVersion":1,"id":"{id}","version":"1.0","name":"{id}"}}"#)
                    .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }
        std::fs::write(
            game.join("crash-reports/crash-2026-12-07_10.00.00-client.txt"),
            "---- Minecraft Crash Report ----\nDescription: Initializing game\n\njava.lang.RuntimeException: Mixin transformation of net.minecraft.class_757 failed\n\tat optifabric.patcher...\nCaused by: org.spongepowered.asm.mixin.injection.throwables.InvalidInjectionException: Critical injection failure: @Inject in iris.mixins.json:MixinGameRenderer from mod iris conflicts with OptiFine\n",
        )
        .unwrap();
        for q in [
            "Почему игра вылетает и что сделать?",
            "Добавь крафт: из одной земли получается 4 палки",
            "Сделай крафт: 9 угля дают алмаз",
            "Хочу верстак из двух берёзовых досок и палки",
        ] {
            let t = std::time::Instant::now();
            let r = ask(&store, &inst.id, false, false, &[], q, &cancel)
                .await
                .unwrap();
            println!("\n### {q} ({:?})\n{}\n", t.elapsed(), r.text);
            for p in &r.proposals {
                println!("  → {} | {} | {:?}", p.title, p.reason, p.action);
            }
        }
        stop().await;
    }

    #[tokio::test]
    async fn refuses_while_game_runs() {
        let root = std::env::temp_dir().join(format!("axel-asst-run-{}", std::process::id()));
        let store = InstanceStore::new(DataDir::new(root.clone()));
        let r = ask(
            &store,
            "x",
            false,
            true,
            &[],
            "почему вылетает?",
            &Cancel::new(),
        )
        .await;
        assert!(matches!(r, Err(Error::Invalid(m)) if m.contains("игра запущена")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
