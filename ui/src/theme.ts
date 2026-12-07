// Темы лаунчера: встроенные (тёмная, светлая, как в системе), готовые и свои.
// Тема задаёт 4 цвета, остальные оттенки выводятся из них, чтобы редактор оставался простым.
import { api, type Theme } from "./api";
import { t } from "./i18n";

/** Готовые темы. id — «preset:<имя>», так значение хранится в настройках. */
export const PRESETS: Theme[] = [
  { id: "preset:nether", name: t("Незер"), base: "dark", colors: { bg: "#140b0a", panel: "#21120f", text: "#f6e8e3", accent: "#ff6a3d" }, cursor: "system", radius: "normal" },
  { id: "preset:ocean", name: t("Океан"), base: "dark", colors: { bg: "#08111c", panel: "#0f1c2b", text: "#e4eef8", accent: "#4cb3ff" }, cursor: "system", radius: "round" },
  { id: "preset:end", name: t("Энд"), base: "dark", colors: { bg: "#0f0b16", panel: "#1a1324", text: "#efe9f7", accent: "#d9c96b" }, cursor: "system", radius: "normal" },
  { id: "preset:desert", name: t("Пустыня"), base: "light", colors: { bg: "#f4ecdc", panel: "#fffaf0", text: "#2b2014", accent: "#a8541c" }, cursor: "system", radius: "normal" },
  { id: "preset:contrast", name: t("Контрастная"), base: "dark", colors: { bg: "#000000", panel: "#0d0d0d", text: "#ffffff", accent: "#ffd400" }, cursor: "system", radius: "sharp" },
];

let mine: Theme[] = [];
const listeners = new Set<() => void>();

/** Свои темы игрока (загружаются один раз, обновляются после изменений). */
export function myThemes(): Theme[] { return mine; }
export function onThemesChange(f: () => void): () => void { listeners.add(f); return () => listeners.delete(f); }
export async function reloadThemes(): Promise<Theme[]> {
  mine = await api.themesList().catch(() => mine);
  listeners.forEach((f) => f());
  return mine;
}

function rgb(hex: string): [number, number, number] {
  const m = hex.match(/^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i);
  return m ? [parseInt(m[1], 16), parseInt(m[2], 16), parseInt(m[3], 16)] : [0, 0, 0];
}

/** Смесь двух цветов: share — доля второго (0–1). */
export function mix(a: string, b: string, share: number): string {
  const [x, y] = [rgb(a), rgb(b)];
  return "#" + x.map((v, i) => Math.round(v + (y[i] - v) * share).toString(16).padStart(2, "0")).join("");
}

