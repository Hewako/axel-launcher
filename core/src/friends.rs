//! Друзья без своего сервера (1.1.1). У каждого игрока постоянный ключ узла iroh
//! (`identity.key` в папке данных). UID — 15 символов хэша открытого ключа: его видно в профиле,
//! по нему друга находят.
//!
//! Поиск по UID: лаунчер держит второй узел, ключ которого выводится из UID, и на вопрос «кто
//! ты» он отвечает настоящим ключом игрока. Такой узел может поднять любой, кто знает UID, но
//! подменить ответ нельзя: хэш присланного ключа обязан совпасть с UID (75 бит — не подобрать).
//! Дальше вся связь идёт с настоящим ключом, и iroh подтверждает, что на том конце именно он.
//!
//! Протокол — запрос и ответ в JSON, по одному на поток. Заявку в друзья подтверждает сам
//! человек; статус и приглашения принимаются только от друзей.

use crate::error::{Error, Result};
use crate::paths::{DataDir, write_atomic};
use iroh::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const UID_LEN: usize = 15;
const ALPN: &[u8] = b"axel/friend/1";
const LOOKUP_ALPN: &[u8] = b"axel/uid/1";
const MSG_MAX: usize = 64 * 1024;
/// Недавних игроков храним не больше этого.
const RECENT_MAX: usize = 30;
const WAIT: Duration = Duration::from_secs(20);

/// Постоянный ключ игрока: создаётся при первом запуске, читать его может только владелец.
pub fn identity(data: &DataDir) -> Result<SecretKey> {
    let path = data.root().join("identity.key");
    if let Ok(bytes) = std::fs::read(&path)
        && let Ok(b) = <[u8; 32]>::try_from(bytes.as_slice())
    {
        return Ok(SecretKey::from_bytes(&b));
    }
    let key = SecretKey::generate();
    write_atomic(&path, &key.to_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(key)
}

/// UID ключа: 15 символов из алфавита без похожих букв.
pub fn uid_of(key: &PublicKey) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"axel-uid-v1:");
    h.update(key.as_bytes());
    let hash: [u8; 32] = h.finalize().into();
    let alphabet = crate::room::ALPHABET;
    (0..UID_LEN)
        .map(|i| {
            // 5 бит на символ подряд из хэша.
            let bit = i * 5;
            let word = u16::from_be_bytes([hash[bit / 8], hash[bit / 8 + 1]]);
            alphabet[((word >> (11 - bit % 8)) & 31) as usize] as char
        })
        .collect()
}

/// UID из ввода: без пробелов и дефисов, заглавными; `None` — не UID.
pub fn normalize_uid(input: &str) -> Option<String> {
    let s: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_ascii_uppercase();
    (s.len() == UID_LEN && s.bytes().all(|b| crate::room::ALPHABET.contains(&b))).then_some(s)
}

/// Ключ узла-указателя для UID.
fn lookup_key(uid: &str) -> SecretKey {
    use sha2::{Digest, Sha256};
    let hash: [u8; 32] = Sha256::digest(format!("axel-uid-lookup-v1:{uid}").as_bytes()).into();
    SecretKey::from_bytes(&hash)
}

/// Игрок: ключ узла, UID и ник.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub key: String,
    pub uid: String,
    pub nick: String,
    /// Когда добавлен (или когда играли вместе — у недавних).
    #[serde(default)]
    pub at: u64,
}

/// Друзья, заявки и недавние игроки — `friends.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Book {
    #[serde(default)]
    pub friends: Vec<Person>,
    /// Заявки, которые прислали нам.
    #[serde(default)]
    pub incoming: Vec<Person>,
    /// Заявки, которые отправили мы.
    #[serde(default)]
    pub outgoing: Vec<Person>,
    #[serde(default)]
    pub recent: Vec<Person>,
}

impl Book {
    fn path(data: &DataDir) -> PathBuf {
        data.root().join("friends.json")
    }

