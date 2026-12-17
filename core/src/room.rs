//! Комната: игра в мире друга по коду из 12 символов, в одной сети или через интернет.
//!
//! Хозяин открывает мир в игре «для сети». Его Minecraft раз в ~1,5 с объявляет мир в локальной
//! сети (UDP multicast 224.0.2.60:4445, `[MOTD]…[/MOTD][AD]порт[/AD]`) — Axel' хозяина слушает
//! это объявление со своего компьютера и узнаёт порт игры. Гость вводит код: его Axel' ищет
//! хозяина широковещательным запросом (UDP 47815), открывает у себя проход до игры хозяина и сам
//! объявляет мир у себя — мир появляется в «Сетевой игре», даже если роутер режет multicast.
//!
//! Через интернет (как Hamachi) — библиотека iroh. Axel' хозяина поднимает узел, ключ которого
//! выводится из кода комнаты, поэтому гость по тому же коду знает, кого искать. Адрес узла
//! публикуется в открытом каталоге n0 (DNS/pkarr); соединение идёт напрямую через пробитый NAT,
//! а если роутеры не пускают — через общий сервер-посредник n0 (данные шифруются от узла до узла).
//! Гость сначала ищет комнату в своей сети и только потом в интернете.

use crate::error::{Error, Result};
use rand::Rng;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::watch;

/// Порт, на котором Axel' хозяина отвечает на поиск комнаты.
pub const DISCOVERY_PORT: u16 = 47815;
const LAN_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
const LAN_PORT: u16 = 4445;
/// Без 0/O и 1/I, чтобы код не путали при диктовке.
pub(crate) const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Длина кода комнаты: 12 знаков из 32 — 60 бит, перебором не подобрать даже для кода,
/// закреплённого за хозяином навсегда (решение владельца 05.12.2026, раньше было 5).
pub const CODE_LEN: usize = 12;
const PROTO: &str = "AXEL-ROOM 2";
/// Протокол комнат через интернет (ALPN). Первый байт потока: `?` — что за мир, `>` — проход к игре,
/// `#` — копия сборки (`share`).
const ALPN: &[u8] = b"axel/room/1";
/// Сколько гость ищет комнату в своей сети, прежде чем искать в интернете.
const LAN_WAIT: Duration = Duration::from_secs(4);
/// Сколько гость ждёт соединения через интернет.
const NET_WAIT: Duration = Duration::from_secs(25);

/// Случайный код комнаты, например `K7M2QX4WBN8T`.
pub fn new_code() -> String {
    let mut rng = rand::thread_rng();
    (0..CODE_LEN)
        .map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char)
        .collect()
}

/// Код, введённый человеком: без пробелов, в любом регистре. `None` — такого кода быть не может.
pub fn normalize_code(input: &str) -> Option<String> {
    let code: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_ascii_uppercase();
    (code.len() == CODE_LEN && code.bytes().all(|b| ALPHABET.contains(&b))).then_some(code)
}

/// Код для показа и для текста приглашения: группами по 4, `K7M2-QX4W-BN8T`.
pub fn pretty_code(code: &str) -> String {
    code.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

/// Объявление мира в формате Minecraft.
pub fn lan_announcement(motd: &str, port: u16) -> String {
    // В названии мира не должно быть служебных скобок, иначе игра разберёт его неверно.
    let motd = motd.replace("[/MOTD]", "").replace("[AD]", "");
    format!("[MOTD]{motd}[/MOTD][AD]{port}[/AD]")
}

/// Разбор объявления Minecraft: название мира и порт.
pub fn parse_lan_announcement(data: &[u8]) -> Option<(String, u16)> {
    let text = std::str::from_utf8(data).ok()?;
    let motd = text.split_once("[MOTD]")?.1.split_once("[/MOTD]")?.0;
    let port = text.split_once("[AD]")?.1.split_once("[/AD]")?.0;
    let port: u16 = port.trim().parse().ok()?;
    (port > 0).then(|| (motd.to_string(), port))
}

/// Отпечаток для поиска в локальной сети: сам код в сеть не уходит, его видели бы все соседи
/// по Wi-Fi. По отпечатку код не узнать.
fn lan_tag(salt: &str, text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(format!("axel-room-lan-{salt}:{text}").as_bytes())[..12])
}

fn query(code: &str) -> String {
    format!("{PROTO} ? #{}", lan_tag("q", code))
}

/// Спрашивают ли нашу комнату: `Some(true)` — по отпечатку, `Some(false)` — открытым кодом
/// (лаунчеры до 1.4.3), `None` — не нас.
fn query_for(data: &[u8], code: &str) -> Option<bool> {
    let asked = std::str::from_utf8(data)
        .ok()?
        .strip_prefix(PROTO)?
        .strip_prefix(" ? ")?;
    if let Some(tag) = asked.strip_prefix('#') {
        return (tag == lan_tag("q", code)).then_some(true);
    }
    (normalize_code(asked).as_deref() == Some(code)).then_some(false)
}

