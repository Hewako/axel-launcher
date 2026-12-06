import { useEffect, useState } from "react";
import { api, errText, type LauncherRelease } from "../api";
import { t } from "../i18n";
import { Icon } from "./icons";

/** Новая версия Axel': лента внизу окна (`ribbon`, с «Позже») и блок в «Настройки → О Axel'»
 *  (`block`). Один компонент, чтобы тексты и порядок кнопок не разошлись. */
export function UpdateNotice({ release, variant, onLater }: { release: LauncherRelease; variant: "ribbon" | "block"; onLater?: () => void }) {
  const open = (url: string) => api.openLink(url).catch(() => {});
  // Обновление прямо из лаунчера (идея 26): файл проверяется по подписи, потом перезапуск.
  const [self, setSelf] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  useEffect(() => { api.launcherCanSelfUpdate().then(setSelf).catch(() => setSelf(false)); }, []);
  const install = async () => {
    setBusy(true);
    setErr("");
    try { await api.launcherInstallUpdate(`v${release.version}`); }
    catch (e) { setErr(errText(e)); setBusy(false); }
  };
  return (
    <div className={`updnote ${variant}`} role="status">
      <Icon name="info" size={18} />
      <div className="txt">
        <b>{t("Вышла новая версия Axel' {0}", release.version)}</b>
        <span>{busy ? t("Скачиваем и ставим, потом Axel' перезапустится…") : self ? t("Обновится за минуту, миры и сборки останутся.") : release.download_url?.endsWith(".zip") ? t("Распакуйте zip поверх папки с программой, миры и сборки останутся.") : release.download_url ? t("Установите поверх, миры и сборки останутся.") : t("Её можно скачать на странице релизов.")}</span>
        {err && <span className="err small">{err}</span>}
      </div>
      <div className="acts">
        {self
          ? <button className="btn get" disabled={busy} onClick={install}><Icon name="download" size={15} /> {busy ? t("Обновляем…") : t("Обновить сейчас")}</button>
          : release.download_url && <button className="btn get" onClick={() => open(release.download_url!)}><Icon name="download" size={15} /> {t("Скачать")}</button>}
        <button className="btn" onClick={() => open(release.url)}>{t("Открыть страницу загрузки")}</button>
        {variant === "ribbon" && onLater && <button className="btn later" onClick={onLater}>{t("Позже")}</button>}
      </div>
    </div>
  );
}
