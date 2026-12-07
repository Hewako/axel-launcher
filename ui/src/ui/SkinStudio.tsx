// Skin Studio на экране «Аккаунты и скины»: 3D-скин аккаунта, примерка и библиотека своих скинов.
import { useEffect, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { api, errText, type AccountRef, type Cape, type LibSkin, type SkinTextures, accountKey } from "../api";
import { useDialog } from "./Dialog";
import { SkinView } from "./SkinView";
import { nick, useStreamer } from "../streamer";
import { t } from "../i18n";

// Библиотека общая для обеих карточек: меняется в одной — обновляется в другой.
let lib: LibSkin[] | null = null;
const subs = new Set<() => void>();
async function reloadLib() { lib = await api.skinsLibrary().catch(() => lib ?? []); subs.forEach((f) => f()); }
function useLib(): LibSkin[] | null {
  const [, set] = useState(0);
  useEffect(() => {
    const f = () => set((n) => n + 1);
    subs.add(f);
    if (lib === null) reloadLib();
    return () => { subs.delete(f); };
  }, []);
  return lib;
}

/** Ely.by не даёт менять скин извне: сохраняем файл и открываем страницу загрузки скина. */
const ELY_UPLOAD = "https://ely.by/skins/add";

/** Правая карточка: скин аккаунта в 3D или примерка скина из библиотеки. */
export function SkinCard({ account, trying, onTry, msReady }: { account: AccountRef; trying: LibSkin | null; onTry: (s: LibSkin | null) => void; msReady: boolean }) {
  const dialog = useDialog();
  const streamer = useStreamer();
  const key = accountKey(account);
  const library = useLib();
  const [tex, setTex] = useState<SkinTextures | null | undefined>(undefined);
  const [capes, setCapes] = useState<Cape[]>([]);
  const [busy, setBusy] = useState(false);
  const [name, setName] = useState("");
  const ms = account.provider === "microsoft";

  useEffect(() => {
    setTex(undefined);
    setCapes([]);
    api.skinTextures(key).then(setTex).catch(() => setTex(null));
    if (ms && msReady) api.skinCapes(key).then(setCapes).catch(() => setCapes([]));
  }, [key, ms, msReady]);
  useEffect(() => setName(trying?.name ?? ""), [trying?.id]);

  const activeCape = ms ? capes.find((c) => c.active)?.image : tex?.cape;
  const keepCurrent = async () => {
    try { await api.skinAddCurrent(key); await reloadLib(); }
    catch (e) { await dialog.alert(t("Скин не сохранился"), errText(e)); }
  };

  const apply = async (s: LibSkin) => {
    setBusy(true);
    try {
      if (ms) {
        // Чтобы можно было вернуться, текущий скин сначала попадает в библиотеку (если его там нет).
        if (tex?.skin && !(library ?? []).some((x) => x.image === tex.skin)) await api.skinAddCurrent(key).catch(() => {});
        setTex(await api.skinApplyMicrosoft(key, s.id));
        await reloadLib();
        onTry(null);
      } else {
        const path = await save({ title: t("Сохранить скин для ely.by"), defaultPath: `${s.name}.png`, filters: [{ name: "PNG", extensions: ["png"] }] }).catch(() => null);
        if (!path) return;
        await api.skinSaveFile(s.id, path);
        await api.openLink(ELY_UPLOAD);
        await dialog.alert(t("Остался один шаг на ely.by"), t("Файл скина сохранён. На открывшейся странице ely.by загрузите его как свой скин. Через несколько минут новый скин появится и в лаунчере."));
      }
    } catch (e) { await dialog.alert(t("Скин не поставился"), errText(e)); }
    finally { setBusy(false); }
  };
  const update = async (s: LibSkin, patch: { name?: string; slim?: boolean }) => {
    try { const n = await api.skinUpdate(s.id, patch.name ?? s.name, patch.slim ?? s.slim); await reloadLib(); onTry(n); }
    catch (e) { await dialog.alert(t("Скин не сохранился"), errText(e)); }
  };
  const toFile = async (s: LibSkin) => {
    const path = await save({ title: t("Сохранить скин в файл"), defaultPath: `${s.name}.png`, filters: [{ name: "PNG", extensions: ["png"] }] }).catch(() => null);
    if (!path) return;
    try { await api.skinSaveFile(s.id, path); } catch (e) { await dialog.alert(t("Скин не сохранился"), errText(e)); }
  };
  const remove = async (s: LibSkin) => {
    const ok = await dialog.confirm({ title: t("Удалить скин «{0}»?", s.name), body: t("Скин пропадёт из библиотеки лаунчера. На аккаунте ничего не изменится."), confirm: t("Удалить скин"), danger: true });
    if (!ok) return;
    try { await api.skinDelete(s.id); await reloadLib(); onTry(null); } catch (e) { await dialog.alert(t("Скин не удалился"), errText(e)); }
  };
  const setCape = async (id: string | null) => {
    try { await api.skinSetCape(key, id); setCapes((cs) => cs.map((c) => ({ ...c, active: c.id === id }))); }
    catch (e) { await dialog.alert(t("Плащ не сменился"), errText(e)); }
  };

  const shown = trying ? { skin: trying.image, slim: trying.slim } : tex?.skin ? { skin: tex.skin, slim: tex.slim } : null;
  return (
    <section className="card skincard studio" aria-label={t("Скин")}>
      <h2>{trying ? t("Примерка: {0}", trying.name) : t("Скин {0}", nick(account.name, streamer))}</h2>
      <div className="stage">
        {tex === undefined && !trying ? <p className="muted"><span className="spinner" /> {t("Загружаем…")}</p>
          : shown ? <SkinView skin={shown.skin} slim={shown.slim} cape={activeCape} label={trying ? t("Скин «{0}» в 3D, стрелками можно повернуть", trying.name) : t("Скин аккаунта в 3D, стрелками можно повернуть")} />
          : <p className="muted small">{t("Скина нет, в игре будет стандартный Steve или Alex.")}</p>}
      </div>
      {trying ? (
        <div className="try">
          <label className="small muted" htmlFor="skin-name">{t("Название")}</label>
          <input id="skin-name" className="field" maxLength={40} value={name} onChange={(e) => setName(e.target.value)}
            onBlur={() => name.trim() && name !== trying.name && update(trying, { name })} />
          <div className="seg" role="radiogroup" aria-label={t("Руки")}>
            {([[false, t("Обычные руки")], [true, t("Тонкие руки")]] as const).map(([v, l]) => (
              <button key={String(v)} role="radio" aria-checked={trying.slim === v} className={trying.slim === v ? "on" : ""} onClick={() => update(trying, { slim: v })}>{l}</button>
            ))}
          </div>
          <div className="acts">
            <button className="btn pri" disabled={busy || (ms && !msReady)} onClick={() => apply(trying)}>{busy ? t("Ставим…") : ms ? t("Поставить на аккаунт") : t("Поставить на ely.by…")}</button>
            <button className="btn" onClick={() => onTry(null)}>{t("Закончить примерку")}</button>
          </div>
          <div className="acts">
            <button className="btn link small" onClick={() => toFile(trying)}>{t("Сохранить в файл…")}</button>
            <button className="btn link small danger" onClick={() => remove(trying)}>{t("Удалить из библиотеки")}</button>
          </div>
        </div>
      ) : (
        <>
          {tex?.skin && <button className="btn" onClick={keepCurrent}>{t("Сохранить в библиотеку")}</button>}
          {ms && capes.length > 0 && (
            <div className="capes" role="radiogroup" aria-label={t("Плащ")}>
              <button className={`btn small ${!capes.some((c) => c.active) ? "on" : ""}`} role="radio" aria-checked={!capes.some((c) => c.active)} onClick={() => setCape(null)}>{t("Без плаща")}</button>
              {capes.map((c) => <button key={c.id} className={`btn small ${c.active ? "on" : ""}`} role="radio" aria-checked={c.active} onClick={() => setCape(c.id)}>{c.name}</button>)}
            </div>
          )}
          <p className="muted small">{ms ? t("Выберите скин в библиотеке слева, примерьте и поставьте на аккаунт.") : t("Скин Ely.by виден только на серверах, которые используют Ely.by. Примерьте скин из библиотеки, а поставить его поможет ely.by.")}</p>
        </>
      )}
    </section>
  );
}

/** Библиотека своих скинов. Нажатие — примерить. */
export function SkinLibrary({ trying, onTry }: { trying: LibSkin | null; onTry: (s: LibSkin | null) => void }) {
  const dialog = useDialog();
  const library = useLib();
  const add = async () => {
    const file = await open({ title: t("Добавить скин"), filters: [{ name: "PNG", extensions: ["png"] }] }).catch(() => null);
    if (typeof file !== "string") return;
    try { const s = await api.skinAddFile(file); await reloadLib(); onTry(s); }
    catch (e) { await dialog.alert(t("Скин не подошёл"), errText(e)); }
  };
  return (
    <section className="card" aria-labelledby="skins-h">
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 10 }}>
        <h2 id="skins-h" style={{ margin: 0 }}>{t("Мои скины")}</h2>
        <button className="btn" onClick={add}>{t("Добавить из файла…")}</button>
      </div>
      {library === null ? <p className="muted"><span className="spinner" /> {t("Загружаем…")}</p>
        : library.length === 0 ? <p className="muted small">{t("Здесь будут ваши скины. Добавьте PNG-файл скина или сохраните текущий скин аккаунта, чтобы потом к нему вернуться.")}</p>
        : (
          <div className="skinlib">
            {library.map((s) => (
              <button key={s.id} className="sk" aria-pressed={trying?.id === s.id} onClick={() => onTry(trying?.id === s.id ? null : s)} title={t("Примерить")}>
                <SkinView skin={s.image} slim={s.slim} px={2.6} still label={s.name} />
                <span>{s.name}</span>
              </button>
            ))}
          </div>
        )}
    </section>
  );
}
