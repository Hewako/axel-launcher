//! «Поделиться миром» по коду (1.1.2). Отправитель упаковывает мир в zip и держит узел iroh,
//! ключ которого выводится из случайного 12-символьного кода — как у комнаты. Получатель по коду
//! видит название, версию и размер, сам жмёт «Принять», скачивает архив, сверяет SHA-256 и
//! распаковывает мир копией в выбранную сборку; сразу после этого — бэкап. Свободное место
//! проверяется до скачивания и до распаковки. Решение владельца 05.12.2026, docs/plans/release-1.1.md.
//!
//! Протокол — один байт на поток: `?` — описание мира (JSON), `G` — сам архив.
//! shortcut: кто знает код, тот может назваться отправителем — как и с комнатой; код живёт, пока
//! отправитель не перестанет делиться, и передаётся другу самим игроком.

use crate::error::{Error, IoContext, Result};
use crate::paths::{DataDir, is_plain_file_name};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const ALPN: &[u8] = b"axel/world/1";
/// Мир больше этого не передаётся.
pub const MAX_WORLD: u64 = 32 << 30;
/// Описание мира больше этого — испорчено.
const OFFER_MAX: usize = 4096;
/// Распакованный мир не больше стольких размеров архива (защита от zip-бомбы).
const MAX_RATIO: u64 = 50;
const WAIT: Duration = Duration::from_secs(25);

/// Что получатель видит до «Принять».
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldOffer {
    /// Папка мира у отправителя — под этим именем мир ляжет и у получателя.
    pub folder: String,
    pub name: String,
    pub version_name: Option<String>,
    pub data_version: Option<i64>,
    /// Размер архива, байты.
    pub size: u64,
    pub sha256: String,
}

impl WorldOffer {
    /// Описание от чужого лаунчера: имена без путей и управляющих символов, размер в пределах.
    fn checked(self) -> Result<Self> {
        let hex_ok = self.sha256.len() == 64 && self.sha256.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_plain_file_name(&self.folder)
            || self.folder.starts_with('.')
            || self.folder.chars().count() > 128
            || self.size == 0
            || self.size > MAX_WORLD
            || !hex_ok
        {
            return Err(Error::invalid("Описание мира повреждено"));
        }
        Ok(Self {
            name: tidy(&self.name, 64),
            version_name: self.version_name.map(|v| tidy(&v, 32)),
            ..self
        })
    }
}

fn tidy(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn net_err(reason: impl std::fmt::Display) -> Error {
    Error::Network {
        host: "мир по коду".into(),
        reason: reason.to_string(),
    }
}

fn gone_err() -> Error {
    Error::invalid(
        "Мир по этому коду не найден. Проверьте код: у друга должен быть открыт Axel', и он не \
         должен перестать делиться.",
    )
}

/// Ключ узла отправителя — из кода: получатель знает адрес по тому же коду.
fn world_key(code: &str) -> iroh::SecretKey {
    use sha2::{Digest, Sha256};
    let hash: [u8; 32] = Sha256::digest(format!("axel-world-v1:{code}").as_bytes()).into();
    iroh::SecretKey::from_bytes(&hash)
}

// ── Отправитель ─────────────────────────────────────────────────────────────────────────────

/// Упаковать мир `folder` из `game_dir/saves` в `out` и описать его.
pub fn pack(game_dir: &Path, folder: &str, out: &Path) -> Result<WorldOffer> {
    use sha2::{Digest, Sha256};
    if !is_plain_file_name(folder) {
        return Err(Error::invalid("Недопустимое имя мира"));
    }
    let info = crate::worlds::read_world(game_dir, &game_dir.join(".no-backups"), folder)?;
    let src = game_dir.join("saves").join(folder);
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p).at(p)?;
    }
    if let Err(e) = crate::snapshot::zip_world(&src, folder, out) {
        let _ = std::fs::remove_file(out);
        return Err(e);
    }
    let mut f = std::fs::File::open(out).at(out)?;
    let mut h = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = std::io::Read::read(&mut f, &mut buf).at(out)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        size += n as u64;
    }
    if size > MAX_WORLD {
        let _ = std::fs::remove_file(out);
        return Err(Error::invalid("Мир больше 32 ГБ — его не передать по коду"));
    }
    Ok(WorldOffer {
        folder: folder.to_string(),
        name: info.name,
        version_name: info.version_name,
        data_version: info.data_version,
        size,
        sha256: hex::encode(h.finalize()),
    })
}