/// Ответ хозяина: порт игры, порт копии сборки и название мира; порт игры 0 — комната есть, но мир
/// ещё не открыт; порт сборки 0 — сборку скопировать нельзя. `proof` — вместо кода подпись
/// ответа кодом: подделать её, не зная кода, нельзя.
fn reply(code: &str, world: Option<&(String, u16)>, share: u16, proof: bool) -> String {
    let (port, motd) = world.map_or((0, ""), |(m, p)| (*p, m.as_str()));
    let who = if proof {
        format!(
            "#{}",
            lan_tag("r", &format!("{code}:{port}:{share}:{motd}"))
        )
    } else {
        code.to_string()
    };
    format!("{PROTO} ! {who} {port} {share} {motd}")
}

/// Что ответил хозяин на наш код.
#[derive(Debug, Clone, PartialEq)]
enum Answer {
    /// Порт игры, порт сборки, название мира.
    Open(u16, u16, String),
    /// Мир не открыт; порт сборки.
    Closed(u16),
}

/// Ответ хозяина — если это ответ на наш код. `proof_only` — в локальной сети ответ должен быть
/// подписан кодом, иначе любой сосед, увидев запрос, ответил бы первым и увёл игру к себе.
fn parse_reply(data: &[u8], code: &str, proof_only: bool) -> Option<Answer> {
    let rest = std::str::from_utf8(data)
        .ok()?
        .strip_prefix(PROTO)?
        .strip_prefix(" ! ")?;
    let (who, rest) = rest.split_once(' ')?;
    let (port, rest) = rest.split_once(' ')?;
    let (share, motd) = rest.split_once(' ').unwrap_or((rest, ""));
    let share = share.parse::<u16>().ok()?;
    let port = port.parse::<u16>().ok()?;
    let ok = match who.strip_prefix('#') {
        Some(p) => p == lan_tag("r", &format!("{code}:{port}:{share}:{motd}")),
        None => !proof_only && who == code,
    };
    if !ok {
        return None;
    }
    match port {
        0 => Some(Answer::Closed(share)),
        p => Some(Answer::Open(p, share, motd.to_string())),
    }
}

/// Что происходит в комнате — для интерфейса.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoomEvent {
    /// Хозяин: комната создана, ждём, пока мир откроют для сети.
    Waiting,
    /// Хозяин: мир открыт, комната отвечает гостям.
    WorldOpen { motd: String, port: u16 },
    /// Хозяин: гость нашёл комнату.
    GuestFound { ip: String },
    /// Хозяин: комната доступна и через интернет (`ok`) или только в своей сети.
    Internet { ok: bool },
    /// Гость: ищем хозяина.
    Searching,
    /// Гость: мир хозяина появился в «Сетевой игре»; `port` — проход на этом компьютере.
    Joined {
        motd: String,
        host: String,
        port: u16,
        /// Связь через интернет, а не в одной сети.
        internet: bool,
    },
    /// Гость: хозяина сейчас нет (мир закрыт, Axel' хозяина выключен) — пробуем снова сами.
    Lost { reason: String },
}

pub type EventFn = Arc<dyn Fn(RoomEvent) + Send + Sync>;

fn net_err(what: &str, e: std::io::Error) -> Error {
    Error::Network {
        host: "локальная сеть".into(),
        reason: format!("{what}: {e}"),
    }
}

/// Сетевой адаптер компьютера: свой адрес и адрес широковещательной рассылки подсети.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Iface {
    ip: Ipv4Addr,
    broadcast: Ipv4Addr,
}

/// Все адаптеры с адресом IPv4 (кроме петли и «link-local» 169.254.x.x). Адаптеров может быть
/// несколько: Wi-Fi, кабель, VPN, виртуальные сети Hyper-V и WSL — игра шлёт объявления
/// через любой из них, поэтому один «основной» адрес не годится.
fn interfaces() -> Vec<Iface> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) if !v4.ip.is_loopback() && !v4.ip.is_link_local() => {
                let mask = u32::from(v4.netmask);
                Some(Iface {
                    ip: v4.ip,
                    broadcast: v4
                        .broadcast
                        .unwrap_or_else(|| Ipv4Addr::from(u32::from(v4.ip) | !mask)),
                })
            }
            _ => None,
        })
        .collect()
}

/// Адрес принадлежит этому компьютеру.
fn is_this_machine(ip: IpAddr) -> bool {
    ip.is_loopback() || interfaces().iter().any(|i| IpAddr::V4(i.ip) == ip)
}

/// Подключение пришло с этого же компьютера: адрес собеседника совпадает с нашим адресом на
/// этом соединении (игра гостя стучится на свой адрес в сети) или это петля.
fn same_machine(peer: IpAddr, local: IpAddr) -> bool {
    peer.is_loopback() || peer == local
}

/// Ошибка, после которой сокет можно читать дальше. На Windows UDP-сокет получает такую ошибку,
/// когда наш ответ ушёл на уже закрытый порт (гость закрыл сокет после ответа).
fn is_transient(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        e.kind(),
        ConnectionReset | ConnectionAborted | Interrupted | WouldBlock
    )
}