    pub fn load(data: &DataDir) -> Book {
        std::fs::read_to_string(Self::path(data))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save(&self, data: &DataDir) -> Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(|e| Error::parse("friends", e))?;
        write_atomic(&Self::path(data), text.as_bytes())
    }

    fn is_friend(&self, key: &str) -> bool {
        self.friends.iter().any(|p| p.key == key)
    }

    fn drop_key(list: &mut Vec<Person>, key: &str) -> Option<Person> {
        let i = list.iter().position(|p| p.key == key)?;
        Some(list.remove(i))
    }

    /// Запомнить, что играли вместе: свежие — сверху, без повторов, не больше 30.
    pub fn met(&mut self, p: Person) {
        Self::drop_key(&mut self.recent, &p.key);
        self.recent.insert(0, p);
        self.recent.truncate(RECENT_MAX);
    }
}

/// Где играет друг. Пусто — просто в сети.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Presence {
    /// Сборка, в которой идёт игра.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing: Option<String>,
    /// Сервер, на который зашёл.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Msg {
    Request { nick: String },
    Accept { nick: String },
    Remove,
    Status,
    Invite { nick: String, code: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Reply {
    Ok,
    /// Ник и где играет; `presence` пусто, если друг скрывает.
    Status {
        nick: String,
        presence: Presence,
    },
    No,
}

/// Что случилось — для интерфейса.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FriendEvent {
    /// Пришла заявка в друзья.
    Request { person: Person },
    /// Нашу заявку приняли.
    Accepted { person: Person },
    /// Друг удалил нас.
    Removed { key: String },
    /// Друг зовёт в комнату.
    Invite { person: Person, code: String },
}

pub type EventFn = Arc<dyn Fn(FriendEvent) + Send + Sync>;

/// О себе: ник и где играем.
#[derive(Debug, Clone, Default)]
struct Me {
    nick: String,
    presence: Presence,
    /// «Показывать друзьям, где я играю».
    show: bool,
}

/// Узел друзей: работает, пока открыт Axel'.
pub struct Node {
    data: DataDir,
    ep: iroh::Endpoint,
    _lookup: iroh::Endpoint,
    me: Mutex<Me>,
    book: Mutex<Book>,
    on_event: EventFn,
}

fn p2p_err(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Network {
        host: "друзья".into(),
        reason: format!("{what}: {e}"),
    }
}

fn key_text(k: &PublicKey) -> String {
    k.to_string()
}

