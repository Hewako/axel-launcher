import { useEffect, useState } from "react";
import { errText, loaderName, sizeText, type Instance } from "../api";
import { prettyCode, room, useRoom, type BuildChanges, type BuildOffer, type CopyGroup, type Diagnosis } from "../room";
import { Icon } from "./icons";
import { t } from "../i18n";
import { Modal, useDialog } from "./Dialog";
import { friends, useFriends, type Person } from "../friends";
import { nick, useStreamer } from "../streamer";

/** «Игра с друзьями»: комната по коду, в одной сети или через интернет. `inst` — сборка, которую
 *  гости смогут скопировать (или копия сборки хозяина у гостя); `onCopied` — открыть копию. */
export function RoomCard({ inst, onCopied }: { inst?: Instance; onCopied?: (i: Instance) => void }) {
  const instance = inst?.id;
  const r = useRoom();
  const [code, setCode] = useState("");
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const [copying, setCopying] = useState(false);
  const [changes, setChanges] = useState<BuildChanges | null>(null);
  const [updated, setUpdated] = useState(false);
  const [checking, setChecking] = useState(false);
  // Гость в комнате хозяина, у которого скопирована эта сборка: не изменил ли он её.
  const sharedCode = r.role === "guest" && inst?.shared_from?.room === r.code ? r.code : "";
  useEffect(() => {
    if (!sharedCode || !instance) return;
    let live = true;
    room.changes(sharedCode, instance).then((c) => { if (live) setChanges(c); }).catch(() => {});
    return () => { live = false; };
  }, [sharedCode, instance]);
  const update = () => run(async () => {
    if (!instance) return;
    const res = await room.update(sharedCode, instance);
    setChanges(null); setUpdated(true);
    if (res.blocked.length) await dialog.alert(t("Часть файлов не поставлена"), t("В этих файлах найдено заражение, они удалены: {0}", res.blocked.join(", ")));
    if (res.missing.length) await dialog.alert(t("Скопировано не всё"), t("Не удалось получить: {0}", res.missing.join(", ")));
  });
  const dialog = useDialog();
  const renew = async () => {
    if (await dialog.confirm({ title: t("Сменить код комнаты?"), body: t("Старый код перестанет работать, друзьям нужно будет дать новый."), confirm: t("Сменить код") })) run(room.newCode);
  };
  // Последняя комната, куда заходили гостем: код уже в поле.
  useEffect(() => { room.lastCode().then((c) => { if (c) setCode((v) => v || prettyCode(c)); }).catch(() => {}); }, []);
  const run = (f: () => Promise<void>) => { setError(""); f().catch((e) => setError(errText(e))); };
  const err = error || (r.role === "none" ? r.error : "");
  return (
    <section className="card room" aria-label={t("Игра с друзьями")}>
      <h2>{t("Игра с друзьями")}</h2>
      {r.role === "none" && (
        <div className="row">
          <button className="btn pri" onClick={() => run(() => room.create(instance))}>{t("Создать комнату")}</button>
          <span className="muted">{t("или")}</span>
          <input className="field mono roomcode" maxLength={14} value={code} onChange={(e) => setCode(e.target.value.toUpperCase())} placeholder="XXXX-XXXX-XXXX" aria-label={t("Код комнаты")}
            onKeyDown={(e) => { if (e.key === "Enter" && code.trim()) run(() => room.join(code)); }} />
          <button className="btn" disabled={!code.trim()} onClick={() => run(() => room.join(code))}>{t("Войти")}</button>
        </div>
      )}
      {r.role === "host" && (
        <>
          <div className="row">
            <span className="roomcode big mono" aria-label={t("Код комнаты")}>{prettyCode(r.code)}</span>
            <button className="btn" onClick={() => { navigator.clipboard?.writeText(prettyCode(r.code)).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1500); }).catch(() => {}); }}>{copied ? t("Скопировано") : t("Скопировать")}</button>
            <button className="btn" onClick={() => run(room.leave)}>{t("Закрыть комнату")}</button>
          </div>
          <button className="btn link" onClick={renew}>{t("Сменить код")}</button>
          <p className="roomstate">
            {r.world
              ? (r.guests ? t("Мир «{0}» открыт, друзей в комнате: {1}", r.world, r.guests) : t("Мир «{0}» открыт, друзья могут заходить", r.world))
              : t("Отправьте код друзьям и откройте мир в игре: Esc, «Открыть для сети».")}
          </p>
          {instance && <p className="muted small">{t("Друзья в комнате могут скопировать эту сборку: моды, ресурспаки и шейдеры.")}</p>}
          {r.internet === true && <p className="muted small">{t("По этому коду зайдут и друзья из другой сети, через интернет.")}</p>}
          {r.internet === false && <p className="muted small">{t("Через интернет комната сейчас недоступна, зайти можно только из этой же сети.")}</p>}
        </>
      )}
      {r.role === "guest" && (
        <>
          <div className="row">
            <span className="roomcode big mono">{prettyCode(r.code)}</span>
            <button className="btn" onClick={() => setCopying(true)}>{t("Скопировать сборку")}</button>
            <button className="btn" onClick={() => run(room.leave)}>{t("Выйти из комнаты")}</button>
          </div>
          {changes && (
            <div className="alert info">
              <span>{t("Хозяин изменил сборку: новых и обновлённых файлов {0}, убранных {1}.", changes.added, changes.removed)}{changes.order ? " " + t("Порядок ресурспаков тоже другой.") : ""}</span>
              <div className="acts"><button className="btn pri" onClick={update}>{t("Обновить как у хозяина")}</button></div>
            </div>
          )}
          {updated && <p className="muted small">{t("Сборка обновлена как у хозяина. Прежний вариант сохранён в снимках.")}</p>}
          <p className="roomstate">
            {r.lost && !r.world ? <><span className="spinner" /> {t("Хозяина сейчас нет. Подключимся сами, как только он откроет мир.")}</>
              : r.world ? (r.internet ? t("Мир «{0}» ждёт вас в игре: «Сетевая игра». Связь через интернет.", r.world) : t("Мир «{0}» ждёт вас в игре: «Сетевая игра».", r.world)) : <><span className="spinner" /> {t("Ищем комнату в вашей сети и в интернете…")}</>}
          </p>
        </>
      )}
      {r.role !== "none" && r.players && r.players.length > 0 && <Players list={r.players} />}
      {err && <div className="alert err"><span>{err}</span></div>}
      <button className="btn link small" onClick={() => setChecking(true)}>{t("Проверить связь")}</button>
      {checking && <NetCheck onClose={() => setChecking(false)} />}
      {copying && r.role === "guest" && <CopyBuild code={r.code} onClose={() => setCopying(false)} onDone={(i) => { setCopying(false); onCopied?.(i); }} />}
    </section>
  );
}