/// UDP-сокет с SO_REUSEADDR: порт 4445 у хозяина может быть занят его же Minecraft.
fn reusable_udp(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    s.set_broadcast(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    s.set_nonblocking(true)?;
    UdpSocket::from_std(s.into())
}

/// Хозяин комнаты: следит, когда мир откроют для сети, и отвечает гостям с этим кодом.
/// `share` — сборка, которую гости могут скопировать. Работает, пока задачу не отменят.
pub async fn host(
    code: String,
    on_event: EventFn,
    share: Option<Arc<crate::share::Host>>,
) -> Result<()> {
    let lan = reusable_udp(LAN_PORT).map_err(|e| net_err("порт объявлений Minecraft", e))?;
    // Группу объявлений слушаем на каждом адаптере: игра шлёт их через тот, что выбрала система.
    let mut joined = 0;
    for i in interfaces() {
        joined += lan.join_multicast_v4(LAN_GROUP, i.ip).is_ok() as usize;
    }
    if joined == 0 {
        lan.join_multicast_v4(LAN_GROUP, Ipv4Addr::UNSPECIFIED)
            .map_err(|e| net_err("группа объявлений Minecraft", e))?;
    }
    let disc = reusable_udp(DISCOVERY_PORT).map_err(|e| net_err("порт комнаты", e))?;
    // Копия сборки в своей сети: TCP на любом свободном порту, порт — в ответе на поиск.
    let shares = match &share {
        Some(_) => Some(
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
                .await
                .map_err(|e| net_err("порт копии сборки", e))?,
        ),
        None => None,
    };
    let share_port = shares
        .as_ref()
        .and_then(|l| l.local_addr().ok())
        .map_or(0, |a| a.port());
    let busy = Arc::new(tokio::sync::Semaphore::new(8));
    on_event(RoomEvent::Waiting);
    let (world_tx, world_rx) = watch::channel::<Option<(String, u16)>>(None);
    // Интернет-часть живёт, пока живёт комната: при закрытии комнаты задача отменяется.
    let _internet = AbortOnDrop(tokio::spawn(internet_host(
        code.clone(),
        world_rx,
        on_event.clone(),
        share.clone(),
    )));
    let mut world: Option<(String, u16)> = None;
    let (mut b1, mut b2) = ([0u8; 1024], [0u8; 256]);
    loop {
        tokio::select! {
            r = lan.recv_from(&mut b1) => {
                let (n, from) = match r {
                    Ok(v) => v,
                    Err(e) if is_transient(&e) => continue,
                    Err(e) => return Err(net_err("объявление Minecraft", e)),
                };
                // Берём только свой мир: объявления других компьютеров сети не наши.
                if let Some(w) = parse_lan_announcement(&b1[..n]).filter(|_| is_this_machine(from.ip()))
                    && world.as_ref() != Some(&w)
                {
                    on_event(RoomEvent::WorldOpen { motd: w.0.clone(), port: w.1 });
                    world_tx.send_replace(Some(w.clone()));
                    world = Some(w);
                }
            }
            r = disc.recv_from(&mut b2) => {
                let (n, from) = match r {
                    Ok(v) => v,
                    Err(e) if is_transient(&e) => continue,
                    Err(e) => return Err(net_err("поиск комнаты", e)),
                };
                if let Some(proof) = query_for(&b2[..n], &code) {
                    // Отвечаем всегда: «мир ещё не открыт» гостю полезнее, чем тишина.
                    let _ = disc.send_to(reply(&code, world.as_ref(), share_port, proof).as_bytes(), from).await;
                    if world.is_some() {
                        on_event(RoomEvent::GuestFound { ip: from.ip().to_string() });
                    }
                }
            }
            r = accept(shares.as_ref()) => {
                let (Ok((stream, _)), Some(h)) = (r, share.clone()) else { continue };
                // Не больше 8 запросов сразу: остальные подождут.
                let Ok(permit) = busy.clone().acquire_owned().await else { continue };
                let code = code.clone();
                tokio::spawn(async move {
                    let _ = stream.set_nodelay(true);
                    crate::share::serve(h, &code, stream).await;
                    drop(permit);
                });
            }
        }
    }
}

/// Принять соединение, если есть на чём; иначе ждать вечно.
async fn accept(l: Option<&TcpListener>) -> std::io::Result<(TcpStream, SocketAddr)> {
    match l {
        Some(l) => l.accept().await,
        None => std::future::pending().await,
    }
}

/// Найденная комната.
#[derive(Debug, Clone)]
pub struct Found {
    /// Адрес игры хозяина.
    pub addr: SocketAddr,
    pub motd: String,
    /// Адаптер этого компьютера, через который пришёл ответ; `None` — хозяин на этом же компьютере.
    pub via: Option<Ipv4Addr>,
    /// Где взять копию сборки хозяина.
    pub share: Option<SocketAddr>,
}

/// Найти хозяина комнаты в своей сети. Ждём до `wait`: комната может быть создана, а мир открыт позже.
pub async fn find(code: &str, wait: Duration) -> Result<Found> {
    search_lan(code, wait, false).await.map_err(|m| match m {
        Miss::Closed => closed_err(code),
        Miss::Silent => silent_err(code),
        Miss::Failed(e) => e,
    })
}

/// Почему комната не нашлась.
enum Miss {
    /// Хозяин ответил: мир ещё не открыт для сети.
    Closed,
    /// Никто не ответил.
    Silent,
    Failed(Error),
}

fn closed_err(code: &str) -> Error {
    Error::invalid(format!(
        "Комната {code} есть, но хозяин ещё не открыл мир для сети. Пусть в игре нажмёт Esc и «Открыть для сети»."
    ))
}

fn silent_err(code: &str) -> Error {
    Error::invalid(format!(
        "Комната {code} не отвечает. Проверьте код и что у хозяина открыт Axel' с этой комнатой."
    ))
}

/// `any` — годится и комната с закрытым миром (для копии сборки), тогда `addr` с портом 0.
async fn search_lan(code: &str, wait: Duration, any: bool) -> std::result::Result<Found, Miss> {
    use tokio::sync::mpsc;
    use tokio::task::JoinSet;
    let q = query(code);
    let mut tasks = JoinSet::new();
    let (tx, mut rx) = mpsc::unbounded_channel::<(Answer, SocketAddr, Option<Ipv4Addr>)>();
    // Один сокет на каждый адаптер, чтобы запрос ушёл во все сети, плюс общий — для петли.
    let mut senders: Vec<(Option<Ipv4Addr>, Vec<Ipv4Addr>, Arc<UdpSocket>)> = Vec::new();
    let mut plan: Vec<(Option<Ipv4Addr>, Vec<Ipv4Addr>)> = interfaces()
        .into_iter()
        .map(|i| (Some(i.ip), vec![i.broadcast, Ipv4Addr::BROADCAST]))
        .collect();
    plan.push((None, vec![Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST]));
    for (via, targets) in plan {
        let bind = via.unwrap_or(Ipv4Addr::UNSPECIFIED);
        let Ok(s) = UdpSocket::bind((bind, 0)).await else {
            continue;
        };
        let _ = s.set_broadcast(true);
        let s = Arc::new(s);
        senders.push((via, targets, s.clone()));
        let (tx, code) = (tx.clone(), code.to_string());
        tasks.spawn(async move {
            let mut buf = [0u8; 512];
            loop {
                match s.recv_from(&mut buf).await {
                    Ok((n, from)) => {
                        if let Some(a) = parse_reply(&buf[..n], &code, true) {
                            let _ = tx.send((a, from, via));
                        }
                    }
                    Err(e) if is_transient(&e) => {}
                    Err(_) => return,
                }
            }
        });
    }
    if senders.is_empty() {
        return Err(Miss::Failed(net_err(
            "поиск комнаты",
            std::io::Error::other("нет сетевого подключения"),
        )));
    }
    let deadline = tokio::time::Instant::now() + wait;
    let mut closed = false;
    while tokio::time::Instant::now() < deadline {
        for (_, targets, s) in &senders {
            for t in targets {
                let _ = s.send_to(q.as_bytes(), (*t, DISCOVERY_PORT)).await;
            }
        }
        let until = (tokio::time::Instant::now() + Duration::from_secs(1)).min(deadline);
        while let Ok(Some((answer, from, via))) = tokio::time::timeout_at(until, rx.recv()).await {
            let share = |p: u16| (p != 0).then(|| SocketAddr::new(from.ip(), p));
            let via = via.filter(|_| !from.ip().is_loopback());
            match answer {
                Answer::Open(port, sp, motd) => {
                    return Ok(Found {
                        addr: SocketAddr::new(from.ip(), port),
                        motd,
                        via,
                        share: share(sp),
                    });
                }
                Answer::Closed(sp) if any && sp != 0 => {
                    return Ok(Found {
                        addr: SocketAddr::new(from.ip(), 0),
                        motd: String::new(),
                        via,
                        share: share(sp),
                    });
                }
                Answer::Closed(_) => closed = true,
            }
        }
    }
    Err(if closed { Miss::Closed } else { Miss::Silent })
}

/// UDP-сокет для объявлений мира: наружу через адаптер `via` (если известен).
fn announcer(via: Option<Ipv4Addr>) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    if let Some(ip) = via {
        s.set_multicast_if_v4(&ip)?;
    }
    s.set_multicast_loop_v4(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)).into())?;
    s.set_nonblocking(true)?;
    UdpSocket::from_std(s.into())
}

