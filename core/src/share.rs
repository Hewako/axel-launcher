//! «Скопировать сборку» в комнате: гость получает от хозяина рецепт сборки и делает у себя такую
//! же — название, версия игры и загрузчика, моды, ресурспаки, шейдеры (включённые и выключенные),
//! порядок ресурспаков. По желанию — настройки модов (config), список серверов, скрипты KubeJS и
//! defaultconfigs. Память, Java, размер окна и остальной options.txt не копируются никогда.
//!
//! Моды с Modrinth и CurseForge гость качает с источника, остальное передаёт хозяин. Каждый файл
//! сверяется по SHA-1 и размеру, JAR проверяются на заражение. Пути из рецепта не выводят за
//! пределы своих папок. Решения владельца 05.12.2026, docs/plans/release-1.1.md.
//!
//! Протокол — по одному запросу на соединение: строка `<код> R` (рецепт) или `<код> F <sha1>`
//! (файл). Ответ: `+` или `-`, длина (8 байт, big-endian) и данные.

use crate::download::{Cancel, Expected, Task, Verify};
use crate::error::{Error, IoContext, Result};
use crate::history::{self, RecipeFile};
use crate::instance::{Instance, InstanceStore};
use crate::loader::LoaderKind;
use crate::metadata::sha1_hex;
use crate::mods::lock::PackLock;
use crate::paths::DataDir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Мод, ресурспак или шейдер больше этого не передаётся.
pub const MAX_FILE: u64 = 1 << 30;
/// Рецепт больше этого — испорчен.
const MAX_OFFER: u64 = 16 << 20;
/// Файл настроек или скрипт больше этого не передаётся (у модов в config бывают кеши).
const EXTRA_MAX: u64 = 8 << 20;
/// Файлов настроек и скриптов не больше этого.
const EXTRA_COUNT: usize = 5000;
const CONTENT_DIRS: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];

/// Что ещё можно скопировать кроме модов.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Настройки модов: `config/`.
    Config,
    /// Список серверов: `servers.dat`.
    Servers,
    /// Скрипты и настройки по умолчанию: `kubejs/`, `defaultconfigs/`.
    Scripts,
}

impl Group {
    /// Может ли файл с таким путём относиться к группе.
    fn allows(self, path: &str) -> bool {
        match self {
            Group::Config => path.starts_with("config/"),
            Group::Servers => path == "servers.dat",
            Group::Scripts => path.starts_with("kubejs/") || path.starts_with("defaultconfigs/"),
        }
    }
}

/// Файл настроек или скрипт хозяина.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extra {
    pub group: Group,
    pub path: String,
    pub sha1: String,
    pub size: u64,
}

/// Сборка хозяина, как её видит гость.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Offer {
    /// ID сборки у хозяина.
    pub host_id: String,
    pub name: String,
    pub game_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub files: Vec<RecipeFile>,
    pub extras: Vec<Extra>,
    /// Строка `resourcePacks` из options.txt хозяина: порядок и выбор ресурспаков.
    pub resource_packs: Option<String>,
}

/// Сколько файлов и места в группе.
#[derive(Debug, Clone, Serialize)]
pub struct GroupInfo {
    pub group: Group,
    pub files: usize,
    pub size: u64,
}

/// Коротко о сборке хозяина — для окна «Скопировать сборку».
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub name: String,
    pub game_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub mods: usize,
    pub resourcepacks: usize,
    pub shaders: usize,
    pub size: u64,
    pub groups: Vec<GroupInfo>,
}

impl Offer {
    pub fn summary(&self) -> Summary {
        let count = |dir: &str| {
            self.files
                .iter()
                .filter(|f| f.path.starts_with(&format!("{dir}/")))
                .count()
        };
        let groups = [Group::Config, Group::Servers, Group::Scripts]
            .into_iter()
            .filter_map(|g| {
                let of: Vec<_> = self.extras.iter().filter(|e| e.group == g).collect();
                (!of.is_empty()).then(|| GroupInfo {
                    group: g,
                    files: of.len(),
                    size: of.iter().map(|e| e.size).sum(),
                })
            })
            .collect();
        Summary {
            name: self.name.clone(),
            game_version: self.game_version.clone(),
            loader: self.loader,
            loader_version: self.loader_version.clone(),
            mods: count("mods"),
            resourcepacks: count("resourcepacks"),
            shaders: count("shaderpacks"),
            size: self.files.iter().map(|f| f.size).sum(),
            groups,
        }
    }
}