/// Ответить на один запрос получателя.
async fn serve<R, W>(offer: &WorldOffer, file: &Path, mut recv: R, mut send: W) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut kind = [0u8; 1];
    recv.read_exact(&mut kind).await.map_err(net_err)?;
    match kind[0] {
        b'?' => {
            let json = serde_json::to_vec(offer).map_err(|e| Error::parse("мир", e))?;
            send.write_all(&json).await.map_err(net_err)?;
        }
        b'G' => {
            let mut f = tokio::fs::File::open(file).await.at(file)?;
            tokio::io::copy(&mut f, &mut send).await.map_err(net_err)?;
        }
        _ => {}
    }
    send.flush().await.map_err(net_err)
}

/// Мир, которым сейчас делятся. Пока значение живо, получатели могут скачать мир по коду;
/// после — узел закрыт, архив удалён.
pub struct Sharing {
    pub code: String,
    pub offer: WorldOffer,
    file: PathBuf,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Sharing {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_file(&self.file);
    }
}

/// Начать делиться миром: упаковать и поднять узел с ключом из нового кода.
pub async fn share(data: &DataDir, game_dir: &Path, folder: &str) -> Result<Sharing> {
    let code = crate::room::new_code();
    let file = data.tmp().join(format!("world-{code}.zip"));
    let offer = {
        let (game_dir, folder, file) = (game_dir.to_path_buf(), folder.to_string(), file.clone());
        tokio::task::spawn_blocking(move || pack(&game_dir, &folder, &file))
            .await
            .map_err(|e| Error::invalid(e.to_string()))??
    };
    let ep = match iroh::Endpoint::builder(iroh::endpoint::presets::N0)
        .secret_key(world_key(&code))
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
    {
        Ok(ep) => ep,
        Err(e) => {
            let _ = std::fs::remove_file(&file);
            return Err(net_err(e));
        }
    };
    // Только после связи с посредником адрес попадает в каталог и мир можно найти по коду.
    let _ = tokio::time::timeout(WAIT, ep.online()).await;
    let task = {
        let (offer, file) = (offer.clone(), file.clone());
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                let (offer, file) = (offer.clone(), file.clone());
                tokio::spawn(async move {
                    let Ok(conn) = incoming.await else { return };
                    while let Ok((mut send, recv)) = conn.accept_bi().await {
                        let (offer, file) = (offer.clone(), file.clone());
                        tokio::spawn(async move {
                            if serve(&offer, &file, recv, &mut send).await.is_ok() {
                                let _ = send.finish();
                                let _ = send.stopped().await;
                            }
                        });
                    }
                });
            }
        })
    };
    Ok(Sharing {
        code,
        offer,
        file,
        task,
    })
}

// ── Получатель ──────────────────────────────────────────────────────────────────────────────

async fn read_offer<R: AsyncRead + Unpin>(r: R) -> Result<WorldOffer> {
    let mut body = Vec::new();
    r.take(OFFER_MAX as u64 + 1)
        .read_to_end(&mut body)
        .await
        .map_err(net_err)?;
    if body.len() > OFFER_MAX {
        return Err(Error::invalid("Описание мира повреждено"));
    }
    serde_json::from_slice::<WorldOffer>(&body)
        .map_err(|e| Error::parse("описание мира", e))?
        .checked()
}

/// Скачать архив в `dest`, сверив размер и SHA-256. `progress` — сколько байт уже пришло.
async fn download<R: AsyncRead + Unpin>(
    mut r: R,
    offer: &WorldOffer,
    dest: &Path,
    progress: &(dyn Fn(u64) + Send + Sync),
) -> Result<()> {
    use sha2::{Digest, Sha256};
    let mut out = tokio::fs::File::create(dest).await.at(dest)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    while got < offer.size {
        let want = (offer.size - got).min(buf.len() as u64) as usize;
        let n = r.read(&mut buf[..want]).await.map_err(net_err)?;
        if n == 0 {
            return Err(net_err("связь оборвалась, мир пришёл не целиком"));
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).await.at(dest)?;
        got += n as u64;
        progress(got);
    }
    out.flush().await.at(dest)?;
    if !hex::encode(h.finalize()).eq_ignore_ascii_case(&offer.sha256) {
        return Err(Error::invalid(
            "Мир повреждён по дороге. Попробуйте принять ещё раз.",
        ));
    }
    Ok(())
}

fn no_space(need: u64) -> Error {
    Error::invalid(format!(
        "Не хватает места на диске: нужно ещё {} МБ",
        need.div_ceil(1 << 20)
    ))
}

