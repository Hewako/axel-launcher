import { useEffect, useRef, useState } from "react";
import { api, errText, mb, statusOf, type Instance, type QuickPlay } from "../api";
import { isActive, launches, type LaunchState } from "../launches";
import { Modal, useDialog } from "./Dialog";
import { t } from "../i18n";
import { Icon } from "./icons";
import { MOD } from "../keys";
import { useCover } from "../covers";

// Цвета значков сборок без выбранного цвета: спокойные, белая буква читается на каждом.
const ICONS = ["#3f7d4e", "#3a6fb0", "#6d52c2", "#a8532f", "#2f7f76", "#7a6234", "#55606e"];

/** Строка таблицы или списка, которая нажимается: мышью, а с клавиатуры — Tab и Enter или пробел. */
export function pressable(fn: () => void) {
  return {
    tabIndex: 0,
    onClick: fn,
    onKeyDown: (e: React.KeyboardEvent) => {
      if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) { e.preventDefault(); fn(); }
    },
  };
}

export function iconFor(id: string): string {
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return ICONS[h % ICONS.length];
}

/** Тёмная буква читается лучше белой (по контрасту WCAG)? Цвет — #rrggbb. */
const isLight = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  if (!Number.isFinite(n)) return false;
  const ch = (c: number) => { const x = c / 255; return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4; };
  const l = 0.2126 * ch(n >> 16) + 0.7152 * ch((n >> 8) & 255) + 0.0722 * ch(n & 255);
  return (l + 0.05) / 0.05 > 1.05 / (l + 0.05); // чёрная буква против белой
};

/** Значок сборки: кадр из её игры, а без скриншотов — первая буква названия на цвете сборки. */
export function ProfileIcon({ id, name, color, size = 36, className = "pi" }: { id: string; name: string; color?: string; size?: number; className?: string }) {
  const cover = useCover(id);
  const radius = Math.max(6, Math.round(size / 5));
  if (cover) return <img className={`${className} pi-shot`} src={cover} alt="" aria-hidden width={size} height={size} style={{ borderRadius: radius }} />;
  const bg = color ?? iconFor(id);
  const letter = [...name.trim()][0]?.toUpperCase() ?? "";
  return (
    <div className={className} aria-hidden
      style={{ width: size, height: size, background: bg, color: isLight(bg) ? "#000" : "#fff", fontSize: Math.round(size * 0.46), borderRadius: radius }}>
      {letter}
    </div>
  );
}

export function StatusBadge({ inst, state }: { inst: Instance; state?: LaunchState }) {
  const s = statusOf(inst, isActive(state) ? state!.phase : undefined);
  return <span className={`badge ${s.cls}`}>{s.text}</span>;
}

/** Ход подготовки: этап, файлы, мегабайты. */
/** Скорость по последним ~3 секундам и оставшееся время. */
function useSpeed(done: number, total: number): { speed: number; eta: number | null } {
  const samples = useRef<[number, number][]>([]);
  const now = Date.now();
  const s = samples.current;
  if (!s.length || s[s.length - 1][1] !== done) s.push([now, done]);
  while (s.length > 2 && now - s[0][0] > 3000) s.shift();
  const [t0, b0] = s[0];
  const speed = now - t0 > 300 ? ((done - b0) * 1000) / (now - t0) : 0;
  return { speed, eta: speed > 0 && total > done ? (total - done) / speed : null };
}

const fmtEta = (sec: number) => (sec < 60 ? t("{0} с", Math.ceil(sec)) : t("{0} мин {1} с", Math.floor(sec / 60), Math.ceil(sec % 60)));

let pausedNow = false;
let pauseListeners: ((v: boolean) => void)[] = [];

/** Кнопка «Пауза / Продолжить» для идущей загрузки: одна пауза на все места, где она видна. */
export function PauseButton({ downloading }: { downloading: boolean }) {
  const [paused, setPaused] = useState(pausedNow);
  useEffect(() => { pauseListeners.push(setPaused); return () => { pauseListeners = pauseListeners.filter((f) => f !== setPaused); }; }, []);
  const set = (v: boolean) => { pausedNow = v; pauseListeners.forEach((f) => f(v)); api.pauseDownloads(v).catch(() => {}); };
  // Загрузка закончилась или отменена — пауза не должна остаться на следующие загрузки.
  useEffect(() => { if (!downloading && pausedNow) set(false); }, [downloading]);
  return downloading ? <button className="btn link small" onClick={() => set(!paused)}>{paused ? t("Продолжить") : t("Пауза")}</button> : null;
}

