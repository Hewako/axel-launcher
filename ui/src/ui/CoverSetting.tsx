import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errText, type Instance, type ProfileMeta } from "../api";
import { refreshCovers } from "../covers";
import { t } from "../i18n";
import { Modal, useDialog } from "./Dialog";
import { ProfileIcon } from "./common";

/** Строка «Картинка значка» в «О профиле»: последний скриншот, выбранный, своя картинка или буква. */
export function CoverSetting({ inst, meta, save, onChanged }: {
  inst: Instance; meta: ProfileMeta;
  save: (patch: Partial<ProfileMeta>) => Promise<void>;
  onChanged: (i: Instance) => void;
}) {
  const dialog = useDialog();
  const [picking, setPicking] = useState(false);
  const mode = !meta.cover ? "auto" : meta.cover === "off" ? "off" : meta.cover === "custom" ? "custom" : "shot";
  const set = async (patch: Partial<ProfileMeta>) => { await save(patch); await refreshCovers(); };
  const own = async () => {
    const file = await open({ title: t("Картинка значка"), filters: [{ name: t("Картинки"), extensions: ["png", "jpg", "jpeg"] }] });
    if (typeof file !== "string") return;
    try { onChanged(await api.instanceSetCoverFile(inst.id, file)); await refreshCovers(); }
    catch (e) { await dialog.alert(t("Картинка не подошла"), errText(e)); }
  };
  const opts: [string, string, () => void][] = [
    ["auto", t("Последний скриншот"), () => set({ cover: undefined })],
    ["shot", t("Выбрать скриншот…"), () => setPicking(true)],
    ["custom", t("Своя картинка…"), own],
    ["off", t("Буква"), () => set({ cover: "off" })],
  ];
  return (
    <div className="setting">
      <div className="lbl">{t("Картинка значка")}<span className="hint">{t("кадр из игры этой сборки")}</span></div>
      <div className="row cover-row">
        <ProfileIcon id={inst.id} name={inst.name} color={meta.color} size={40} />
        <div className="seg" role="radiogroup" aria-label={t("Картинка значка")}>
          {opts.map(([k, label, fn]) => (
            <button key={k} role="radio" aria-checked={mode === k} className={mode === k ? "on" : ""} onClick={fn}>{label}</button>
          ))}
        </div>
      </div>
      <span />
      {picking && <ShotPicker id={inst.id} current={meta.cover?.replace(/^shot:/, "")} onClose={() => setPicking(false)}
        onPick={async (f) => { setPicking(false); await set({ cover: `shot:${f}` }); }} />}
    </div>
  );
}

function ShotPicker({ id, current, onPick, onClose }: { id: string; current?: string; onPick: (f: string) => void; onClose: () => void }) {
  const [shots, setShots] = useState<string[] | null>(null);
  const [previews, setPreviews] = useState<Record<string, string>>({});
  useEffect(() => { api.instanceShots(id).then(setShots).catch(() => setShots([])); }, [id]);
  useEffect(() => {
    let alive = true;
    (async () => {
      // По одному, чтобы первые появлялись сразу, а не после всех.
      for (const f of shots ?? []) {
        const url = await api.instanceShotPreview(id, f).catch(() => "");
        if (!alive) return;
        if (url) setPreviews((p) => ({ ...p, [f]: url }));
      }
    })();
    return () => { alive = false; };
  }, [shots, id]);
  return (
    <Modal title={t("Скриншот для значка")} onClose={onClose} wide>
      {shots === null ? <p className="muted">{t("Загрузка…")}</p>
        : shots.length === 0 ? <p className="muted">{t("В этой сборке пока нет скриншотов. В игре они делаются клавишей F2.")}</p>
        : <div className="shot-grid">
          {shots.map((f) => (
            <button key={f} className={`shot ${f === current ? "on" : ""}`} aria-label={f} title={f} onClick={() => onPick(f)}>
              {previews[f] ? <img src={previews[f]} alt="" /> : <span className="shot-wait" aria-hidden />}
            </button>
          ))}
        </div>}
      <div className="acts"><button className="btn" onClick={onClose}>{t("Закрыть")}</button></div>
    </Modal>
  );
}