// ── Хозяин ──────────────────────────────────────────────────────────────────────────────

/// Сборка, которую хозяин комнаты даёт скопировать.
/// Знакомство в комнате (1.1.1): получает игрока-гостя, отвечает собой (хозяином).
pub type MeetFn =
    Arc<dyn Fn(crate::friends::Person) -> Option<crate::friends::Person> + Send + Sync>;

pub struct Host {
    store: InstanceStore,
    /// Сборка, которую можно скопировать; `None` — хозяин сборкой не делится.
    id: Option<String>,
    meet: Option<MeetFn>,
    /// Файлы последнего отданного рецепта: SHA-1 → путь. Отдаются только они.
    files: Mutex<HashMap<String, PathBuf>>,
}

impl Host {
    pub fn new(data: DataDir, id: Option<&str>, meet: Option<MeetFn>) -> Result<Arc<Self>> {
        if let Some(id) = id {
            crate::instance::validate_id(id)?;
        }
        Ok(Arc::new(Self {
            store: InstanceStore::new(data),
            id: id.map(str::to_string),
            meet,
            files: Mutex::new(HashMap::new()),
        }))
    }

    /// Рецепт сборки сейчас (сборка могла измениться с прошлого запроса).
    pub fn offer(&self) -> Result<Offer> {
        let id = self
            .id
            .as_deref()
            .ok_or_else(|| Error::invalid("Хозяин комнаты не делится сборкой."))?;
        let recipe = history::build(&self.store, id)?;
        let game = self.store.game_dir(id)?;
        let mut map = HashMap::new();
        for f in &recipe.files {
            map.insert(f.sha1.clone(), game.join(&f.path));
        }
        let mut extras = Vec::new();
        for (dir, group) in [
            ("config", Group::Config),
            ("kubejs", Group::Scripts),
            ("defaultconfigs", Group::Scripts),
        ] {
            walk(&game.join(dir), &game, group, &mut extras, &mut map);
        }
        let servers = game.join("servers.dat");
        if let Ok(body) = std::fs::read(&servers) {
            let sha1 = sha1_hex(&body);
            map.insert(sha1.clone(), servers);
            extras.push(Extra {
                group: Group::Servers,
                path: "servers.dat".into(),
                sha1,
                size: body.len() as u64,
            });
        }
        *self.files.lock().unwrap() = map;
        let inst = recipe.instance;
        Ok(Offer {
            host_id: id.to_string(),
            name: inst.name,
            game_version: inst.game_version,
            loader: inst.loader,
            loader_version: inst.loader_version,
            files: recipe.files,
            extras,
            resource_packs: resource_packs(&game),
        })
    }

    fn file(&self, sha1: &str) -> Option<PathBuf> {
        self.files.lock().unwrap().get(sha1).cloned()
    }
}

fn walk(
    dir: &Path,
    game: &Path,
    group: Group,
    out: &mut Vec<Extra>,
    map: &mut HashMap<String, PathBuf>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        if out.len() >= EXTRA_COUNT {
            return;
        }
        let p = e.path();
        // Ссылки не идём: они могут вести за пределы папки игры.
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            walk(&p, game, group, out, map);
        } else if ft.is_file() && e.metadata().is_ok_and(|m| m.len() <= EXTRA_MAX) {
            let Ok(body) = std::fs::read(&p) else {
                continue;
            };
            let Ok(rel) = p.strip_prefix(game) else {
                continue;
            };
            let sha1 = sha1_hex(&body);
            map.insert(sha1.clone(), p.clone());
            out.push(Extra {
                group,
                path: rel.to_string_lossy().replace('\\', "/"),
                sha1,
                size: body.len() as u64,
            });
        }
    }
}

