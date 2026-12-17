//! Список серверов игры (`servers.dat`) и проверка сервера по протоколу Server List Ping.
//! Формат файла: minecraft.wiki/w/Servers.dat_format; протокол: minecraft.wiki/w/Java_Edition_protocol/Server_List_Ping.

use crate::error::{Error, IoContext, Result};
use crate::nbt::{self, Tag};
use crate::paths::write_atomic;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Server {
    pub name: String,
    /// Адрес как в игре: `host`, `host:port` или `[ipv6]:port`.
    pub ip: String,
    /// Иконка сервера (PNG в base64), которую сохранила игра.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Ресурспак сервера: `Some(true)` — принимать, `Some(false)` — отклонять, `None` — спрашивать.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept_textures: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub version: String,
    pub protocol: i64,
    pub online: i64,
    pub max: i64,
    /// Описание сервера (MOTD) без кодов форматирования.
    pub motd: String,
    pub latency_ms: u64,
    /// Иконка `data:image/png;base64,…`.
    pub favicon: Option<String>,
}

pub fn read(game_dir: &Path) -> Result<Vec<Server>> {
    let path = game_dir.join("servers.dat");
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io(&path, e)),
    };
    let root = nbt::read(&bytes)?;
    let list = root.get("servers").and_then(|t| t.as_list()).unwrap_or(&[]);
    Ok(list
        .iter()
        .filter_map(|s| {
            Some(Server {
                name: s
                    .get("name")
                    .and_then(|t| t.as_str())
                    .unwrap_or("Сервер Minecraft")
                    .to_string(),
                ip: s.get("ip")?.as_str()?.to_string(),
                icon: s.get("icon").and_then(|t| t.as_str()).map(str::to_string),
                accept_textures: s
                    .get("acceptTextures")
                    .and_then(|t| t.as_i64())
                    .map(|v| v != 0),
            })
        })
        .collect())
}

/// Записать список. Прежний файл сохраняется как `servers.dat_old` (так же делает игра).
pub fn write(game_dir: &Path, servers: &[Server]) -> Result<()> {
    for s in servers {
        if s.name.trim().is_empty() || s.name.chars().count() > 64 {
            return Err(Error::invalid("Название сервера: от 1 до 64 символов"));
        }
        parse_address(&s.ip)?;
    }
    let list = servers
        .iter()
        .map(|s| {
            let mut m = BTreeMap::new();
            m.insert("name".to_string(), Tag::String(s.name.trim().to_string()));
            m.insert("ip".to_string(), Tag::String(s.ip.trim().to_string()));
            if let Some(i) = &s.icon {
                m.insert("icon".to_string(), Tag::String(i.clone()));
            }
            if let Some(a) = s.accept_textures {
                m.insert("acceptTextures".to_string(), Tag::Byte(a as i8));
            }
            Tag::Compound(m)
        })
        .collect();
    let root = Tag::Compound(BTreeMap::from([("servers".to_string(), Tag::List(list))]));
    std::fs::create_dir_all(game_dir).at(game_dir)?;
    let path = game_dir.join("servers.dat");
    if path.is_file() {
        let old = game_dir.join("servers.dat_old");
        std::fs::copy(&path, &old).at(&old)?;
    }
    write_atomic(&path, &nbt::write(&root))
}

// ── Общий список серверов линейки ────────────────────────────────────────────────────────
//
// Решение владельца 26.11.2026: список серверов общий для всех сборок одной линейки версий
// (1.16.x). Он лежит в `<данные>/servers/<линейка>/servers.dat`; перед запуском копируется в
// сборку, после выхода из игры — обратно. При первом подключении сборки её собственные серверы
// добавляются к общему списку; потом общий главный, чтобы удалённый сервер не вернулся из
// другой сборки. Сборки во внешних папках (официальный лаунчер) не участвуют.

