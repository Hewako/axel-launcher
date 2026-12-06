// Вкладка «Моды → Помощник»: чат с помощником Mod Doctor (ИИ на компьютере). Он отвечает на
// вопросы о сборке и предлагает изменения; меняется что-то только после «Да» игрока.
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { assistant, errText, mods, sizeText, type AssistantMsg, type AssistantProposal, type AssistantStatus, type Instance } from "../api";
import { currentLang, t, tc } from "../i18n";
import { MOD } from "../keys";

type Item = AssistantMsg & { proposals?: (AssistantProposal & { state?: "done" | "no" | "busy"; result?: string })[] };

// Разговор хранится в окне по сборке: короткий, без личных данных, сбрасывается кнопкой.
const key = (id: string) => `axel.assistant.${id}`;
function load(id: string): Item[] {
  try { return JSON.parse(localStorage.getItem(key(id)) ?? "[]"); } catch { return []; }
}
function save(id: string, items: Item[]) {
  try { localStorage.setItem(key(id), JSON.stringify(items.slice(-40))); } catch { /* без хранилища разговор просто не запомнится */ }
}

const TIER: Record<string, string> = { low: t("для слабого компьютера"), medium: t("для среднего компьютера"), high: t("для мощного компьютера") };

export function AssistantTab({ inst, running, seed, onChanged }: {
  inst: Instance;
  running: boolean;
  /** Вопрос, с которым пришли (например, из разбора краша). */
  seed?: string;
  onChanged: () => void;
}) {
  const [status, setStatus] = useState<AssistantStatus | null>(null);
  const [progress, setProgress] = useState<[number, number] | null>(null);
  const [items, setItems] = useState<Item[]>(() => load(inst.id));
  const [text, setText] = useState(seed ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [findings, setFindings] = useState(0);
  const end = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);

  useEffect(() => { assistant.status().then(setStatus).catch((e) => setError(errText(e))); }, []);
  useEffect(() => {
    const un = listen<[number, number]>("assistant-download", ({ payload }) => setProgress(payload));
    return () => { un.then((f) => f()); };
  }, []);
  useEffect(() => { mods.view(inst.id).then((v) => setFindings(v.report.findings.length)).catch(() => setFindings(0)); }, [inst.id]);
  useEffect(() => { save(inst.id, items); end.current?.scrollIntoView({ block: "end" }); }, [inst.id, items]);
  useEffect(() => { if (seed) { setText(seed); box.current?.focus(); } }, [seed]);

  const download = async () => {
    setError(""); setProgress([0, status?.download_bytes ?? 0]);
    try { await assistant.install(); setStatus(await assistant.status()); }
    catch (e) { setError(errText(e)); }
    finally { setProgress(null); }
  };

  const send = async (q = text) => {
    const question = q.trim();
    if (!question || busy) return;
    const history: AssistantMsg[] = items.map(({ role, content }) => ({ role, content }));
    const next: Item[] = [...items, { role: "user", content: question }];
    setItems(next); setText(""); setError(""); setBusy(true);
    try {
      const r = await assistant.ask(inst.id, currentLang() !== "ru", history, question);
      setItems([...next, { role: "assistant", content: r.text, proposals: r.proposals }]);
    } catch (e) {
      const m = errText(e);
      if (!/отмен|cancel/i.test(m)) setError(tc(m));
      setText(question);
      setItems(items);
    } finally { setBusy(false); }
  };

  const decide = async (mi: number, pi: number, yes: boolean) => {
    const mark = (state?: "done" | "no" | "busy", result?: string) =>
      setItems((cur) => cur.map((m, i) => i !== mi ? m : { ...m, proposals: m.proposals?.map((p, j) => j !== pi ? p : { ...p, state, result }) }));
    const p = items[mi].proposals?.[pi];
    if (!p) return;
    if (!yes) { mark("no"); return; }
    mark("busy");
    try { mark("done", await assistant.apply(inst.id, p)); onChanged(); }
    catch (e) { mark(); setError(errText(e)); }
  };

  const clear = () => { setItems([]); setError(""); };

  if (!status) return <div className="card muted">{error || t("Загрузка…")}</div>;
  if (status.unsupported) return <div className="card muted">{t("Помощник Mod Doctor для этой системы пока не поддерживается.")}</div>;

  if (!status.installed) {
    return (
      <div className="card asst-intro">
        <h3>{t("Помощник Mod Doctor")}</h3>
        <p>{t("Отвечает на вопросы о сборке своими словами: почему игра вылетает, почему мало FPS, как поменять крафт. Может предложить исправление, но без вашего «Да» ничего не меняет, а всё сделанное откатывается на вкладке «Откат».")}</p>
        <p className="muted small">{t("Работает прямо на компьютере, без интернета и чужих серверов. Модель {0} подобрана {1}. Пока идёт игра, помощник выключен и не отнимает FPS.", status.model, TIER[status.tier] ?? "")}</p>
        {progress
          ? <div className="asst-progress">
              <progress max={progress[1] || 1} value={progress[0]} aria-label={t("Скачивание помощника")} />
              <span className="muted small">{sizeText(progress[0])} / {sizeText(progress[1])}</span>
              <button className="btn" onClick={() => assistant.cancel()}>{t("Отменить")}</button>
            </div>
          : <button className="btn pri" onClick={download}>{t("Скачать помощника ({0})", sizeText(status.download_bytes))}</button>}
        {error && <div className="alert err">{error}</div>}
      </div>
    );
  }

  const quick = [
    ...(findings > 0 ? [t("Разбери замечания Mod Doctor и предложи, как исправить")] : []),
    t("Почему игра вылетает?"),
    t("Почему мало FPS и что можно сделать?"),
    t("Какие моды в этой сборке лишние или конфликтуют?"),
  ];

  return (
    <div className="card asst">
      <div className="asst-head">
        <h3>{t("Помощник Mod Doctor")}</h3>
        <span className="muted small">{status.model}</span>
        <span style={{ flex: 1 }} />
        {items.length > 0 && <button className="btn link" onClick={clear}>{t("Начать заново")}</button>}
      </div>
      {running && <div className="alert">{t("Пока игра запущена, помощник отдыхает, чтобы не отнимать FPS. Закройте игру и спросите снова.")}</div>}
      <div className="asst-log" aria-live="polite">
        {items.length === 0 && (
          <div className="asst-empty">
            <p className="muted">{t("Спросите о сборке своими словами или выберите вопрос:")}</p>
            <div className="asst-quick">
              {quick.map((q) => <button key={q} className="btn" disabled={running || busy} onClick={() => send(q)}>{q}</button>)}
            </div>
          </div>
        )}
        {items.map((m, mi) => (
          <div key={mi} className={`asst-msg ${m.role}`}>
            <div className="asst-text">{m.content}</div>
            {m.proposals?.map((p, pi) => (
              <div key={pi} className={`asst-prop ${p.state ?? ""}`}>
                <b>{tc(p.title)}</b>
                {p.reason && <span className="small">{p.reason}</span>}
                {p.state === "done" ? <span className="badge ok">{t("Сделано: {0}", tc(p.result ?? ""))}</span>
                  : p.state === "no" ? <span className="muted small">{t("Не стали делать")}</span>
                  : <div className="asst-acts">
                      <button className="btn pri" disabled={running || p.state === "busy"} onClick={() => decide(mi, pi, true)}>{p.state === "busy" ? t("Делаю…") : t("Да, сделать")}</button>
                      <button className="btn" disabled={p.state === "busy"} onClick={() => decide(mi, pi, false)}>{t("Нет")}</button>
                    </div>}
              </div>
            ))}
          </div>
        ))}
        {busy && (
          <div className="asst-msg assistant">
            <span className="muted">{t("Помощник думает… На слабом компьютере ответ может идти минуту-две.")}</span>
            <button className="btn link" onClick={() => assistant.cancel()}>{t("Отменить")}</button>
          </div>
        )}
        <div ref={end} />
      </div>
      {error && <div className="alert err">{error}</div>}
      <div className="asst-input">
        <textarea
          ref={box}
          rows={2}
          value={text}
          maxLength={2000}
          disabled={running}
          placeholder={t("Например: после установки Iris игра вылетает при входе в мир")}
          aria-label={t("Вопрос помощнику")}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => { if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) { e.preventDefault(); send(); } }}
        />
        <button className="btn pri" disabled={running || busy || !text.trim()} onClick={() => send()}>{t("Спросить")} <kbd>{MOD}↵</kbd></button>
      </div>
      <p className="muted small">{t("Ответы пишет ИИ на вашем компьютере, он может ошибаться. Без вашего «Да» ничего не меняется.")}</p>
    </div>
  );
}