/// Строка `resourcePacks:…` из options.txt (без имени ключа).
fn resource_packs(game: &Path) -> Option<String> {
    let text = std::fs::read_to_string(game.join("options.txt")).ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix("resourcePacks:"))
        .map(str::to_string)
}

/// Ответить на один запрос гостя. `code` — код комнаты: без него ничего не отдаётся.
pub async fn serve<S: AsyncRead + AsyncWrite + Unpin>(host: Arc<Host>, code: &str, mut s: S) {
    let Ok(Ok(line)) =
        tokio::time::timeout(std::time::Duration::from_secs(10), read_line(&mut s)).await
    else {
        return;
    };
    let Some((c, req)) = line.split_once(' ') else {
        return;
    };
    if crate::room::normalize_code(c).as_deref() != Some(code) {
        return;
    }
    if req == "R" {
        let h = host.clone();
        let offer = tokio::task::spawn_blocking(move || h.offer()).await;
        match offer {
            Ok(Ok(o)) => {
                let body = serde_json::to_vec(&o).unwrap_or_default();
                let _ = send(&mut s, b'+', &body).await;
            }
            Ok(Err(e)) => {
                let _ = send(&mut s, b'-', e.to_string().as_bytes()).await;
            }
            Err(_) => {}
        }
    } else if let Some(json) = req.strip_prefix("I ") {
        // Знакомство: гость прислал себя, отвечаем собой.
        let me = serde_json::from_str(json)
            .ok()
            .and_then(|p| host.meet.as_ref().and_then(|m| m(p)));
        let _ = match me {
            Some(me) => send(&mut s, b'+', &serde_json::to_vec(&me).unwrap_or_default()).await,
            None => send(&mut s, b'-', b"no friends").await,
        };
    } else if let Some(sha1) = req.strip_prefix("F ") {
        let Some(path) = host.file(sha1) else {
            let _ = send(&mut s, b'-', b"no such file").await;
            return;
        };
        let Ok(mut f) = tokio::fs::File::open(&path).await else {
            let _ = send(&mut s, b'-', b"no such file").await;
            return;
        };
        let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
        let mut head = vec![b'+'];
        head.extend_from_slice(&len.to_be_bytes());
        if s.write_all(&head).await.is_ok() {
            let _ = tokio::io::copy(&mut (&mut f).take(len), &mut s).await;
            let _ = s.flush().await;
            let _ = s.shutdown().await;
        }
    }
}

async fn read_line<S: AsyncRead + Unpin>(s: &mut S) -> std::io::Result<String> {
    let mut out = Vec::new();
    let mut b = [0u8; 1];
    // Запрос знакомства несёт ник и ключ в JSON — поэтому до 1024 байт.
    while out.len() < 1024 {
        s.read_exact(&mut b).await?;
        if b[0] == b'\n' {
            return String::from_utf8(out).map_err(std::io::Error::other);
        }
        out.push(b[0]);
    }
    Err(std::io::Error::other("слишком длинный запрос"))
}

async fn send<S: AsyncWrite + Unpin>(s: &mut S, status: u8, body: &[u8]) -> std::io::Result<()> {
    let mut msg = vec![status];
    msg.extend_from_slice(&(body.len() as u64).to_be_bytes());
    msg.extend_from_slice(body);
    s.write_all(&msg).await?;
    s.flush().await?;
    s.shutdown().await
}

// ── Гость ───────────────────────────────────────────────────────────────────────────────

fn share_err(reason: impl std::fmt::Display) -> Error {
    Error::Network {
        host: "комната".into(),
        reason: format!("копия сборки: {reason}"),
    }
}