impl Node {
    /// Поднять узел игрока и узел-указатель его UID.
    pub async fn start(
        data: DataDir,
        nick: String,
        show: bool,
        on_event: EventFn,
    ) -> Result<Arc<Node>> {
        let secret = identity(&data)?;
        let me_key = secret.public();
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::N0)
            .secret_key(secret)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .map_err(|e| p2p_err("узел игрока", e))?;
        let lookup = iroh::Endpoint::builder(iroh::endpoint::presets::N0)
            .secret_key(lookup_key(&uid_of(&me_key)))
            .alpns(vec![LOOKUP_ALPN.to_vec()])
            .bind()
            .await
            .map_err(|e| p2p_err("указатель UID", e))?;
        // Ждём связи с сервером-посредником: только после неё адрес попадает в каталог и игрока
        // можно найти по UID. Без интернета узлы всё равно поднимаются — свяжутся позже сами.
        let _ =
            tokio::time::timeout(WAIT, async { tokio::join!(ep.online(), lookup.online()) }).await;
        let node = Arc::new(Node {
            book: Mutex::new(Book::load(&data)),
            data,
            ep,
            _lookup: lookup.clone(),
            me: Mutex::new(Me {
                nick,
                presence: Presence::default(),
                show,
            }),
            on_event,
        });
        // Указатель: на любой вопрос отвечает настоящим ключом игрока.
        tokio::spawn(async move {
            while let Some(incoming) = lookup.accept().await {
                tokio::spawn(async move {
                    let Ok(conn) = incoming.await else { return };
                    if let Ok((mut send, _recv)) = conn.accept_bi().await {
                        let _ = send.write_all(me_key.as_bytes()).await;
                        let _ = send.finish();
                        let _ = send.stopped().await;
                    }
                });
            }
        });
        let weak = Arc::downgrade(&node);
        let ep = node.ep.clone();
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                let Some(node) = weak.upgrade() else { return };
                tokio::spawn(async move {
                    let Ok(conn) = incoming.await else { return };
                    let from = conn.remote_id();
                    while let Ok((mut send, mut recv)) = conn.accept_bi().await {
                        let Ok(body) = recv.read_to_end(MSG_MAX).await else {
                            return;
                        };
                        let reply = match serde_json::from_slice::<Msg>(&body) {
                            Ok(m) => node.handle(&from, m),
                            Err(_) => Reply::No,
                        };
                        let _ = send
                            .write_all(&serde_json::to_vec(&reply).unwrap_or_default())
                            .await;
                        let _ = send.finish();
                        let _ = send.stopped().await;
                    }
                });
            }
        });
        Ok(node)
    }

    pub fn key(&self) -> PublicKey {
        self.ep.id()
    }

    pub fn uid(&self) -> String {
        uid_of(&self.key())
    }

    /// Мы для других: ключ, UID, ник.
    pub fn me(&self) -> Person {
        Person {
            key: key_text(&self.key()),
            uid: self.uid(),
            nick: self.me.lock().unwrap().nick.clone(),
            at: crate::instance::now(),
        }
    }

    pub fn book(&self) -> Book {
        self.book.lock().unwrap().clone()
    }

    pub fn set_nick(&self, nick: String) {
        self.me.lock().unwrap().nick = nick;
    }

    pub fn set_presence(&self, presence: Presence) {
        self.me.lock().unwrap().presence = presence;
    }

    pub fn set_show(&self, show: bool) {
        self.me.lock().unwrap().show = show;
    }

    fn edit<T>(&self, f: impl FnOnce(&mut Book) -> T) -> T {
        let mut b = self.book.lock().unwrap();
        let out = f(&mut b);
        let _ = b.save(&self.data);
        out
    }

    /// Запомнить игрока из комнаты (себя не запоминаем).
    pub fn met(&self, p: Person) {
        if p.key == key_text(&self.key()) {
            return;
        }
        let ok = p
            .key
            .parse::<PublicKey>()
            .is_ok_and(|k| uid_of(&k) == p.uid);
        if ok {
            let p = Person {
                nick: tidy_nick(&p.nick),
                at: crate::instance::now(),
                ..p
            };
            self.edit(|b| b.met(p));
        }
    }

    fn person(&self, from: &PublicKey, nick: &str) -> Person {
        Person {
            key: key_text(from),
            uid: uid_of(from),
            nick: tidy_nick(nick),
            at: crate::instance::now(),
        }
    }

    fn handle(&self, from: &PublicKey, m: Msg) -> Reply {
        let key = key_text(from);
        match m {
            Msg::Request { nick } => {
                let p = self.person(from, &nick);
                let ev = self.edit(|b| {
                    if b.is_friend(&key) {
                        return None;
                    }
                    // Заявки навстречу друг другу — сразу друзья.
                    if Book::drop_key(&mut b.outgoing, &key).is_some() {
                        b.friends.push(p.clone());
                        return Some(FriendEvent::Accepted { person: p });
                    }
                    if b.incoming.iter().any(|x| x.key == key) || b.incoming.len() >= 100 {
                        return None;
                    }
                    b.incoming.push(p.clone());
                    Some(FriendEvent::Request { person: p })
                });
                if let Some(ev) = ev {
                    (self.on_event)(ev);
                }
                Reply::Ok
            }
            Msg::Accept { nick } => {
                let p = self.person(from, &nick);
                let ok = self.edit(|b| {
                    Book::drop_key(&mut b.outgoing, &key).is_some() && {
                        b.friends.push(p.clone());
                        true
                    }
                });
                if ok {
                    (self.on_event)(FriendEvent::Accepted { person: p });
                }
                Reply::Ok
            }
            Msg::Remove => {
                let had = self.edit(|b| {
                    Book::drop_key(&mut b.incoming, &key);
                    Book::drop_key(&mut b.friends, &key).is_some()
                });
                if had {
                    (self.on_event)(FriendEvent::Removed { key });
                }
                Reply::Ok
            }
            Msg::Status => {
                if !self.book.lock().unwrap().is_friend(&key) {
                    return Reply::No;
                }
                let me = self.me.lock().unwrap().clone();
                Reply::Status {
                    nick: me.nick,
                    presence: if me.show {
                        me.presence
                    } else {
                        Presence::default()
                    },
                }
            }
            Msg::Invite { nick, code } => {
                if !self.book.lock().unwrap().is_friend(&key) {
                    return Reply::No;
                }
                let Some(code) = crate::room::normalize_code(&code) else {
                    return Reply::No;
                };
                (self.on_event)(FriendEvent::Invite {
                    person: self.person(from, &nick),
                    code,
                });
                Reply::Ok
            }
        }
    }

    /// Отправить сообщение игроку с ключом `to` и получить ответ.
    async fn send(&self, to: PublicKey, m: &Msg) -> Result<Reply> {
        let go = async {
            let conn = connect(&self.ep, to, ALPN)
                .await
                .map_err(|e| p2p_err("связь с игроком", e))?;
            let (mut send, mut recv) = conn.open_bi().await.map_err(|e| p2p_err("связь", e))?;
            send.write_all(&serde_json::to_vec(m).unwrap_or_default())
                .await
                .map_err(|e| p2p_err("связь", e))?;
            let _ = send.finish();
            let body = recv
                .read_to_end(MSG_MAX)
                .await
                .map_err(|e| p2p_err("связь", e))?;
            serde_json::from_slice(&body).map_err(|e| Error::parse("ответ игрока", e))
        };
        tokio::time::timeout(WAIT, go)
            .await
            .map_err(|_| offline_err())?
    }

    /// Найти ключ игрока по UID и проверить, что он настоящий.
    pub async fn find(&self, uid: &str) -> Result<PublicKey> {
        let uid = normalize_uid(uid)
            .ok_or_else(|| Error::invalid("UID: 15 букв и цифр, например K7M2Q-X4WBN-8TR3D"))?;
        let go = async {
            let conn = connect(&self.ep, lookup_key(&uid).public(), LOOKUP_ALPN)
                .await
                .map_err(|_| offline_err())?;
            let (mut send, mut recv) = conn.open_bi().await.map_err(|e| p2p_err("поиск", e))?;
            // Поток виден другой стороне только после первых данных.
            send.write_all(b"?")
                .await
                .map_err(|e| p2p_err("поиск", e))?;
            let _ = send.finish();
            let mut b = [0u8; 32];
            recv.read_exact(&mut b)
                .await
                .map_err(|e| p2p_err("поиск", e))?;
            PublicKey::from_bytes(&b).map_err(|e| p2p_err("поиск", e))
        };
        let key = tokio::time::timeout(WAIT, go)
            .await
            .map_err(|_| offline_err())??;
        // Указатель может поднять кто угодно — верим только ключу, чей хэш и есть UID.
        if uid_of(&key) != uid {
            return Err(Error::invalid(
                "По этому UID отвечает не тот игрок. Проверьте UID.",
            ));
        }
        Ok(key)
    }

    /// Отправить заявку в друзья по UID (или принять встречную).
    pub async fn add(&self, uid: &str) -> Result<Person> {
        let key = self.find(uid).await?;
        if key == self.key() {
            return Err(Error::invalid("Это ваш собственный UID."));
        }
        let k = key_text(&key);
        if let Some(p) = self.book().incoming.into_iter().find(|p| p.key == k) {
            self.accept(&k).await?;
            return Ok(p);
        }
        let nick = self.me.lock().unwrap().nick.clone();
        self.send(key, &Msg::Request { nick }).await?;
        let p = Person {
            key: k.clone(),
            uid: uid_of(&key),
            nick: self
                .book()
                .recent
                .iter()
                .find(|p| p.key == k)
                .map_or_else(|| uid_of(&key), |p| p.nick.clone()),
            at: crate::instance::now(),
        };
        self.edit(|b| {
            if !b.is_friend(&k) && !b.outgoing.iter().any(|x| x.key == k) {
                b.outgoing.push(p.clone());
            }
        });
        Ok(p)
    }

    /// Принять заявку.
    pub async fn accept(&self, key: &str) -> Result<()> {
        let pk: PublicKey = key.parse().map_err(|e| p2p_err("ключ", e))?;
        let nick = self.me.lock().unwrap().nick.clone();
        self.send(pk, &Msg::Accept { nick }).await?;
        self.edit(|b| {
            if let Some(p) = Book::drop_key(&mut b.incoming, key)
                && !b.is_friend(key)
            {
                b.friends.push(p);
            }
        });
        Ok(())
    }

    /// Отклонить заявку (тому, кто прислал, ничего не сообщается).
    pub fn decline(&self, key: &str) {
        self.edit(|b| Book::drop_key(&mut b.incoming, key));
    }

    /// Удалить друга или отменить свою заявку.
    pub async fn remove(&self, key: &str) {
        self.edit(|b| {
            Book::drop_key(&mut b.friends, key);
            Book::drop_key(&mut b.outgoing, key);
        });
        if let Ok(pk) = key.parse::<PublicKey>() {
            let _ = self.send(pk, &Msg::Remove).await;
        }
    }

    /// Позвать друга в комнату.
    pub async fn invite(&self, key: &str, code: &str) -> Result<()> {
        let pk: PublicKey = key.parse().map_err(|e| p2p_err("ключ", e))?;
        let nick = self.me.lock().unwrap().nick.clone();
        match self
            .send(
                pk,
                &Msg::Invite {
                    nick,
                    code: code.to_string(),
                },
            )
            .await?
        {
            Reply::Ok => Ok(()),
            _ => Err(Error::invalid(
                "Друг не принял приглашение: вы у него не в друзьях.",
            )),
        }
    }

    /// Статус всех друзей сразу: `None` — не в сети.
    pub async fn statuses(self: &Arc<Self>) -> Vec<(String, Option<(String, Presence)>)> {
        let mut set = tokio::task::JoinSet::new();
        for p in self.book().friends {
            let me = self.clone();
            set.spawn(async move {
                let st = match p.key.parse::<PublicKey>() {
                    Ok(pk) => match me.send(pk, &Msg::Status).await {
                        Ok(Reply::Status { nick, presence }) => Some((
                            tidy_nick(&nick),
                            Presence {
                                playing: presence.playing.map(|s| tidy_text(&s)),
                                server: presence.server.map(|s| tidy_text(&s)),
                            },
                        )),
                        _ => None,
                    },
                    Err(_) => None,
                };
                (p.key, st)
            });
        }
        let out = set.join_all().await;
        // Ник друга мог смениться — обновляем.
        self.edit(|b| {
            for (k, st) in &out {
                if let (Some((nick, _)), Some(p)) = (st, b.friends.iter_mut().find(|p| &p.key == k))
                {
                    p.nick = nick.clone();
                }
            }
        });
        out
    }

    /// Закрыть узлы.
    pub async fn close(&self) {
        self.ep.close().await;
        self._lookup.close().await;
    }
}