/// Куда ведёт проход гостя.
enum Route {
    /// Хозяин в этой же сети: прямо на его игру.
    Lan(SocketAddr),
    /// Хозяин в другой сети: потоки через соединение iroh.
    Internet(iroh::endpoint::Connection),
}

/// Гость: найти комнату (сначала в своей сети, потом в интернете), открыть у себя проход до игры
/// хозяина и объявить мир в «Сетевой игре». Работает, пока задачу не отменят.
pub async fn join(code: String, on_event: EventFn) -> Result<()> {
    on_event(RoomEvent::Searching);
    // Узел iroh живёт, пока живёт проход: с ним закрывается и соединение.
    let mut _endpoint = None;
    let (route, motd, via) = match search_lan(&code, LAN_WAIT, false).await {
        Ok(f) => (Route::Lan(f.addr), f.motd, f.via),
        Err(Miss::Closed) => return Err(closed_err(&code)),
        // В своей сети не нашли (или сети нет) — ищем через интернет.
        Err(Miss::Silent | Miss::Failed(_)) => {
            let (ep, conn, motd) = internet_find(&code).await?;
            _endpoint = Some(ep);
            (Route::Internet(conn), motd, None)
        }
    };
    // Проход: игра гостя подключается к нему, он пересылает всё хозяину.
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .map_err(|e| net_err("проход до игры хозяина", e))?;
    let local_port = listener
        .local_addr()
        .map_err(|e| net_err("проход", e))?
        .port();
    let shown = format!("{motd} · {code}");
    on_event(RoomEvent::Joined {
        motd: shown.clone(),
        host: match &route {
            Route::Lan(a) => a.ip().to_string(),
            Route::Internet(c) => c.remote_id().fmt_short().to_string(),
        },
        port: local_port,
        internet: matches!(route, Route::Internet(_)),
    });
    // Объявляем мир через тот адаптер, где нашли хозяина: так в списке игры один адрес, а не по
    // одному на каждый адаптер.
    let announcer = announcer(via)
        .or_else(|_| announcer(None))
        .map_err(|e| net_err("объявление мира", e))?;
    // В объявлении только название мира: код комнаты по сети открытым текстом не рассылаем.
    let ad = lan_announcement(&motd, local_port);
    let mut tick = tokio::time::interval(Duration::from_millis(1500));
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let _ = announcer.send_to(ad.as_bytes(), (LAN_GROUP, LAN_PORT)).await;
            }
            r = listener.accept() => {
                let Ok((mut game, from)) = r else { continue };
                // Проход только для игры на этом компьютере. Игра идёт по адресу из списка, то есть
                // на один из адресов этого компьютера, поэтому сверяем с адресом на самом соединении.
                let local = game.local_addr().map(|a| a.ip()).ok();
                if !local.is_some_and(|l| same_machine(from.ip(), l)) {
                    continue;
                }
                let _ = game.set_nodelay(true);
                match &route {
                    Route::Lan(host_addr) => {
                        let host_addr = *host_addr;
                        tokio::spawn(async move {
                            if let Ok(mut up) = TcpStream::connect(host_addr).await {
                                let _ = up.set_nodelay(true);
                                let _ = tokio::io::copy_bidirectional(&mut game, &mut up).await;
                            }
                        });
                    }
                    Route::Internet(conn) => {
                        let conn = conn.clone();
                        tokio::spawn(async move {
                            let Ok((mut send, recv)) = conn.open_bi().await else { return };
                            if send.write_all(b">").await.is_err() {
                                return;
                            }
                            let mut up = tokio::io::join(recv, send);
                            let _ = tokio::io::copy_bidirectional(&mut game, &mut up).await;
                        });
                    }
                }
            }
        }
    }
}