/** Идёт ли скачивание файлов и сколько процентов готово. */
export function progressOf(state?: LaunchState) {
  const p = state?.progress;
  const pct = p && p.bytes_total > 0 ? Math.min(100, (p.bytes_done / p.bytes_total) * 100) : p && p.files_total > 0 ? (p.files_done / p.files_total) * 100 : 0;
  return { pct, downloading: state?.phase === "preparing" && !!p && p.files_total > 0 && p.files_done < p.files_total };
}

export function LaunchProgress({ state }: { state: LaunchState }) {
  const p = state.progress;
  const { pct, downloading } = progressOf(state);
  const { speed, eta } = useSpeed(p?.bytes_done ?? 0, p?.bytes_total ?? 0);
  return (
    <div className="prep" aria-live="polite">
      <div className="row small">
        {state.phase === "preparing" && <span className="spinner" />}
        <b>{t(state.stageLabel)}</b>
        {p && p.files_total > 0 && (
          <span className="muted">
            {p.files_done} {t("из")} {p.files_total} {t("файлов ·")} {mb(p.bytes_done)} / {mb(p.bytes_total)} {t("МБ")}{p.retries ? t(" · повторов: {0}", p.retries) : ""}
            {downloading && (pausedNow ? t(" · на паузе") : speed > 0 ? t(" · {0} МБ/с{1}", (speed / 1048576).toFixed(1), eta !== null ? t(" · осталось ≈ {0}", fmtEta(eta)) : "") : "")}
          </span>
        )}
        <PauseButton downloading={downloading} />
      </div>
      {p && p.files_total > 0 && <div className="bar wide"><i style={{ width: `${pct}%` }} /></div>}
      {state.javaReason && <span className="muted small">Java: {state.javaReason}</span>}
      {state.warnings.map((w, i) => <span key={i} className="small" style={{ color: "var(--warn)" }}><Icon name="warn" size={14} /> {w}</span>)}
    </div>
  );
}

function QuickPlayDialog({ kind, onClose, onGo }: { kind: "singleplayer" | "multiplayer"; onClose: () => void; onGo: (q: QuickPlay) => void }) {
  const [target, setTarget] = useState("");
  return (
    <Modal title={kind === "singleplayer" ? t("Сразу в мир") : t("Сразу на сервер")} onClose={onClose}>
      <form className="form" onSubmit={(e) => { e.preventDefault(); if (target.trim()) onGo({ kind, target: target.trim() }); }}>
        <label>
          <span>{kind === "singleplayer" ? t("Имя папки мира (в saves/)") : t("Адрес сервера, например play.example.net:25565")}</span>
          <input className="field" value={target} onChange={(e) => setTarget(e.target.value)} data-autofocus />
        </label>
        <span className="muted small">{t("Quick Play работает в версиях, которые его поддерживают; для старых версий вход на сервер передаётся через --server/--port.")}</span>
        <div className="acts">
          <button type="button" className="btn" onClick={onClose}>{t("Отмена")}</button>
          <button className="btn pri" disabled={!target.trim()}>{t("Играть")}</button>
        </div>
      </form>
    </Modal>
  );
}

/** Стрелки вверх и вниз, Home и End в меню: переход между пунктами. */
export function menuArrows(e: React.KeyboardEvent<HTMLElement>) {
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled)")];
  if (items.length === 0) return;
  e.preventDefault();
  const i = items.indexOf(document.activeElement as HTMLElement);
  const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1
    : e.key === "ArrowDown" ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
  items[next].focus();
}