/// Папка общего списка серверов линейки (внутри — обычный `servers.dat`).
pub fn shared_dir(data: &crate::paths::DataDir, game_version: &str) -> std::path::PathBuf {
    data.root()
        .join("servers")
        .join(crate::worlds::version_line(game_version))
}

const SHARED_MARKER: &str = "servers-shared";
/// Список, который сборка взяла из общего при запуске: по нему видно, что игрок поменял сам.
const BASE: &str = "servers-base.json";

fn ip_key(s: &Server) -> String {
    s.ip.trim().to_ascii_lowercase()
}

/// Взять общий список в сборку (перед запуском и при открытии вкладки «Серверы»).
pub fn sync_in(
    data: &crate::paths::DataDir,
    instance_dir: &Path,
    game_dir: &Path,
    game_version: &str,
) -> Result<()> {
    let shared = shared_dir(data, game_version);
    let marker = instance_dir.join(SHARED_MARKER);
    let mine = read(game_dir)?;
    let common = read(&shared)?;
    let merged = if marker.exists() {
        common.clone()
    } else {
        let mut all = common.clone();
        for s in &mine {
            let key = s.ip.trim().to_ascii_lowercase();
            if !all.iter().any(|x| x.ip.trim().to_ascii_lowercase() == key) {
                all.push(s.clone());
            }
        }
        all
    };
    if merged != common {
        write(&shared, &merged)?;
    }
    if merged != mine {
        write(game_dir, &merged)?;
    }
    write_atomic(
        &instance_dir.join(BASE),
        serde_json::to_string(&merged)
            .unwrap_or_default()
            .as_bytes(),
    )?;
    write_atomic(&marker, b"")
}

/// Отдать список сборки в общий (после выхода из игры и после правки на вкладке).
pub fn sync_out(
    data: &crate::paths::DataDir,
    instance_dir: &Path,
    game_dir: &Path,
    game_version: &str,
) -> Result<()> {
    if !instance_dir.join(SHARED_MARKER).exists() {
        return Ok(());
    }
    let shared = shared_dir(data, game_version);
    let mine = read(game_dir)?;
    let common = read(&shared)?;
    // Только то, что поменяли в этой сборке после запуска: правки другой сборки той же линейки,
    // сделанные за это время, не затираются.
    let base: Vec<Server> = std::fs::read_to_string(instance_dir.join(BASE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| common.clone());
    let base_keys: std::collections::HashSet<String> = base.iter().map(ip_key).collect();
    let mine_keys: std::collections::HashSet<String> = mine.iter().map(ip_key).collect();
    let mut result: Vec<Server> = common
        .iter()
        .filter(|s| !(base_keys.contains(&ip_key(s)) && !mine_keys.contains(&ip_key(s))))
        .map(|s| {
            mine.iter()
                .find(|m| ip_key(m) == ip_key(s) && !base.contains(m))
                .cloned()
                .unwrap_or_else(|| s.clone())
        })
        .collect();
    for m in &mine {
        if !base_keys.contains(&ip_key(m)) && !result.iter().any(|r| ip_key(r) == ip_key(m)) {
            result.push(m.clone());
        }
    }
    if result != common {
        write(&shared, &result)?;
    }
    write_atomic(
        &instance_dir.join(BASE),
        serde_json::to_string(&result)
            .unwrap_or_default()
            .as_bytes(),
    )?;
    Ok(())
}

const TAGS: &str = "server-tags.toml";

/// Теги серверов профиля (адрес → теги). Хранятся отдельно: игра перезаписывает servers.dat.
pub fn load_tags(instance_dir: &Path) -> BTreeMap<String, Vec<String>> {
    std::fs::read_to_string(instance_dir.join(TAGS))
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn set_tags(instance_dir: &Path, ip: &str, tags: &[String]) -> Result<()> {
    let mut all = load_tags(instance_dir);
    let clean: Vec<String> = tags
        .iter()
        .map(|t| t.trim().chars().take(32).collect::<String>())
        .filter(|t| !t.is_empty())
        .take(10)
        .collect();
    if clean.is_empty() {
        all.remove(ip);
    } else {
        all.insert(ip.to_string(), clean);
    }
    let text = toml::to_string_pretty(&all).map_err(|e| Error::parse(TAGS, e))?;
    write_atomic(&instance_dir.join(TAGS), text.as_bytes())
}

/// Разобрать адрес сервера на хост и порт (по умолчанию 25565).
pub fn parse_address(addr: &str) -> Result<(String, u16)> {
    let addr = addr.trim();
    let bad = || Error::invalid(format!("Непонятный адрес сервера: {addr:?}"));
    if addr.is_empty() || addr.len() > 255 || addr.chars().any(|c| c.is_whitespace() || c == '/') {
        return Err(bad());
    }
    if let Some(rest) = addr.strip_prefix('[') {
        let (host, tail) = rest.split_once(']').ok_or_else(bad)?;
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| bad())?,
            None if tail.is_empty() => 25565,
            None => return Err(bad()),
        };
        return Ok((host.to_string(), port));
    }
    match addr.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => {
            Ok((host.to_string(), port.parse().map_err(|_| bad())?))
        }
        // IPv6 без скобок или адрес без порта.
        _ => Ok((addr.to_string(), 25565)),
    }
}

