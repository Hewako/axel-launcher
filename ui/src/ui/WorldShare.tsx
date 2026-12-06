// «Поделиться миром» и «Принять мир по коду» (1.1.2): код у отправителя и приём у друга.
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState, type FormEvent } from "react";
import { errText, sizeText, worldShare, type Instance, type SharedWorld, type WorldOffer } from "../api";
import { prettyCode } from "../room";
import { Icon } from "./icons";
import { t } from "../i18n";

/** Линейка версий, как в ядре: `1.21.4` → `1.21`. */
const line = (v?: string | null) => (v ? (v.match(/^(\d+\.\d+)/)?.[1] ?? v) : "");

/** Строка под миром, которым делятся: код, «Скопировать», «Перестать делиться». */
export function SharedCode({ s, onStop }: { s: SharedWorld; onStop: () => void }) {
  const [copied, setCopied] = useState(false);
  const copy = () => navigator.clipboard?.writeText(prettyCode(s.code)).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1500); }).catch(() => {});
  return (
    <div className="world sub" aria-live="polite">
      <div className="grow">
        <b className="mono">{prettyCode(s.code)}</b>
        <div className="muted small">{t("Друг вводит этот код в «Принять мир по коду». Код работает, пока у вас открыт Axel'.")}</div>
      </div>
      <div className="acts">
        <button className="btn" onClick={copy}>{copied ? t("Скопировано") : t("Скопировать")}</button>
        <button className="btn link small" onClick={onStop}>{t("Перестать делиться")}</button>
      </div>
    </div>
  );
}

/** Приём мира по коду в эту сборку: код → что за мир → «Принять» → ход скачивания. */
export function ReceiveWorld({ inst, running, onDone, onClose }: {
  inst: Instance;
  running: boolean;
  onDone: (folder: string, offer: WorldOffer) => void;
  onClose: () => void;
}) {
  const [code, setCode] = useState("");
  const [offer, setOffer] = useState<WorldOffer | null>(null);
  const [phase, setPhase] = useState<"idle" | "looking" | "receiving">("idle");
  const [got, setGot] = useState(0);
  const [error, setError] = useState("");
  useEffect(() => {
    const un = listen<{ got: number; total: number }>("world-receive", ({ payload }) => setGot(payload.got));
    return () => { un.then((f) => f()).catch(() => {}); };
  }, []);

  const look = async (e: FormEvent) => {
    e.preventDefault();
    setError(""); setOffer(null); setPhase("looking");
    try { setOffer(await worldShare.peek(code)); } catch (x) { setError(errText(x)); } finally { setPhase("idle"); }
  };
  const accept = async () => {
    if (!offer) return;
    setError(""); setGot(0); setPhase("receiving");
    try { onDone(await worldShare.receive(inst.id, code, t("копия")), offer); } catch (x) { setError(errText(x)); setPhase("idle"); }
  };
  const busy = phase !== "idle";
  const other = offer?.version_name && line(offer.version_name) !== line(inst.game_version);
  const pct = offer && offer.size > 0 ? Math.min(100, (got / offer.size) * 100) : 0;

  return (
    <div className="receive">
      <form className="row" onSubmit={look}>
        <label className="grow">
          <span className="small muted">{t("Код мира от друга")}</span>
          <input className="field mono" value={code} maxLength={14} autoFocus spellCheck={false} placeholder="XXXX-XXXX-XXXX"
            disabled={phase === "receiving"} onChange={(e) => { setCode(e.target.value.toUpperCase()); setOffer(null); setError(""); }} />
        </label>
        <button className="btn" type="submit" disabled={busy || code.replace(/[-\s]/g, "").length !== 12}>{phase === "looking" ? t("Ищем…") : t("Найти")}</button>
        <button className="btn link small" type="button" disabled={phase === "receiving"} onClick={onClose}>{t("Отмена")}</button>
      </form>
      {error && <div className="alert err" role="alert" style={{ marginTop: 8 }}><span>{error}</span></div>}
      {offer && (
        <div className="world">
          <div className="grow">
            <b>{offer.name || offer.folder}</b>
            <div className="muted small">{offer.version_name ?? t("версия неизвестна")} · {sizeText(offer.size)}</div>
            {other && (
              <div className="small" style={{ color: "var(--warn)" }}>
                <Icon name="warn" size={14} /> {t("Мир из {0}, а сборка на {1}. Сразу после приёма Axel' сделает бэкап мира.", offer.version_name!, inst.game_version)}
              </div>
            )}
            {phase === "receiving" && (
              <div aria-live="polite">
                <div className="bar wide" style={{ marginTop: 8 }}><i style={{ width: `${pct}%` }} /></div>
                <span className="muted small">{sizeText(got)} / {sizeText(offer.size)}</span>
              </div>
            )}
          </div>
          <div className="acts">
            <button className="btn pri" disabled={busy || running} onClick={accept}>{phase === "receiving" ? t("Принимаем…") : t("Принять")}</button>
          </div>
        </div>
      )}
      {offer && running && <p className="muted small">{t("Закройте игру в этой сборке, чтобы принять мир.")}</p>}
    </div>
  );
}