/** fix — «Починить и играть»: сначала починка (Mod Doctor), потом обычный запуск. */
export function PlayButton({ inst, state, compact, fix }: { inst: Instance; state?: LaunchState; compact?: boolean; fix?: () => Promise<void> }) {
  const dialog = useDialog();
  const [menu, setMenu] = useState(false);
  const [quick, setQuick] = useState<null | "singleplayer" | "multiplayer">(null);
  const ref = useRef<HTMLDivElement>(null);
  const active = isActive(state);

  const moreBtn = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!menu) return;
    ref.current?.querySelector<HTMLElement>("[role=menuitem]")?.focus();
    const close = (e: MouseEvent) => { if (!ref.current?.contains(e.target as Node)) setMenu(false); };
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, [menu]);

  const go = async (quickPlay?: QuickPlay, fullVerify = false, safeMode = false, before?: () => Promise<void>) => {
    setMenu(false);
    setQuick(null);
    try {
      await before?.();
      launches.begin(inst.id);
      await api.launch(inst.id, quickPlay, fullVerify, safeMode);
    } catch (e) {
      await dialog.alert(t("Не удалось начать запуск"), errText(e));
    }
  };

  const stop = async () => {
    if (state?.phase === "running") {
      const ok = await dialog.confirm({
        title: t("Закрыть игру?"),
        body: t("Игра будет закрыта без сохранения последних секунд. Мир сохраняется игрой периодически; надёжнее выйти из мира в самой игре."),
        confirm: t("Закрыть игру"),
        danger: true,
      });
      if (!ok) return;
    }
    try { await api.stop(inst.id); }
    catch (e) { await dialog.alert(t("Игра не закрылась"), errText(e)); }
  };

  if (active) {
    return (
      <div className="play">
        <button className={`go solo stop ${state?.phase === "running" ? "running" : ""}`} onClick={stop} style={compact ? { padding: "8px 16px", minWidth: 0, fontSize: 14 } : undefined}>
          {state?.phase === "running" ? <><Icon name="stop" size={15} /> {t("Закрыть игру")}</> : <>{t("Отменить")}{progressOf(state).downloading ? ` · ${Math.round(progressOf(state).pct)}%` : ""}</>}
        </button>
      </div>
    );
  }
  return (
    <div className={`play ${fix ? "fix" : ""}`} ref={ref}>
      <button className="go" data-tour="play" aria-keyshortcuts={compact ? "Control+Enter Meta+Enter" : undefined} onClick={() => go(undefined, false, false, fix)} style={compact ? { padding: "8px 18px", minWidth: 0, fontSize: 14 } : undefined}><Icon name={fix ? "wrench" : "play"} size={16} /> {fix ? t("Починить и играть") : t("Играть")}{compact && <kbd>{MOD} Enter</kbd>}</button>
      <button ref={moreBtn} className="more" aria-label={t("Другие варианты запуска")} aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu((m) => !m)}><Icon name="chevron" size={16} /></button>
      {menu && (
        <div className="menu" role="menu" onKeyDown={(e) => {
          if (e.key === "Escape") { e.stopPropagation(); setMenu(false); moreBtn.current?.focus(); }
          else menuArrows(e);
        }}>
          <button role="menuitem" onClick={() => setQuick("singleplayer")}>{t("Сразу в мир…")}<small>{t("Quick Play: запуск сразу в выбранный мир")}</small></button>
          <button role="menuitem" onClick={() => setQuick("multiplayer")}>{t("Сразу на сервер…")}<small>{t("Quick Play или --server для старых версий")}</small></button>
          <button role="menuitem" onClick={() => go(undefined, true)}>{t("Проверить файлы и играть")}<small>{t("Пересчитать хэши всех файлов и докачать повреждённые")}</small></button>
          {inst.loader !== "vanilla" && <button role="menuitem" onClick={() => go(undefined, false, true)}>{t("Безопасный запуск")}<small>{t("Без модов; моды вернутся после выхода из игры")}</small></button>}
          <button role="menuitem" onClick={() => { setMenu(false); api.openFolder(inst.id).catch((e) => dialog.alert(t("Не удалось открыть папку"), errText(e))); }}>{t("Открыть папку сборки")}</button>
        </div>
      )}
      {quick && <QuickPlayDialog kind={quick} onClose={() => setQuick(null)} onGo={(q) => go(q)} />}
    </div>
  );
}

/** Кнопка с выпадающим списком: закрывается кликом мимо и Esc (фокус возвращается на кнопку). */
export function Dropdown({ label, title, disabled, role = "menu", children }: {
  label: React.ReactNode;
  title?: string;
  disabled?: boolean;
  /** "menu" — список команд; "group" — флажки и прочее, что не закрывает список. */
  role?: "menu" | "group";
  children: (close: () => void) => React.ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const close = () => { setOpen(false); btn.current?.focus(); };
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => { if (!wrap.current?.contains(e.target as Node)) setOpen(false); };
    document.addEventListener("mousedown", away);
    wrap.current?.querySelector<HTMLElement>("[role=menuitem]:not(:disabled), input")?.focus();
    return () => document.removeEventListener("mousedown", away);
  }, [open]);
  return (
    <div className="menuwrap" ref={wrap} onKeyDown={(e) => { if (e.key === "Escape" && open) { e.stopPropagation(); close(); } else if (open) menuArrows(e); }}>
      <button ref={btn} className="btn" title={title} disabled={disabled} aria-haspopup={role === "menu" ? "menu" : "true"} aria-expanded={open} onClick={() => setOpen(!open)}>
        {label} <Icon name="chevron" size={14} />
      </button>
      {open && <div className={`menu ${role === "group" ? "menu-group" : ""}`} role={role}>{children(close)}</div>}
    </div>
  );
}