fn varint(mut v: i32, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v = ((v as u32) >> 7) as i32;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn packet(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 5);
    varint(body.len() as i32, &mut out);
    out.extend_from_slice(body);
    out
}

async fn read_varint<R: AsyncReadExt + Unpin>(r: &mut R) -> Result<i32> {
    let mut v: i32 = 0;
    for i in 0..5 {
        let b = r.read_u8().await.map_err(net_err)?;
        v |= ((b & 0x7f) as i32) << (7 * i);
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err(Error::parse("ответ сервера", "слишком длинное число"))
}

fn net_err(e: std::io::Error) -> Error {
    Error::invalid(format!("Сервер не ответил: {e}"))
}

/// Имя SRV-записи, как её ищет игра: только для имени без порта (не IP, не localhost).
pub fn srv_query(addr: &str) -> Option<String> {
    let a = addr.trim();
    let (host, _) = parse_address(a).ok()?;
    let explicit_port = a.starts_with('[') || a.contains(':');
    (!explicit_port && host.parse::<std::net::IpAddr>().is_err() && host != "localhost")
        .then(|| format!("_minecraft._tcp.{host}."))
}

/// Куда на самом деле подключаться: по SRV-записи `_minecraft._tcp`, если она есть.
// shortcut: DNS-серверы берутся из системных настроек (/etc/resolv.conf, реестр Windows);
// если они недоступны напрямую (VPN, частный DNS на macOS), SRV тихо пропускается —
// нужен системный резолвер macOS (DNSServiceQueryRecord), если на это начнут жаловаться.
async fn resolve_srv(addr: &str) -> Option<(String, u16)> {
    let query = srv_query(addr)?;
    let resolver = hickory_resolver::TokioResolver::builder_tokio()
        .ok()?
        .build()
        .ok()?;
    let lookup = tokio::time::timeout(Duration::from_secs(2), resolver.srv_lookup(query))
        .await
        .ok()?
        .ok()?;
    lookup.answers().iter().find_map(|r| match &r.data {
        hickory_resolver::proto::rr::RData::SRV(srv) => Some((
            srv.target.to_utf8().trim_end_matches('.').to_string(),
            srv.port,
        )),
        _ => None,
    })
}

/// Опросить сервер: версия, игроки, описание, задержка. Таймаут — 5 секунд.
/// Как и игра, для адреса без порта сначала смотрит SRV-запись `_minecraft._tcp`.
pub async fn ping(addr: &str) -> Result<Status> {
    let (host, port) = match resolve_srv(addr).await {
        Some(hp) => hp,
        None => parse_address(addr)?,
    };
    tokio::time::timeout(Duration::from_secs(5), ping_inner(&host, port))
        .await
        .map_err(|_| Error::invalid("Сервер не ответил за 5 секунд"))?
}

async fn ping_inner(host: &str, port: u16) -> Result<Status> {
    let mut s = tokio::net::TcpStream::connect((host, port))
        .await
        .map_err(net_err)?;
    let mut hs = vec![0x00];
    varint(-1, &mut hs); // для запроса статуса версия протокола не важна
    varint(host.len() as i32, &mut hs);
    hs.extend_from_slice(host.as_bytes());
    hs.extend_from_slice(&port.to_be_bytes());
    varint(1, &mut hs);
    let mut req = packet(&hs);
    req.extend(packet(&[0x00]));
    s.write_all(&req).await.map_err(net_err)?;

    let len = read_varint(&mut s).await?;
    if !(1..=2 * 1024 * 1024).contains(&len) {
        return Err(Error::parse("ответ сервера", "неверная длина"));
    }
    let mut body = vec![0; len as usize];
    s.read_exact(&mut body).await.map_err(net_err)?;
    let mut cur = std::io::Cursor::new(&body[..]);
    if read_varint(&mut cur).await? != 0 {
        return Err(Error::parse("ответ сервера", "не ответ на запрос статуса"));
    }
    let n = read_varint(&mut cur).await? as usize;
    let start = cur.position() as usize;
    let json = body
        .get(start..start.saturating_add(n))
        .ok_or_else(|| Error::parse("ответ сервера", "обрывается"))?;
    let v: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| Error::parse("ответ сервера", e))?;

    let started = Instant::now();
    let mut ping = vec![0x01];
    ping.extend_from_slice(&1i64.to_be_bytes());
    let mut pong = [0u8; 10];
    let latency_ms = match s.write_all(&packet(&ping)).await {
        Ok(()) => match tokio::time::timeout(Duration::from_secs(2), s.read_exact(&mut pong)).await
        {
            Ok(Ok(_)) => started.elapsed().as_millis() as u64,
            _ => 0,
        },
        Err(_) => 0,
    };
    Ok(Status {
        version: v["version"]["name"].as_str().unwrap_or("?").to_string(),
        protocol: v["version"]["protocol"].as_i64().unwrap_or(-1),
        online: v["players"]["online"].as_i64().unwrap_or(0),
        max: v["players"]["max"].as_i64().unwrap_or(0),
        motd: plain_text(&v["description"]).trim().to_string(),
        latency_ms,
        favicon: v["favicon"]
            .as_str()
            .filter(|f| f.starts_with("data:image/png;base64,"))
            .map(str::to_string),
    })
}

