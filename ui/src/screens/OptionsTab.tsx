// Вкладка «Настройки игры»: options.txt без ручной правки — графика, звук, управление,
// конфликты клавиш, пресеты, импорт и экспорт раскладки.
import { open, save } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useAutosave } from "../unsaved";
import { api, errText, gameOptions, metaOf, type GraphicsSuggestion, type HardwareTier, type Instance, type OptCategory, type OptionsView, type SharedPart } from "../api";
import { Modal, useDialog } from "../ui/Dialog";
import { t } from "../i18n";

const TIER_WORD: Record<HardwareTier, string> = { low: t("лёгкие"), medium: t("средние"), high: t("высокие") };
/** Итог подбора графики: под что подобрано и сколько значений изменится. */
function fitText(s: GraphicsSuggestion): string {
  const who = [s.gpu, s.memory_mb ? t("{0} ГБ памяти", Math.round(s.memory_mb / 1024)) : ""].filter(Boolean).join(", ");
  const n = Object.keys(s.changes).length;
  const head = who ? t("Подобраны {0} настройки ({1}).", TIER_WORD[s.tier], who) : t("Подобраны {0} настройки.", TIER_WORD[s.tier]);
  return `${head} ${n ? t("Изменится значений: {0}, сохраните, если подходит.", n) : t("Сейчас уже стоят такие.")}`;
}

type Num = { key: string; label: string; min: number; max: number; step: number; show: (v: number) => string };
const GRAPHICS: Num[] = [
  { key: "renderDistance", label: t("Дальность прорисовки"), min: 2, max: 32, step: 1, show: (v) => t("{0} чанков", v) },
  { key: "simulationDistance", label: t("Дальность симуляции"), min: 5, max: 32, step: 1, show: (v) => t("{0} чанков", v) },
  { key: "maxFps", label: t("Ограничение FPS"), min: 10, max: 260, step: 10, show: (v) => (v >= 260 ? t("без ограничения") : `${v}`) },
  { key: "fov", label: t("Поле зрения"), min: -1, max: 1, step: 0.025, show: (v) => `${Math.round(70 + v * 40)}°` },
  { key: "gamma", label: t("Яркость"), min: 0, max: 1, step: 0.05, show: (v) => `${Math.round(v * 100)}%` },
  { key: "guiScale", label: t("Размер интерфейса"), min: 0, max: 6, step: 1, show: (v) => (v === 0 ? t("авто") : `${v}`) },
];
const TOGGLES: [string, string][] = [["enableVsync", t("Вертикальная синхронизация")], ["fullscreen", t("Полный экран")], ["entityShadows", t("Тени существ")]];
const SOUND_NAMES: Record<string, string> = {
  master: t("Общая громкость"), music: t("Музыка"), record: t("Пластинки"), weather: t("Погода"), block: t("Блоки"), hostile: t("Враждебные"),
  neutral: t("Дружелюбные"), player: t("Игроки"), ambient: t("Окружение"), voice: t("Голос"), ui: t("Интерфейс"),
};