/** Игроки в комнате с кнопкой «Добавить в друзья». */
function Players({ list }: { list: Person[] }) {
  const f = useFriends();
  const streamer = useStreamer();
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  return (
    <div className="room-players">
      <h3 className="small muted">{t("В комнате")}</h3>
      {list.map((p) => {
        const friend = f.book.friends.some((x) => x.key === p.key);
        const sent = f.book.outgoing.some((x) => x.key === p.key);
        return (
          <div className="row" key={p.key}>
            <b className="grow">{nick(p.nick, streamer) ?? p.nick}</b>
            {friend ? <span className="badge ok">{t("в друзьях")}</span>
              : <button className="btn small" disabled={sent || busy !== ""}
                  onClick={() => { setBusy(p.key); setError(""); friends.add(p.uid).catch((e) => setError(errText(e))).finally(() => setBusy("")); }}>
                  {sent ? t("Заявка отправлена") : busy === p.key ? t("Отправляем…") : t("Добавить в друзья")}
                </button>}
          </div>
        );
      })}
      {error && <div className="alert err"><span>{error}</span></div>}
    </div>
  );
}

const GROUPS: { group: CopyGroup; label: string }[] = [
  { group: "config", label: "Настройки модов (config)" },
  { group: "servers", label: "Список серверов" },
  { group: "scripts", label: "Скрипты KubeJS и настройки по умолчанию" },
];