/// Распаковать скачанный мир копией в `game_dir/saves` и сделать бэкап. Имя занято — рядом
/// ляжет «Мир (`label`)». Возвращает имя папки мира.
pub fn install(
    zip_file: &Path,
    offer: &WorldOffer,
    game_dir: &Path,
    backups_dir: &Path,
    label: &str,
) -> Result<String> {
    let f = std::fs::File::open(zip_file).at(zip_file)?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| Error::parse("архив мира", e))?;
    let total: u64 = (0..zip.len())
        .filter_map(|i| zip.by_index_raw(i).ok().map(|e| e.size()))
        .sum();
    if total > offer.size.saturating_mul(MAX_RATIO) {
        return Err(Error::invalid("Архив мира повреждён"));
    }
    let saves = game_dir.join("saves");
    std::fs::create_dir_all(&saves).at(&saves)?;
    if let Some(free) = crate::paths::free_space(&saves)
        && free < total
    {
        return Err(no_space(total - free));
    }
    let saves = std::fs::canonicalize(&saves).at(&saves)?;
    let dest = crate::worlds::free_name(&saves, &offer.folder, label);
    let staging = crate::paths::unique_sibling(&dest, "incoming");
    let unpacked = crate::worlds::unpack_world(&mut zip, &offer.folder, &staging, zip_file)
        .and_then(|_| {
            if staging.join("level.dat").is_file() {
                Ok(())
            } else {
                Err(Error::invalid("В архиве нет мира"))
            }
        });
    if let Err(e) = unpacked {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    std::fs::rename(&staging, &dest).at(&staging)?;
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    crate::snapshot::backup_world(game_dir, backups_dir, &name)?;
    Ok(name)
}

/// Соединиться с отправителем и задать вопрос `kind`.
/// Узел и соединение возвращаются вместе с потоком: пока они живы, поток не закроется.
async fn ask(
    code: &str,
    kind: u8,
) -> Result<(
    iroh::Endpoint,
    iroh::endpoint::Connection,
    iroh::endpoint::RecvStream,
)> {
    let ep = iroh::Endpoint::bind(iroh::endpoint::presets::N0)
        .await
        .map_err(net_err)?;
    let conn = tokio::time::timeout(
        WAIT,
        crate::friends::connect(&ep, world_key(code).public(), ALPN),
    )
    .await
    .map_err(|_| gone_err())?
    .map_err(|_| gone_err())?;
    let (mut send, recv) = conn.open_bi().await.map_err(net_err)?;
    send.write_all(&[kind]).await.map_err(net_err)?;
    let _ = send.finish();
    Ok((ep, conn, recv))
}

/// Что за мир по этому коду.
pub async fn peek(code: &str) -> Result<WorldOffer> {
    let code = crate::room::normalize_code(code).ok_or_else(gone_err)?;
    let (_ep, _conn, recv) = ask(&code, b'?').await?;
    tokio::time::timeout(Duration::from_secs(15), read_offer(recv))
        .await
        .map_err(|_| gone_err())?
}