/// Текстовый компонент Minecraft → обычный текст без кодов форматирования `§x`.
pub fn plain_text(v: &serde_json::Value) -> String {
    fn walk(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::String(s) => out.push_str(s),
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            serde_json::Value::Object(o) => {
                if let Some(t) = o.get("text") {
                    walk(t, out);
                }
                if let Some(e) = o.get("extra") {
                    walk(e, out);
                }
            }
            _ => {}
        }
    }
    let mut raw = String::new();
    walk(v, &mut raw);
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn address_default_port_and_ipv6() {
        assert_eq!(
            parse_address("play.example.org").unwrap(),
            ("play.example.org".into(), 25565)
        );
        assert_eq!(
            parse_address("1.2.3.4:25570").unwrap(),
            ("1.2.3.4".into(), 25570)
        );
        assert_eq!(parse_address("[::1]:25566").unwrap(), ("::1".into(), 25566));
    }

    #[test]
    fn address_rejects_garbage() {
        assert!(parse_address("host:notaport").is_err());
        assert!(parse_address("a b").is_err());
        assert!(parse_address("").is_err());
    }

    #[test]
    fn servers_dat_roundtrip_keeps_old_copy() {
        let d = std::env::temp_dir().join(format!("axel-servers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert!(read(&d).unwrap().is_empty());
        let list = vec![
            Server {
                name: "Друзья".into(),
                ip: "mc.example.org".into(),
                icon: None,
                accept_textures: Some(true),
            },
            Server {
                name: "Локальный".into(),
                ip: "127.0.0.1:25566".into(),
                icon: Some("iVBOR".into()),
                accept_textures: None,
            },
        ];
        write(&d, &list).unwrap();
        assert_eq!(read(&d).unwrap(), list);
        write(&d, &list[..1]).unwrap();
        assert!(d.join("servers.dat_old").is_file());
        assert!(
            write(
                &d,
                &[Server {
                    name: " ".into(),
                    ..list[0].clone()
                }]
            )
            .is_err()
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn motd_component_to_plain_text() {
        let v: serde_json::Value =
            serde_json::from_str(r#"{"text":"§aПривет ","extra":[{"text":"мир"},"!"]}"#).unwrap();
        assert_eq!(plain_text(&v), "Привет мир!");
    }

    /// Минимальный сервер: читает рукопожатие и запрос, отвечает статусом и понгом.
    async fn fake_server(json: &'static str) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut c, _) = listener.accept().await.unwrap();
            for _ in 0..2 {
                let n = c.read_u8().await.unwrap(); // пакеты короче 128 байт
                let mut b = vec![0; n as usize];
                c.read_exact(&mut b).await.unwrap();
            }
            let mut body = vec![0x00, json.len() as u8];
            body.extend_from_slice(json.as_bytes());
            let mut out = vec![body.len() as u8];
            out.extend(body);
            c.write_all(&out).await.unwrap();
            let mut ping = [0u8; 10];
            c.read_exact(&mut ping).await.unwrap();
            c.write_all(&ping).await.unwrap();
        });
        port
    }

    #[tokio::test]
    async fn ping_reads_status() {
        let port = fake_server(r#"{"version":{"name":"26.3","protocol":800},"players":{"max":20,"online":3},"description":"§eТест"}"#).await;
        let s = ping(&format!("127.0.0.1:{port}")).await.unwrap();
        assert_eq!(
            (s.version.as_str(), s.online, s.max, s.motd.as_str()),
            ("26.3", 3, 20, "Тест")
        );
    }

    #[tokio::test]
    async fn ping_closed_port_is_error() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert!(ping(&format!("127.0.0.1:{port}")).await.is_err());
    }

    #[test]
    fn tags_live_next_to_servers_dat() {
        let d = std::env::temp_dir().join(format!("axel-srvtags-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert!(load_tags(&d).is_empty());
        set_tags(
            &d,
            "mc.example.org",
            &[" друзья ".into(), "".into(), "выживание".into()],
        )
        .unwrap();
        assert_eq!(load_tags(&d)["mc.example.org"], ["друзья", "выживание"]);
        set_tags(&d, "mc.example.org", &[]).unwrap();
        assert!(load_tags(&d).is_empty(), "пустые теги не хранятся");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn srv_only_for_names_without_port() {
        assert_eq!(
            srv_query("play.example.org").as_deref(),
            Some("_minecraft._tcp.play.example.org.")
        );
        assert_eq!(
            srv_query("play.example.org:25565"),
            None,
            "порт указан, SRV не нужен"
        );
        assert_eq!(srv_query("1.2.3.4"), None);
        assert_eq!(srv_query("[::1]"), None);
        assert_eq!(srv_query("localhost"), None);
    }

    /// Сеть: системный DNS отвечает на SRV-запрос (у hypixel.net записи нет — проверяем, что
    /// резолвер работает и не падает; печатаем, что нашёл).
    #[tokio::test]
    #[ignore = "нужна сеть и DNS"]
    async fn srv_resolver_works_with_system_dns() {
        for host in ["mc.hypixel.net", "play.cubecraft.net"] {
            println!("{host}: {:?}", resolve_srv(host).await);
        }
        // Запись, которая точно есть (XMPP): ошибка здесь значит, что DNS-серверы из
        // системных настроек недоступны напрямую (VPN, частный DNS).
        let r = hickory_resolver::TokioResolver::builder_tokio()
            .unwrap()
            .build()
            .unwrap();
        println!(
            "jabber.org: {:?}",
            r.srv_lookup("_xmpp-server._tcp.jabber.org.")
                .await
                .map(|l| l.answers().len())
        );
    }

    #[test]
    fn server_list_is_shared_within_a_version_line() {
        let root = std::env::temp_dir().join(format!("axel-srv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = crate::paths::DataDir::open(&root).unwrap();
        let (ia, ga, ib, gb) = (
            root.join("a"),
            root.join("a/game"),
            root.join("b"),
            root.join("b/game"),
        );
        let srv = |n: &str, ip: &str| Server {
            name: n.into(),
            ip: ip.into(),
            icon: None,
            accept_textures: None,
        };
        write(&ga, &[srv("A", "a.example.org")]).unwrap();
        write(&gb, &[srv("B", "b.example.org")]).unwrap();
        sync_in(&data, &ia, &ga, "1.16.5").unwrap();
        sync_in(&data, &ib, &gb, "1.16.4").unwrap();
        assert_eq!(
            read(&gb).unwrap().len(),
            2,
            "сервер из сборки A виден в сборке B той же линейки"
        );
        // Удалили сервер в B — после выхода из игры он пропадает и в A.
        write(&gb, &[srv("B", "b.example.org")]).unwrap();
        sync_out(&data, &ib, &gb, "1.16.4").unwrap();
        sync_in(&data, &ia, &ga, "1.16.5").unwrap();
        assert_eq!(read(&ga).unwrap(), vec![srv("B", "b.example.org")]);
        // Другая линейка — свой список.
        assert!(read(&shared_dir(&data, "1.20.1")).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn two_builds_playing_at_once_do_not_erase_each_others_servers() {
        let root = std::env::temp_dir().join(format!("axel-srv2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = crate::paths::DataDir::open(&root).unwrap();
        let (ia, ga, ib, gb) = (
            root.join("a"),
            root.join("a/game"),
            root.join("b"),
            root.join("b/game"),
        );
        let srv = |n: &str, ip: &str| Server {
            name: n.into(),
            ip: ip.into(),
            icon: None,
            accept_textures: None,
        };
        write(&ga, &[srv("Общий", "common.example.org")]).unwrap();
        sync_in(&data, &ia, &ga, "1.16.5").unwrap();
        sync_in(&data, &ib, &gb, "1.16.5").unwrap();
        // Обе сборки запущены. В A добавили сервер, в B — свой и переименовали общий.
        write(
            &ga,
            &[
                srv("Общий", "common.example.org"),
                srv("A", "a.example.org"),
            ],
        )
        .unwrap();
        write(
            &gb,
            &[
                srv("Общий 2", "common.example.org"),
                srv("B", "b.example.org"),
            ],
        )
        .unwrap();
        sync_out(&data, &ia, &ga, "1.16.5").unwrap();
        sync_out(&data, &ib, &gb, "1.16.5").unwrap();
        let all = read(&shared_dir(&data, "1.16.5")).unwrap();
        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Общий 2", "A", "B"], "ни один сервер не потерялся");
        // Удаление в одной сборке расходится, не воскрешая сервер.
        sync_in(&data, &ia, &ga, "1.16.5").unwrap();
        write(&ga, &[srv("A", "a.example.org"), srv("B", "b.example.org")]).unwrap();
        sync_out(&data, &ia, &ga, "1.16.5").unwrap();
        assert_eq!(
            read(&shared_dir(&data, "1.16.5")).unwrap().len(),
            2,
            "удалили только «Общий 2»"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