/// Задача, которая отменяется вместе с владельцем.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Ключ узла комнаты: из кода, чтобы гость знал адрес хозяина по тому же коду.
/// shortcut: кто знает код, тот может назваться хозяином этой комнаты — как и войти в неё;
/// при росте до публичных комнат — ключ хозяина отдельно, а код как короткая ссылка на него.
fn room_key(code: &str) -> iroh::SecretKey {
    use sha2::{Digest, Sha256};
    let hash: [u8; 32] = Sha256::digest(format!("axel-room-v1:{code}").as_bytes()).into();
    iroh::SecretKey::from_bytes(&hash)
}

fn p2p_err(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Network {
        host: "интернет".into(),
        reason: format!("{what}: {e}"),
    }
}

/// Хозяин в интернете: узел с ключом комнаты. Отвечает на «что за мир» и пробрасывает потоки
/// гостей в свою игру на этом компьютере. Без интернета комната просто работает только в сети.
async fn internet_host(
    code: String,
    world: watch::Receiver<Option<(String, u16)>>,
    on_event: EventFn,
    share: Option<Arc<crate::share::Host>>,
) {
    let ep = match iroh::Endpoint::builder(iroh::endpoint::presets::N0)
        .secret_key(room_key(&code))
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
    {
        Ok(ep) => ep,
        Err(_) => return on_event(RoomEvent::Internet { ok: false }),
    };
    let online = tokio::time::timeout(Duration::from_secs(20), ep.online())
        .await
        .is_ok();
    on_event(RoomEvent::Internet { ok: online });
    while let Some(incoming) = ep.accept().await {
        let (world, on_event, code, share) =
            (world.clone(), on_event.clone(), code.clone(), share.clone());
        tokio::spawn(async move {
            let Ok(conn) = incoming.await else { return };
            let guest = conn.remote_id().fmt_short().to_string();
            while let Ok((mut send, mut recv)) = conn.accept_bi().await {
                let (world, on_event, code, guest, share) = (
                    world.clone(),
                    on_event.clone(),
                    code.clone(),
                    guest.clone(),
                    share.clone(),
                );
                tokio::spawn(async move {
                    let mut kind = [0u8; 1];
                    if recv.read_exact(&mut kind).await.is_err() {
                        return;
                    }
                    let w = world.borrow().clone();
                    match (kind[0], w) {
                        (b'?', w) => {
                            let _ = send
                                .write_all(reply(&code, w.as_ref(), 0, false).as_bytes())
                                .await;
                            let _ = send.finish();
                            if w.is_some() {
                                on_event(RoomEvent::GuestFound { ip: guest });
                            }
                        }
                        (b'>', Some((_, port))) => {
                            if let Ok(mut game) =
                                TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await
                            {
                                let _ = game.set_nodelay(true);
                                let mut down = tokio::io::join(recv, send);
                                let _ = tokio::io::copy_bidirectional(&mut game, &mut down).await;
                            }
                        }
                        (b'#', _) => {
                            if let Some(h) = share {
                                crate::share::serve(h, &code, tokio::io::join(recv, send)).await;
                            }
                        }
                        _ => {}
                    }
                });
            }
        });
    }
}

