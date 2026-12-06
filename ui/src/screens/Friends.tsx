// Вкладка «Друзья» (1.1.1): свой UID, добавить по UID, заявки, друзья со статусом, приглашения
// в комнату и недавние игроки — с кем были в одной комнате.
import { useState } from "react";
import { errText } from "../api";
import { friends, prettyUid, useFriends, type FriendStatus, type Person } from "../friends";
import { prettyCode, room, useRoom } from "../room";
import { useDialog } from "../ui/Dialog";
import { Icon } from "../ui/icons";
import { nick, useStreamer } from "../streamer";
import { t } from "../i18n";

function statusText(s?: FriendStatus): { text: string; cls: string } {
  if (!s) return { text: t("статус неизвестен"), cls: "" };
  if (!s.online) return { text: t("не в сети"), cls: "" };
  if (s.playing && (s.known_server || s.server)) return { text: t("играет в «{0}», сервер {1}", s.playing, s.known_server ? `«${s.known_server}»` : s.server ?? ""), cls: "ok" };
  if (s.playing) return { text: t("играет в «{0}»", s.playing), cls: "ok" };
  return { text: t("в сети"), cls: "ok" };
}

export function Friends() {
  const f = useFriends();
  const r = useRoom();
  const dialog = useDialog();
  const streamer = useStreamer();
  const [uid, setUid] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const [sent, setSent] = useState("");

  const run = async (id: string, fn: () => Promise<unknown>) => {
    setBusy(id); setError("");
    try { await fn(); } catch (e) { setError(errText(e)); } finally { setBusy(null); }
  };
  const add = (e: React.FormEvent) => {
    e.preventDefault();
    if (!uid.trim()) return;
    run("add", async () => { const p = await friends.add(uid); setUid(""); setSent(t("Заявка отправлена: {0}", p.nick)); });
  };
  const isFriend = (key: string) => f.book.friends.some((p) => p.key === key);
  const pending = (key: string) => f.book.outgoing.some((p) => p.key === key);
  const recent = f.book.recent.filter((p) => !isFriend(p.key));
  const who = (p: Person) => nick(p.nick, streamer) ?? p.nick;

  return (
    <>
      <div className="shead">
        <div>
          <h1>{t("Друзья")}</h1>
          <p className="sub">{t("Друзья видят, что вы в сети и где играете, и могут позвать вас в комнату. Чтобы вас нашли, у вас должен быть открыт Axel'.")}</p>
        </div>
      </div>

      <div className="stack friends">
          {f.invites.map((i) => (
            <div className="alert info" key={i.person.key}>
              <div className="h">{t("{0} зовёт вас в комнату", who(i.person))}</div>
              <div className="row" style={{ gap: 8, marginTop: 6 }}>
                <button className="btn pri" disabled={busy !== null} onClick={() => run("join", async () => { await room.join(i.code); friends.dropInvite(i.person.key); })}>
                  {t("Войти в комнату {0}", prettyCode(i.code))}
                </button>
                <button className="btn" onClick={() => friends.dropInvite(i.person.key)}>{t("Не сейчас")}</button>
              </div>
            </div>
          ))}

          <section className="card fr-top">
            <div>
              <h2>{t("Ваш UID")}</h2>
            {f.uid ? (
              <>
                <p className="mono" style={{ fontSize: 20, margin: "4px 0 10px", userSelect: "text" }}>{streamer ? "•••••-•••••-•••••" : prettyUid(f.uid)}</p>
                <button className="btn" onClick={() => { navigator.clipboard?.writeText(prettyUid(f.uid!)).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1500); }).catch(() => {}); }}>
                  {copied ? t("Скопировано") : t("Скопировать")}
                </button>
                <p className="small muted">{t("Отправьте UID другу: по нему он добавит вас в друзья. UID не меняется.")}</p>
              </>
            ) : (
              <p className="muted"><span className="spinner" /> {t("Подключаемся… Без интернета друзья не работают.")}</p>
            )}
            </div>
            <div>
              <h2>{t("Добавить друга")}</h2>
            <form onSubmit={add} className="row" style={{ gap: 8 }}>
              <input className="field grow mono" aria-label={t("UID друга")} placeholder="XXXXX-XXXXX-XXXXX" maxLength={17} value={uid}
                onChange={(e) => { setUid(e.target.value.toUpperCase()); setSent(""); }} />
              <button type="submit" className="btn pri" disabled={!uid.trim() || busy !== null || !f.uid}>{busy === "add" ? t("Ищем…") : t("Отправить заявку")}</button>
            </form>
            {sent && <p className="small ok-text" role="status">{sent}</p>}
            {error && <div className="alert err" role="alert" style={{ marginTop: 8 }}><span>{error}</span></div>}
            </div>
          </section>

          {f.book.incoming.length > 0 && (
            <section className="card">
              <h2>{t("Заявки в друзья")}</h2>
              {f.book.incoming.map((p) => (
                <div className="acc" key={p.key}>
                  <div className="grow"><b>{who(p)}</b><div className="small muted mono">{prettyUid(p.uid)}</div></div>
                  <button className="btn pri" disabled={busy !== null} onClick={() => run(p.key, () => friends.accept(p.key))}>{busy === p.key ? t("Принимаем…") : t("Принять")}</button>
                  <button className="btn" disabled={busy !== null} onClick={() => run(p.key, () => friends.decline(p.key))}>{t("Отклонить")}</button>
                </div>
              ))}
            </section>
          )}

          <section className="card">
            <h2>{t("Друзья")}</h2>
            {f.book.friends.length === 0 && f.book.outgoing.length === 0 && (
              <p className="muted">{t("Пока никого. Попросите друга прислать свой UID или добавьте того, с кем играли в комнате.")}</p>
            )}
            {f.book.friends.map((p) => {
              const st = statusText(f.statuses[p.key]);
              return (
                <div className="acc" key={p.key}>
                  <div className="grow">
                    <b>{who(p)}</b>
                    <div className={`small ${st.cls === "ok" ? "ok-text" : "muted"}`}>{st.text}</div>
                  </div>
                  <button className="btn" disabled={r.role !== "host" || busy !== null}
                    title={r.role === "host" ? undefined : t("Сначала откройте свою комнату на вкладке «Серверы» сборки")}
                    onClick={() => r.role === "host" && run(p.key, async () => { await friends.invite(p.key, r.code); setSent(t("Приглашение отправлено: {0}", who(p))); })}>
                    {t("Позвать в комнату")}
                  </button>
                  <button className="btn" aria-label={t("Удалить {0} из друзей", who(p))} title={t("Удалить из друзей")} disabled={busy !== null}
                    onClick={async () => { if (await dialog.confirm({ title: t("Удалить {0} из друзей?", who(p)), body: t("Вы перестанете видеть друг друга в сети. Снова добавить можно по UID."), confirm: t("Удалить"), danger: true })) run(p.key, () => friends.remove(p.key)); }}>
                    <Icon name="error" size={16} />
                  </button>
                </div>
              );
            })}
            {f.book.outgoing.map((p) => (
              <div className="acc" key={p.key}>
                <div className="grow"><b>{who(p)}</b><div className="small muted">{t("ждём, когда примет заявку")}</div></div>
                <button className="btn" disabled={busy !== null} onClick={() => run(p.key, () => friends.remove(p.key))}>{t("Отменить")}</button>
              </div>
            ))}
          </section>

          <section className="card">
            <h2>{t("Недавние игроки")}</h2>
            {recent.length === 0 ? (
              <p className="muted">{t("Здесь появятся те, с кем вы были в одной комнате.")}</p>
            ) : recent.map((p) => (
              <div className="acc" key={p.key}>
                <div className="grow"><b>{who(p)}</b><div className="small muted">{new Date(p.at * 1000).toLocaleDateString()}</div></div>
                <button className="btn" disabled={busy !== null || pending(p.key)} onClick={() => run(p.key, async () => { await friends.add(p.uid); setSent(t("Заявка отправлена: {0}", who(p))); })}>
                  {pending(p.key) ? t("Заявка отправлена") : t("Добавить в друзья")}
                </button>
              </div>
            ))}
          </section>
      </div>
    </>
  );
}