function luminance(hex: string): number {
  const [r, g, b] = rgb(hex).map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** Контраст двух цветов по WCAG (1–21). */
export function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

/** Цвет текста на акцентном фоне: белый или тёмный — что контрастнее. */
export function inkFor(hex: string): string {
  return contrast(hex, "#ffffff") >= contrast(hex, "#06210f") ? "#ffffff" : "#06210f";
}

const RADIUS = { sharp: ["4px", "3px"], normal: ["12px", "8px"], round: ["18px", "12px"] } as const;

// Пиксельная стрелка 12×19, нарисована по клеткам: 1 — контур, 2 — заливка.
const ARROW = [
  "1", "11", "121", "1221", "12221", "122221", "1222221", "12222221", "122222221", "1222222221",
  "12222211111", "1221221", "121 1221", "11  1221", "1    1221", "     1221", "      1221", "      1221", "       11",
];
const PIXEL_CURSOR = (() => {
  const cells = ARROW.flatMap((row, y) => [...row].map((c, x) => (c === "1" ? `<rect x="${x}" y="${y}" width="1" height="1" fill="#000"/>` : c === "2" ? `<rect x="${x}" y="${y}" width="1" height="1" fill="#fff"/>` : "")));
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="38" viewBox="0 0 12 19" shape-rendering="crispEdges">${cells.join("")}</svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
})();

/** Токены CSS для темы: 4 цвета игрока и выведенные из них оттенки. */
export function tokens(th: Theme): Record<string, string> {
  const { bg, panel, text, accent } = th.colors;
  const dark = th.base === "dark";
  return {
    "--bg": bg, "--panel": panel, "--text": text, "--accent": accent, "--accent-ink": inkFor(accent),
    "--panel2": mix(panel, text, dark ? 0.06 : 0.04),
    "--line": mix(panel, text, dark ? 0.15 : 0.16),
    "--rail": dark ? mix(bg, "#000000", 0.35) : mix(bg, text, 0.05),
    "--ctl": mix(panel, text, 0.42),
    "--muted": mix(text, panel, dark ? 0.3 : 0.28),
    "--ok-bg": mix(panel, accent, 0.12),
    "--radius": RADIUS[th.radius]?.[0] ?? "12px", "--radius-sm": RADIUS[th.radius]?.[1] ?? "8px",
  };
}

const SET_BY_THEME = ["--bg", "--panel", "--text", "--accent", "--accent-ink", "--panel2", "--line", "--rail", "--ctl", "--muted", "--ok-bg", "--radius", "--radius-sm", "--bg-url", "--bg-blur", "--bg-dim", "--cur"];

/** Тема по значению из настроек: preset:… или custom:…; null — встроенная тёмная/светлая. */
export function findTheme(choice: string): Theme | null {
  if (choice.startsWith("preset:")) return PRESETS.find((p) => p.id === choice) ?? null;
  if (choice.startsWith("custom:")) return mine.find((m) => m.id === choice.slice(7)) ?? null;
  return null;
}

/** Применить тему к окну. Свой акцент из настроек ставится после — applyAppearance. */
export function applyThemeObject(th: Theme | null, builtin = "dark") {
  const root = document.documentElement;
  SET_BY_THEME.forEach((k) => root.style.removeProperty(k));
  delete root.dataset.bgimg;
  delete root.dataset.cursor;
  if (!th) {
    const dark = builtin === "system" ? window.matchMedia("(prefers-color-scheme: dark)").matches : builtin !== "light";
    root.dataset.theme = dark ? "dark" : "light";
    return;
  }
  root.dataset.theme = th.base;
  Object.entries(tokens(th)).forEach(([k, v]) => root.style.setProperty(k, v));
  if (th.background?.image) {
    root.dataset.bgimg = "";
    root.style.setProperty("--bg-url", `url("${th.background.image}")`);
    root.style.setProperty("--bg-blur", `${th.background.blur}px`);
    root.style.setProperty("--bg-dim", `${th.background.dim / 100}`);
  }
  const cur = th.cursor === "pixel" ? PIXEL_CURSOR : th.cursor.startsWith("data:image/") ? th.cursor : "";
  if (cur) {
    root.dataset.cursor = "";
    root.style.setProperty("--cur", `url("${cur}") 1 1, auto`);
  }
}

/** Применить выбор из настроек («dark», «light», «system», «preset:…», «custom:…»). */
let current = "dark";
/** Акцент текущей темы (для сброса своего акцента из настроек). */
export function themeAccent(): string | null { return findTheme(current)?.colors.accent ?? null; }

export function applyTheme(choice: string) {
  current = choice;
  const th = findTheme(choice);
  applyThemeObject(th, th ? "dark" : choice.includes(":") ? "dark" : choice);
}

/** Новая тема для редактора: от текущих цветов окна, чтобы начинать с привычного. */
export function blankTheme(): Theme {
  const css = getComputedStyle(document.documentElement);
  const get = (k: string, d: string) => {
    const v = css.getPropertyValue(k).trim();
    return /^#[0-9a-f]{6}$/i.test(v) ? v : d;
  };
  return {
    id: "", name: t("Моя тема"), base: document.documentElement.dataset.theme === "light" ? "light" : "dark",
    colors: { bg: get("--bg", "#0b1110"), panel: get("--panel", "#121b19"), text: get("--text", "#eaf2ed"), accent: get("--accent", "#52d6a0") },
    cursor: "system", radius: "normal",
  };
}
