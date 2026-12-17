//! Тонкие команды Tauri поверх axel-core. Логики здесь нет: только преобразование
//! ошибок в текст для интерфейса и пересылка событий запуска.

use axel_core::account::{AccountRef, AccountStore, KeyringStore};
use axel_core::download::Cancel;
use axel_core::instance::{AuthMode, BrokenInstance, Instance, InstanceStore};
use axel_core::launch::{self, LaunchEvent, LaunchOptions, LaunchRegistry, args::QuickPlay};
use axel_core::loader::{self, LoaderKind, LoaderVersion};
use axel_core::metadata::{self, Freshness};
use axel_core::paths::DataDir;
use axel_core::settings::{self, GlobalSettings, LaunchOverrides, ResolvedLaunch};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

struct AppState {
    data: DataDir,
    registry: LaunchRegistry,
    /// Текущий вход (Microsoft device code или Ely.by), чтобы его можно было отменить.
    login_cancel: Mutex<Option<Cancel>>,
    /// Комната для игры с друзьями в одной сети: одна на лаунчер (хозяин или гость).
    room: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Сборки, для которых уже ждёт запись истории (несколько правок подряд — одна запись).
    history_pending: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Узел друзей (1.1.1): поднимается в фоне при запуске, без интернета — `None`.
    friends: Arc<Mutex<Option<Arc<axel_core::friends::Node>>>>,
    /// Миры, которыми сейчас делятся по коду (1.1.2): ключ — `<сборка>/<папка мира>`.
    world_shares: Mutex<std::collections::HashMap<String, axel_core::worldshare::Sharing>>,
    /// Модели и атлас для карты мира: одна сборка за раз (ключ — id сборки).
    map_assets: Mutex<Option<(String, std::sync::Arc<axel_core::map::Assets>)>>,
    /// Идущая загрузка переводчика или перевод мода: одна за раз, её можно отменить.
    translator_cancel: Mutex<Option<Cancel>>,
    /// Скачивание модели или ответ помощника Mod Doctor (одно за раз).
    assistant_cancel: Mutex<Option<Cancel>>,
}

type CmdResult<T> = Result<T, String>;

fn err(e: axel_core::Error) -> String {
    e.to_string()
}

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    dev_launch: bool,
    data_dir: String,
    microsoft_configured: bool,
    /// В сборку подставлен ключ CurseForge.
    curseforge: bool,
    /// Свободно на диске с данными Axel' (для проверки перед запуском).
    free_bytes: Option<u64>,
    os: &'static str,
    /// Портативная версия: данные рядом с программой, папку не сменить.
    portable: bool,
}

/// Событие комнаты для интерфейса: шаги из ядра или ошибка (комната при этом закрыта).
#[derive(Clone, Serialize)]
#[serde(untagged)]
enum RoomPayload {
    Event(axel_core::room::RoomEvent),
    Error { kind: &'static str, message: String },
}

fn start_room<F>(app: &tauri::AppHandle, state: &AppState, run: F)
where
    F: FnOnce(
        axel_core::room::EventFn,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = axel_core::error::Result<()>> + Send>,
    >,
{
    if let Some(old) = state.room.lock().unwrap().take() {
        old.abort();
    }
    let emitter = app.clone();
    let on_event: axel_core::room::EventFn = Arc::new(move |e| {
        let _ = emitter.emit("room-event", RoomPayload::Event(e));
    });
    let fut = run(on_event);
    let app = app.clone();
    let handle = tauri::async_runtime::spawn(async move {
        if let Err(e) = fut.await {
            let _ = app.emit(
                "room-event",
                RoomPayload::Error {
                    kind: "error",
                    message: e.to_string(),
                },
            );
        }
    });
    *state.room.lock().unwrap() = Some(handle);
}

/// Закреплённый код хозяина из настроек; нет или испорчен — новый, сохраняется.
fn host_code(data: &DataDir, renew: bool) -> String {
    let mut g = GlobalSettings::load(data).unwrap_or_default();
    match g
        .room_code
        .as_deref()
        .and_then(axel_core::room::normalize_code)
    {
        Some(code) if !renew => code,
        _ => {
            let code = axel_core::room::new_code();
            g.room_code = Some(code.clone());
            let _ = g.save(data);
            code
        }
    }
}

/// Запустить комнату хозяина; `instance` — сборка, которую гости могут скопировать.
fn start_host(
    app: &tauri::AppHandle,
    state: &AppState,
    code: &str,
    instance: Option<String>,
) -> CmdResult<()> {
    // Знакомство: гость попадает в «Недавние игроки», интерфейс показывает его с кнопкой
    // «Добавить в друзья» (событие `room-met`), в ответ гость получает нас.
    let slot = state.friends.clone();
    let emitter = app.clone();
    let meet: axel_core::share::MeetFn = Arc::new(move |guest| {
        let node = slot.lock().unwrap().clone()?;
        node.met(guest.clone());
        let _ = emitter.emit("room-met", &guest);
        Some(node.me())
    });
    let share = Some(
        axel_core::share::Host::new(state.data.clone(), instance.as_deref(), Some(meet))
            .map_err(err)?,
    );
    let c = code.to_string();
    start_room(app, state, move |ev| {
        Box::pin(axel_core::room::host(c, ev, share))
    });
    Ok(())
}

/// Создать комнату: код закреплён за хозяином, ждём, пока он откроет мир для сети.
#[tauri::command]
fn room_create(
    app: tauri::AppHandle,
    state: State<AppState>,
    instance: Option<String>,
) -> CmdResult<String> {
    let code = host_code(&state.data, false);
    start_host(&app, &state, &code, instance)?;
    Ok(code)
}

/// Сменить код комнаты (старый утёк): новый код, комната перезапускается с ним.
#[tauri::command]
fn room_new_code(
    app: tauri::AppHandle,
    state: State<AppState>,
    instance: Option<String>,
) -> CmdResult<String> {
    let code = host_code(&state.data, true);
    start_host(&app, &state, &code, instance)?;
    Ok(code)
}

/// Что за сборка у хозяина комнаты: для окна «Скопировать сборку».
#[tauri::command]
async fn room_offer(code: String) -> CmdResult<axel_core::share::Summary> {
    let code = axel_core::room::normalize_code(&code).ok_or("Неверный код комнаты")?;
    let remote = axel_core::room::locate(&code).await.map_err(err)?;
    let offer = axel_core::share::fetch_offer(&remote, &code)
        .await
        .map_err(err)?;
    Ok(offer.summary())
}

/// Познакомиться с хозяином комнаты: он попадает в «Недавние игроки». `None` — у кого-то из
/// двоих друзья не подключены (нет интернета или старая версия Axel').
#[tauri::command]
async fn room_meet(
    state: State<'_, AppState>,
    code: String,
) -> CmdResult<Option<axel_core::friends::Person>> {
    let code = axel_core::room::normalize_code(&code).ok_or("Неверный код комнаты")?;
    let Some(node) = state.friends.lock().unwrap().clone() else {
        return Ok(None);
    };
    let remote = axel_core::room::locate(&code).await.map_err(err)?;
    let Ok(host) = axel_core::share::introduce(&remote, &code, &node.me()).await else {
        return Ok(None);
    };
    node.met(host.clone());
    Ok(node.book().recent.into_iter().find(|p| p.key == host.key))
}

/// Скопировать сборку хозяина комнаты 1:1; `groups` — что ещё взять кроме модов.
#[tauri::command]
async fn room_copy(
    state: State<'_, AppState>,
    code: String,
    groups: Vec<axel_core::share::Group>,
) -> CmdResult<axel_core::share::Copied> {
    let code = axel_core::room::normalize_code(&code).ok_or("Неверный код комнаты")?;
    let remote = axel_core::room::locate(&code).await.map_err(err)?;
    let offer = axel_core::share::fetch_offer(&remote, &code)
        .await
        .map_err(err)?;
    let store = InstanceStore::new(state.data.clone());
    axel_core::share::copy(&store, &remote, &code, &offer, &groups, &Cancel::new())
        .await
        .map_err(err)
}

/// Изменил ли хозяин комнаты сборку, скопированную у него. `None` — сборка не из этой комнаты.
#[tauri::command]
async fn room_changes(
    state: State<'_, AppState>,
    code: String,
    instance: String,
) -> CmdResult<Option<axel_core::share::Changes>> {
    let store = InstanceStore::new(state.data.clone());
    let code = axel_core::room::normalize_code(&code).ok_or("Неверный код комнаты")?;
    let inst = store.get(&instance).map_err(err)?;
    if inst.shared_from.as_ref().map(|s| s.room.as_str()) != Some(code.as_str()) {
        return Ok(None);
    }
    let remote = axel_core::room::locate(&code).await.map_err(err)?;
    let offer = axel_core::share::fetch_offer(&remote, &code)
        .await
        .map_err(err)?;
    let ch = axel_core::share::changes(&store, &instance, &offer).map_err(err)?;
    Ok(ch.any().then_some(ch))
}

/// «Обновить как у хозяина»: снимок, затем моды, ресурспаки и шейдеры как у хозяина.
#[tauri::command]
async fn room_update(
    state: State<'_, AppState>,
    code: String,
    instance: String,
) -> CmdResult<axel_core::share::Copied> {
    let store = InstanceStore::new(state.data.clone());
    let code = axel_core::room::normalize_code(&code).ok_or("Неверный код комнаты")?;
    let remote = axel_core::room::locate(&code).await.map_err(err)?;
    let offer = axel_core::share::fetch_offer(&remote, &code)
        .await
        .map_err(err)?;
    axel_core::share::update(&store, &instance, &remote, &code, &offer, &Cancel::new())
        .await
        .map_err(err)
}

/// «Проверить связь»: что может помешать комнате.
#[tauri::command]
async fn room_diagnose() -> axel_core::room::Diagnosis {
    axel_core::room::diagnose().await
}

/// Последний код комнаты, куда заходили гостем (подставляется в поле).
#[tauri::command]
fn room_last_code(state: State<AppState>) -> Option<String> {
    GlobalSettings::load(&state.data).ok()?.last_room_code
}

/// Войти в комнату по коду. Хозяина нет — пробуем снова каждые 10 секунд, пока гость не
/// выйдет сам: так он переподключается, когда хозяин перезапустил игру или лаунчер.
#[tauri::command]
fn room_join(app: tauri::AppHandle, state: State<AppState>, code: String) -> CmdResult<String> {
    let code = axel_core::room::normalize_code(&code)
        .ok_or_else(|| "Код комнаты: 12 букв и цифр, например K7M2-QX4W-BN8T".to_string())?;
    let mut g = GlobalSettings::load(&state.data).unwrap_or_default();
    g.last_room_code = Some(code.clone());
    let _ = g.save(&state.data);
    let c = code.clone();
    start_room(&app, &state, move |ev| {
        Box::pin(async move {
            loop {
                if let Err(e) = axel_core::room::join(c.clone(), ev.clone()).await {
                    ev(axel_core::room::RoomEvent::Lost {
                        reason: e.to_string(),
                    });
                }
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            }
        })
    });
    Ok(code)
}

/// Закрыть комнату или выйти из неё.
#[tauri::command]
fn room_leave(state: State<AppState>) {
    if let Some(h) = state.room.lock().unwrap().take() {
        h.abort();
    }
}

#[tauri::command]
fn app_info(state: State<AppState>) -> AppInfo {
    AppInfo {
        version: launch::LAUNCHER_VERSION,
        dev_launch: launch::DEV_LAUNCH,
        data_dir: state.data.root().display().to_string(),
        microsoft_configured: axel_core::account::microsoft::CLIENT_ID.is_some(),
        curseforge: axel_core::curseforge::api_key().is_some(),
        free_bytes: axel_core::paths::free_space(state.data.root()),
        os: std::env::consts::OS,
        portable: axel_core::relocate::portable_root().is_some(),
    }
}

#[derive(Serialize)]
struct InstanceList {
    instances: Vec<Instance>,
    broken: Vec<BrokenInstance>,
    running: Vec<String>,
    /// Включённых модов в профиле (для карточек).
    mods: std::collections::BTreeMap<String, usize>,
}

#[derive(Serialize)]
struct LaunchRun {
    id: String,
    #[serde(flatten)]
    run: axel_core::instance::LastLaunch,
}

/// Журнал запусков всех профилей (новые первыми) — для экрана «Логи и краши».
#[tauri::command]
fn launch_history(state: State<AppState>) -> CmdResult<Vec<LaunchRun>> {
    let store = InstanceStore::new(state.data.clone());
    let (instances, _) = store.list().map_err(err)?;
    let mut runs: Vec<LaunchRun> = instances
        .iter()
        .flat_map(|i| {
            store
                .launches(&i.id)
                .unwrap_or_default()
                .into_iter()
                .map(|run| LaunchRun {
                    id: i.id.clone(),
                    run,
                })
        })
        .collect();
    runs.sort_by_key(|r| std::cmp::Reverse(r.run.at));
    Ok(runs)
}

/// Отчёт о плавности игры для запуска `at` (нет отчёта — `None`).
#[tauri::command]
fn smoothness_get(
    state: State<AppState>,
    id: String,
    at: u64,
) -> CmdResult<Option<axel_core::launch::smooth::Report>> {
    let dir = InstanceStore::new(state.data.clone())
        .dir(&id)
        .map_err(err)?;
    Ok(axel_core::launch::smooth::get(&dir, at))
}

/// Сколько памяти советовать сборке, МБ: по модам, ОЗУ и последней игре.
#[tauri::command(async)]
fn memory_suggestion(state: State<AppState>, id: String) -> CmdResult<u32> {
    use axel_core::launch::smooth;
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(&id).map_err(err)?;
    let mods = store
        .game_dir(&id)
        .ok()
        .and_then(|g| std::fs::read_dir(g.join("mods")).ok())
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".jar"))
                .count()
        })
        .unwrap_or(0);
    let dir = store.dir(&id).map_err(err)?;
    let last = smooth::list(&dir)
        .into_iter()
        .max()
        .and_then(|at| smooth::get(&dir, at));
    Ok(smooth::suggest_memory_mb(
        mods,
        inst.loader == axel_core::loader::LoaderKind::Vanilla,
        axel_core::settings::total_memory_mb(),
        last.as_ref(),
    ))
}

#[tauri::command]
fn list_instances(state: State<AppState>) -> CmdResult<InstanceList> {
    let store = InstanceStore::new(state.data.clone());
    let (instances, broken) = store.list().map_err(err)?;
    let mods = instances
        .iter()
        .map(|i| {
            let n = store
                .game_dir(&i.id)
                .ok()
                .and_then(|g| std::fs::read_dir(g.join("mods")).ok())
                .map(|rd| {
                    rd.flatten()
                        .filter(|e| e.file_name().to_string_lossy().ends_with(".jar"))
                        .count()
                })
                .unwrap_or(0);
            (i.id.clone(), n)
        })
        .collect();
    Ok(InstanceList {
        instances,
        broken,
        running: state.registry.running_ids(),
        mods,
    })
}

#[tauri::command]
async fn create_instance(
    state: State<'_, AppState>,
    name: String,
    game_version: String,
    loader: String,
    loader_version: Option<String>,
) -> CmdResult<Instance> {
    let kind = LoaderKind::parse(&loader).map_err(err)?;
    // Совместимость версии игры и загрузчика проверяется до создания и скачивания.
    let lv = loader::resolve_version(kind, &game_version, loader_version.as_deref())
        .await
        .map_err(err)?;
    InstanceStore::new(state.data.clone())
        .create(&name, &game_version, kind, lv)
        .map_err(err)
}