/// Принять мир по коду в сборку с папкой игры `game_dir`. Возвращает имя папки мира.
pub async fn receive(
    data: &DataDir,
    code: &str,
    game_dir: &Path,
    backups_dir: &Path,
    label: &str,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<String> {
    let code = crate::room::normalize_code(code).ok_or_else(gone_err)?;
    let offer = peek(&code).await?;
    let tmp = data.tmp();
    std::fs::create_dir_all(&tmp).at(&tmp)?;
    if let Some(free) = crate::paths::free_space(&tmp)
        && free < offer.size
    {
        return Err(no_space(offer.size - free));
    }
    let zip_file = crate::paths::unique_sibling(&tmp.join(format!("world-{code}.zip")), "in");
    let got = async {
        let (_ep, _conn, recv) = ask(&code, b'G').await?;
        let size = offer.size;
        download(recv, &offer, &zip_file, &|n| progress(n, size)).await
    }
    .await;
    if let Err(e) = got {
        let _ = std::fs::remove_file(&zip_file);
        return Err(e);
    }
    let installed = {
        let (zip_file, offer, game_dir, backups_dir, label) = (
            zip_file.clone(),
            offer.clone(),
            game_dir.to_path_buf(),
            backups_dir.to_path_buf(),
            label.to_string(),
        );
        tokio::task::spawn_blocking(move || {
            install(&zip_file, &offer, &game_dir, &backups_dir, &label)
        })
        .await
        .map_err(|e| Error::invalid(e.to_string()))?
    };
    let _ = std::fs::remove_file(&zip_file);
    installed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("axel-ws-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_world(game: &Path, folder: &str) {
        crate::worlds::tests::make_world(game, folder, folder, 4189, 0);
        let w = game.join("saves").join(folder);
        std::fs::write(w.join("region/r.0.0.mca"), vec![7u8; 10_000]).unwrap();
        std::fs::write(w.join("session.lock"), b"lock").unwrap();
    }

    #[tokio::test]
    async fn world_travels_by_code_and_lands_as_a_copy() {
        let root = temp("travel");
        let (from, to) = (root.join("from"), root.join("to"));
        make_world(&from, "Base");
        // У получателя мир с таким именем уже есть — новый не должен его затереть.
        make_world(&to, "Base");
        let zip = root.join("out.zip");
        let offer = pack(&from, "Base", &zip).unwrap();
        assert_eq!(offer.folder, "Base");

        // Описание и архив — через поток в памяти, как через iroh.
        let (a, b) = tokio::io::duplex(1 << 16);
        let (ar, mut aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        aw.write_all(b"?").await.unwrap();
        serve(&offer, &zip, br, bw).await.unwrap();
        drop(aw);
        let got = read_offer(ar).await.unwrap();
        assert_eq!(got, offer);

        let (a, b) = tokio::io::duplex(1 << 16);
        let (ar, mut aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        aw.write_all(b"G").await.unwrap();
        let dl = root.join("in.zip");
        let server = serve(&offer, &zip, br, bw);
        let client = download(ar, &offer, &dl, &|_| {});
        let (s, c) = tokio::join!(server, client);
        s.unwrap();
        c.unwrap();

        let name = install(&dl, &offer, &to, &root.join("backups"), "копия").unwrap();
        assert_eq!(name, "Base (копия)");
        let w = to.join("saves").join(&name);
        assert_eq!(
            std::fs::read(w.join("region/r.0.0.mca")).unwrap().len(),
            10_000
        );
        assert!(!w.join("session.lock").exists());
        assert!(to.join("saves/Base/level.dat").is_file());
        assert!(std::fs::read_dir(root.join("backups")).unwrap().count() == 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn damaged_download_is_rejected() {
        let root = temp("damaged");
        make_world(&root.join("from"), "W");
        let zip = root.join("out.zip");
        let mut offer = pack(&root.join("from"), "W", &zip).unwrap();
        offer.sha256 = "0".repeat(64);
        let data = std::fs::read(&zip).unwrap();
        let err = download(&data[..], &offer, &root.join("in.zip"), &|_| {})
            .await
            .unwrap_err();
        assert!(err.to_string().contains("повреждён"));
        let short = download(&data[..10], &offer, &root.join("in2.zip"), &|_| {}).await;
        assert!(short.is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn offers_from_strangers_are_checked() {
        let ok = WorldOffer {
            folder: "Мир".into(),
            name: "Мир\u{7}\n".into(),
            version_name: Some("1.21.4".into()),
            data_version: Some(4189),
            size: 10,
            sha256: "a".repeat(64),
        };
        assert_eq!(ok.clone().checked().unwrap().name, "Мир");
        for bad in ["../x", "a/b", "C:x", ".hidden", ""] {
            let o = WorldOffer {
                folder: bad.into(),
                ..ok.clone()
            };
            assert!(o.checked().is_err(), "{bad}");
        }
        let big = WorldOffer {
            size: MAX_WORLD + 1,
            ..ok.clone()
        };
        assert!(big.checked().is_err());
        let hash = WorldOffer {
            sha256: "zz".into(),
            ..ok
        };
        assert!(hash.checked().is_err());
    }

    /// Настоящая передача через интернет: `cargo test -p axel-core worldshare -- --ignored`.
    #[tokio::test]
    #[ignore = "нужна сеть: iroh"]
    async fn world_travels_over_the_internet() {
        let root = temp("live");
        make_world(&root.join("from"), "Live");
        let data = DataDir::new(root.join("data"));
        let sharing = share(&data, &root.join("from"), "Live").await.unwrap();
        let offer = peek(&sharing.code).await.unwrap();
        assert_eq!(offer, sharing.offer);
        let name = receive(
            &data,
            &crate::room::pretty_code(&sharing.code),
            &root.join("to"),
            &root.join("backups"),
            "копия",
            &|_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(name, "Live");
        assert!(root.join("to/saves/Live/level.dat").is_file());
        // Перестал делиться — по коду больше ничего нет.
        let code = sharing.code.clone();
        drop(sharing);
        assert!(peek(&code).await.is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn world_key_comes_from_the_code() {
        assert_eq!(
            world_key("AAAABBBBCCCC").public(),
            world_key("AAAABBBBCCCC").public()
        );
        assert_ne!(
            world_key("AAAABBBBCCCC").public(),
            world_key("AAAABBBBCCCD").public()
        );
    }
}