/// Гость в интернете: соединиться с узлом комнаты и узнать, что за мир.
async fn internet_find(code: &str) -> Result<(iroh::Endpoint, iroh::endpoint::Connection, String)> {
    let ep = iroh::Endpoint::bind(iroh::endpoint::presets::N0)
        .await
        .map_err(|e| p2p_err("узел комнаты", e))?;
    let conn = match tokio::time::timeout(NET_WAIT, ep.connect(room_key(code).public(), ALPN)).await
    {
        Ok(Ok(c)) => c,
        _ => return Err(silent_err(code)),
    };
    let ask = async {
        let (mut send, mut recv) = conn.open_bi().await.map_err(|e| p2p_err("комната", e))?;
        send.write_all(b"?")
            .await
            .map_err(|e| p2p_err("комната", e))?;
        let _ = send.finish();
        recv.read_to_end(512)
            .await
            .map_err(|e| p2p_err("комната", e))
    };
    let answer = tokio::time::timeout(Duration::from_secs(10), ask)
        .await
        .map_err(|_| silent_err(code))??;
    match parse_reply(&answer, code, false) {
        Some(Answer::Open(_, _, motd)) => Ok((ep, conn, motd)),
        Some(Answer::Closed(_)) => Err(closed_err(code)),
        None => Err(silent_err(code)),
    }
}

/// Похоже на VPN или туннель: такие адаптеры уводят трафик мимо своей сети.
fn is_vpn(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "utun",
        "tun",
        "tap",
        "wg",
        "ppp",
        "ipsec",
        "tailscale",
        "zerotier",
        "nordlynx",
        "wireguard",
        "openvpn",
        "proton",
    ]
    .iter()
    .any(|p| n.starts_with(p) || n.contains(p))
}

/// Итог «Проверить связь»: факты, а объясняет их интерфейс.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Diagnosis {
    /// Адреса в своей сети (Wi-Fi, кабель).
    pub lan: Vec<String>,
    /// Адаптеры VPN с адресом IPv4.
    pub vpn: Vec<String>,
    /// Порт поиска комнаты открывается.
    pub port: bool,
    /// Каталог комнат n0 находится по имени (DNS).
    pub catalog: bool,
    /// Посредник n0 доступен: комната работает и через интернет.
    pub relay: bool,
    /// Windows: друзьям из сети может мешать брандмауэр.
    pub windows: bool,
}

/// Проверить, что может помешать комнате. Занимает до ~20 секунд.
pub async fn diagnose() -> Diagnosis {
    let (mut lan, mut vpn) = (Vec::new(), Vec::new());
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        let if_addrs::IfAddr::V4(v4) = &i.addr else {
            continue;
        };
        if v4.ip.is_loopback() || v4.ip.is_link_local() {
            continue;
        }
        if is_vpn(&i.name) {
            vpn.push(i.name.clone());
        } else {
            lan.push(v4.ip.to_string());
        }
    }
    let port = reusable_udp(DISCOVERY_PORT).is_ok();
    let catalog = matches!(
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host(("dns.iroh.link", 443))
        )
        .await,
        Ok(Ok(_))
    );
    let relay = match iroh::Endpoint::bind(iroh::endpoint::presets::N0).await {
        Ok(ep) => {
            let ok = tokio::time::timeout(Duration::from_secs(15), ep.online())
                .await
                .is_ok();
            ep.close().await;
            ok
        }
        Err(_) => false,
    };
    Diagnosis {
        lan,
        vpn,
        port,
        catalog,
        relay,
        windows: cfg!(windows),
    }
}

/// Хозяин комнаты для копии сборки: в своей сети или через интернет.
pub enum Remote {
    Lan(SocketAddr),
    Internet {
        /// Узел живёт, пока жив `Remote`: с ним закрывается и соединение.
        _endpoint: iroh::Endpoint,
        conn: iroh::endpoint::Connection,
    },
}

impl Remote {
    /// Отправить строку запроса и вернуть поток ответа.
    pub async fn open(&self, line: &str) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        use tokio::io::AsyncWriteExt;
        match self {
            Remote::Lan(addr) => {
                let mut s = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
                    .await
                    .map_err(|_| net_err("копия сборки", std::io::ErrorKind::TimedOut.into()))?
                    .map_err(|e| net_err("копия сборки", e))?;
                s.write_all(line.as_bytes())
                    .await
                    .map_err(|e| net_err("копия сборки", e))?;
                Ok(Box::new(s))
            }
            Remote::Internet { conn, .. } => {
                let (mut send, recv) = conn.open_bi().await.map_err(|e| p2p_err("комната", e))?;
                send.write_all(b"#")
                    .await
                    .map_err(|e| p2p_err("комната", e))?;
                send.write_all(line.as_bytes())
                    .await
                    .map_err(|e| p2p_err("комната", e))?;
                let _ = send.finish();
                Ok(Box::new(recv))
            }
        }
    }
}