/// Соединиться с узлом. Свежий адрес появляется в каталоге не сразу, поэтому «адрес не найден»
/// повторяем каждые 2 с; общий предел ставит вызывающий (`WAIT`).
pub(crate) async fn connect(
    ep: &iroh::Endpoint,
    to: PublicKey,
    alpn: &[u8],
) -> std::result::Result<iroh::endpoint::Connection, iroh::endpoint::ConnectError> {
    loop {
        match ep.connect(to, alpn).await {
            Err(e) if e.to_string().contains("No addressing information") => {
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            r => return r,
        }
    }
}

fn offline_err() -> Error {
    Error::invalid("Игрок сейчас не в сети: у него должен быть открыт Axel'.")
}

/// Ник от другого игрока: без управляющих символов, не длиннее 32.
fn tidy_nick(nick: &str) -> String {
    let n: String = nick
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect::<String>()
        .trim()
        .to_string();
    if n.is_empty() { "Player".into() } else { n }
}

/// Строка о себе от другого игрока (сборка, сервер): без управляющих символов, не длиннее 64.
fn tidy_text(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Путь к ключу для проверок прав.
pub fn identity_path(data: &DataDir) -> PathBuf {
    data.root().join("identity.key")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_is_stable_readable_and_checked() {
        let k = SecretKey::from_bytes(&[7u8; 32]).public();
        let a = uid_of(&k);
        assert_eq!(a, uid_of(&k));
        assert_eq!(a.len(), UID_LEN);
        assert_eq!(
            normalize_uid(&format!("{}-{}-{}", &a[..5], &a[5..10], &a[10..])),
            Some(a.clone())
        );
        assert_eq!(normalize_uid(&a.to_lowercase()), Some(a.clone()));
        assert_eq!(normalize_uid("K7M2Q"), None);
        assert_eq!(normalize_uid("K7M2QX4WBN8TR3O"), None, "O нет в алфавите");
        let other = SecretKey::from_bytes(&[8u8; 32]).public();
        assert_ne!(uid_of(&other), a);
    }

    #[test]
    fn identity_survives_restart() {
        let root = std::env::temp_dir().join(format!("axel-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = DataDir::open(&root).unwrap();
        let a = identity(&data).unwrap().public();
        let b = identity(&data).unwrap().public();
        assert_eq!(a, b);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(identity_path(&data))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn recent_players_are_deduplicated_and_capped() {
        let mut b = Book::default();
        for i in 0..40 {
            b.met(Person {
                key: format!("k{}", i % 35),
                uid: "U".into(),
                nick: format!("n{i}"),
                at: i,
            });
        }
        assert_eq!(b.recent.len(), RECENT_MAX);
        assert_eq!(b.recent[0].nick, "n39");
        assert_eq!(b.recent.iter().filter(|p| p.key == "k4").count(), 1);
    }

    #[test]
    fn nicks_from_others_are_tidied() {
        assert_eq!(tidy_nick("  Вася\u{7}\n "), "Вася");
        assert_eq!(tidy_nick(""), "Player");
        assert_eq!(tidy_nick(&"x".repeat(100)).len(), 32);
    }

    /// Два узла по-настоящему (через n0): поиск по UID, заявка, принятие, статус, приглашение.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "интернет: серверы n0, `cargo test -p axel-core friends -- --ignored`"]
    async fn two_players_become_friends() {
        let mk = |tag: &str| {
            let root = std::env::temp_dir().join(format!("axel-fr-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            DataDir::open(&root).unwrap()
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let a = Node::start(mk("a"), "Аня".into(), true, Arc::new(|_| {}))
            .await
            .unwrap();
        let b = Node::start(
            mk("b"),
            "Боря".into(),
            true,
            Arc::new(move |e| ev.lock().unwrap().push(e)),
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_secs(3)).await;
        a.add(&b.uid()).await.unwrap();
        assert!(matches!(
            events.lock().unwrap()[0],
            FriendEvent::Request { .. }
        ));
        b.accept(&a.me().key).await.unwrap();
        assert_eq!(a.book().friends.len(), 1);
        b.set_presence(Presence {
            playing: Some("Техно".into()),
            server: None,
        });
        let st = a.statuses().await;
        assert_eq!(
            st[0].1.as_ref().unwrap().1.playing.as_deref(),
            Some("Техно")
        );
        a.invite(&b.me().key, "K7M2QX4WBN8T").await.unwrap();
        assert!(
            events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, FriendEvent::Invite { .. }))
        );
    }
}