#[tauri::command]
fn trash_instance(state: State<AppState>, id: String) -> CmdResult<String> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    // Рецепт перед удалением: по нему сборку можно вернуть, даже когда корзину очистят.
    let store = InstanceStore::new(state.data.clone());
    let _ = axel_core::history::record(&store, &id);
    store
        .trash(&id)
        .map(|p| p.display().to_string())
        .map_err(err)
}

/// Сборку изменили — через две секунды записать её рецепт в историю (правки подряд — одна запись).
#[tauri::command]
fn history_touch(state: State<AppState>, id: String) {
    if !state.history_pending.lock().unwrap().insert(id.clone()) {
        return;
    }
    let (data, pending) = (state.data.clone(), state.history_pending.clone());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        pending.lock().unwrap().remove(&id);
        let _ = axel_core::history::record(&InstanceStore::new(data), &id);
    });
}

/// Сборки в истории (живые и удалённые).
#[tauri::command(async)]
fn history_items(state: State<AppState>) -> Vec<axel_core::history::Item> {
    axel_core::history::items(&InstanceStore::new(state.data.clone()))
}

/// Карта изменений сборки.
#[tauri::command(async)]
fn history_timeline(state: State<AppState>, id: String) -> Vec<axel_core::history::Point> {
    axel_core::history::timeline(&state.data, &id)
}

/// Чем отличаются две любые записи истории сборки.
#[tauri::command(async)]
fn history_compare(
    state: State<AppState>,
    id: String,
    a: u64,
    b: u64,
) -> CmdResult<Vec<axel_core::history::Change>> {
    axel_core::history::compare(&state.data, &id, a, b).map_err(err)
}

/// Бэкапы миров сборки на дату записи истории: для каждого мира — последний не позже.
#[tauri::command(async)]
fn history_world_backups(
    state: State<AppState>,
    id: String,
    at: u64,
) -> CmdResult<Vec<axel_core::snapshot::WorldBackup>> {
    axel_core::instance::validate_id(&id).map_err(err)?;
    Ok(axel_core::worlds::backups_at(
        &axel_core::worlds::backups_dir(&state.data, &id),
        at,
    ))
}

/// Вернуть миры из бэкапов сборки `from` в сборку `to` (после возврата сборки из истории).
#[tauri::command(async)]
fn history_restore_worlds(
    state: State<AppState>,
    from: String,
    to: String,
    files: Vec<String>,
) -> CmdResult<Vec<String>> {
    if state.registry.is_running(&to) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    axel_core::instance::validate_id(&from).map_err(err)?;
    let store = InstanceStore::new(state.data.clone());
    let game = store.game_dir(&to).map_err(err)?;
    let source = axel_core::worlds::backups_dir(&state.data, &from);
    let target = axel_core::worlds::backups_dir(&state.data, &to);
    files
        .iter()
        .map(|f| {
            axel_core::worlds::restore_from(&game, &target, &source, std::path::Path::new(f))
                .map_err(err)
        })
        .collect()
}

/// Статистика сборки: часы, сессии, падения, миры.
#[tauri::command]
fn instance_stats(state: State<AppState>, id: String) -> axel_core::history::Stats {
    axel_core::history::stats(&state.data, &id)
}

#[derive(Serialize)]
struct StatsItem {
    id: String,
    name: String,
    stats: axel_core::history::Stats,
}

/// Статистика всех сборок, где играли, в том числе удалённых.
#[tauri::command(async)]
fn stats_all(state: State<AppState>) -> Vec<StatsItem> {
    axel_core::history::stats_all(&InstanceStore::new(state.data.clone()))
        .into_iter()
        .map(|(id, name, stats)| StatsItem { id, name, stats })
        .collect()
}

/// Вернуть сборку из записи истории (удалённую — под прежним id, живую — копией).
#[tauri::command]
async fn history_restore(
    state: State<'_, AppState>,
    id: String,
    at: u64,
) -> CmdResult<axel_core::history::Restored> {
    let store = InstanceStore::new(state.data.clone());
    let r = axel_core::history::restore(&store, &id, at, &Cancel::new())
        .await
        .map_err(err)?;
    // Файлы без источника вернулись копиями из истории — тоже в общее хранилище.
    let _ = axel_core::filestore::adopt_instance(&store, &r.instance.id);
    Ok(r)
}

/// Сборки в корзине.
#[tauri::command(async)]
fn trash_list(state: State<AppState>) -> Vec<axel_core::trash::TrashEntry> {
    axel_core::trash::list(&InstanceStore::new(state.data.clone()))
}

/// Вернуть сборку из корзины целиком.
#[tauri::command(async)]
fn trash_restore(state: State<AppState>, key: String) -> CmdResult<Instance> {
    axel_core::trash::restore(&InstanceStore::new(state.data.clone()), &key).map_err(err)
}

/// Удалить папку сборки из корзины навсегда (миры и рецепт остаются).
#[tauri::command(async)]
fn trash_delete(state: State<AppState>, key: String) -> CmdResult<()> {
    axel_core::trash::delete_forever(&InstanceStore::new(state.data.clone()), &key).map_err(err)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn update_instance(
    state: State<AppState>,
    id: String,
    name: Option<String>,
    settings: Option<LaunchOverrides>,
    auth_mode: Option<AuthMode>,
    // `None` — не менять, пустая строка — аккаунт по умолчанию.
    account: Option<String>,
    meta: Option<ProfileMeta>,
    // Команды запуска: окно присылает их после того, как игрок подтвердил точные строки.
    hooks: Option<axel_core::launch::hooks::Hooks>,
) -> CmdResult<Instance> {
    let store = InstanceStore::new(state.data.clone());
    let mut inst = store.get(&id).map_err(err)?;
    if let Some(n) = name {
        inst.name = axel_core::instance::clean_name(&n).map_err(err)?;
    }
    if let Some(s) = settings {
        inst.settings = s;
    }
    if let Some(m) = auth_mode {
        if m == AuthMode::ElyBy {
            AccountStore::new(&state.data, &KeyringStore)
                .ensure_ely_allowed()
                .map_err(err)?;
        }
        inst.auth_mode = m;
    }
    if let Some(a) = account {
        inst.account = (!a.is_empty()).then_some(a);
    }
    if let Some(mut h) = hooks {
        for c in [&h.pre, &h.post_exit, &h.post_crash, &h.wrapper]
            .into_iter()
            .flatten()
        {
            if c.chars().count() > 1000 || c.contains(['\n', '\r']) {
                return Err("Команда: одна строка до 1000 символов".into());
            }
        }
        h.approved = (!h.is_empty()).then(|| h.fingerprint());
        inst.hooks = h;
    }
    if let Some(m) = meta {
        let text = |v: Option<String>, max: usize| -> CmdResult<Option<String>> {
            let v = v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            if v.as_ref().is_some_and(|s| s.chars().count() > max) {
                return Err(format!("Не длиннее {max} символов"));
            }
            Ok(v)
        };
        inst.group = text(m.group, 40)?;
        inst.description = text(m.description, 300)?;
        inst.color = text(m.color, 16)?;
        if inst
            .color
            .as_ref()
            .is_some_and(|c| !c.starts_with('#') || !c[1..].chars().all(|c| c.is_ascii_hexdigit()))
        {
            return Err("Цвет нужен в виде #RRGGBB".into());
        }
        if let Some(c) = &m.cover {
            axel_core::cover::check_choice(c).map_err(err)?;
        }
        inst.cover = m.cover;
        inst.favorite = m.favorite;
        inst.own_options = m.own_options;
        inst.archived = m.archived;
    }
    store.save(&inst).map_err(err)?;
    Ok(inst)
}

/// Оформление профиля: группа, заметка, цвет, избранное, архив.
#[derive(serde::Deserialize)]
struct ProfileMeta {
    group: Option<String>,
    description: Option<String>,
    color: Option<String>,
    #[serde(default)]
    cover: Option<String>,
    favorite: bool,
    archived: bool,
    #[serde(default)]
    own_options: bool,
}

#[tauri::command(async)]
fn clone_instance(
    state: State<AppState>,
    id: String,
    name: String,
    parts: axel_core::instance::ops::CloneParts,
) -> CmdResult<Instance> {
    axel_core::instance::ops::clone_instance(
        &InstanceStore::new(state.data.clone()),
        &id,
        &name,
        parts,
    )
    .map_err(err)
}

/// Экономит ли Axel' трафик прямо сейчас (мобильный интернет или режим «Всегда»).
#[tauri::command]
async fn traffic_saving(state: State<'_, AppState>) -> CmdResult<bool> {
    let mode = GlobalSettings::load(&state.data)
        .map(|g| g.traffic_saver)
        .unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || axel_core::metered::saving(mode))
        .await
        .map_err(|e| e.to_string())
}

/// Тихое обновление скачанной Java: не чаще раза в неделю и только когда игра не запущена.
#[tauri::command]
async fn java_update_check(
    state: State<'_, AppState>,
) -> CmdResult<Vec<axel_core::java::JavaUpdate>> {
    let on = GlobalSettings::load(&state.data)
        .map(|g| g.update_java)
        .unwrap_or(true);
    if !on || !state.registry.running_ids().is_empty() {
        return Ok(Vec::new());
    }
    let stamp = state.data.runtimes().join(".update-checked");
    let week = std::time::Duration::from_secs(7 * 24 * 3600);
    if std::fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().unwrap_or_default() < week)
    {
        return Ok(Vec::new());
    }
    let done = axel_core::java::update_managed(&state.data, &Cancel::new())
        .await
        .map_err(err)?;
    let _ = std::fs::create_dir_all(state.data.runtimes());
    let _ = std::fs::write(&stamp, b"");
    Ok(done)
}

#[tauri::command]
async fn migrate_plan(
    state: State<'_, AppState>,
    id: String,
    game_version: String,
) -> CmdResult<axel_core::instance::migrate::MigratePlan> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::instance::migrate::plan(&store, &id, &game_version)
        .await
        .map_err(err)
}

#[tauri::command]
async fn migrate_apply(
    state: State<'_, AppState>,
    id: String,
    plan: axel_core::instance::migrate::MigratePlan,
    name: String,
    disable: Vec<String>,
    worlds: bool,
) -> CmdResult<Instance> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::instance::migrate::apply(&store, &id, plan, &name, &disable, worlds, &Cancel::new())
        .await
        .map_err(err)
}