/// Отправить запрос хозяину и прочитать заголовок ответа: поток с данными и их длина.
async fn ask(
    remote: &crate::room::Remote,
    code: &str,
    req: &str,
) -> Result<(Box<dyn AsyncRead + Unpin + Send>, u64)> {
    let mut r = remote.open(&format!("{code} {req}\n")).await?;
    let mut head = [0u8; 9];
    r.read_exact(&mut head).await.map_err(share_err)?;
    let len = u64::from_be_bytes(head[1..].try_into().unwrap_or_default());
    if head[0] != b'+' {
        let mut msg = Vec::new();
        let _ = (&mut r).take(len.min(4096)).read_to_end(&mut msg).await;
        return Err(share_err(String::from_utf8_lossy(&msg)));
    }
    Ok((r, len))
}

/// Познакомиться с хозяином комнаты: отправить себя, получить его.
pub async fn introduce(
    remote: &crate::room::Remote,
    code: &str,
    me: &crate::friends::Person,
) -> Result<crate::friends::Person> {
    let json = serde_json::to_string(me).map_err(|e| Error::parse("игрок", e))?;
    let (r, len) = ask(remote, code, &format!("I {json}")).await?;
    if len > 4096 {
        return Err(share_err("ответ слишком большой"));
    }
    let mut body = Vec::new();
    r.take(len)
        .read_to_end(&mut body)
        .await
        .map_err(share_err)?;
    serde_json::from_slice(&body).map_err(|e| Error::parse("хозяин комнаты", e))
}

/// Получить рецепт сборки хозяина.
pub async fn fetch_offer(remote: &crate::room::Remote, code: &str) -> Result<Offer> {
    let (r, len) = ask(remote, code, "R").await?;
    if len > MAX_OFFER {
        return Err(share_err("рецепт слишком большой"));
    }
    let mut body = Vec::new();
    r.take(len)
        .read_to_end(&mut body)
        .await
        .map_err(share_err)?;
    serde_json::from_slice(&body).map_err(|e| Error::parse("рецепт сборки хозяина", e))
}

/// Скачать у хозяина файл в `dest`, сверив размер и SHA-1.
async fn fetch_file(
    remote: &crate::room::Remote,
    code: &str,
    sha1: &str,
    size: u64,
    dest: &Path,
) -> Result<()> {
    use sha1::{Digest, Sha1};
    let (mut r, len) = ask(remote, code, &format!("F {sha1}")).await?;
    if len != size {
        return Err(share_err("файл не совпадает с рецептом"));
    }
    if let Some(p) = dest.parent() {
        std::fs::create_dir_all(p).at(p)?;
    }
    let part = dest.with_extension("part");
    let mut out = tokio::fs::File::create(&part).await.at(&part)?;
    let mut h = Sha1::new();
    const CHUNK: u64 = 64 * 1024;
    let mut buf = vec![0u8; CHUNK as usize];
    let mut left = len;
    while left > 0 {
        let n = r
            .read(&mut buf[..left.min(CHUNK) as usize])
            .await
            .map_err(share_err)?;
        if n == 0 {
            let _ = std::fs::remove_file(&part);
            return Err(share_err("связь оборвалась"));
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).await.at(&part)?;
        left -= n as u64;
    }
    out.flush().await.at(&part)?;
    drop(out);
    if !hex::encode(h.finalize()).eq_ignore_ascii_case(sha1) {
        let _ = std::fs::remove_file(&part);
        return Err(share_err("файл повреждён по дороге"));
    }
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&part, dest).at(dest)
}

/// Итог копирования.
#[derive(Debug, Clone, Serialize)]
pub struct Copied {
    pub instance: Instance,
    /// Чего скопировать не удалось.
    pub missing: Vec<String>,
    /// Что не поставлено: в файле найдено заражение.
    pub blocked: Vec<String>,
}

/// Путь мода, ресурспака или шейдера: `<папка>/<имя файла>`, без вложенных папок.
fn content_path(game: &Path, path: &str) -> Option<PathBuf> {
    let (dir, name) = path.split_once('/')?;
    if !CONTENT_DIRS.contains(&dir) || name.is_empty() || name.contains(['/', '\\']) {
        return None;
    }
    crate::paths::safe_join(game, path)
}