/** KeyboardEvent.code / кнопка мыши → название клавиши Minecraft. */
function mcKey(e: KeyboardEvent | MouseEvent): string | null {
  if (e instanceof MouseEvent) return ["key.mouse.left", "key.mouse.middle", "key.mouse.right", "key.mouse.4", "key.mouse.5"][e.button] ?? null;
  const c = e.code;
  const special: Record<string, string> = {
    Space: "space", Tab: "tab", Enter: "enter", Backspace: "backspace", CapsLock: "caps.lock", Escape: "escape",
    ShiftLeft: "left.shift", ShiftRight: "right.shift", ControlLeft: "left.control", ControlRight: "right.control",
    AltLeft: "left.alt", AltRight: "right.alt", MetaLeft: "left.win", MetaRight: "right.win",
    ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Backquote: "grave.accent",
    Minus: "minus", Equal: "equal", BracketLeft: "left.bracket", BracketRight: "right.bracket", Semicolon: "semicolon",
    Quote: "apostrophe", Comma: "comma", Period: "period", Slash: "slash", Backslash: "backslash",
  };
  if (special[c]) return `key.keyboard.${special[c]}`;
  if (/^Key[A-Z]$/.test(c)) return `key.keyboard.${c.slice(3).toLowerCase()}`;
  if (/^Digit\d$/.test(c)) return `key.keyboard.${c.slice(5)}`;
  if (/^F\d{1,2}$/.test(c)) return `key.keyboard.${c.toLowerCase()}`;
  if (/^Numpad\d$/.test(c)) return `key.keyboard.keypad.${c.slice(6)}`;
  return null;
}
const keyLabel = (k: string) => {
  if (k.endsWith(".unknown")) return t("не назначена");
  const m: Record<string, string> = { "key.mouse.left": t("ЛКМ"), "key.mouse.right": t("ПКМ"), "key.mouse.middle": t("Колесо") };
  return m[k] ?? k.replace(/^key\.(keyboard|mouse)\./, "").replace(/\./g, " ").toUpperCase();
};

/** Название действия управления, как в самой игре; у модов — как есть. */
const ACTIONS: Record<string, string> = {
  "attack": t("Атаковать / разрушить"),
  "use": t("Использовать / поставить"),
  "forward": t("Вперёд"),
  "back": t("Назад"),
  "left": t("Влево"),
  "right": t("Вправо"),
  "jump": t("Прыжок"),
  "sneak": t("Красться"),
  "sprint": t("Бег"),
  "drop": t("Выбросить предмет"),
  "inventory": t("Инвентарь"),
  "chat": t("Открыть чат"),
  "playerlist": t("Список игроков"),
  "pickItem": t("Выбрать блок"),
  "command": t("Ввести команду"),
  "socialInteractions": t("Социальные взаимодействия"),
  "screenshot": t("Снимок экрана"),
  "togglePerspective": t("Сменить вид"),
  "smoothCamera": t("Плавная камера"),
  "fullscreen": t("Полный экран"),
  "spectatorOutlines": t("Подсветить игроков"),
  "swapOffhand": t("Поменять предметы в руках"),
  "saveToolbarActivator": t("Сохранить панель"),
  "loadToolbarActivator": t("Загрузить панель"),
  "advancements": t("Достижения"),
  "quickActions": t("Быстрые действия"),
};
function actionName(id: string): string {
  const a = id.replace(/^key_key\./, "").replace(/^key_/, "").replace(/^key\./, "");
  const slot = a.match(/^hotbar\.(\d)$/);
  return slot ? t("Слот {0}", slot[1]) : ACTIONS[a] ?? a;
}

/** Что общее для всех сборок и берёт ли его эта сборка (живая синхронизация, идея 5). */
function SharedNote({ inst, onChanged }: { inst: Instance; onChanged: (i: Instance) => void }) {
  const dialog = useDialog();
  const [parts, setParts] = useState<SharedPart[] | null>(null);
  useEffect(() => { api.globalSettings().then((g) => setParts(g.shared_options ?? [])).catch(() => setParts([])); }, []);
  if (!parts?.length) return null;
  const names: Record<SharedPart, string> = { controls: t("управление"), sound: t("звук"), language: t("язык"), resourcepacks: t("ресурспаки") };
  const own = !!inst.own_options;
  const toggle = async (v: boolean) => {
    try { onChanged(await api.updateInstance(inst.id, { meta: { ...metaOf(inst), own_options: v } })); }
    catch (e) { await dialog.alert(t("Не сохранено"), errText(e)); }
  };
  return (
    <div className="card" style={{ marginBottom: 12 }}>
      <p className="small" style={{ marginTop: 0 }}>
        {own ? t("У этой сборки всё своё, общие настройки не подтягиваются.") : t("Общие для всех сборок: {0}. Что поменяете здесь, другие сборки возьмут при следующем запуске.", parts.map((p) => names[p]).join(", "))}
      </p>
      <label className="row small"><input type="checkbox" checked={own} onChange={(e) => toggle(e.target.checked)} /> {t("У этой сборки свои настройки")}</label>
    </div>
  );
}

