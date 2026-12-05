import { useEffect, useState } from "react";
import { errText } from "../api";
import { prettyCode, room, useRoom } from "../room";
import { t } from "../i18n";
import { useDialog } from "./Dialog";

/** «Игра с друзьями»: комната по коду, в одной сети или через интернет. */
export function RoomCard() {
  const r = useRoom();
  const [code, setCode] = useState("");
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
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
          <button className="btn pri" onClick={() => run(room.create)}>{t("Создать комнату")}</button>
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
          {r.internet === true && <p className="muted small">{t("По этому коду зайдут и друзья из другой сети, через интернет.")}</p>}
          {r.internet === false && <p className="muted small">{t("Через интернет комната сейчас недоступна, зайти можно только из этой же сети.")}</p>}
        </>
      )}
      {r.role === "guest" && (
        <>
          <div className="row">
            <span className="roomcode big mono">{prettyCode(r.code)}</span>
            <button className="btn" onClick={() => run(room.leave)}>{t("Выйти из комнаты")}</button>
          </div>
          <p className="roomstate">
            {r.lost && !r.world ? <><span className="spinner" /> {t("Хозяина сейчас нет. Подключимся сами, как только он откроет мир.")}</>
              : r.world ? (r.internet ? t("Мир «{0}» ждёт вас в игре: «Сетевая игра». Связь через интернет.", r.world) : t("Мир «{0}» ждёт вас в игре: «Сетевая игра».", r.world)) : <><span className="spinner" /> {t("Ищем комнату в вашей сети и в интернете…")}</>}
          </p>
        </>
      )}
      {err && <div className="alert err"><span>{err}</span></div>}
    </section>
  );
}