fn is_sha1(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// ID проекта и версии с Modrinth или CurseForge: только буквы и цифры.
fn plain_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn file_title(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// Сделать у себя сборку как у хозяина. Ошибка — недоделанная сборка удаляется.
pub async fn copy(
    store: &InstanceStore,
    remote: &crate::room::Remote,
    code: &str,
    offer: &Offer,
    groups: &[Group],
    cancel: &Cancel,
) -> Result<Copied> {
    let mut inst = store.create(
        &offer.name,
        &offer.game_version,
        offer.loader,
        offer.loader_version.clone(),
    )?;
    inst.shared_from = Some(crate::instance::SharedFrom {
        room: code.to_string(),
        host_id: offer.host_id.clone(),
    });
    store.save(&inst)?;
    match fill(store, &inst, remote, code, offer, groups, cancel).await {
        Ok((missing, blocked)) => {
            let _ = history::record(store, &inst.id);
            Ok(Copied {
                instance: store.get(&inst.id)?,
                missing,
                blocked,
            })
        }
        Err(e) => {
            if let Ok(dir) = store.dir(&inst.id) {
                let _ = std::fs::remove_dir_all(dir);
            }
            Err(e)
        }
    }
}

async fn fill(
    store: &InstanceStore,
    inst: &Instance,
    remote: &crate::room::Remote,
    code: &str,
    offer: &Offer,
    groups: &[Group],
    cancel: &Cancel,
) -> Result<(Vec<String>, Vec<String>)> {
    let data = store.data();
    let game = store.game_dir(&inst.id)?;
    crate::worlds::ensure_store(data, &inst.id, &game, false, &inst.name);
    let (mut missing, mut blocked) = (Vec::new(), Vec::new());
    let mut tasks = Vec::new();
    let mut lock = PackLock::load(&store.dir(&inst.id)?).unwrap_or_default();
    let mut from_host: Vec<(&RecipeFile, PathBuf)> = Vec::new();
    for f in &offer.files {
        let Some(dest) = content_path(&game, &f.path).filter(|_| is_sha1(&f.sha1)) else {
            missing.push(file_title(&f.path));
            continue;
        };
        if f.size > MAX_FILE {
            missing.push(file_title(&f.path));
            continue;
        }
        // Уже есть (при обновлении): несовпадающие файлы удалены до этого.
        if dest.is_file() {
            continue;
        }
        let src = f
            .from
            .as_ref()
            .filter(|s| plain_id(&s.project_id) && s.version_id.as_deref().is_some_and(plain_id));
        let url = match src {
            Some(s) => history::url_for(s, &f.sha1).await,
            None => None,
        };
        match (url, src) {
            (Some(url), Some(s)) => {
                tasks.push(Task {
                    url,
                    dest,
                    expected: Expected::Sha1(f.sha1.clone()),
                    size: Some(f.size),
                });
                lock.upsert(history::lock_entry(f, s));
            }
            _ => from_host.push((f, dest)),
        }
    }
    crate::filestore::download(data, tasks, 8, Verify::Quick, None, cancel).await?;
    for (f, dest) in from_host {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if fetch_file(remote, code, &f.sha1, f.size, &dest)
            .await
            .is_err()
        {
            missing.push(file_title(&f.path));
            continue;
        }
        let jar = f.path.ends_with(".jar") || f.path.ends_with(".jar.disabled");
        if jar && !matches!(crate::mods::malware::scan_jar(&dest), Ok(None)) {
            let _ = std::fs::remove_file(&dest);
            blocked.push(file_title(&f.path));
            continue;
        }
        let _ = crate::filestore::adopt(data, &dest, &f.sha1);
    }
    lock.save(&store.dir(&inst.id)?)?;
    for e in &offer.extras {
        if !groups.contains(&e.group) || !e.group.allows(&e.path) {
            continue;
        }
        if !is_sha1(&e.sha1) || e.size > EXTRA_MAX {
            continue;
        }
        let Some(dest) = crate::paths::safe_join(&game, &e.path) else {
            continue;
        };
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if fetch_file(remote, code, &e.sha1, e.size, &dest)
            .await
            .is_err()
        {
            missing.push(e.path.clone());
        }
    }
    if let Some(rp) = &offer.resource_packs {
        set_resource_packs(&game, rp)?;
    }
    Ok((missing, blocked))
}

/// Порядок ресурспаков как у хозяина: в options.txt гостя меняется только строка
/// `resourcePacks`, остальные настройки игры не трогаются.
fn set_resource_packs(game: &Path, value: &str) -> Result<()> {
    if value.len() >= 64 * 1024 || value.contains(['\n', '\r']) {
        return Ok(());
    }
    let path = game.join("options.txt");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let line = format!("resourcePacks:{value}");
    let mut found = false;
    let mut out: Vec<String> = old
        .lines()
        .map(|l| {
            if l.starts_with("resourcePacks:") {
                found = true;
                line.clone()
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        out.push(line);
    }
    crate::paths::write_atomic(&path, (out.join("\n") + "\n").as_bytes())
}

/// Чем сборка гостя отличается от сборки хозяина.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Changes {
    /// Новые или другие версии файлов у хозяина.
    pub added: usize,
    /// Файлы, которых у хозяина больше нет.
    pub removed: usize,
    /// Другой порядок ресурспаков.
    pub order: bool,
}

impl Changes {
    pub fn any(&self) -> bool {
        self.added + self.removed > 0 || self.order
    }
}

/// Пути и SHA-1 модов, ресурспаков и шейдеров сборки гостя.
fn local_files(store: &InstanceStore, id: &str) -> Result<HashMap<String, String>> {
    Ok(history::build(store, id)?
        .files
        .into_iter()
        .map(|f| (f.path, f.sha1))
        .collect())
}

/// Сравнить сборку гостя со сборкой хозяина.
pub fn changes(store: &InstanceStore, id: &str, offer: &Offer) -> Result<Changes> {
    let mine = local_files(store, id)?;
    let theirs: HashMap<&str, &str> = offer
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.sha1.as_str()))
        .collect();
    let game = store.game_dir(id)?;
    Ok(Changes {
        added: theirs
            .iter()
            .filter(|(p, h)| !mine.get(**p).is_some_and(|m| m.eq_ignore_ascii_case(h)))
            .count(),
        removed: mine
            .keys()
            .filter(|p| !theirs.contains_key(p.as_str()))
            .count(),
        order: offer.resource_packs.is_some() && offer.resource_packs != resource_packs(&game),
    })
}

/// «Обновить как у хозяина»: снимок, затем моды, ресурспаки и шейдеры — как у хозяина. Лишние
/// файлы убираются (они остаются в снимке), настройки и миры гостя не трогаются.
pub async fn update(
    store: &InstanceStore,
    id: &str,
    remote: &crate::room::Remote,
    code: &str,
    offer: &Offer,
    cancel: &Cancel,
) -> Result<Copied> {
    let inst = store.get(id)?;
    let dir = store.dir(id)?;
    let game = store.game_dir(id)?;
    crate::snapshot::create(&dir, &game, "Перед обновлением как у хозяина", false)?;
    let theirs: HashMap<&str, &str> = offer
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.sha1.as_str()))
        .collect();
    let mut lock = PackLock::load(&dir).unwrap_or_default();
    for (path, sha1) in local_files(store, id)? {
        if !theirs
            .get(path.as_str())
            .is_some_and(|h| h.eq_ignore_ascii_case(&sha1))
            && let Some(p) = content_path(&game, &path)
        {
            std::fs::remove_file(&p).at(&p)?;
            lock.remove(path.trim_end_matches(".disabled"));
        }
    }
    lock.save(&dir)?;
    let (missing, blocked) = fill(store, &inst, remote, code, offer, &[], cancel).await?;
    let _ = history::record(store, id);
    Ok(Copied {
        instance: store.get(id)?,
        missing,
        blocked,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_from_the_host_stay_in_their_folders() {
        let game = Path::new("/g");
        assert!(content_path(game, "mods/sodium.jar").is_some());
        assert!(content_path(game, "mods/x.jar.disabled").is_some());
        assert!(content_path(game, "mods/../options.txt").is_none());
        assert!(content_path(game, "mods/sub/x.jar").is_none());
        assert!(content_path(game, "config/x.toml").is_none());
        assert!(content_path(game, "/etc/passwd").is_none());
        assert!(Group::Config.allows("config/sodium.json"));
        assert!(!Group::Config.allows("options.txt"));
        assert!(!Group::Servers.allows("config/servers.dat"));
        assert!(Group::Scripts.allows("kubejs/server_scripts/a.js"));
        assert!(!plain_id("AABB/../x"));
        assert!(plain_id("P7dR8mSH"));
    }

    #[test]
    fn host_offers_build_and_never_memory_or_options() {
        let root = std::env::temp_dir().join(format!("axel-share-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = DataDir::open(&root).unwrap();
        let store = InstanceStore::new(data.clone());
        let a = store
            .create("Моды", "26.3", LoaderKind::Fabric, Some("0.19".into()))
            .unwrap();
        let game = store.game_dir(&a.id).unwrap();
        for (rel, body) in [
            ("mods/own.jar", "jar"),
            ("resourcepacks/pack.zip", "zip"),
            ("config/x.toml", "a = 1"),
            ("kubejs/startup_scripts/a.js", "//"),
            (
                "options.txt",
                "fov:1.0\nresourcePacks:[\"vanilla\",\"file/pack.zip\"]\n",
            ),
        ] {
            let p = game.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        let host = Host::new(data, Some(&a.id), None).unwrap();
        let o = host.offer().unwrap();
        assert_eq!(o.name, "Моды");
        assert_eq!(o.files.len(), 2);
        assert_eq!(
            o.resource_packs.as_deref(),
            Some("[\"vanilla\",\"file/pack.zip\"]")
        );
        assert!(o.extras.iter().all(|e| e.path != "options.txt"));
        let s = o.summary();
        assert_eq!((s.mods, s.resourcepacks), (1, 1));
        assert_eq!(s.groups.len(), 2, "config и скрипты");
        assert!(host.file(&o.files[0].sha1).is_some());
        assert!(
            host.file(&"0".repeat(40)).is_none(),
            "чужие файлы не отдаются"
        );
    }

    #[test]
    fn only_the_resource_pack_line_changes() {
        let g = std::env::temp_dir().join(format!("axel-share-rp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&g);
        std::fs::create_dir_all(&g).unwrap();
        std::fs::write(
            g.join("options.txt"),
            "fov:0.5\nresourcePacks:[]\nguiScale:2\n",
        )
        .unwrap();
        set_resource_packs(&g, "[\"vanilla\",\"file/a.zip\"]").unwrap();
        assert_eq!(
            std::fs::read_to_string(g.join("options.txt")).unwrap(),
            "fov:0.5\nresourcePacks:[\"vanilla\",\"file/a.zip\"]\nguiScale:2\n"
        );
        set_resource_packs(&g, "x\nfov:9").unwrap();
        assert!(
            !std::fs::read_to_string(g.join("options.txt"))
                .unwrap()
                .contains("fov:9")
        );
    }

    /// Хозяин и гость через TCP на этом компьютере: рецепт, файлы, выбранные настройки, порядок
    /// ресурспаков; чужой код не получает ничего.
    #[tokio::test]
    async fn guest_copies_build_from_host() {
        let root = std::env::temp_dir().join(format!("axel-share-net-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = DataDir::open(&root).unwrap();
        let store = InstanceStore::new(data.clone());
        let a = store
            .create(
                "Сборка Васи",
                "26.3",
                LoaderKind::Fabric,
                Some("0.19".into()),
            )
            .unwrap();
        let game = store.game_dir(&a.id).unwrap();
        for (rel, body) in [
            ("mods/own.jar.disabled", "jar"),
            ("shaderpacks/sh.zip", "zip"),
            ("config/x.toml", "a = 1"),
            ("kubejs/startup_scripts/a.js", "//"),
            ("options.txt", "fov:1.0\nresourcePacks:[\"vanilla\"]\n"),
        ] {
            let p = game.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        let host = Host::new(data.clone(), Some(&a.id), None).unwrap();
        let code = "K7M2QX4WBN8T".to_string();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let c = code.clone();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let (h, c) = (host.clone(), c.clone());
                tokio::spawn(async move { serve(h, &c, s).await });
            }
        });
        let remote = crate::room::Remote::Lan(addr);
        assert!(
            fetch_offer(&remote, "AAAAAAAAAAAA").await.is_err(),
            "чужой код"
        );
        let offer = fetch_offer(&remote, &code).await.unwrap();
        let done = copy(
            &store,
            &remote,
            &code,
            &offer,
            &[Group::Config],
            &Cancel::new(),
        )
        .await
        .unwrap();
        assert!(
            done.missing.is_empty() && done.blocked.is_empty(),
            "{done:?}"
        );
        assert_ne!(done.instance.id, a.id);
        let g = store.game_dir(&done.instance.id).unwrap();
        assert_eq!(
            std::fs::read(g.join("mods/own.jar.disabled")).unwrap(),
            b"jar"
        );
        assert!(g.join("shaderpacks/sh.zip").is_file());
        assert!(g.join("config/x.toml").is_file());
        assert!(!g.join("kubejs").exists(), "скрипты не выбраны");
        assert_eq!(
            std::fs::read_to_string(g.join("options.txt")).unwrap(),
            "resourcePacks:[\"vanilla\"]\n",
            "из options.txt — только порядок ресурспаков"
        );
        assert_eq!(
            done.instance
                .shared_from
                .as_ref()
                .map(|s| s.host_id.as_str()),
            Some(a.id.as_str())
        );

        // Хозяин поменял сборку: гость видит разницу и обновляется, его настройки целы.
        std::fs::remove_file(game.join("shaderpacks/sh.zip")).unwrap();
        std::fs::write(game.join("mods/new.jar"), "new").unwrap();
        std::fs::write(g.join("config/mine.toml"), "my = 1").unwrap();
        let offer = fetch_offer(&remote, &code).await.unwrap();
        let ch = changes(&store, &done.instance.id, &offer).unwrap();
        assert_eq!((ch.added, ch.removed, ch.order), (1, 1, false));
        update(
            &store,
            &done.instance.id,
            &remote,
            &code,
            &offer,
            &Cancel::new(),
        )
        .await
        .unwrap();
        assert!(g.join("mods/new.jar").is_file());
        assert!(!g.join("shaderpacks/sh.zip").exists());
        assert!(
            g.join("config/mine.toml").is_file(),
            "настройки гостя не трогаются"
        );
        assert!(!changes(&store, &done.instance.id, &offer).unwrap().any());
    }

    /// Знакомство в комнате: гость отправляет себя, хозяин отвечает собой; без сборки
    /// «Скопировать» честно говорит, что хозяин не делится.
    #[tokio::test]
    async fn guest_and_host_meet() {
        use crate::friends::Person;
        let root = std::env::temp_dir().join(format!("axel-share-meet-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = DataDir::open(&root).unwrap();
        let met = Arc::new(Mutex::new(Vec::new()));
        let m = met.clone();
        let meet: MeetFn = Arc::new(move |p: Person| {
            m.lock().unwrap().push(p);
            Some(Person {
                key: "host".into(),
                uid: "H".into(),
                nick: "Хозяин".into(),
                at: 0,
            })
        });
        let host = Host::new(data, None, Some(meet)).unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let h = host.clone();
                tokio::spawn(async move { serve(h, "K7M2QX4WBN8T", s).await });
            }
        });
        let remote = crate::room::Remote::Lan(addr);
        let me = Person {
            key: "guest".into(),
            uid: "G".into(),
            nick: "Гость с очень длинным ником".repeat(4),
            at: 0,
        };
        let host_p = introduce(&remote, "K7M2QX4WBN8T", &me).await.unwrap();
        assert_eq!(host_p.nick, "Хозяин");
        assert_eq!(met.lock().unwrap()[0].key, "guest");
        assert!(fetch_offer(&remote, "K7M2QX4WBN8T").await.is_err());
    }
}