export function OptionsTab({ inst, running, onChanged }: { inst: Instance; running: boolean; onChanged: (i: Instance) => void }) {
  const dialog = useDialog();
  const [view, setView] = useState<OptionsView | null>(null);
  const [draft, setDraft] = useState<Record<string, string>>({});
  const [capture, setCapture] = useState<string | null>(null);
  const [naming, setNaming] = useState<OptCategory | null>(null);
  const [presetName, setPresetName] = useState("");
  const [filter, setFilter] = useState("");
  const [fit, setFit] = useState<GraphicsSuggestion | null>(null);
  const [fitting, setFitting] = useState(false);

  const load = useCallback(() => { gameOptions.view(inst.id).then((v) => { setView(v); setDraft({}); setFit(null); }).catch(() => setView(null)); }, [inst.id]);
  useEffect(load, [load]);
  const values = useMemo(() => ({ ...Object.fromEntries(view?.entries ?? []), ...draft }), [view, draft]);
  const set = (k: string, v: string) => setDraft((d) => ({ ...d, [k]: v }));

  // Назначение клавиши: следующее нажатие или клик мышью.
  useEffect(() => {
    if (!capture) return;
    const onKey = (e: KeyboardEvent) => { e.preventDefault(); const k = e.code === "Escape" ? "key.keyboard.unknown" : mcKey(e); if (k) { set(capture, k); setCapture(null); } };
    const onMouse = (e: MouseEvent) => { const k = mcKey(e); if (k) { e.preventDefault(); set(capture, k); setCapture(null); } };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("mousedown", onMouse, true);
    return () => { window.removeEventListener("keydown", onKey, true); window.removeEventListener("mousedown", onMouse, true); };
  }, [capture]);

  const dirty = Object.keys(draft).length > 0;
  useAutosave(dirty && !running, async () => {
    try { await gameOptions.set(inst.id, draft); setDraft({}); return true; }
    catch (e) { await dialog.alert(t("Настройки игры не сохранены"), errText(e)); return false; }
  });
  if (!view) return <p className="muted"><span className="spinner" /> {t("Загружаем…")}</p>;
  if (view.entries.length === 0) return <div className="card empty"><p>{t("Файла настроек игры ещё нет, он появится после первого запуска этой сборки.")}</p></div>;

  const act = async (f: () => Promise<unknown>, ok?: string) => {
    try { await f(); load(); if (ok) await dialog.alert(t("Готово"), ok); } catch (e) { await dialog.alert(t("Настройки игры не изменились"), errText(e)); }
  };
  const fitGraphics = async () => {
    setFitting(true);
    try {
      const s = await gameOptions.suggest(inst.id);
      setFit(s);
      setDraft((d) => ({ ...d, ...s.changes }));
    } catch (e) { await dialog.alert(t("Настройки не подобраны"), errText(e)); }
    setFitting(false);
  };
  const keys = Object.entries(values).filter(([k]) => k.startsWith("key_")).sort(([a], [b]) => a.localeCompare(b));
  const conflictKeys = new Set(Object.entries(keys.reduce<Record<string, number>>((m, [, v]) => (v.endsWith(".unknown") ? m : { ...m, [v]: (m[v] ?? 0) + 1 }), {})).filter(([, n]) => n > 1).map(([k]) => k));
  const sounds = Object.keys(values).filter((k) => k.startsWith("soundCategory_"));
  const presets = (c: OptCategory) => view.presets.filter((p) => p.category === c);
  const PresetBar = ({ c }: { c: OptCategory }) => (
    <div className="row small" style={{ marginBottom: 8 }}>
      {c === "graphics" && <button className="btn" disabled={running || fitting} onClick={fitGraphics}>{fitting ? <span className="spinner" /> : null}{t("Подобрать под компьютер")}</button>}
      {presets(c).length > 0 && (
        <select className="field auto mini" aria-label={t("Применить пресет")} value="" disabled={running || dirty}
          onChange={(e) => e.target.value && act(() => gameOptions.applyPreset(inst.id, e.target.value), t("Пресет применён. Перед этим сохранён снимок, вернуть можно на вкладке «Откат»."))}>
          <option value="">{t("Применить пресет…")}</option>
          {presets(c).map((p) => <option key={p.name} value={p.name}>{p.name}</option>)}
        </select>
      )}
      <button className="btn link small" disabled={dirty} onClick={() => { setPresetName(""); setNaming(c); }}>{t("Сохранить как пресет…")}</button>
    </div>
  );

  return (
    <div className="ov">
      <div className="stack">
      <SharedNote inst={inst} onChanged={onChanged} />
      {running && <div className="alert warn" style={{ marginBottom: 12 }}><span>{t("Игра запущена: при выходе она перезапишет настройки, поэтому сохранить можно после закрытия.")}</span></div>}
      {view.conflicts.length > 0 && (
        <div className="alert warn" style={{ marginBottom: 12 }}>
          <div className="h">{t("Одна клавиша на несколько действий:")} {view.conflicts.length}</div>
          {view.conflicts.map((c) => <span key={c.key} className="small">{keyLabel(c.key)}: {c.actions.map(actionName).join(", ")}</span>)}
        </div>
      )}
      <div className="row" style={{ marginBottom: 12 }}>
        <button className="btn pri" disabled={!dirty || running} onClick={() => act(() => gameOptions.set(inst.id, draft))}>{t("Сохранить изменения")}</button>
        <button className="btn" disabled={!dirty} onClick={() => { setDraft({}); setFit(null); }}>{t("Отменить")}</button>
        <span className="muted small">{t("Перед сохранением делается снимок, вернуть можно на вкладке «Откат».")}</span>
      </div>

      <h2 className="subhead">{t("Графика")}</h2>
      <PresetBar c="graphics" />
      {fit && <p className="muted small" style={{ margin: "0 0 8px" }}>{fitText(fit)}</p>}
      <div className="card">
        {GRAPHICS.filter((g) => values[g.key] !== undefined).map((g) => {
          const v = Number(values[g.key]);
          return (
            <div className="setting" key={g.key}>
              <div className="lbl">{g.label}</div>
              <input type="range" min={g.min} max={g.max} step={g.step} value={v} aria-label={g.label} onChange={(e) => set(g.key, e.target.value)} />
              <span className="muted small">{g.show(v)}</span>
            </div>
          );
        })}
        {TOGGLES.filter(([k]) => values[k] !== undefined).map(([k, l]) => (
          <div className="setting" key={k}>
            <div className="lbl">{l}</div>
            <label className="row"><input type="checkbox" checked={values[k] === "true"} onChange={(e) => set(k, String(e.target.checked))} /> {t("включено")}</label>
            <span />
          </div>
        ))}
      </div>

      {sounds.length > 0 && (
        <>
          <h2 className="subhead">{t("Звук")}</h2>
          <PresetBar c="sound" />
          <div className="card">
            {sounds.map((k) => {
              const name = k.replace("soundCategory_", "");
              const v = Number(values[k]);
              return (
                <div className="setting" key={k}>
                  <div className="lbl">{SOUND_NAMES[name] ?? name}</div>
                  <input type="range" min={0} max={1} step={0.05} value={v} aria-label={SOUND_NAMES[name] ?? name} onChange={(e) => set(k, e.target.value)} />
                  <span className="muted small">{Math.round(v * 100)}%</span>
                </div>
              );
            })}
          </div>
        </>
      )}

      <h2 className="subhead">{t("Управление")}</h2>
      <PresetBar c="controls" />
      <div className="row small" style={{ marginBottom: 8 }}>
        <button className="btn link small" onClick={async () => {
          const path = await save({ title: t("Экспорт раскладки"), defaultPath: t("раскладка-{0}.txt", inst.name) }).catch(() => null);
          if (path) act(() => gameOptions.exportLayout(inst.id, path), t("Раскладка сохранена в файл."));
        }}>{t("Экспорт раскладки…")}</button>
        <button className="btn link small" disabled={running || dirty} onClick={async () => {
          const path = await open({ title: t("Импорт раскладки"), filters: [{ name: t("Раскладка"), extensions: ["txt"] }] }).catch(() => null);
          if (typeof path === "string") act(async () => { const n = await gameOptions.importLayout(inst.id, path); await dialog.alert(t("Раскладка загружена"), t("Назначено клавиш: {0}. Перед этим сохранён снимок.", n)); });
        }}>{t("Импорт раскладки…")}</button>
      </div>
      <div className="card" style={{ padding: 0 }}>
        <table className="servers">
          <tbody>
            {keys.map(([k, v]) => (
              <tr key={k} className={conflictKeys.has(v) ? "conflict" : ""}>
                <td className="small">{actionName(k)}</td>
                <td style={{ textAlign: "right" }}>
                  {conflictKeys.has(v) && <span className="badge warn" style={{ marginRight: 8 }}>{t("конфликт")}</span>}
                  <button className={`btn ${capture === k ? "pri" : ""}`} onClick={() => setCapture(capture === k ? null : k)}>
                    {capture === k ? t("Нажмите клавишу… (Esc, чтобы снять)") : keyLabel(v)}
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <details style={{ marginTop: 16 }}>
        <summary>{t("Все параметры options.txt (")}{view.entries.length})</summary>
        <input className="field" type="search" placeholder={t("Найти параметр…")} aria-label={t("Найти параметр…")} value={filter} onChange={(e) => setFilter(e.target.value)} style={{ margin: "8px 0" }} />
        <div className="card" style={{ padding: 0, maxHeight: 360, overflow: "auto" }}>
          <table className="servers">
            <tbody>
              {Object.entries(values).filter(([k]) => !filter || k.toLowerCase().includes(filter.toLowerCase())).map(([k, v]) => (
                <tr key={k}>
                  <td className="mono small">{k}</td>
                  <td><input className="field mono mini" aria-label={k} value={v} onChange={(e) => set(k, e.target.value)} /></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>

      {naming && (
        <Modal title={t("Сохранить пресет")} onClose={() => setNaming(null)}>
          <p className="small muted">{t("Пресет хранит")} {naming === "graphics" ? t("настройки графики") : naming === "sound" ? t("громкость") : t("управление")} {t("этой сборки, его можно применить к любой сборке.")}</p>
          <input className="field" maxLength={48} placeholder={t("Например: Слабый ноутбук")} value={presetName} onChange={(e) => setPresetName(e.target.value)} data-autofocus />
          <div className="acts">
            <button className="btn" onClick={() => setNaming(null)}>{t("Отмена")}</button>
            <button className="btn pri" disabled={!presetName.trim()} onClick={() => { const c = naming; setNaming(null); act(() => gameOptions.savePreset(inst.id, presetName, c), t("Пресет сохранён.")); }}>{t("Сохранить")}</button>
          </div>
        </Modal>
      )}
      </div>
      <aside className="stack">
        <section className="card">
          <h2>{t("Откуда берутся значения")}</h2>
          <p className="muted">{t("Здесь только то, что игра хранит в options.txt этой сборки. Файл входит в снимки, поэтому откат вернёт и эти значения. Память, Java и размер окна настраиваются на вкладке «Запуск и память».")}</p>
        </section>
      </aside>
    </div>
  );
}
