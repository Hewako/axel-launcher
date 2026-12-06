// Управление лаунчером с геймпада (раскладка Xbox; у PlayStation те же места кнопок):
// крестовина или левый стик — переход к соседней кнопке в эту сторону, A (крест) — нажать,
// B (круг) — назад или закрыть окно (как Esc), Start (Options) — играть (как Ctrl/⌘ Enter),
// правый стик — прокрутка. На ползунках и списках влево и вправо меняют значение.
import { MAC } from "./keys";

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
const DEAD = 0.5; // стик дальше этой доли — нажатие
const FIRST_REPEAT = 350;
const REPEAT = 120;

type Dir = "up" | "down" | "left" | "right";

function visible(el: Element): boolean {
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden";
}

/** Где искать кнопки: верхнее открытое окно, иначе вся страница. */
function scope(): ParentNode {
  const dialogs = document.querySelectorAll("[role=dialog]");
  return dialogs.length ? dialogs[dialogs.length - 1] : document;
}

function candidates(): HTMLElement[] {
  return [...scope().querySelectorAll<HTMLElement>(FOCUSABLE)].filter(visible);
}

/** Ближайший элемент в сторону `dir`: расстояние по направлению плюс двойной сдвиг вбок. */
function nearest(from: DOMRect, items: { rect: DOMRect }[], dir: Dir): number {
  const cx = from.left + from.width / 2, cy = from.top + from.height / 2;
  let best = -1, bestScore = Infinity;
  items.forEach(({ rect }, i) => {
    const x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
    const dx = x - cx, dy = y - cy;
    const along = dir === "up" ? -dy : dir === "down" ? dy : dir === "left" ? -dx : dx;
    const side = dir === "up" || dir === "down" ? Math.abs(dx) : Math.abs(dy);
    if (along <= 1) return;
    const score = along + side * 2;
    if (score < bestScore) { bestScore = score; best = i; }
  });
  return best;
}

function setNative(el: HTMLInputElement | HTMLSelectElement, value: string) {
  // React следит за значением через собственный сеттер: меняем им и шлём событие, как при вводе.
  const proto = el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")?.set?.call(el, value);
  el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
}

/** Влево и вправо на ползунке или списке меняют значение; `true` — событие обработано. */
function adjust(el: Element | null, dir: Dir): boolean {
  if (dir !== "left" && dir !== "right") return false;
  const d = dir === "right" ? 1 : -1;
  if (el instanceof HTMLInputElement && el.type === "range") {
    const step = Number(el.step) || 1;
    const v = Math.min(Number(el.max), Math.max(Number(el.min), Number(el.value) + d * step));
    setNative(el, String(v));
    return true;
  }
  if (el instanceof HTMLSelectElement && el.options.length) {
    const i = Math.min(el.options.length - 1, Math.max(0, el.selectedIndex + d));
    setNative(el, el.options[i].value);
    return true;
  }
  return false;
}

function move(dir: Dir) {
  document.documentElement.dataset.gamepad = "1";
  const cur = document.activeElement as HTMLElement | null;
  if (adjust(cur, dir)) return;
  const items = candidates();
  if (!items.length) return;
  const inScope = cur && cur !== document.body && items.includes(cur);
  const next = inScope ? items[nearest(cur.getBoundingClientRect(), items.map((el) => ({ rect: el.getBoundingClientRect() })), dir)] : items[0];
  if (!next) return;
  next.focus();
  next.scrollIntoView({ block: "nearest", inline: "nearest" });
}

function key(k: string, mod = false) {
  const target = (document.activeElement as HTMLElement | null) ?? document.body;
  target.dispatchEvent(new KeyboardEvent("keydown", { key: k, code: k, bubbles: true, cancelable: true, ctrlKey: mod && !MAC, metaKey: mod && MAC }));
}

function press() {
  document.documentElement.dataset.gamepad = "1";
  const el = document.activeElement as HTMLElement | null;
  if (!el || el === document.body) { move("down"); return; }
  if (el instanceof HTMLInputElement && !["checkbox", "radio", "button", "submit"].includes(el.type)) return; // поле ввода: печатают с клавиатуры
  el.click();
}

function scroll(dy: number) {
  let el = document.activeElement as HTMLElement | null;
  while (el && el !== document.body) {
    const s = getComputedStyle(el).overflowY;
    if ((s === "auto" || s === "scroll") && el.scrollHeight > el.clientHeight) break;
    el = el.parentElement;
  }
  (el && el !== document.body ? el : document.scrollingElement ?? document.body).scrollBy(0, dy);
}

/** Запустить опрос геймпадов. Опрос идёт, только пока геймпад подключён. */
export function startGamepad() {
  if (!("getGamepads" in navigator)) return;
  const held = new Map<string, number>(); // кнопка → когда повторить
  let running = false;

  const fire = (name: string, down: boolean, now: number, repeat: boolean, act: () => void) => {
    if (!down) { held.delete(name); return; }
    const at = held.get(name);
    if (at === undefined) { held.set(name, now + FIRST_REPEAT); act(); }
    else if (repeat && now >= at) { held.set(name, now + REPEAT); act(); }
  };

  const tick = (now: number) => {
    const pads = navigator.getGamepads().filter((p): p is Gamepad => !!p);
    if (!pads.length) { running = false; held.clear(); return; }
    if (document.hasFocus()) {
      for (const p of pads) {
        const b = (i: number) => !!p.buttons[i]?.pressed;
        const ax = (i: number) => p.axes[i] ?? 0;
        fire(`${p.index}up`, b(12) || ax(1) < -DEAD, now, true, () => move("up"));
        fire(`${p.index}down`, b(13) || ax(1) > DEAD, now, true, () => move("down"));
        fire(`${p.index}left`, b(14) || ax(0) < -DEAD, now, true, () => move("left"));
        fire(`${p.index}right`, b(15) || ax(0) > DEAD, now, true, () => move("right"));
        fire(`${p.index}a`, b(0), now, false, press);
        fire(`${p.index}b`, b(1), now, false, () => key("Escape"));
        fire(`${p.index}start`, b(9), now, false, () => key("Enter", true));
        const ry = ax(3);
        if (Math.abs(ry) > 0.2) scroll(ry * 18);
      }
    }
    requestAnimationFrame(tick);
  };

  const start = () => { if (!running) { running = true; requestAnimationFrame(tick); } };
  window.addEventListener("gamepadconnected", start);
  // Мышь или клавиатура — рамка фокуса снова как обычно (только при управлении с клавиатуры).
  const off = () => { delete document.documentElement.dataset.gamepad; };
  window.addEventListener("mousedown", off, true);
  window.addEventListener("keydown", (e) => { if (e.isTrusted) off(); }, true);
  start();
}