/// Картинки значков всех сборок (data URL); сборки без картинки в ответе нет.
#[tauri::command]
async fn instance_covers(
    state: State<'_, AppState>,
) -> CmdResult<std::collections::HashMap<String, String>> {
    let store = InstanceStore::new(state.data.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let (list, _) = store.list().map_err(err)?;
        Ok(list
            .iter()
            .filter_map(|i| Some((i.id.clone(), axel_core::cover::thumbnail(&store, i)?)))
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Скриншоты сборки для выбора картинки значка, новые первыми.
#[tauri::command(async)]
fn instance_shots(state: State<AppState>, id: String) -> CmdResult<Vec<String>> {
    axel_core::cover::shots(&InstanceStore::new(state.data.clone()), &id).map_err(err)
}

#[tauri::command]
async fn instance_shot_preview(
    state: State<'_, AppState>,
    id: String,
    file: String,
) -> CmdResult<String> {
    let store = InstanceStore::new(state.data.clone());
    tauri::async_runtime::spawn_blocking(move || axel_core::cover::shot_preview(&store, &id, &file))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)
}

/// Своя картинка значка из файла, выбранного игроком.
#[tauri::command]
async fn instance_set_cover_file(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> CmdResult<Instance> {
    let store = InstanceStore::new(state.data.clone());
    tauri::async_runtime::spawn_blocking(move || {
        axel_core::cover::set_custom(&store, &id, std::path::Path::new(&path))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(err)
}

#[tauri::command]
fn themes_list(state: State<'_, AppState>) -> Vec<axel_core::themes::Theme> {
    axel_core::themes::list(&state.data)
}

/// Тяжёлые шаги тем (перекодирование картинок) — вне главного потока.
async fn themes_blocking<T: Send + 'static>(
    f: impl FnOnce() -> axel_core::error::Result<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)
}

#[tauri::command]
async fn theme_save(
    state: State<'_, AppState>,
    theme: axel_core::themes::Theme,
) -> CmdResult<axel_core::themes::Theme> {
    let data = state.data.clone();
    themes_blocking(move || axel_core::themes::save(&data, theme)).await
}

#[tauri::command]
fn theme_delete(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    axel_core::themes::delete(&state.data, &id).map_err(err)
}

#[tauri::command]
async fn theme_import(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<axel_core::themes::Theme> {
    let data = state.data.clone();
    themes_blocking(move || axel_core::themes::import(&data, std::path::Path::new(&path))).await
}

#[tauri::command]
async fn theme_export(state: State<'_, AppState>, id: String, path: String) -> CmdResult<()> {
    let data = state.data.clone();
    themes_blocking(move || axel_core::themes::export(&data, &id, std::path::Path::new(&path)))
        .await
}

#[tauri::command]
async fn theme_image(path: String, kind: String) -> CmdResult<String> {
    themes_blocking(move || axel_core::themes::image_from_file(std::path::Path::new(&path), &kind))
        .await
}

#[tauri::command]
async fn disk_usage(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<axel_core::instance::ops::DiskUsage> {
    let store = InstanceStore::new(state.data.clone());
    tauri::async_runtime::spawn_blocking(move || axel_core::instance::ops::disk_usage(&store, &id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)
}

#[tauri::command(async)]
fn copy_between(
    state: State<AppState>,
    from: String,
    to: String,
    items: Vec<String>,
) -> CmdResult<()> {
    if state.registry.is_running(&to) {
        return Err("Сначала закройте игру в сборке, куда переносите".into());
    }
    axel_core::instance::ops::copy_between(
        &InstanceStore::new(state.data.clone()),
        &from,
        &to,
        &items,
    )
    .map_err(err)
}

#[derive(Serialize)]
struct LaunchSettingsView {
    resolved: ResolvedLaunch,
    profile: LaunchOverrides,
    global: LaunchOverrides,
    total_memory_mb: Option<u64>,
    /// Память без предупреждений (полоса на ползунке), МБ.
    memory_range: Option<(u32, u32)>,
}

#[tauri::command]
fn launch_settings(state: State<AppState>, id: String) -> CmdResult<LaunchSettingsView> {
    let inst = InstanceStore::new(state.data.clone())
        .get(&id)
        .map_err(err)?;
    let global = GlobalSettings::load(&state.data).map_err(err)?;
    Ok(LaunchSettingsView {
        resolved: settings::resolve(&inst.settings, &inst.pack_settings, &global.launch),
        profile: inst.settings,
        global: global.launch,
        total_memory_mb: total_memory_mb(),
        memory_range: settings::memory_range(total_memory_mb(), inst.pack_settings.max_memory_mb),
    })
}

/// Советы по памяти с учётом ОЗУ компьютера.
#[tauri::command(async)]
fn memory_advice(max_mb: u32, pack_mb: Option<u32>) -> Vec<String> {
    axel_core::settings::memory_advice(max_mb, total_memory_mb(), pack_mb)
}

fn total_memory_mb() -> Option<u64> {
    axel_core::settings::total_memory_mb()
}

#[tauri::command]
fn global_settings(state: State<AppState>) -> CmdResult<GlobalSettings> {
    GlobalSettings::load(&state.data).map_err(err)
}

/// Значения настроек по умолчанию — для кнопок «Сбросить» в «Настройках».
#[tauri::command]
fn global_settings_default() -> GlobalSettings {
    GlobalSettings::default()
}

#[tauri::command]
fn save_global_settings(state: State<AppState>, settings: GlobalSettings) -> CmdResult<()> {
    settings.save(&state.data).map_err(err)?;
    axel_core::download::throttle().set_limit_kbps(settings.download_limit_kbps.into());
    if let Some(node) = state.friends.lock().unwrap().clone() {
        node.set_show(settings.show_presence);
    }
    Ok(())
}

/// Пауза всех загрузок (и снятие паузы).
#[tauri::command]
fn downloads_pause(paused: bool) {
    axel_core::download::throttle().set_paused(paused);
}

#[derive(Serialize)]
struct VersionList {
    versions: Vec<metadata::VersionEntry>,
    latest_release: String,
    offline: bool,
}

#[tauri::command]
async fn list_versions(
    state: State<'_, AppState>,
    snapshots: bool,
    old: bool,
) -> CmdResult<VersionList> {
    let (m, fresh) = metadata::manifest(&state.data).await.map_err(err)?;
    Ok(VersionList {
        versions: m.filtered(snapshots, old).into_iter().cloned().collect(),
        latest_release: m.latest.release.clone(),
        offline: fresh == Freshness::Cached,
    })
}

#[derive(Serialize)]
struct VersionInfo {
    java_major: u32,
    java_reason: String,
}

#[tauri::command]
async fn version_info(state: State<'_, AppState>, id: String) -> CmdResult<VersionInfo> {
    let v = metadata::vanilla_version(&state.data, &id)
        .await
        .map_err(err)?;
    let (java_major, java_reason) = v.required_java();
    Ok(VersionInfo {
        java_major,
        java_reason,
    })
}

#[tauri::command]
async fn loader_versions(loader: String, game_version: String) -> CmdResult<Vec<LoaderVersion>> {
    let kind = LoaderKind::parse(&loader).map_err(err)?;
    loader::versions(kind, &game_version).await.map_err(err)
}

#[derive(Clone, Serialize)]
struct LaunchPayload {
    id: String,
    event: LaunchEvent,
}

#[derive(Clone, Serialize)]
struct LaunchFinished {
    id: String,
    error: Option<String>,
}

/// Запуск идёт в фоне; ход и итог приходят событиями `launch-event` и `launch-finished`.
#[tauri::command]
fn launch_instance(
    app: tauri::AppHandle,
    state: State<AppState>,
    id: String,
    quick_play: Option<QuickPlay>,
    full_verify: bool,
    safe_mode: Option<bool>,
    allow_metered: Option<bool>,
) -> CmdResult<()> {
    if state.registry.is_running(&id) {
        return Err(format!("Сборка «{id}» уже запускается или запущена"));
    }
    let data = state.data.clone();
    let registry = state.registry.clone();
    let emitter = app.clone();
    let event_id = id.clone();
    // Где играем — для друзей: сборка и сервер, если заходим сразу на него.
    let friends = state.friends.clone();
    let playing = InstanceStore::new(data.clone())
        .get(&id)
        .map(|i| i.name)
        .unwrap_or_else(|_| id.clone());
    let server = match &quick_play {
        Some(QuickPlay::Multiplayer(addr)) => Some(addr.clone()),
        _ => None,
    };
    let emit: launch::LaunchEventFn = Arc::new(move |event| {
        let presence = match &event {
            LaunchEvent::Started { .. } => Some(axel_core::friends::Presence {
                playing: Some(playing.clone()),
                server: server.clone(),
            }),
            LaunchEvent::Exited { .. } => Some(axel_core::friends::Presence::default()),
            _ => None,
        };
        if let (Some(p), Some(node)) = (presence, friends.lock().unwrap().clone()) {
            node.set_presence(p);
        }
        let _ = emitter.emit(
            "launch-event",
            LaunchPayload {
                id: event_id.clone(),
                event,
            },
        );
    });
    tauri::async_runtime::spawn(async move {
        let result = launch::launch(
            &data,
            &KeyringStore,
            &registry,
            &id,
            LaunchOptions {
                quick_play,
                full_verify,
                safe_mode: safe_mode.unwrap_or(false),
                allow_metered: allow_metered.unwrap_or(false),
            },
            emit,
        )
        .await;
        let error = match result {
            Ok(_) => None,
            Err(axel_core::Error::Cancelled) => Some("Запуск отменён".into()),
            Err(e) => Some(e.to_string()),
        };
        let _ = app.emit("launch-finished", LaunchFinished { id, error });
    });
    Ok(())
}

#[tauri::command]
async fn preview_command(state: State<'_, AppState>, id: String) -> CmdResult<String> {
    launch::preview(&state.data, &KeyringStore, &id)
        .await
        .map_err(err)
}

#[tauri::command]
fn stop_instance(state: State<AppState>, id: String) -> bool {
    state.registry.stop(&id)
}

#[tauri::command]
fn open_instance_folder(
    app: tauri::AppHandle,
    state: State<AppState>,
    id: String,
    sub: Option<String>,
) -> CmdResult<()> {
    let store = InstanceStore::new(state.data.clone());
    let mut dir = store.game_dir(&id).map_err(err)?;
    if let Some(sub) = sub {
        // Только известные подпапки игры.
        if ![
            "mods",
            "saves",
            "screenshots",
            "resourcepacks",
            "shaderpacks",
            "config",
            "logs",
            "crash-reports",
        ]
        .contains(&sub.as_str())
        {
            return Err("Неизвестная папка".into());
        }
        dir = dir.join(sub);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn read_log_file(
    state: State<AppState>,
    id: String,
    file: Option<String>,
) -> CmdResult<Vec<String>> {
    let logs = InstanceStore::new(state.data.clone())
        .logs_dir(&id)
        .map_err(err)?;
    let path = match file {
        Some(name) => {
            // Только файлы из папки логов профиля.
            if !axel_core::paths::is_plain_file_name(&name) {
                return Err("Недопустимое имя файла".into());
            }
            logs.join(name)
        }
        None => {
            let mut files: Vec<_> = std::fs::read_dir(&logs)
                .map_err(|_| "Логов этой сборки пока нет".to_string())?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("game-"))
                })
                .collect();
            files.sort();
            files.pop().ok_or("Логов этой сборки пока нет")?
        }
    };
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    // Последние 5000 строк — достаточно для разбора, не перегружает интерфейс.
    Ok(lines[lines.len().saturating_sub(5000)..].to_vec())
}

#[tauri::command]
fn list_accounts(state: State<AppState>) -> CmdResult<Vec<AccountRef>> {
    AccountStore::new(&state.data, &KeyringStore)
        .list()
        .map_err(err)
}

#[tauri::command]
async fn account_avatar(state: State<'_, AppState>, key: String) -> CmdResult<Option<String>> {
    let account = AccountStore::new(&state.data, &KeyringStore)
        .get(&key)
        .map_err(err)?;
    Ok(match account {
        Some(a) => axel_core::skin::avatar_data_url(&state.data, &a).await,
        None => None,
    })
}

/// Текущий скин аккаунта: фигура спереди и сзади (data-URL); `None` — скина нет.
#[tauri::command]
async fn account_skin(state: State<'_, AppState>, key: String) -> CmdResult<Option<String>> {
    let account = AccountStore::new(&state.data, &KeyringStore)
        .get(&key)
        .map_err(err)?;
    Ok(match account {
        Some(a) => axel_core::skin::figure_data_url(&state.data, &a).await,
        None => None,
    })
}

#[tauri::command]
fn set_default_account(state: State<AppState>, key: String) -> CmdResult<()> {
    let mut g = GlobalSettings::load(&state.data).map_err(err)?;
    g.default_account = Some(key);
    g.save(&state.data).map_err(err)?;
    if let Some(node) = state.friends.lock().unwrap().clone() {
        node.set_nick(my_nick(&state.data));
    }
    Ok(())
}

#[tauri::command]
fn remove_account(state: State<AppState>, key: String) -> CmdResult<()> {
    AccountStore::new(&state.data, &KeyringStore)
        .remove(&key)
        .map_err(err)
}

#[tauri::command]
async fn microsoft_start(
    state: State<'_, AppState>,
) -> CmdResult<axel_core::account::microsoft::DeviceCode> {
    let code = axel_core::account::microsoft::start_device_code()
        .await
        .map_err(err)?;
    *state.login_cancel.lock().unwrap_or_else(|p| p.into_inner()) = Some(Cancel::new());
    Ok(code)
}

#[tauri::command]
async fn microsoft_finish(
    state: State<'_, AppState>,
    code: axel_core::account::microsoft::DeviceCode,
) -> CmdResult<AccountRef> {
    let cancel = state
        .login_cancel
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .unwrap_or_default();
    let secrets = KeyringStore;
    let store = AccountStore::new(&state.data, &secrets);
    axel_core::account::microsoft::complete_login(&store, &code, &cancel)
        .await
        .map_err(err)
}

#[tauri::command]
async fn ely_login(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<AccountRef> {
    let cancel = Cancel::new();
    *state.login_cancel.lock().unwrap_or_else(|p| p.into_inner()) = Some(cancel.clone());
    let secrets = KeyringStore;
    let store = AccountStore::new(&state.data, &secrets);
    axel_core::account::ely::login(
        &store,
        |url| {
            app.opener()
                .open_url(url, None::<&str>)
                .map_err(|e| axel_core::Error::Auth(format!("Не удалось открыть браузер: {e}")))
        },
        &cancel,
    )
    .await
    .map_err(err)
}

#[derive(Serialize)]
struct PasswordLoginResult {
    account: Option<AccountRef>,
    need_totp: bool,
}

/// Вход Ely.by логином и паролем. Пароль не сохраняется и не логируется.
#[tauri::command]
async fn ely_login_password(
    state: State<'_, AppState>,
    login: String,
    password: String,
    totp: Option<String>,
) -> CmdResult<PasswordLoginResult> {
    let secrets = KeyringStore;
    let store = AccountStore::new(&state.data, &secrets);
    match axel_core::account::ely::login_password(&store, &login, &password, totp.as_deref())
        .await
        .map_err(err)?
    {
        axel_core::account::ely::PasswordLogin::Done(a) => Ok(PasswordLoginResult {
            account: Some(a),
            need_totp: false,
        }),
        axel_core::account::ely::PasswordLogin::NeedTotp => Ok(PasswordLoginResult {
            account: None,
            need_totp: true,
        }),
    }
}

#[tauri::command]
fn cancel_login(state: State<AppState>) {
    if let Some(c) = state
        .login_cancel
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()
    {
        c.cancel();
    }
}

/// Можно ли открыть ссылку: только адреса входа Microsoft и сайты проекта. Префикс должен
/// заканчиваться на границе адреса — `https://ely.by` не пропускает `https://ely.by.evil.com`.
fn link_allowed(url: &str) -> bool {
    const ALLOWED: [&str; 8] = [
        "https://www.microsoft.com/link",
        "https://microsoft.com/devicelogin",
        "https://www.microsoft.com/devicelogin",
        "https://ely.by",
        "https://github.com/Hewako/axel-launcher",
        "https://www.curseforge.com/",
        "https://modrinth.com/",
        "https://optifine.net/downloads",
    ];
    ALLOWED.iter().any(|a| {
        url.strip_prefix(a).is_some_and(|rest| {
            a.ends_with('/') || rest.is_empty() || rest.starts_with(['/', '?', '#'])
        })
    })
}

/// Открыть ссылку в системном браузере. Только адреса входа Microsoft и сайты проекта.
#[tauri::command]
fn open_link(app: tauri::AppHandle, url: String) -> CmdResult<()> {
    if !link_allowed(&url) {
        return Err("Эту ссылку лаунчер не открывает".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

// ---------- Новости ----------

#[tauri::command]
async fn news_minecraft(state: State<'_, AppState>) -> CmdResult<Vec<axel_core::news::Entry>> {
    axel_core::news::minecraft(&state.data).await.map_err(err)
}

#[tauri::command]
async fn news_minecraft_body(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<axel_core::news::Body> {
    axel_core::news::minecraft_body(&state.data, &id)
        .await
        .map_err(err)
}

/// Что нового в Axel': CHANGELOG.md, вшитый в программу (работает без сети).
#[tauri::command]
fn news_axel() -> &'static str {
    include_str!("../../../CHANGELOG.md")
}

// ---------- Skin Studio ----------

fn account_by_key(data: &DataDir, key: &str) -> CmdResult<AccountRef> {
    AccountStore::new(data, &KeyringStore)
        .get(key)
        .map_err(err)?
        .ok_or_else(|| "Аккаунт не найден".to_string())
}

/// Скин и плащ аккаунта для 3D-просмотра.
#[tauri::command]
async fn skin_textures(
    state: State<'_, AppState>,
    key: String,
) -> CmdResult<axel_core::skin::Textures> {
    let a = account_by_key(&state.data, &key)?;
    Ok(axel_core::skin::textures(&state.data, &a).await)
}

#[tauri::command]
fn skins_library(state: State<'_, AppState>) -> Vec<axel_core::skin::library::Entry> {
    axel_core::skin::library::list(&state.data)
}

#[tauri::command(async)]
fn skin_add_file(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<axel_core::skin::library::Entry> {
    axel_core::skin::library::add_file(&state.data, std::path::Path::new(&path)).map_err(err)
}

#[tauri::command]
async fn skin_add_current(
    state: State<'_, AppState>,
    key: String,
) -> CmdResult<axel_core::skin::library::Entry> {
    let a = account_by_key(&state.data, &key)?;
    axel_core::skin::add_current(&state.data, &a)
        .await
        .map_err(err)
}

#[tauri::command]
fn skin_update(
    state: State<'_, AppState>,
    id: String,
    name: String,
    slim: bool,
) -> CmdResult<axel_core::skin::library::Entry> {
    axel_core::skin::library::update(&state.data, &id, &name, slim).map_err(err)
}

#[tauri::command]
fn skin_delete(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    axel_core::skin::library::delete(&state.data, &id).map_err(err)
}

/// Сохранить скин в файл (поделиться или загрузить на ely.by вручную).
#[tauri::command]
fn skin_save_file(state: State<'_, AppState>, id: String, path: String) -> CmdResult<()> {
    axel_core::skin::library::export(&state.data, &id, std::path::Path::new(&path)).map_err(err)
}

/// Поставить скин на аккаунт Microsoft.
#[tauri::command]
async fn skin_apply_microsoft(
    state: State<'_, AppState>,
    key: String,
    id: String,
) -> CmdResult<axel_core::skin::Textures> {
    let a = account_by_key(&state.data, &key)?;
    let (png, slim) = axel_core::skin::library::png(&state.data, &id).map_err(err)?;
    let store = AccountStore::new(&state.data, &KeyringStore);
    let a = axel_core::account::microsoft::upload_skin(&store, &a, &png, slim)
        .await
        .map_err(err)?;
    axel_core::skin::forget_cached(&state.data, &a);
    Ok(axel_core::skin::textures(&state.data, &a).await)
}

#[derive(Serialize)]
struct CapeView {
    id: String,
    name: String,
    active: bool,
    image: Option<String>,
}

/// Плащи аккаунта Microsoft с картинками.
#[tauri::command]
async fn skin_capes(state: State<'_, AppState>, key: String) -> CmdResult<Vec<CapeView>> {
    let a = account_by_key(&state.data, &key)?;
    let store = AccountStore::new(&state.data, &KeyringStore);
    let capes = axel_core::account::microsoft::capes(&store, &a)
        .await
        .map_err(err)?;
    let mut out = Vec::new();
    for c in capes {
        out.push(CapeView {
            image: axel_core::skin::cape_data_url(&c.url).await,
            id: c.id,
            name: c.name,
            active: c.active,
        });
    }
    Ok(out)
}

/// Надеть плащ Microsoft или снять (`id` пустой).
#[tauri::command]
async fn skin_set_cape(
    state: State<'_, AppState>,
    key: String,
    id: Option<String>,
) -> CmdResult<()> {
    let a = account_by_key(&state.data, &key)?;
    let store = AccountStore::new(&state.data, &KeyringStore);
    axel_core::account::microsoft::set_cape(&store, &a, id.as_deref())
        .await
        .map_err(err)
}

// ---------- Моды, каталог, снимки, импорт ----------

/// Свежий файл OptiFine для версии игры сборки в папке «Загрузки» (скачан после `since_ms`).
#[tauri::command(async)]
fn optifine_find(state: State<AppState>, id: String, since_ms: u64) -> CmdResult<Option<String>> {
    let inst = InstanceStore::new(state.data.clone())
        .get(&id)
        .map_err(err)?;
    let since = std::time::UNIX_EPOCH + std::time::Duration::from_millis(since_ms);
    Ok(
        axel_core::optifine::find_downloaded(&inst.game_version, since)
            .map(|p| p.display().to_string()),
    )
}

#[derive(Serialize)]
struct OptiFineAdded {
    edition: String,
    /// Fabric и Quilt: OptiFine работает только вместе с модом OptiFabric.
    needs_optifabric: bool,
}

/// Проверить файл OptiFine и положить его в mods/ (со снимком, как файлы с диска).
#[tauri::command]
async fn optifine_add(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> CmdResult<OptiFineAdded> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(&id).map_err(err)?;
    let path = std::path::PathBuf::from(path);
    let (file, needs_optifabric) =
        axel_core::optifine::check(&path, &inst.game_version, inst.loader).map_err(err)?;
    axel_core::mods::manage::add_files(&store, &id, &[path])
        .await
        .map_err(err)?;
    Ok(OptiFineAdded {
        edition: file.edition,
        needs_optifabric,
    })
}

#[derive(Serialize)]
struct ModsView {
    files: Vec<axel_core::mods::ModFile>,
    report: axel_core::mods::doctor::Report,
    journal: Vec<axel_core::mods::manage::JournalEntry>,
}

// Читает все JAR профиля: не на главном потоке, иначе окно замирает.
#[tauri::command(async)]
fn mods_view(state: State<AppState>, id: String) -> CmdResult<ModsView> {
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(&id).map_err(err)?;
    let (game, dir) = (
        store.game_dir(&id).map_err(err)?,
        store.dir(&id).map_err(err)?,
    );
    let files = axel_core::mods::inventory(&game, &dir).map_err(err)?;
    let report = axel_core::mods::doctor::check(
        &files,
        inst.loader,
        &inst.game_version,
        inst.loader_version.as_deref(),
    );
    let mut journal = axel_core::mods::manage::journal(&dir);
    journal.reverse();
    journal.truncate(50);
    Ok(ModsView {
        files,
        report,
        journal,
    })
}

/// Сравнить два профиля: версия, моды, настройки запуска, options.txt.
#[tauri::command(async)]
fn profiles_compare(
    state: State<AppState>,
    a: String,
    b: String,
) -> CmdResult<axel_core::compare::ProfileDiff> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::compare::compare(&store, &a, &b).map_err(err)
}

#[tauri::command]
fn mods_toggle(state: State<AppState>, id: String, file: String, enabled: bool) -> CmdResult<()> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let store = InstanceStore::new(state.data.clone());
    axel_core::mods::manage::toggle(&store, &id, &file, enabled, "вручную").map_err(err)
}

#[tauri::command(async)]
fn mods_remove(
    state: State<AppState>,
    id: String,
    file: String,
) -> CmdResult<axel_core::snapshot::SnapshotInfo> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let store = InstanceStore::new(state.data.clone());
    axel_core::mods::manage::remove(&store, &id, &file, "вручную").map_err(err)
}

#[tauri::command]
fn mods_pin(state: State<AppState>, id: String, file: String, pinned: bool) -> CmdResult<()> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::mods::manage::set_pinned(&store, &id, &file, pinned).map_err(err)
}

/// «Что нового» в файле CurseForge (Modrinth присылает его вместе с версией).
#[tauri::command]
async fn cf_changelog(mod_id: u64, file_id: u64) -> CmdResult<String> {
    axel_core::curseforge::file_changelog(mod_id, file_id)
        .await
        .map_err(err)
}

#[tauri::command]
async fn mods_add_files(
    state: State<'_, AppState>,
    id: String,
    paths: Vec<String>,
) -> CmdResult<Vec<axel_core::mods::manage::AddedFile>> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let store = InstanceStore::new(state.data.clone());
    let paths: Vec<std::path::PathBuf> = paths.into_iter().map(std::path::PathBuf::from).collect();
    axel_core::mods::manage::add_files(&store, &id, &paths)
        .await
        .map(|(_, added)| added)
        .map_err(err)
}

#[tauri::command]
async fn catalog_search(
    state: State<'_, AppState>,
    id: String,
    query: String,
    kind: axel_core::catalog::ProjectType,
    offset: u32,
    filters: Option<axel_core::catalog::Filters>,
    source: Option<String>,
) -> CmdResult<axel_core::catalog::SearchResult> {
    let inst = InstanceStore::new(state.data.clone())
        .get(&id)
        .map_err(err)?;
    if source.as_deref() == Some("curseforge") {
        let hits =
            axel_core::curseforge::search(&query, kind, inst.loader, &inst.game_version, offset)
                .await
                .map_err(err)?;
        // CurseForge не сообщает, сколько всего нашлось: полная страница — значит, есть следующая.
        let more = hits.len() as u64 >= axel_core::catalog::PAGE as u64;
        return Ok(axel_core::catalog::SearchResult {
            total_hits: offset as u64 + hits.len() as u64 + more as u64,
            hits,
        });
    }
    let loaders = axel_core::catalog::loaders_for(inst.loader);
    axel_core::catalog::search(
        &query,
        kind,
        &loaders,
        &inst.game_version,
        offset,
        &filters.unwrap_or_default(),
    )
    .await
    .map_err(err)
}

/// Что из каталога уже стоит в профиле — в виде карточек каталога. Для проектов Modrinth
/// подтягиваются значок и описание; без сети — только названия из `pack.lock`.
#[tauri::command]
async fn catalog_installed(
    state: State<'_, AppState>,
    id: String,
    kind: axel_core::catalog::ProjectType,
) -> CmdResult<Vec<axel_core::catalog::SearchHit>> {
    use axel_core::mods::lock::{PackLock, Source};
    let store = InstanceStore::new(state.data.clone());
    let lock = PackLock::load(&store.dir(&id).map_err(err)?).map_err(err)?;
    let entries = axel_core::catalog::installed(&lock, kind);
    let modrinth: Vec<String> = entries
        .iter()
        .filter(|e| e.source == Source::Modrinth)
        .filter_map(|e| e.project_id.clone())
        .collect();
    let projects = if modrinth.is_empty() {
        Vec::new()
    } else {
        axel_core::catalog::projects(&modrinth)
            .await
            .unwrap_or_default()
    };
    Ok(entries
        .iter()
        .map(|e| {
            let pid = e.project_id.clone().unwrap_or_default();
            match projects.iter().find(|p| p.id == pid) {
                Some(p) => axel_core::catalog::SearchHit {
                    project_id: p.id.clone(),
                    slug: p.slug.clone(),
                    title: p.title.clone(),
                    description: p.description.clone(),
                    categories: p.categories.clone(),
                    client_side: p.client_side.clone(),
                    server_side: p.server_side.clone(),
                    downloads: p.downloads,
                    icon_url: p.icon_url.clone(),
                    author: String::new(),
                },
                None => axel_core::catalog::SearchHit {
                    title: e.title.clone().unwrap_or_else(|| {
                        e.path.rsplit('/').next().unwrap_or(&e.path).to_string()
                    }),
                    project_id: pid,
                    slug: String::new(),
                    description: String::new(),
                    categories: Vec::new(),
                    client_side: String::new(),
                    server_side: String::new(),
                    downloads: 0,
                    icon_url: None,
                    author: String::new(),
                },
            }
        })
        .collect())
}

/// План «Больше FPS»: Sodium, Lithium, FerriteCore, ImmediatelyFast (что подходит к версии).
#[tauri::command]
async fn mods_plan_fps(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<axel_core::mods::manage::Plan> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::mods::manage::plan_fps(&store, &id)
        .await
        .map_err(err)
}

#[tauri::command]
async fn mods_plan_install(
    state: State<'_, AppState>,
    id: String,
    project: String,
    channel: Option<axel_core::catalog::Channel>,
    source: Option<String>,
) -> CmdResult<axel_core::mods::manage::Plan> {
    let store = InstanceStore::new(state.data.clone());
    if source.as_deref() == Some("curseforge") {
        let mod_id: u64 = project
            .parse()
            .map_err(|_| "Неверный номер мода CurseForge".to_string())?;
        return axel_core::curseforge::plan_install(
            &store,
            &id,
            mod_id,
            channel.unwrap_or_default(),
        )
        .await
        .map_err(err);
    }
    axel_core::mods::manage::plan_install(&store, &id, &project, channel.unwrap_or_default())
        .await
        .map_err(err)
}

#[tauri::command]
async fn mods_check_updates(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<axel_core::mods::manage::Plan> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::mods::manage::check_updates(&store, &id)
        .await
        .map_err(err)
}

#[tauri::command]
async fn mods_apply(
    state: State<'_, AppState>,
    id: String,
    plan: axel_core::mods::manage::Plan,
    reason: String,
) -> CmdResult<axel_core::snapshot::SnapshotInfo> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let store = InstanceStore::new(state.data.clone());
    axel_core::mods::manage::apply(&store, &id, plan, &reason, &Cancel::new())
        .await
        .map_err(err)
}

#[tauri::command(async)]
fn snapshots_list(
    state: State<AppState>,
    id: String,
) -> CmdResult<Vec<axel_core::snapshot::SnapshotInfo>> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::snapshot::list(&store.dir(&id).map_err(err)?).map_err(err)
}

#[tauri::command(async)]
fn snapshot_create(
    state: State<AppState>,
    id: String,
    reason: String,
) -> CmdResult<axel_core::snapshot::SnapshotInfo> {
    let store = InstanceStore::new(state.data.clone());
    let reason = if reason.trim().is_empty() {
        "Создан вручную".to_string()
    } else {
        reason
    };
    axel_core::snapshot::create(
        &store.dir(&id).map_err(err)?,
        &store.game_dir(&id).map_err(err)?,
        &reason,
        false,
    )
    .map_err(err)
}

#[tauri::command(async)]
fn snapshot_diff(
    state: State<AppState>,
    id: String,
    snapshot: String,
) -> CmdResult<axel_core::snapshot::Diff> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::snapshot::diff(
        &store.dir(&id).map_err(err)?,
        &store.game_dir(&id).map_err(err)?,
        &snapshot,
    )
    .map_err(err)
}

#[tauri::command(async)]
fn snapshot_restore(
    state: State<AppState>,
    id: String,
    snapshot: String,
) -> CmdResult<axel_core::snapshot::SnapshotInfo> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let store = InstanceStore::new(state.data.clone());
    axel_core::snapshot::restore(
        &store.dir(&id).map_err(err)?,
        &store.game_dir(&id).map_err(err)?,
        &snapshot,
    )
    .map_err(err)
}

#[tauri::command]
fn snapshot_pin(
    state: State<AppState>,
    id: String,
    snapshot: String,
    pinned: bool,
) -> CmdResult<()> {
    let store = InstanceStore::new(state.data.clone());
    axel_core::snapshot::set_pinned(&store.dir(&id).map_err(err)?, &snapshot, pinned).map_err(err)
}

#[tauri::command(async)]
fn worlds_list(state: State<AppState>, id: String) -> CmdResult<Vec<axel_core::worlds::WorldInfo>> {
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    Ok(axel_core::worlds::list(
        &game,
        &axel_core::worlds::backups_dir(&state.data, &id),
    ))
}

/// Миры других сборок (и удалённых), которые можно перенести в эту.
#[tauri::command(async)]
fn worlds_foreign(
    state: State<AppState>,
    id: String,
) -> CmdResult<Vec<axel_core::worlds::ForeignWorld>> {
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(&id).map_err(err)?;
    Ok(axel_core::worlds::foreign_worlds(
        &store,
        &id,
        &inst.game_version,
    ))
}

/// Перенести мир другой сборки в эту (с бэкапом сразу после переноса).
#[tauri::command(async)]
fn world_adopt(
    state: State<AppState>,
    id: String,
    from: String,
    world: String,
) -> CmdResult<String> {
    if state.registry.is_running(&id) || state.registry.is_running(&from) {
        return Err("Сначала закройте игру".into());
    }
    let store = InstanceStore::new(state.data.clone());
    axel_core::worlds::adopt_world(&store, &from, &world, &id).map_err(err)
}

/// Все миры всех сборок (раздел «Миры»), в том числе удалённых сборок.
#[tauri::command(async)]
fn worlds_all(state: State<AppState>) -> Vec<axel_core::worlds::StoredWorld> {
    axel_core::worlds::all_worlds(&InstanceStore::new(state.data.clone()))
}

#[tauri::command(async)]
fn world_backup(
    state: State<AppState>,
    id: String,
    world: String,
) -> CmdResult<axel_core::snapshot::WorldBackup> {
    let store = InstanceStore::new(state.data.clone());
    let game = store.game_dir(&id).map_err(err)?;
    axel_core::snapshot::backup_world(
        &game,
        &axel_core::worlds::backups_dir(&state.data, &id),
        &world,
    )
    .map_err(err)
}

/// Был бэкап, а папка для копий бэкапов не выбрана.
#[tauri::command]
fn backup_copy_pending(state: State<AppState>) -> bool {
    axel_core::snapshot::copy_ask_pending(&state.data)
}

/// Ответ на вопрос о папке для копий: `copy` — скопировать туда бэкап, из-за которого спрашивали.
#[tauri::command]
async fn backup_copy_resolve(state: State<'_, AppState>, copy: bool) -> CmdResult<()> {
    let data = state.data.clone();
    tauri::async_runtime::spawn_blocking(move || axel_core::snapshot::resolve_copy_ask(&data, copy))
        .await
        .map_err(|e| e.to_string())
}

/// Что есть на карте мира: измерения с регионами, метки, размер атласа.
#[derive(Serialize)]
struct MapInfo {
    dims: Vec<axel_core::map::Dimension>,
    markers: Vec<axel_core::map::Marker>,
    atlas: (u32, u32),
}

/// Папка мира сборки и папка кеша его карты.
fn map_paths(
    data: &axel_core::paths::DataDir,
    id: &str,
    world: &str,
) -> CmdResult<(std::path::PathBuf, std::path::PathBuf)> {
    if !axel_core::paths::is_plain_file_name(world) {
        return Err("Недопустимое имя мира".into());
    }
    let store = InstanceStore::new(data.clone());
    let game = store.game_dir(id).map_err(err)?;
    Ok((
        game.join("saves").join(world),
        data.cache().join("maps").join(id).join(world),
    ))
}

/// Модели и текстуры сборки (читаются один раз и держатся в памяти, пока открыта её карта).
fn map_assets(state: &AppState, id: &str) -> CmdResult<std::sync::Arc<axel_core::map::Assets>> {
    if let Some((k, a)) = state.map_assets.lock().expect("карта").as_ref()
        && k == id
    {
        return Ok(a.clone());
    }
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(id).map_err(err)?;
    let game = store.game_dir(id).map_err(err)?;
    let jars = axel_core::map::jars(&state.data, &inst.game_version, &game);
    let a = std::sync::Arc::new(
        axel_core::map::Assets::load(&jars)
            .map_err(|_| "Нет файлов игры для карты: запустите сборку хотя бы раз".to_string())?,
    );
    *state.map_assets.lock().expect("карта") = Some((id.to_string(), a.clone()));
    Ok(a)
}

#[tauri::command]
async fn map_open(app: tauri::AppHandle, id: String, world: String) -> CmdResult<MapInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (dir, _) = map_paths(&state.data, &id, &world)?;
        let a = map_assets(&state, &id)?;
        Ok(MapInfo {
            dims: axel_core::map::dimensions(&dir),
            markers: axel_core::map::markers(&dir),
            atlas: a.atlas_size(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn map_atlas(app: tauri::AppHandle, id: String) -> CmdResult<tauri::ipc::Response> {
    tauri::async_runtime::spawn_blocking(move || {
        let a = map_assets(&app.state::<AppState>(), &id)?;
        Ok(tauri::ipc::Response::new(a.atlas_png().to_vec()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Дальняя карта региона (высоты и цвета столбцов).
#[tauri::command]
async fn map_columns(
    app: tauri::AppHandle,
    id: String,
    world: String,
    dim: String,
    x: i32,
    z: i32,
) -> CmdResult<tauri::ipc::Response> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (dir, cache) = map_paths(&state.data, &id, &world)?;
        let a = map_assets(&state, &id)?;
        let b = axel_core::map::columns(&a, &dir, &dim, x, z, &cache).map_err(err)?;
        Ok(tauri::ipc::Response::new(b))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Ближняя сетка плитки 32×32 блоков.
#[tauri::command]
async fn map_hires(
    app: tauri::AppHandle,
    id: String,
    world: String,
    dim: String,
    x: i32,
    z: i32,
) -> CmdResult<tauri::ipc::Response> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (dir, cache) = map_paths(&state.data, &id, &world)?;
        let a = map_assets(&state, &id)?;
        let b = axel_core::map::hires(&a, &dir, &dim, x, z, &cache).map_err(err)?;
        Ok(tauri::ipc::Response::new(b))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Заметка к миру и свои точки на карте.
#[tauri::command]
fn world_notes(
    state: State<AppState>,
    id: String,
    world: String,
) -> CmdResult<axel_core::notes::WorldNotes> {
    axel_core::notes::load(&state.data, &id, &world).map_err(err)
}

#[tauri::command]
fn world_notes_save(
    state: State<AppState>,
    id: String,
    world: String,
    notes: axel_core::notes::WorldNotes,
) -> CmdResult<axel_core::notes::WorldNotes> {
    axel_core::notes::save(&state.data, &id, &world, notes).map_err(err)
}

/// Мир, которым делятся по коду.
#[derive(Serialize)]
struct SharedWorld {
    id: String,
    folder: String,
    code: String,
    offer: axel_core::worldshare::WorldOffer,
}

fn share_key(id: &str, folder: &str) -> String {
    format!("{id}/{folder}")
}

/// Начать делиться миром по коду. Уже делимся — тот же код.
#[tauri::command]
async fn world_share_start(
    state: State<'_, AppState>,
    id: String,
    folder: String,
) -> CmdResult<SharedWorld> {
    let key = share_key(&id, &folder);
    if let Some(s) = state.world_shares.lock().unwrap().get(&key) {
        return Ok(SharedWorld {
            id,
            folder,
            code: s.code.clone(),
            offer: s.offer.clone(),
        });
    }
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    let sharing = axel_core::worldshare::share(&state.data, &game, &folder)
        .await
        .map_err(err)?;
    let out = SharedWorld {
        id,
        folder,
        code: sharing.code.clone(),
        offer: sharing.offer.clone(),
    };
    state.world_shares.lock().unwrap().insert(key, sharing);
    Ok(out)
}

#[tauri::command]
fn world_share_stop(state: State<AppState>, id: String, folder: String) {
    state
        .world_shares
        .lock()
        .unwrap()
        .remove(&share_key(&id, &folder));
}

#[tauri::command]
fn world_shares(state: State<AppState>) -> Vec<SharedWorld> {
    state
        .world_shares
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(k, s)| {
            let (id, folder) = k.split_once('/')?;
            Some(SharedWorld {
                id: id.into(),
                folder: folder.into(),
                code: s.code.clone(),
                offer: s.offer.clone(),
            })
        })
        .collect()
}

/// Что за мир по этому коду.
#[tauri::command]
async fn world_peek(code: String) -> CmdResult<axel_core::worldshare::WorldOffer> {
    axel_core::worldshare::peek(&code).await.map_err(err)
}

#[derive(Clone, Serialize)]
struct WorldProgress {
    got: u64,
    total: u64,
}

/// Принять мир по коду в сборку `id`. Ход скачивания — событием «world-receive».
#[tauri::command]
async fn world_receive(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    code: String,
    id: String,
    label: String,
) -> CmdResult<String> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    // Подпись идёт в имя папки: «Мир (копия)».
    let label: String = label
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .take(24)
        .collect();
    let label = if label.trim().is_empty() {
        "copy".to_string()
    } else {
        label
    };
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(&id).map_err(err)?;
    let game = store.game_dir(&id).map_err(err)?;
    axel_core::worlds::ensure_store(
        &state.data,
        &id,
        &game,
        inst.external_game_dir.is_some(),
        &inst.name,
    );
    let last = std::sync::atomic::AtomicU64::new(0);
    let progress = move |got: u64, total: u64| {
        // Не чаще, чем на каждый мегабайт, и обязательно в конце.
        let prev = last.load(std::sync::atomic::Ordering::Relaxed);
        if got == total || got - prev >= 1 << 20 {
            last.store(got, std::sync::atomic::Ordering::Relaxed);
            let _ = app.emit("world-receive", WorldProgress { got, total });
        }
    };
    axel_core::worldshare::receive(
        &state.data,
        &code,
        &game,
        &axel_core::worlds::backups_dir(&state.data, &id),
        &label,
        &progress,
    )
    .await
    .map_err(err)
}

#[tauri::command(async)]
fn world_restore(state: State<AppState>, id: String, file: String) -> CmdResult<String> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    axel_core::worlds::restore(
        &game,
        &axel_core::worlds::backups_dir(&state.data, &id),
        std::path::Path::new(&file),
    )
    .map_err(err)
}

#[tauri::command]
async fn move_game_dir(
    state: State<'_, AppState>,
    id: String,
    target: Option<String>,
) -> CmdResult<String> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let store = InstanceStore::new(state.data.clone());
    tauri::async_runtime::spawn_blocking(move || {
        axel_core::instance::ops::move_game_dir(
            &store,
            &id,
            target.as_deref().map(std::path::Path::new),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map(|p| p.display().to_string())
    .map_err(err)
}

#[derive(Serialize)]
struct ResourcesView {
    packs: Vec<axel_core::resources::PackInfo>,
    /// Формат ресурспаков игры; `None` — игра ещё не скачана.
    game_format: Option<i64>,
    /// Установлен Iris или Oculus — без них шейдеры не работают.
    shader_loader: bool,
    /// Видеокарта слабая для шейдеров (только для вида «шейдеры»).
    weak_gpu: bool,
    /// Шейдеры, которым нужен OpenGL новее 4.1: на macOS могут не запуститься.
    new_gl: Vec<String>,
}

/// Форматы ресурспаков и датапаков игры (из скачанного клиента); `None` — ещё не скачан.
fn game_pack_format(
    state: &AppState,
    game_version: &str,
    kind: axel_core::resources::Kind,
) -> Option<i64> {
    let jar = state
        .data
        .versions()
        .join(game_version)
        .join(format!("{game_version}.jar"));
    let info = axel_core::worlds::game_jar_info(&jar).ok()?;
    match kind {
        axel_core::resources::Kind::Datapack => info.data_pack_format,
        _ => info.resource_pack_format,
    }
}

#[tauri::command(async)]
fn resources_list(
    state: State<AppState>,
    id: String,
    kind: axel_core::resources::Kind,
    world: Option<String>,
) -> CmdResult<ResourcesView> {
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(&id).map_err(err)?;
    let game = store.game_dir(&id).map_err(err)?;
    let game_format = game_pack_format(&state, &inst.game_version, kind);
    // Список ищет папку вида внутри: для датапаков это папка мира.
    let base = match kind {
        axel_core::resources::Kind::Datapack => {
            axel_core::resources::target_dir(&game, kind, world.as_deref())
                .map_err(err)?
                .parent()
                .map(std::path::Path::to_path_buf)
                .unwrap_or_default()
        }
        _ => game.clone(),
    };
    let shader_loader = axel_core::mods::inventory(&game, &store.dir(&id).map_err(err)?)
        .unwrap_or_default()
        .iter()
        .any(|f| f.enabled && f.mods.iter().any(|m| m.id == "iris" || m.id == "oculus"));
    let packs = axel_core::resources::list(&base, kind, game_format);
    let shaders = kind == axel_core::resources::Kind::Shader;
    let new_gl = if shaders && cfg!(target_os = "macos") {
        let dir = game.join(kind.folder());
        packs
            .iter()
            .filter(|p| axel_core::hardware::shader_needs_new_gl(&dir.join(&p.file_name)))
            .map(|p| p.file_name.clone())
            .collect()
    } else {
        Vec::new()
    };
    Ok(ResourcesView {
        packs,
        game_format,
        shader_loader,
        weak_gpu: shaders && axel_core::hardware::detect().tier == axel_core::hardware::Tier::Low,
        new_gl,
    })
}

#[tauri::command]
fn resources_set_enabled(
    state: State<AppState>,
    id: String,
    enabled: Vec<String>,
) -> CmdResult<()> {
    // Игра перезаписывает options.txt при выходе.
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру: она перезапишет настройки при выходе".into());
    }
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(&id).map_err(err)?;
    let game = store.game_dir(&id).map_err(err)?;
    axel_core::resources::set_enabled(
        &game,
        &enabled,
        game_pack_format(
            &state,
            &inst.game_version,
            axel_core::resources::Kind::Resourcepack,
        ),
    )
    .map_err(err)
}

#[tauri::command]
fn shader_set(state: State<AppState>, id: String, shader: Option<String>) -> CmdResult<()> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру: шейдер меняется в самой игре или после выхода".into());
    }
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    axel_core::resources::set_shader(&game, shader.as_deref()).map_err(err)
}

#[tauri::command(async)]
fn resource_remove(
    state: State<AppState>,
    id: String,
    kind: axel_core::resources::Kind,
    world: Option<String>,
    file: String,
) -> CmdResult<()> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    axel_core::resources::remove(
        &InstanceStore::new(state.data.clone()),
        &id,
        kind,
        world.as_deref(),
        &file,
    )
    .map_err(err)
}

#[tauri::command]
async fn resource_install(
    state: State<'_, AppState>,
    id: String,
    project: String,
    kind: axel_core::resources::Kind,
    world: Option<String>,
    source: Option<String>,
) -> CmdResult<String> {
    let source = if source.as_deref() == Some("curseforge") {
        axel_core::mods::lock::Source::CurseForge
    } else {
        axel_core::mods::lock::Source::Modrinth
    };
    axel_core::resources::install(
        &InstanceStore::new(state.data.clone()),
        &id,
        &project,
        kind,
        world.as_deref(),
        source,
    )
    .await
    .map_err(err)
}

/// Готовые русификаторы мода с Modrinth для версии игры профиля.
#[tauri::command]
async fn russify_find(
    state: State<'_, AppState>,
    id: String,
    name: String,
    mod_id: String,
) -> CmdResult<Vec<axel_core::catalog::SearchHit>> {
    let inst = InstanceStore::new(state.data.clone())
        .get(&id)
        .map_err(err)?;
    axel_core::russify::find_packs(&name, &mod_id, &inst.game_version)
        .await
        .map_err(err)
}

/// Скачан ли машинный переводчик и сколько осталось скачать.
#[tauri::command]
fn translator_status(state: State<AppState>) -> axel_core::translator::Status {
    axel_core::translator::status(&state.data)
}

/// Начать работу переводчика: вторая одновременно не запускается.
fn translator_begin(state: &AppState) -> CmdResult<Cancel> {
    let mut slot = state
        .translator_cancel
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if slot.as_ref().is_some_and(|c| !c.is_cancelled()) {
        return Err("Переводчик уже занят: дождитесь конца или отмените".into());
    }
    let cancel = Cancel::new();
    *slot = Some(cancel.clone());
    Ok(cancel)
}

fn translator_end(state: &AppState) {
    *state
        .translator_cancel
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = None;
}

/// Скачать переводчик (llama.cpp и модель), прогресс — событие `translator-download`.
#[tauri::command]
async fn translator_install(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    let cancel = translator_begin(&state)?;
    let progress: axel_core::download::ProgressFn =
        Arc::new(move |p: &axel_core::download::Progress| {
            let _ = app.emit("translator-download", (p.bytes_done, p.bytes_total));
        });
    let r = axel_core::translator::install(&state.data, Some(progress), &cancel).await;
    translator_end(&state);
    r.map_err(err)
}

#[tauri::command]
fn translator_cancel(state: State<AppState>) {
    if let Some(c) = state
        .translator_cancel
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
    {
        c.cancel();
    }
}

/// Помощник Mod Doctor: подобранная под компьютер модель и скачана ли она.
#[tauri::command]
fn assistant_status(state: State<AppState>) -> axel_core::assistant::Status {
    axel_core::assistant::status(&state.data)
}

/// Начать работу помощника (скачивание или ответ): вторая одновременно не запускается.
fn assistant_begin(state: &AppState) -> CmdResult<Cancel> {
    let mut slot = state
        .assistant_cancel
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if slot.as_ref().is_some_and(|c| !c.is_cancelled()) {
        return Err("Помощник уже занят: дождитесь ответа или отмените".into());
    }
    let cancel = Cancel::new();
    *slot = Some(cancel.clone());
    Ok(cancel)
}

fn assistant_end(state: &AppState) {
    *state
        .assistant_cancel
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = None;
}

/// Скачать помощника (движок и модель), прогресс — событие `assistant-download`.
#[tauri::command]
async fn assistant_install(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    let cancel = assistant_begin(&state)?;
    let progress: axel_core::download::ProgressFn =
        Arc::new(move |p: &axel_core::download::Progress| {
            let _ = app.emit("assistant-download", (p.bytes_done, p.bytes_total));
        });
    let r = axel_core::assistant::install(&state.data, Some(progress), &cancel).await;
    assistant_end(&state);
    r.map_err(err)
}

#[tauri::command]
fn assistant_cancel(state: State<AppState>) {
    if let Some(c) = state
        .assistant_cancel
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
    {
        c.cancel();
    }
}

/// Удалить модель помощника, освободить место.
#[tauri::command]
async fn assistant_remove(state: State<'_, AppState>) -> CmdResult<()> {
    axel_core::assistant::remove(&state.data).await.map_err(err)
}

/// Вопрос помощнику о сборке. Пока игра запущена, он не отвечает.
#[tauri::command]
async fn assistant_ask(
    state: State<'_, AppState>,
    id: String,
    english: bool,
    history: Vec<axel_core::assistant::Msg>,
    question: String,
) -> CmdResult<axel_core::assistant::Reply> {
    let store = InstanceStore::new(state.data.clone());
    let running = !state.registry.running_ids().is_empty();
    let cancel = assistant_begin(&state)?;
    let r = axel_core::assistant::ask(&store, &id, english, running, &history, &question, &cancel)
        .await;
    assistant_end(&state);
    r.map_err(err)
}

/// Применить предложение помощника после «Да» игрока.
#[tauri::command]
async fn assistant_apply(
    state: State<'_, AppState>,
    id: String,
    proposal: axel_core::assistant::Proposal,
) -> CmdResult<String> {
    let store = InstanceStore::new(state.data.clone());
    let running = state.registry.is_running(&id);
    let cancel = Cancel::new();
    axel_core::assistant::apply(&store, &id, &proposal, running, &cancel)
        .await
        .map_err(err)
}

/// Перевести мод машиной в ресурспак сборки и включить пак (ниже остальных).
/// Прогресс — событие `russify-progress`.
#[tauri::command]
async fn russify_translate(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    file_name: String,
) -> CmdResult<axel_core::translator::TranslateReport> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру".into());
    }
    if !axel_core::paths::is_plain_file_name(&file_name) {
        return Err(format!("Нет такого мода: {file_name}"));
    }
    let store = InstanceStore::new(state.data.clone());
    let inst = store.get(&id).map_err(err)?;
    let game = store.game_dir(&id).map_err(err)?;
    let mods = game.join("mods");
    let jar = [
        mods.join(&file_name),
        mods.join(format!("{file_name}.disabled")),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .ok_or_else(|| format!("Нет такого мода: {file_name}"))?;
    let format = game_pack_format(
        &state,
        &inst.game_version,
        axel_core::resources::Kind::Resourcepack,
    );
    let cancel = translator_begin(&state)?;
    let progress = Arc::new(move |p: axel_core::translator::TranslateProgress| {
        let _ = app.emit("russify-progress", p);
    });
    let r = axel_core::translator::translate_mod(
        &state.data,
        &game,
        &jar,
        &inst.game_version,
        format,
        progress,
        &cancel,
    )
    .await;
    translator_end(&state);
    let report = r.map_err(err)?;
    let mut enabled: Vec<String> =
        axel_core::resources::list(&game, axel_core::resources::Kind::Resourcepack, format)
            .into_iter()
            .filter(|p| p.enabled)
            .map(|p| p.file_name)
            .collect();
    if !enabled
        .iter()
        .any(|n| n == axel_core::translator::PACK_NAME)
    {
        enabled.push(axel_core::translator::PACK_NAME.to_string());
        axel_core::resources::set_enabled(&game, &enabled, format).map_err(err)?;
    }
    Ok(report)
}

#[derive(Serialize)]
struct GroupsView {
    names: Vec<&'static str>,
    groups: std::collections::BTreeMap<String, String>,
}

#[tauri::command]
fn mods_groups(state: State<AppState>, id: String) -> CmdResult<GroupsView> {
    let dir = InstanceStore::new(state.data.clone())
        .dir(&id)
        .map_err(err)?;
    Ok(GroupsView {
        names: axel_core::mods::groups::GROUPS.to_vec(),
        groups: axel_core::mods::groups::ModGroups::load(&dir)
            .map_err(err)?
            .groups,
    })
}

#[tauri::command]
fn mods_set_group(
    state: State<AppState>,
    id: String,
    file: String,
    group: Option<String>,
) -> CmdResult<()> {
    axel_core::mods::groups::set_group(
        &InstanceStore::new(state.data.clone()),
        &id,
        &file,
        group.as_deref(),
    )
    .map_err(err)
}

#[tauri::command]
fn mods_toggle_group(
    state: State<AppState>,
    id: String,
    group: String,
    enabled: bool,
) -> CmdResult<Vec<String>> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    axel_core::mods::groups::toggle_group(
        &InstanceStore::new(state.data.clone()),
        &id,
        &group,
        enabled,
    )
    .map_err(err)
}

#[tauri::command]
async fn mods_auto_groups(state: State<'_, AppState>, id: String) -> CmdResult<usize> {
    axel_core::mods::groups::auto_assign(&InstanceStore::new(state.data.clone()), &id)
        .await
        .map_err(err)
}

fn config_dirs(state: &AppState, id: &str) -> CmdResult<(std::path::PathBuf, std::path::PathBuf)> {
    let store = InstanceStore::new(state.data.clone());
    Ok((
        store.game_dir(id).map_err(err)?,
        store.dir(id).map_err(err)?,
    ))
}

#[tauri::command(async)]
fn configs_list(
    state: State<AppState>,
    id: String,
) -> CmdResult<Vec<axel_core::configs::ConfigFile>> {
    let (game, dir) = config_dirs(&state, &id)?;
    Ok(axel_core::configs::list(&game, &dir))
}

#[tauri::command]
async fn configs_search(
    state: State<'_, AppState>,
    id: String,
    query: String,
) -> CmdResult<Vec<axel_core::configs::Hit>> {
    let (game, _) = config_dirs(&state, &id)?;
    tauri::async_runtime::spawn_blocking(move || axel_core::configs::search(&game, &query))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn config_read(state: State<AppState>, id: String, path: String) -> CmdResult<String> {
    let (game, _) = config_dirs(&state, &id)?;
    axel_core::configs::read(&game, &path).map_err(err)
}

#[derive(Serialize)]
struct ConfigPreview {
    diff: Vec<axel_core::configs::DiffLine>,
    error: Option<String>,
}

#[tauri::command]
fn config_preview(
    state: State<AppState>,
    id: String,
    path: String,
    text: String,
) -> CmdResult<ConfigPreview> {
    let (game, _) = config_dirs(&state, &id)?;
    let old = axel_core::configs::read(&game, &path).unwrap_or_default();
    Ok(ConfigPreview {
        diff: axel_core::configs::diff(&old, &text),
        error: axel_core::configs::validate(&path, &text).err(),
    })
}

#[tauri::command]
fn config_save(state: State<AppState>, id: String, path: String, text: String) -> CmdResult<()> {
    // Игра и моды перезаписывают свои настройки при выходе.
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру: она перезапишет настройки при выходе".into());
    }
    let (game, dir) = config_dirs(&state, &id)?;
    axel_core::configs::save(&game, &dir, &path, &text).map_err(err)
}

#[tauri::command(async)]
fn config_history(
    state: State<AppState>,
    id: String,
    path: String,
) -> CmdResult<Vec<axel_core::configs::HistoryEntry>> {
    let (_, dir) = config_dirs(&state, &id)?;
    Ok(axel_core::configs::history(&dir, &path))
}

#[tauri::command]
fn config_history_read(
    state: State<AppState>,
    id: String,
    path: String,
    at: u64,
) -> CmdResult<String> {
    let (_, dir) = config_dirs(&state, &id)?;
    axel_core::configs::history_read(&dir, &path, at).map_err(err)
}

#[derive(Serialize)]
struct OptionsView {
    entries: Vec<(String, String)>,
    conflicts: Vec<axel_core::options::KeyConflict>,
    presets: Vec<axel_core::options::Preset>,
}

fn presets_dir(state: &AppState) -> std::path::PathBuf {
    state.data.root().join("option-presets")
}

#[tauri::command]
fn options_view(state: State<AppState>, id: String) -> CmdResult<OptionsView> {
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    let entries = axel_core::options::read(&game).map_err(err)?;
    Ok(OptionsView {
        conflicts: axel_core::options::conflicts(&entries),
        presets: axel_core::options::list_presets(&presets_dir(&state)),
        entries,
    })
}

#[derive(Serialize)]
struct GraphicsSuggestion {
    tier: axel_core::hardware::Tier,
    gpu: Option<String>,
    memory_mb: Option<u64>,
    /// Что поменять в options.txt; пусто — уже подходит.
    changes: std::collections::BTreeMap<String, String>,
}

/// Графика под этот компьютер. Ничего не записывает: значения ложатся в черновик вкладки.
#[tauri::command]
async fn graphics_suggest(state: State<'_, AppState>, id: String) -> CmdResult<GraphicsSuggestion> {
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || {
        let hw = axel_core::hardware::detect();
        let entries = axel_core::options::read(&game).map_err(err)?;
        Ok(GraphicsSuggestion {
            tier: hw.tier,
            gpu: hw.gpu.as_ref().map(|g| g.name.clone()),
            memory_mb: hw.memory_mb,
            changes: axel_core::hardware::graphics_for(hw.tier, &entries),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Записать настройки игры; перед этим — снимок (в него входит options.txt).
fn options_apply(
    state: &AppState,
    id: &str,
    changes: &std::collections::BTreeMap<String, String>,
    reason: &str,
) -> CmdResult<()> {
    // Игра перезаписывает options.txt при выходе.
    if state.registry.is_running(id) {
        return Err("Сначала закройте игру: она перезапишет настройки при выходе".into());
    }
    let store = InstanceStore::new(state.data.clone());
    let game = store.game_dir(id).map_err(err)?;
    axel_core::snapshot::create(&store.dir(id).map_err(err)?, &game, reason, true).map_err(err)?;
    axel_core::options::set(&game, changes).map_err(err)?;
    // Общие настройки (клавиши, звук…) сразу уходят другим сборкам — к их следующему запуску.
    let inst = store.get(id).map_err(err)?;
    if !inst.own_options && inst.external_game_dir.is_none() {
        let shared = GlobalSettings::load(&state.data)
            .map(|g| g.shared_options)
            .unwrap_or_default();
        let _ = axel_core::shared_options::sync_out(
            &state.data,
            &store.dir(id).map_err(err)?,
            &game,
            &shared,
        );
    }
    Ok(())
}

#[tauri::command]
fn options_set(
    state: State<AppState>,
    id: String,
    changes: std::collections::BTreeMap<String, String>,
) -> CmdResult<()> {
    options_apply(&state, &id, &changes, "Перед изменением настроек игры")
}

#[tauri::command]
fn options_preset_save(
    state: State<AppState>,
    id: String,
    name: String,
    category: axel_core::options::Category,
) -> CmdResult<axel_core::options::Preset> {
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    let entries = axel_core::options::read(&game).map_err(err)?;
    axel_core::options::save_preset(&presets_dir(&state), &name, category, &entries).map_err(err)
}

#[tauri::command]
fn options_preset_apply(state: State<AppState>, id: String, name: String) -> CmdResult<()> {
    let changes = axel_core::options::load_preset(&presets_dir(&state), &name).map_err(err)?;
    options_apply(&state, &id, &changes, &format!("Перед пресетом «{name}»"))
}

#[tauri::command]
fn options_layout_export(state: State<AppState>, id: String, path: String) -> CmdResult<()> {
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    let keys: String = axel_core::options::read(&game)
        .map_err(err)?
        .into_iter()
        .filter(|(k, _)| k.starts_with("key_"))
        .map(|(k, v)| format!("{k}:{v}\n"))
        .collect();
    if keys.is_empty() {
        return Err("Назначений клавиш пока нет, запустите игру хотя бы раз".into());
    }
    std::fs::write(
        &path,
        format!("# Раскладка управления Minecraft (Axel')\n{keys}"),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn options_layout_import(state: State<AppState>, id: String, path: String) -> CmdResult<usize> {
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() > 256 * 1024 {
        return Err("Файл раскладки слишком большой".into());
    }
    let text = std::fs::read_to_string(&path).map_err(|_| "Это не текстовый файл".to_string())?;
    let keys = axel_core::options::import_layout(&text).map_err(err)?;
    options_apply(&state, &id, &keys, "Перед импортом раскладки")?;
    Ok(keys.len())
}

#[tauri::command(async)]
fn crash_reports(
    state: State<AppState>,
    id: String,
) -> CmdResult<Vec<axel_core::diagnostics::CrashReportInfo>> {
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    Ok(axel_core::diagnostics::crash_reports(&game))
}

#[tauri::command]
fn crash_report_read(state: State<AppState>, id: String, file: String) -> CmdResult<String> {
    let game = InstanceStore::new(state.data.clone())
        .game_dir(&id)
        .map_err(err)?;
    axel_core::diagnostics::read_crash_report(&game, &file).map_err(err)
}

/// Отчёт поддержки. В режиме стримера скрывается и ник аккаунта профиля.
fn build_report(state: &AppState, id: &str) -> CmdResult<Vec<axel_core::diagnostics::ReportFile>> {
    let store = InstanceStore::new(state.data.clone());
    let global = GlobalSettings::load(&state.data).unwrap_or_default();
    let nick = if global.streamer_mode {
        let inst = store.get(id).map_err(err)?;
        let wanted = inst.account.or(global.default_account);
        let accounts = AccountStore::new(&state.data, &KeyringStore)
            .list()
            .unwrap_or_default();
        accounts
            .iter()
            .find(|a| wanted.as_deref() == Some(a.key().as_str()))
            .or(accounts.first())
            .map(|a| a.name.clone())
    } else {
        None
    };
    axel_core::diagnostics::support_report(&store, id, nick.as_deref()).map_err(err)
}

#[tauri::command(async)]
fn support_report_preview(
    state: State<AppState>,
    id: String,
) -> CmdResult<Vec<axel_core::diagnostics::ReportFile>> {
    build_report(&state, &id)
}

#[tauri::command(async)]
fn support_report_save(state: State<AppState>, id: String, path: String) -> CmdResult<()> {
    let files = build_report(&state, &id)?;
    axel_core::diagnostics::write_zip(&files, std::path::Path::new(&path)).map_err(err)
}

#[tauri::command]
async fn storage_overview(
    state: State<'_, AppState>,
) -> CmdResult<Vec<axel_core::diagnostics::StoragePart>> {
    let data = state.data.clone();
    tauri::async_runtime::spawn_blocking(move || axel_core::diagnostics::storage(&data))
        .await
        .map_err(|e| e.to_string())
}

/// Сколько места сберегло общее хранилище файлов сборок (одинаковые моды лежат один раз).
#[tauri::command]
async fn files_saved(state: State<'_, AppState>) -> CmdResult<u64> {
    let data = state.data.clone();
    tauri::async_runtime::spawn_blocking(move || {
        axel_core::filestore::saved_bytes(&InstanceStore::new(data))
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn cache_clean(state: State<'_, AppState>) -> CmdResult<u64> {
    // Распакованные natives нужны запущенной игре.
    if !state.registry.running_ids().is_empty() {
        return Err("Сначала закройте все запущенные игры".into());
    }
    let data = state.data.clone();
    tauri::async_runtime::spawn_blocking(move || axel_core::diagnostics::clean_cache(&data))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)
}

#[derive(Serialize)]
struct FirstRunInfo {
    data_dir: String,
    free_bytes: Option<u64>,
    javas: Vec<axel_core::java::JavaInstall>,
}

#[tauri::command]
async fn first_run_info(state: State<'_, AppState>) -> CmdResult<FirstRunInfo> {
    let data = state.data.clone();
    let root = data.root().to_path_buf();
    Ok(FirstRunInfo {
        data_dir: root.display().to_string(),
        free_bytes: tauri::async_runtime::spawn_blocking(move || {
            axel_core::paths::free_space(&root)
        })
        .await
        .ok()
        .flatten(),
        javas: axel_core::java::discover(Some(&data)).await,
    })
}

/// Мастер пройден: запомнить язык и больше не показывать.
#[tauri::command]
fn first_run_done(state: State<AppState>, language: String) -> CmdResult<()> {
    let mut g = GlobalSettings::load(&state.data).map_err(err)?;
    g.first_run_done = true;
    g.language = if language == "en" {
        "en".into()
    } else {
        "ru".into()
    };
    g.save(&state.data).map_err(err)
}

#[tauri::command]
fn bisect_status(
    state: State<AppState>,
    id: String,
) -> CmdResult<Option<axel_core::mods::bisect::Bisect>> {
    axel_core::mods::bisect::load(&InstanceStore::new(state.data.clone()), &id).map_err(err)
}

/// Начать (`start`), ответить (`answer`) или прекратить поиск виновника краша.
#[tauri::command]
fn bisect_step(
    state: State<AppState>,
    id: String,
    action: String,
    crashed: Option<bool>,
) -> CmdResult<Option<axel_core::mods::bisect::Step>> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    let store = InstanceStore::new(state.data.clone());
    use axel_core::mods::bisect;
    match action.as_str() {
        "start" => bisect::start(&store, &id).map(|b| Some(bisect::Step::Next { state: b })),
        "answer" => bisect::answer(&store, &id, crashed.unwrap_or(true)).map(Some),
        _ => bisect::cancel(&store, &id).map(|_| None),
    }
    .map_err(err)
}

/// Новая версия Axel' на GitHub (если проверка включена). Ошибки сети — не повод мешать.
/// Можно ли обновиться прямо из лаунчера: Windows и macOS, на Linux — только AppImage
/// (пакеты .deb и .rpm обновляет система).
#[tauri::command]
fn launcher_can_self_update() -> bool {
    // Портативную версию обновление поставило бы установщиком в Program Files, мимо папки с ней.
    if axel_core::relocate::portable_root().is_some() {
        return false;
    }
    !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some()
}

/// Скачать и поставить версию `tag` (идея 26): файл обновления проверяется по подписи
/// ключом из tauri.conf.json, потом лаунчер перезапускается. Миры и сборки не трогаются.
#[tauri::command]
async fn launcher_install_update(app: tauri::AppHandle, tag: String) -> CmdResult<()> {
    use tauri_plugin_updater::UpdaterExt;
    if !tag.starts_with('v')
        || !tag[1..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err("Неверная версия".into());
    }
    let url = tauri::Url::parse(&format!(
        "{}/download/{tag}/latest.json",
        axel_core::updates::RELEASES_URL
    ))
    .map_err(|e| e.to_string())?;
    let update = app
        .updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        // Ставим ту версию, что выбрал игрок, даже если она старше: так можно откатиться со
        // сломанного выпуска. Та же самая версия не ставится заново.
        .version_comparator(|current, update| update.version != current)
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| format!("Не удалось проверить обновление: {e}"))?
        .ok_or("Эта версия Axel' уже стоит")?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("Обновление не установилось: {e}"))?;
    app.restart();
}

#[tauri::command]
async fn launcher_update(
    state: State<'_, AppState>,
) -> CmdResult<Option<axel_core::updates::Release>> {
    let g = GlobalSettings::load(&state.data).unwrap_or_default();
    if !g.check_launcher_updates {
        return Ok(None);
    }
    Ok(axel_core::updates::latest(&g.update_channel)
        .await
        .unwrap_or(None))
}

#[tauri::command]
fn servers_list(state: State<AppState>, id: String) -> CmdResult<Vec<axel_core::servers::Server>> {
    let store = InstanceStore::new(state.data.clone());
    let game = store.game_dir(&id).map_err(err)?;
    // Общий список линейки — пока игра этой сборки не запущена (она сама перепишет файл при выходе).
    if let Ok(inst) = store.get(&id)
        && inst.external_game_dir.is_none()
        && !state.registry.is_running(&id)
    {
        let _ = axel_core::servers::sync_in(
            &state.data,
            &store.dir(&id).map_err(err)?,
            &game,
            &inst.game_version,
        );
    }
    axel_core::servers::read(&game).map_err(err)
}

#[tauri::command]
fn servers_save(
    state: State<AppState>,
    id: String,
    servers: Vec<axel_core::servers::Server>,
) -> CmdResult<()> {
    // Игра перезаписывает servers.dat при выходе — правки во время игры потерялись бы.
    if state.registry.is_running(&id) {
        return Err(
            "Сначала закройте игру в этой сборке: она перезапишет список при выходе".into(),
        );
    }
    let store = InstanceStore::new(state.data.clone());
    let game = store.game_dir(&id).map_err(err)?;
    axel_core::servers::write(&game, &servers).map_err(err)?;
    if let Ok(inst) = store.get(&id)
        && inst.external_game_dir.is_none()
    {
        axel_core::servers::sync_out(
            &state.data,
            &store.dir(&id).map_err(err)?,
            &game,
            &inst.game_version,
        )
        .map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
fn server_tags(
    state: State<AppState>,
    id: String,
) -> CmdResult<std::collections::BTreeMap<String, Vec<String>>> {
    Ok(axel_core::servers::load_tags(
        &InstanceStore::new(state.data.clone())
            .dir(&id)
            .map_err(err)?,
    ))
}

#[tauri::command]
fn server_set_tags(
    state: State<AppState>,
    id: String,
    ip: String,
    tags: Vec<String>,
) -> CmdResult<()> {
    let dir = InstanceStore::new(state.data.clone())
        .dir(&id)
        .map_err(err)?;
    axel_core::servers::set_tags(&dir, &ip, &tags).map_err(err)
}

#[tauri::command]
async fn server_ping(address: String) -> CmdResult<axel_core::servers::Status> {
    axel_core::servers::ping(&address).await.map_err(err)
}

#[derive(Serialize)]
struct ImportSources {
    found: Vec<axel_core::launchers::Found>,
    official: Option<String>,
}

/// Сборки Prism, MultiMC, CurseForge App, ATLauncher, Technic и FTB App на этом компьютере.
#[tauri::command]
async fn import_sources() -> ImportSources {
    tauri::async_runtime::spawn_blocking(|| ImportSources {
        found: axel_core::launchers::find_all(),
        official: axel_core::import::official_minecraft_dir().map(|p| p.display().to_string()),
    })
    .await
    .unwrap_or(ImportSources {
        found: Vec::new(),
        official: None,
    })
}

#[tauri::command]
async fn import_path(
    state: State<'_, AppState>,
    path: String,
    skip_optional: Option<Vec<String>>,
    // Сборка из каталога Modrinth: запомнить проект и версию для обновлений.
    project_id: Option<String>,
    version_id: Option<String>,
) -> CmdResult<axel_core::import::ImportResult> {
    let store = InstanceStore::new(state.data.clone());
    let p = std::path::PathBuf::from(&path);
    let r = import_any(&store, &p, skip_optional, project_id, version_id).await?;
    // Файлы из архива модпака и копии из Prism — тоже в общее хранилище (как скачанные).
    let _ = axel_core::filestore::adopt_instance(&store, &r.instance.id);
    Ok(r)
}

async fn import_any(
    store: &InstanceStore,
    p: &std::path::Path,
    skip_optional: Option<Vec<String>>,
    project_id: Option<String>,
    version_id: Option<String>,
) -> CmdResult<axel_core::import::ImportResult> {
    let (store, p) = (store, p.to_path_buf());
    if p.is_dir() {
        axel_core::launchers::import(store, &p).map_err(err)
    } else if p.extension().is_some_and(|e| e == "mrpack") {
        let mut r = axel_core::import::import_mrpack(
            store,
            &p,
            &skip_optional.unwrap_or_default(),
            &Cancel::new(),
        )
        .await
        .map_err(err)?;
        if let Some(pack) = r.instance.pack.as_mut()
            && project_id.is_some()
        {
            pack.project_id = project_id;
            pack.version_id = version_id;
            store.save(&r.instance).map_err(err)?;
        }
        Ok(r)
    } else if p.extension().is_some_and(|e| e == "zip") {
        axel_core::import::import_curseforge(store, &p).map_err(err)
    } else {
        Err("Поддерживаются папка сборки другого лаунчера, .mrpack и .zip CurseForge".into())
    }
}

#[derive(Serialize)]
struct PackVersion {
    path: Option<String>,
    version_id: String,
    version_number: String,
    changelog: Option<String>,
}

#[tauri::command]
async fn modpack_search(
    query: String,
    offset: u32,
    filters: Option<axel_core::catalog::Filters>,
) -> CmdResult<axel_core::catalog::SearchResult> {
    axel_core::catalog::search(
        &query,
        axel_core::catalog::ProjectType::Modpack,
        &[],
        "",
        offset,
        &filters.unwrap_or_default(),
    )
    .await
    .map_err(err)
}

/// Скачать .mrpack сборки (версию или новейшую по каналу) во временную папку.
#[tauri::command]
async fn pack_download(
    state: State<'_, AppState>,
    project_id: String,
    version_id: Option<String>,
    channel: Option<axel_core::catalog::Channel>,
) -> CmdResult<PackVersion> {
    let (path, v) = axel_core::import::download_pack(
        &state.data,
        &project_id,
        version_id.as_deref(),
        channel.unwrap_or_default(),
        &Cancel::new(),
    )
    .await
    .map_err(err)?;
    Ok(PackVersion {
        path: Some(path.display().to_string()),
        version_id: v.id,
        version_number: v.version_number,
        changelog: v.changelog,
    })
}

#[tauri::command]
async fn pack_check(state: State<'_, AppState>, id: String) -> CmdResult<Option<PackVersion>> {
    let v = axel_core::import::pack_update_check(&InstanceStore::new(state.data.clone()), &id)
        .await
        .map_err(err)?;
    Ok(v.map(|v| PackVersion {
        path: None,
        version_id: v.id,
        version_number: v.version_number,
        changelog: v.changelog,
    }))
}

#[tauri::command]
fn pack_settings(
    state: State<AppState>,
    id: String,
    channel: axel_core::catalog::Channel,
    pinned: bool,
) -> CmdResult<Instance> {
    let store = InstanceStore::new(state.data.clone());
    let mut inst = store.get(&id).map_err(err)?;
    let pack = inst.pack.as_mut().ok_or("Сборка сделана не из модпака")?;
    pack.channel = channel;
    pack.pinned = pinned;
    store.save(&inst).map_err(err)?;
    Ok(inst)
}

/// Картинки со страницы проекта Modrinth (предпросмотр модпака), главная первой.
#[tauri::command]
async fn catalog_gallery(project_id: String) -> CmdResult<Vec<String>> {
    let mut g = axel_core::catalog::project(&project_id)
        .await
        .map_err(err)?
        .gallery;
    g.sort_by_key(|i| !i.featured);
    Ok(g.into_iter().take(8).map(|i| i.url).collect())
}

#[tauri::command(async)]
fn mrpack_preview(path: String) -> CmdResult<axel_core::import::MrpackPreview> {
    axel_core::import::preview_mrpack(std::path::Path::new(&path)).map_err(err)
}

#[tauri::command]
fn pack_update_plan(
    state: State<AppState>,
    id: String,
    path: String,
) -> CmdResult<axel_core::import::PackUpdatePlan> {
    axel_core::import::plan_pack_update(
        &InstanceStore::new(state.data.clone()),
        &id,
        std::path::Path::new(&path),
    )
    .map_err(err)
}

#[tauri::command]
async fn pack_update_apply(
    state: State<'_, AppState>,
    id: String,
    path: String,
    skip_optional: Vec<String>,
    version_id: Option<String>,
) -> CmdResult<axel_core::snapshot::SnapshotInfo> {
    if state.registry.is_running(&id) {
        return Err("Сначала закройте игру в этой сборке".into());
    }
    axel_core::import::apply_pack_update(
        &InstanceStore::new(state.data.clone()),
        &id,
        std::path::Path::new(&path),
        &skip_optional,
        version_id.as_deref(),
        &Cancel::new(),
    )
    .await
    .map_err(err)
}

#[derive(Serialize)]
struct ExportDone {
    linked: usize,
    bundled: Vec<String>,
    report_path: String,
}

/// Экспорт сборки в .mrpack или .zip CurseForge (по расширению) и отчёт для автора
/// (лицензии — с Modrinth, без сети «?»).
#[tauri::command]
async fn export_pack(
    state: State<'_, AppState>,
    id: String,
    path: String,
    name: String,
    version: String,
) -> CmdResult<ExportDone> {
    let store = InstanceStore::new(state.data.clone());
    let out = std::path::PathBuf::from(&path);
    let report = if out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        axel_core::import::export_curseforge(&store, &id, &out, &name, &version)
    } else {
        axel_core::import::export_mrpack(&store, &id, &out, &name, &version)
    }
    .map_err(err)?;
    let ids: Vec<String> = report
        .mods
        .iter()
        .filter_map(|m| m.project_id.clone())
        .collect();
    let licenses = axel_core::catalog::projects(&ids)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| Some((p.id, p.license?.id)))
        .collect();
    let md = axel_core::import::modpack_report(&name, &version, &report, &licenses);
    let report_path = out.with_extension("md");
    std::fs::write(&report_path, md).map_err(|e| e.to_string())?;
    Ok(ExportDone {
        linked: report.linked,
        bundled: report.bundled,
        report_path: report_path.display().to_string(),
    })
}

#[tauri::command]
fn link_minecraft(
    state: State<AppState>,
    path: String,
    name: String,
    game_version: String,
    loader: String,
) -> CmdResult<axel_core::import::ImportResult> {
    let store = InstanceStore::new(state.data.clone());
    let kind = LoaderKind::parse(&loader).map_err(err)?;
    axel_core::import::link_existing(
        &store,
        std::path::Path::new(&path),
        &name,
        &game_version,
        kind,
        None,
    )
    .map_err(err)
}

/// Что будет, если сделать папкой данных `path`.
#[tauri::command]
async fn data_dir_check(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<axel_core::relocate::Check> {
    let cur = state.data.root().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        axel_core::relocate::check(&cur, std::path::Path::new(&path))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(err)
}

/// Сменить папку данных и перезапустить лаунчер. Ход копирования — событие `data-move`.
#[tauri::command]
async fn data_dir_change(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    target: String,
    mode: axel_core::relocate::Mode,
) -> CmdResult<()> {
    if !state.registry.running_ids().is_empty() {
        return Err("Сначала закройте игру".into());
    }
    if axel_core::relocate::portable_root().is_some() {
        return Err(
            "В портативной версии данные всегда лежат рядом с программой, в папке data".into(),
        );
    }
    let cur = state.data.root().to_path_buf();
    let emitter = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let last = std::sync::atomic::AtomicU64::new(u64::MAX);
        axel_core::relocate::relocate(&cur, std::path::Path::new(&target), mode, &|done, total| {
            // Сообщаем не чаще, чем раз на процент: файлов бывают десятки тысяч.
            let pct = done * 100 / total.max(1);
            if last.swap(pct, std::sync::atomic::Ordering::Relaxed) != pct {
                let _ = emitter.emit("data-move", (done, total));
            }
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(err)?;
    app.restart()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
const TRAY_ID: &str = "main";

/// Меню значка в трее (идея 57): три последние сборки, «Открыть», «Выйти». Подписи присылает
/// окно на текущем языке.
fn tray_menu(
    app: &tauri::AppHandle,
    recent: &[(String, String)],
    open: &str,
    quit: &str,
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    let menu = Menu::new(app)?;
    for (id, name) in recent.iter().take(3) {
        menu.append(&MenuItem::with_id(
            app,
            format!("launch:{id}"),
            format!("▶ {name}"),
            true,
            None::<&str>,
        )?)?;
    }
    if !recent.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    menu.append(&MenuItem::with_id(app, "open", open, true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", quit, true, None::<&str>)?)?;
    Ok(menu)
}

/// Показать главное окно: развернуть, если свёрнуто, и вывести вперёд.
fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Обновить меню трея: последние сборки и подписи на языке окна.
#[tauri::command]
fn tray_update(
    app: tauri::AppHandle,
    recent: Vec<(String, String)>,
    open: String,
    quit: String,
) -> CmdResult<()> {
    let menu = tray_menu(&app, &recent, &open, &quit).map_err(|e| e.to_string())?;
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        tray.set_menu(Some(menu)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Окно на время игры (идея 30): `minimize` — свернуть, `hide` — спрятать в трей, `show` — вернуть.
#[tauri::command]
fn main_window(app: tauri::AppHandle, action: String) -> CmdResult<()> {
    let w = app.get_webview_window("main").ok_or("Нет главного окна")?;
    match action.as_str() {
        "minimize" => w.minimize().map_err(|e| e.to_string()),
        "hide" => w.hide().map_err(|e| e.to_string()),
        "show" => {
            show_main(&app);
            Ok(())
        }
        _ => Err(format!("Неизвестное действие с окном: {action}")),
    }
}

// ---------- Друзья (1.1.1) ----------

/// Ник для друзей — аккаунта по умолчанию (или первого).
fn my_nick(data: &DataDir) -> String {
    let g = GlobalSettings::load(data).unwrap_or_default();
    let accounts = AccountStore::new(data, &KeyringStore)
        .list()
        .unwrap_or_default();
    accounts
        .iter()
        .find(|a| g.default_account.as_deref() == Some(a.key().as_str()))
        .or(accounts.first())
        .map_or_else(|| "Player".into(), |a| a.name.clone())
}

/// Поднять узел друзей в фоне; события — `friend-event`.
fn start_friends(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let (data, slot) = (state.data.clone(), state.friends.clone());
    let emitter = app.clone();
    tauri::async_runtime::spawn(async move {
        let show = GlobalSettings::load(&data)
            .map(|g| g.show_presence)
            .unwrap_or(true);
        let on_event: axel_core::friends::EventFn = Arc::new(move |e| {
            let _ = emitter.emit("friend-event", e);
        });
        if let Ok(node) =
            axel_core::friends::Node::start(data.clone(), my_nick(&data), show, on_event).await
        {
            *slot.lock().unwrap() = Some(node);
        }
    });
}

fn friends_node(state: &AppState) -> CmdResult<Arc<axel_core::friends::Node>> {
    state
        .friends
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "Друзья ещё подключаются, попробуйте через минуту".into())
}

#[derive(Serialize)]
struct FriendsInfo {
    /// Свой UID; `None`, пока узел не поднялся.
    uid: Option<String>,
    book: axel_core::friends::Book,
}

#[tauri::command]
fn friends_info(state: State<AppState>) -> FriendsInfo {
    let node = state.friends.lock().unwrap().clone();
    match node {
        Some(n) => FriendsInfo {
            uid: Some(n.uid()),
            book: n.book(),
        },
        None => FriendsInfo {
            uid: None,
            book: axel_core::friends::Book::load(&state.data),
        },
    }
}

#[tauri::command]
async fn friends_add(
    state: State<'_, AppState>,
    uid: String,
) -> CmdResult<axel_core::friends::Person> {
    friends_node(&state)?.add(&uid).await.map_err(err)
}

#[tauri::command]
async fn friends_accept(state: State<'_, AppState>, key: String) -> CmdResult<()> {
    friends_node(&state)?.accept(&key).await.map_err(err)
}

#[tauri::command]
fn friends_decline(state: State<AppState>, key: String) -> CmdResult<()> {
    friends_node(&state)?.decline(&key);
    Ok(())
}

#[tauri::command]
async fn friends_remove(state: State<'_, AppState>, key: String) -> CmdResult<()> {
    friends_node(&state)?.remove(&key).await;
    Ok(())
}

#[tauri::command]
async fn friends_invite(state: State<'_, AppState>, key: String, code: String) -> CmdResult<()> {
    friends_node(&state)?.invite(&key, &code).await.map_err(err)
}

#[derive(Serialize)]
struct FriendStatus {
    key: String,
    online: bool,
    playing: Option<String>,
    server: Option<String>,
    /// Название сервера, если он есть в списке серверов одной из ваших сборок.
    known_server: Option<String>,
}

/// Адрес сервера без порта по умолчанию и без регистра: `Mc.Example.org:25565` = `mc.example.org`.
fn server_key(addr: &str) -> String {
    let a = addr.trim().to_ascii_lowercase();
    a.strip_suffix(":25565").map(str::to_string).unwrap_or(a)
}

/// Серверы из списков всех сборок: адрес → название.
fn my_servers(data: &DataDir) -> std::collections::HashMap<String, String> {
    let store = InstanceStore::new(data.clone());
    let mut out = std::collections::HashMap::new();
    for inst in store.list().map(|(l, _)| l).unwrap_or_default() {
        let Ok(game) = store.game_dir(&inst.id) else {
            continue;
        };
        for s in axel_core::servers::read(&game).unwrap_or_default() {
            out.entry(server_key(&s.ip)).or_insert(s.name);
        }
    }
    out
}

/// Статус друзей (опрашивается раз в минуту).
#[tauri::command]
async fn friends_statuses(state: State<'_, AppState>) -> CmdResult<Vec<FriendStatus>> {
    let node = friends_node(&state)?;
    let list = node.statuses().await;
    let servers = my_servers(&state.data);
    Ok(list
        .into_iter()
        .map(|(key, st)| {
            let (online, p) = match st {
                Some((_, p)) => (true, p),
                None => (false, Default::default()),
            };
            FriendStatus {
                key,
                online,
                known_server: p
                    .server
                    .as_deref()
                    .and_then(|s| servers.get(&server_key(s)).cloned()),
                playing: p.playing,
                server: p.server,
            }
        })
        .collect())
}

pub fn run() {
    if let Some(root) = axel_core::relocate::resolve_root() {
        axel_core::diagnostics::install_panic_hook(root);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let root = axel_core::relocate::resolve_root()
                .ok_or("Не удалось определить домашнюю папку")?;
            let data = DataDir::open(root)?;
            if let Ok(g) = GlobalSettings::load(&data) {
                axel_core::download::throttle().set_limit_kbps(g.download_limit_kbps.into());
            }
            // Миры и скриншоты сборок — вне папок сборок (переносит и старые, см. worlds::ensure_store).
            InstanceStore::new(data.clone()).ensure_stores();
            // Видеокарта определяется заранее: вкладка шейдеров спрашивает её без ожидания.
            std::thread::spawn(|| {
                axel_core::hardware::detect();
            });
            // История: записать сборки, изменённые, пока лаунчер был закрыт (в фоне).
            let d = data.clone();
            std::thread::spawn(move || {
                let store = InstanceStore::new(d);
                if let Ok((list, _)) = store.list() {
                    for inst in list {
                        let _ = axel_core::history::record(&store, &inst.id);
                    }
                }
                // Общее хранилище файлов: перевести старые сборки один раз, убрать ненужное.
                axel_core::filestore::adopt_all_once(&store);
                let _ = axel_core::filestore::gc(&store);
            });
            // Корзина: сборки, пролежавшие дольше срока из настроек, удаляются (рецепт — в истории).
            let days = GlobalSettings::load(&data)
                .map(|g| g.trash_days)
                .unwrap_or(30);
            axel_core::trash::purge_expired(
                &InstanceStore::new(data.clone()),
                days,
                axel_core::instance::now(),
            );
            // Правила Mod Doctor: сначала кеш, свежие — в фоне (не чаще раза в сутки).
            axel_core::mods::rules::load_cached(&data);
            let d = data.clone();
            tauri::async_runtime::spawn(async move {
                let _ = axel_core::mods::rules::refresh(&d).await;
            });
            // Сборка разработчика отмечена в названии окна (вместо полосы сверху).
            if launch::DEV_LAUNCH
                && let Some(w) = app.get_webview_window("main")
            {
                let _ = w.set_title("Axel' Dev");
            }
            // Значок в трее: левый клик открывает окно, меню — последние сборки.
            {
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
                let mut tray = TrayIconBuilder::with_id(TRAY_ID)
                    .tooltip("Axel'")
                    .menu(&tray_menu(app.handle(), &[], "Открыть Axel'", "Выйти")?)
                    .show_menu_on_left_click(false)
                    .on_menu_event(|app, e| match e.id().as_ref() {
                        "open" => show_main(app),
                        "quit" => app.exit(0),
                        id => {
                            if let Some(inst) = id.strip_prefix("launch:") {
                                let _ = app.emit("tray-launch", inst);
                            }
                        }
                    })
                    .on_tray_icon_event(|tray, e| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = e
                        {
                            show_main(tray.app_handle());
                        }
                    });
                if let Some(icon) = app.default_window_icon() {
                    tray = tray.icon(icon.clone());
                }
                tray.build(app)?;
            }
            app.manage(AppState {
                data,
                registry: LaunchRegistry::default(),
                login_cancel: Mutex::new(None),
                translator_cancel: Mutex::new(None),
                assistant_cancel: Mutex::new(None),
                room: Mutex::new(None),
                history_pending: Arc::default(),
                friends: Arc::default(),
                world_shares: Mutex::default(),
                map_assets: Mutex::default(),
            });
            start_friends(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            tray_update,
            launcher_can_self_update,
            launcher_install_update,
            main_window,
            app_info,
            room_create,
            room_new_code,
            room_offer,
            room_copy,
            room_changes,
            room_update,
            room_diagnose,
            room_last_code,
            room_join,
            room_leave,
            list_instances,
            launch_history,
            create_instance,
            trash_instance,
            update_instance,
            launch_settings,
            global_settings,
            global_settings_default,
            save_global_settings,
            list_versions,
            version_info,
            loader_versions,
            profiles_compare,
            launch_instance,
            stop_instance,
            preview_command,
            open_instance_folder,
            read_log_file,
            list_accounts,
            remove_account,
            account_avatar,
            set_default_account,
            room_meet,
            friends_info,
            friends_add,
            friends_accept,
            friends_decline,
            friends_remove,
            friends_invite,
            friends_statuses,
            microsoft_start,
            microsoft_finish,
            ely_login,
            ely_login_password,
            cancel_login,
            open_link,
            mods_view,
            mods_toggle,
            mods_remove,
            mods_pin,
            mods_add_files,
            optifine_find,
            optifine_add,
            cf_changelog,
            catalog_search,
            catalog_installed,
            data_dir_check,
            data_dir_change,
            mods_plan_install,
            mods_plan_fps,
            mods_check_updates,
            mods_apply,
            snapshots_list,
            snapshot_create,
            snapshot_diff,
            snapshot_restore,
            snapshot_pin,
            worlds_list,
            worlds_all,
            history_touch,
            history_items,
            history_timeline,
            history_restore,
            history_compare,
            history_world_backups,
            history_restore_worlds,
            instance_stats,
            stats_all,
            trash_list,
            trash_restore,
            trash_delete,
            worlds_foreign,
            world_adopt,
            world_backup,
            backup_copy_pending,
            backup_copy_resolve,
            map_open,
            map_atlas,
            map_columns,
            map_hires,
            world_notes,
            world_notes_save,
            world_restore,
            world_share_start,
            world_share_stop,
            world_shares,
            world_peek,
            world_receive,
            clone_instance,
            migrate_plan,
            java_update_check,
            traffic_saving,
            migrate_apply,
            disk_usage,
            copy_between,
            servers_list,
            server_tags,
            server_set_tags,
            account_skin,
            instance_covers,
            instance_shots,
            instance_shot_preview,
            instance_set_cover_file,
            themes_list,
            skin_textures,
            news_minecraft,
            news_minecraft_body,
            news_axel,
            skins_library,
            skin_add_file,
            skin_add_current,
            skin_update,
            skin_delete,
            skin_save_file,
            skin_apply_microsoft,
            skin_capes,
            smoothness_get,
            memory_suggestion,
            skin_set_cape,
            theme_save,
            theme_delete,
            theme_import,
            theme_export,
            theme_image,
            launcher_update,
            bisect_status,
            bisect_step,
            mrpack_preview,
            catalog_gallery,
            modpack_search,
            pack_download,
            pack_check,
            pack_settings,
            export_pack,
            pack_update_plan,
            pack_update_apply,
            first_run_info,
            first_run_done,
            crash_reports,
            crash_report_read,
            support_report_preview,
            support_report_save,
            storage_overview,
            files_saved,
            cache_clean,
            options_view,
            graphics_suggest,
            options_set,
            options_preset_save,
            options_preset_apply,
            options_layout_export,
            options_layout_import,
            downloads_pause,
            memory_advice,
            configs_list,
            configs_search,
            config_read,
            config_preview,
            config_save,
            config_history,
            config_history_read,
            mods_groups,
            mods_set_group,
            mods_toggle_group,
            mods_auto_groups,
            resources_list,
            resources_set_enabled,
            shader_set,
            resource_remove,
            resource_install,
            russify_find,
            russify_translate,
            translator_status,
            translator_install,
            translator_cancel,
            assistant_status,
            assistant_install,
            assistant_cancel,
            assistant_remove,
            assistant_ask,
            assistant_apply,
            move_game_dir,
            servers_save,
            server_ping,
            import_sources,
            import_path,
            link_minecraft,
        ])
        .run(tauri::generate_context!())
        .expect("ошибка запуска приложения Axel'");
}

#[cfg(test)]
mod tests {
    use super::link_allowed;

    #[test]
    fn links_stop_at_address_boundary() {
        assert!(link_allowed("https://ely.by"));
        assert!(link_allowed("https://ely.by/oauth2/v1"));
        assert!(link_allowed(
            "https://github.com/Hewako/axel-launcher/releases/tag/v0.2.0"
        ));
        assert!(link_allowed("https://www.microsoft.com/link?otc=ABC"));
        assert!(link_allowed("https://modrinth.com/project/sodium"));
        // Кнопка «Скачать» новой версии (updates::download_url).
        assert!(link_allowed(
            "https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-macOS.dmg"
        ));
        assert!(!link_allowed("https://ely.by.evil.com/login"));
        assert!(!link_allowed(
            "https://github.com/Hewako/axel-launcher-evil"
        ));
        assert!(!link_allowed("https://evil.com/?https://ely.by"));
        assert!(!link_allowed("http://ely.by"));
    }
}