/// Найти хозяина комнаты для копии сборки: мир может быть ещё не открыт.
pub async fn locate(code: &str) -> Result<Remote> {
    match search_lan(code, LAN_WAIT, true).await {
        Ok(Found { share: Some(a), .. }) => return Ok(Remote::Lan(a)),
        Ok(_) => {
            return Err(Error::invalid(
                "Хозяин этой комнаты не даёт копировать сборку.",
            ));
        }
        Err(Miss::Closed | Miss::Silent | Miss::Failed(_)) => {}
    }
    let ep = iroh::Endpoint::bind(iroh::endpoint::presets::N0)
        .await
        .map_err(|e| p2p_err("узел комнаты", e))?;
    match tokio::time::timeout(NET_WAIT, ep.connect(room_key(code).public(), ALPN)).await {
        Ok(Ok(conn)) => Ok(Remote::Internet {
            _endpoint: ep,
            conn,
        }),
        _ => Err(silent_err(code)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_random_and_readable() {
        let a = new_code();
        assert_eq!(a.len(), CODE_LEN);
        assert!(a.bytes().all(|b| ALPHABET.contains(&b)));
        assert!(!a.contains(['0', 'O', '1', 'I']));
        let many: std::collections::HashSet<String> = (0..200).map(|_| new_code()).collect();
        assert!(many.len() > 190, "коды не повторяются подряд");
    }

    #[test]
    fn typed_codes_are_normalized() {
        assert_eq!(
            normalize_code(" k7m2qx4wbn8t ").as_deref(),
            Some("K7M2QX4WBN8T")
        );
        assert_eq!(
            normalize_code("K7M2-QX4W-BN8T").as_deref(),
            Some("K7M2QX4WBN8T")
        );
        assert_eq!(
            normalize_code("K7M2Q"),
            None,
            "старый короткий код не подходит"
        );
        assert_eq!(
            normalize_code("K7M2-QX4W-BN8O"),
            None,
            "буквы O в кодах нет"
        );
        assert_eq!(pretty_code("K7M2QX4WBN8T"), "K7M2-QX4W-BN8T");
    }

    #[test]
    fn minecraft_announcements() {
        let ad = lan_announcement("Мир Васи", 51234);
        assert_eq!(ad, "[MOTD]Мир Васи[/MOTD][AD]51234[/AD]");
        assert_eq!(
            parse_lan_announcement(ad.as_bytes()),
            Some(("Мир Васи".into(), 51234))
        );
        assert_eq!(parse_lan_announcement(b"[MOTD]x[/MOTD][AD]0[/AD]"), None);
        assert_eq!(parse_lan_announcement(b"garbage"), None);
    }

    #[test]
    fn room_protocol_round_trip() {
        let code = "K7M2QX4WBN8T";
        let q = query(code);
        assert!(!q.contains(code), "код не уходит в сеть открытым текстом");
        assert_eq!(query_for(q.as_bytes(), code), Some(true));
        assert_eq!(query_for(q.as_bytes(), "AAAAAAAAAAAA"), None);
        assert_eq!(
            query_for(format!("{PROTO} ? {code}").as_bytes(), code),
            Some(false),
            "старый лаунчер"
        );
        assert_eq!(query_for(b"AXEL-ROOM 1 ? nope", code), None);
        let world = ("Мир Васи".to_string(), 51234);
        let r = reply(code, Some(&world), 40001, true);
        assert!(!r.contains(code));
        assert_eq!(
            parse_reply(r.as_bytes(), code, true),
            Some(Answer::Open(51234, 40001, "Мир Васи".into()))
        );
        assert_eq!(
            parse_reply(reply(code, None, 40001, true).as_bytes(), code, true),
            Some(Answer::Closed(40001)),
            "мир не открыт, это ответ, а не тишина"
        );
        assert_eq!(
            parse_reply(r.as_bytes(), "AAAAAAAAAAAA", true),
            None,
            "чужой код"
        );
        // Сосед подменил порт в подписанном ответе: подпись не сходится.
        let forged = r.replace("51234", "6666");
        assert_eq!(parse_reply(forged.as_bytes(), code, true), None);
        // Ответ открытым кодом в локальной сети не принимаем, через iroh — можно.
        let plain = reply(code, Some(&world), 40001, false);
        assert_eq!(parse_reply(plain.as_bytes(), code, true), None);
        assert!(parse_reply(plain.as_bytes(), code, false).is_some());
    }

    #[test]
    fn room_key_comes_from_the_code() {
        assert_eq!(
            room_key("K7M2QX4WBN8T").public(),
            room_key("K7M2QX4WBN8T").public(),
            "гость знает адрес хозяина по коду"
        );
        assert_ne!(
            room_key("K7M2QX4WBN8T").public(),
            room_key("K7M2QX4WBN8U").public()
        );
    }

    #[test]
    fn same_machine_connections() {
        let lan: IpAddr = "192.168.1.5".parse().unwrap();
        let other: IpAddr = "192.168.1.9".parse().unwrap();
        assert!(same_machine("127.0.0.1".parse().unwrap(), lan));
        assert!(same_machine(lan, lan), "игра идёт на свой адрес в сети");
        assert!(
            !same_machine(other, lan),
            "чужой компьютер в проход не пускаем"
        );
    }

    #[test]
    fn loopback_is_this_machine() {
        assert!(is_this_machine("127.0.0.1".parse().unwrap()));
        assert!(!is_this_machine("203.0.113.7".parse().unwrap()));
    }

    #[test]
    fn vpn_adapters_are_recognised() {
        for n in ["utun4", "tun0", "wg0", "Tailscale", "NordLynx", "ppp0"] {
            assert!(is_vpn(n), "{n}");
        }
        for n in ["en0", "eth0", "Wi-Fi", "Ethernet", "wlan0"] {
            assert!(!is_vpn(n), "{n}");
        }
    }

    #[test]
    fn dropped_replies_do_not_kill_the_room() {
        let reset = std::io::Error::from(std::io::ErrorKind::ConnectionReset);
        assert!(is_transient(&reset));
        assert!(!is_transient(&std::io::Error::from(
            std::io::ErrorKind::PermissionDenied
        )));
    }

    /// Поиск и ответ по-настоящему, через петлю 127.0.0.1 (широковещательные пакеты в тестах
    /// на macOS режет защита «Локальная сеть»). Проверяет и проход гостя до «игры» хозяина.
    #[tokio::test]
    #[ignore = "сеть компьютера: проверено вручную, `cargo test -p axel-core room -- --ignored`"]
    async fn host_answers_search_and_guest_proxies() {
        let code = new_code();
        let h = tokio::spawn(host(code.clone(), Arc::new(|_| {}), None));
        tokio::time::sleep(Duration::from_millis(300)).await;
        // «Игра» хозяина: TCP-сервер, который отвечает эхом.
        // Как настоящий Minecraft — на всех адресах: гость стучится по адресу хозяина в сети.
        let game = TcpListener::bind("0.0.0.0:0").await.unwrap();
        let game_port = game.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut c, _) = game.accept().await.unwrap();
            let (mut r, mut w) = c.split();
            let _ = tokio::io::copy(&mut r, &mut w).await;
        });
        // Притворяемся Minecraft хозяина: объявляем мир на этот же компьютер.
        let mc = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        for _ in 0..3 {
            mc.send_to(
                lan_announcement("Тест", game_port).as_bytes(),
                ("127.0.0.1", LAN_PORT),
            )
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let f = find(&code, Duration::from_secs(5)).await.unwrap();
        assert_eq!((f.addr.port(), f.motd.as_str()), (game_port, "Тест"));

        // Гость: проход до игры хозяина передаёт данные в обе стороны.
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev = events.clone();
        let g = tokio::spawn(join(
            code.clone(),
            Arc::new(move |e| ev.lock().unwrap().push(e)),
        ));
        let mut port = None;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            port = events.lock().unwrap().iter().find_map(|e| match e {
                RoomEvent::Joined { port, .. } => Some(*port),
                _ => None,
            });
            if port.is_some() {
                break;
            }
        }
        let mut c = TcpStream::connect(("127.0.0.1", port.expect("гость вошёл")))
            .await
            .unwrap();
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        c.write_all(b"ping").await.unwrap();
        let mut buf = [0u8; 4];
        c.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping");
        h.abort();
        g.abort();
    }

    /// Комната создана, а мир ещё не открыт: гость узнаёт об этом, а не получает тишину.
    #[tokio::test]
    #[ignore = "сеть компьютера: `cargo test -p axel-core room -- --ignored`"]
    async fn closed_room_is_reported() {
        let code = new_code();
        let h = tokio::spawn(host(code.clone(), Arc::new(|_| {}), None));
        tokio::time::sleep(Duration::from_millis(300)).await;
        let e = find(&code, Duration::from_secs(3)).await.unwrap_err();
        assert!(e.to_string().contains("не открыл мир"), "{e}");
        h.abort();
    }

    /// Комната через интернет по-настоящему: хозяин и гость — два узла iroh, связь через
    /// каталог и посредника n0. Проверяет и «что за мир», и проход до игры хозяина.
    // Многопоточный, как в приложении: iroh держит фоновые задачи.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "интернет: серверы n0, `cargo test -p axel-core room -- --ignored`"]
    async fn internet_room_round_trip() {
        let code = new_code();
        // «Игра» хозяина: TCP-сервер с эхом.
        let game = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let game_port = game.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = game.accept().await {
                tokio::spawn(async move {
                    let (mut r, mut w) = c.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
            }
        });
        let (tx, rx) = watch::channel(Some(("Тест".to_string(), game_port)));
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev = events.clone();
        let _host = AbortOnDrop(tokio::spawn(internet_host(
            code.clone(),
            rx,
            Arc::new(move |e| ev.lock().unwrap().push(e)),
            None,
        )));
        // Хозяин вышел в сеть и опубликовал адрес.
        for _ in 0..200 {
            if events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, RoomEvent::Internet { .. }))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            events
                .lock()
                .unwrap()
                .contains(&RoomEvent::Internet { ok: true }),
            "{:?}",
            events.lock().unwrap()
        );
        let (_ep, conn, motd) = internet_find(&code).await.unwrap();
        assert_eq!(motd, "Тест");
        let (mut send, recv) = conn.open_bi().await.unwrap();
        send.write_all(b">ping").await.unwrap();
        let mut up = tokio::io::join(recv, send);
        use tokio::io::AsyncReadExt;
        let mut buf = [0u8; 4];
        up.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping");
        drop(tx);
    }
}