/** «Скопировать сборку»: что за сборка у хозяина и что взять кроме модов. */
function CopyBuild({ code, onClose, onDone }: { code: string; onClose: () => void; onDone: (i: Instance) => void }) {
  const dialog = useDialog();
  const [offer, setOffer] = useState<BuildOffer | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [off, setOff] = useState<CopyGroup[]>([]);
  useEffect(() => { room.offer(code).then(setOffer).catch((e) => setError(errText(e))); }, [code]);
  const start = async () => {
    if (!offer) return;
    setBusy(true); setError("");
    try {
      const r = await room.copy(code, offer.groups.map((g) => g.group).filter((g) => !off.includes(g)));
      if (r.blocked.length) await dialog.alert(t("Часть файлов не поставлена"), t("В этих файлах найдено заражение, они удалены: {0}", r.blocked.join(", ")));
      if (r.missing.length) await dialog.alert(t("Скопировано не всё"), t("Не удалось получить: {0}", r.missing.join(", ")));
      onDone(r.instance);
    } catch (e) { setError(errText(e)); setBusy(false); }
  };
  return (
    <Modal title={t("Скопировать сборку")} onClose={() => { if (!busy) onClose(); }}>
      {!offer && !error && <p><span className="spinner" /> {t("Узнаём, что за сборка у хозяина…")}</p>}
      {offer && <>
        <p><b>{offer.name}</b> · Minecraft {offer.game_version}, {loaderName[offer.loader]}{offer.loader_version ? ` ${offer.loader_version}` : ""}</p>
        <label className="check">
          <input type="checkbox" checked disabled />
          <span>{t("Моды, ресурспаки и шейдеры")} <span className="muted small">{t("модов: {0}, ресурспаков: {1}, шейдеров: {2} · {3}", offer.mods, offer.resourcepacks, offer.shaders, sizeText(offer.size))}</span></span>
        </label>
        {GROUPS.map(({ group, label }) => {
          const g = offer.groups.find((x) => x.group === group);
          if (!g) return null;
          return (
            <label key={group} className="check">
              <input type="checkbox" disabled={busy} checked={!off.includes(group)} onChange={(e) => setOff(e.target.checked ? off.filter((x) => x !== group) : [...off, group])} />
              <span>{t(label)} <span className="muted small">{t("файлов: {0} · {1}", g.files, sizeText(g.size))}</span></span>
            </label>
          );
        })}
        <p className="muted small">{t("Порядок ресурспаков будет как у хозяина. Память, Java и размер окна останутся вашими.")}</p>
      </>}
      {error && <div className="alert err"><span>{error}</span></div>}
      <div className="acts">
        <button className="btn" disabled={busy} onClick={onClose}>{t("Отмена")}</button>
        <button className="btn pri" disabled={!offer || busy} onClick={start}>{busy ? <><span className="spinner" /> {t("Копируем…")}</> : t("Скопировать")}</button>
      </div>
    </Modal>
  );
}

/** Что мешает комнате — одной фразой, по самой важной причине. */
function verdict(d: Diagnosis): { ok: boolean; text: string } {
  if (!d.lan.length && !d.relay) return { ok: false, text: t("Нет сети. Проверьте подключение к интернету.") };
  if (d.vpn.length && d.relay) return { ok: false, text: t("Включён VPN ({0}). Через интернет связь есть, но друзья из вашей сети могут не найти комнату. Если не получается войти, выключите VPN на время игры.", d.vpn.join(", ")) };
  if (d.vpn.length) return { ok: false, text: t("Мешает VPN ({0}). Выключите его на время игры: с ним друзья могут не найти комнату, а связь через интернет не заработать.", d.vpn.join(", ")) };
  if (!d.port) return { ok: false, text: t("Порт комнаты 47815 занят другой программой. Закройте вторую копию Axel' или программу, которая его заняла.") };
  if (!d.catalog) return { ok: false, text: t("Каталог комнат не находится: мешает фильтр DNS или блокировщик рекламы. Пока играть получится только в одной сети.") };
  if (!d.relay) return { ok: false, text: t("Нет связи с посредником: через интернет комната не заработает, только в одной сети. Обычно мешает прокси или строгий брандмауэр.") };
  return { ok: true, text: t("Всё в порядке: комната работает и в вашей сети, и через интернет.") };
}

/** «Проверить связь»: своя сеть, VPN, порт комнаты, каталог и посредник. */
function NetCheck({ onClose }: { onClose: () => void }) {
  const [d, setD] = useState<Diagnosis | null>(null);
  const [error, setError] = useState("");
  useEffect(() => { room.diagnose().then(setD).catch((e) => setError(errText(e))); }, []);
  const row = (label: string, ok: boolean, text: string) => (
    <><dt>{label}</dt><dd className={ok ? "" : "warn-text"}><Icon name={ok ? "check" : "warn"} size={14} /> {text}</dd></>
  );
  const v = d && verdict(d);
  return (
    <Modal title={t("Проверка связи")} onClose={onClose}>
      {!d && !error && <p><span className="spinner" /> {t("Проверяем сеть, VPN и доступ к посреднику… Это до 20 секунд.")}</p>}
      {d && v && <>
        <div className={v.ok ? "alert ok" : "alert warn"}><span>{v.text}</span></div>
        <dl className="kv">
          {row(t("Своя сеть"), d.lan.length > 0, d.lan.length ? d.lan.join(", ") : t("нет подключения"))}
          {row(t("VPN"), d.vpn.length === 0, d.vpn.length ? t("включён: {0}", d.vpn.join(", ")) : t("нет"))}
          {row(t("Порт комнаты"), d.port, d.port ? t("свободен") : t("занят"))}
          {row(t("Каталог комнат"), d.catalog, d.catalog ? t("доступен") : t("недоступен"))}
          {row(t("Посредник"), d.relay, d.relay ? t("доступен") : t("недоступен"))}
        </dl>
        {d.windows && <p className="muted small">{t("Если друзья из вашей сети не находят комнату, разрешите Axel' в брандмауэре Windows для частных сетей.")}</p>}
      </>}
      {error && <div className="alert err"><span>{error}</span></div>}
      <div className="acts"><button className="btn" onClick={onClose}>{t("Закрыть")}</button></div>
    </Modal>
  );
}
