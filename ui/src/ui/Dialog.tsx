// Собственные диалоги вместо confirm()/alert(): с фокусом, Esc и понятными кнопками.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { t } from "../i18n";
import { Icon } from "./icons";

interface ConfirmOptions {
  title: string;
  body: ReactNode;
  confirm: string;
  cancel?: string;
  danger?: boolean;
}

interface DialogApi {
  confirm: (o: ConfirmOptions) => Promise<boolean>;
  alert: (title: string, body: ReactNode) => Promise<void>;
}

const Ctx = createContext<DialogApi | null>(null);

export function useDialog(): DialogApi {
  const v = useContext(Ctx);
  if (!v) throw new Error(t("useDialog вне DialogProvider"));
  return v;
}

/** То же содержимое, что у Modal, но карточкой на странице (экран «Новый профиль»). */
export function Panel({ title, children }: { title: string; children: ReactNode; onClose?: () => void; wide?: boolean }) {
  return <section className="card panel" aria-label={title}><h2>{title}</h2>{children}</section>;
}

/** Открытые окна, верхнее последнее: Esc и Tab обрабатывает только верхнее. */
const openModals: object[] = [];

export function Modal({ title, children, onClose, wide, closable = true }: { title: string; children: ReactNode; onClose: () => void; wide?: boolean; closable?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  // Родители передают новую функцию на каждой отрисовке: держим последнюю в ref, а фокус ставим
  // один раз при открытии. Иначе любая перерисовка экрана под окном уводила бы фокус из поля.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const me = {};
    openModals.push(me);
    const prev = document.activeElement as HTMLElement | null;
    const el = ref.current?.querySelector<HTMLElement>("[data-autofocus], input, select, button.pri, button");
    el?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (openModals[openModals.length - 1] !== me) return;
      if (e.key === "Escape") { e.stopPropagation(); close.current(); }
      // Tab не выходит за пределы окна.
      if (e.key === "Tab" && ref.current) {
        const items = [...ref.current.querySelectorAll<HTMLElement>("button, [href], input, select, textarea, [tabindex]:not([tabindex='-1'])")].filter((x) => !x.hasAttribute("disabled"));
        if (items.length === 0) return;
        const first = items[0], last = items[items.length - 1];
        if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
        else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
      }
    };
    // Перехват до обработчиков экрана: Esc в окне закрывает окно, а не уводит назад к сборке.
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      openModals.splice(openModals.indexOf(me), 1);
      prev?.focus();
    };
  }, []);
  return (
    <div className="overlay" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="dialog" role="dialog" aria-modal="true" aria-label={title} ref={ref} style={wide ? { width: "min(720px, calc(100vw - 40px))" } : undefined}>
        <h2>{title}</h2>
        {children}
        {/* В конце, чтобы автофокус и Tab сначала шли по содержимому окна. */}
        {closable && <button className="iconbtn dialog-x" aria-label={t("Закрыть окно")} title={t("Закрыть окно")} onClick={onClose}><Icon name="plus" size={18} /></button>}
      </div>
    </div>
  );
}

type Pending =
  | { kind: "confirm"; o: ConfirmOptions; resolve: (v: boolean) => void; n: number }
  | { kind: "alert"; title: string; body: ReactNode; resolve: () => void; n: number };

let dialogs = 0;

export function DialogProvider({ children }: { children: ReactNode }) {
  const [pending, setPending] = useState<Pending | null>(null);
  const confirm = useCallback((o: ConfirmOptions) => new Promise<boolean>((resolve) => setPending({ kind: "confirm", o, resolve, n: ++dialogs })), []);
  const alert = useCallback((title: string, body: ReactNode) => new Promise<void>((resolve) => setPending({ kind: "alert", title, body, resolve, n: ++dialogs })), []);
  const api = useMemo(() => ({ confirm, alert }), [confirm, alert]);
  const close = (v: boolean) => {
    if (!pending) return;
    if (pending.kind === "confirm") pending.resolve(v); else pending.resolve();
    setPending(null);
  };
  return (
    <Ctx.Provider value={api}>
      {children}
      {pending && (
        <Modal key={pending.n} title={pending.kind === "confirm" ? pending.o.title : pending.title} onClose={() => close(false)}>
          <div style={{ userSelect: "text" }}>{pending.kind === "confirm" ? pending.o.body : pending.body}</div>
          <div className="acts">
            {pending.kind === "confirm" ? (
              <>
                {/* У опасного действия фокус на «Отмене»: случайный Enter ничего не удалит. */}
                <button className="btn" data-autofocus={pending.o.danger ? true : undefined} onClick={() => close(false)}>{pending.o.cancel ?? t("Отмена")}</button>
                <button className={pending.o.danger ? "btn danger" : "btn pri"} data-autofocus={pending.o.danger ? undefined : true} onClick={() => close(true)}>{pending.o.confirm}</button>
              </>
            ) : (
              <button className="btn pri" data-autofocus onClick={() => close(true)}>{t("Понятно")}</button>
            )}
          </div>
        </Modal>
      )}
    </Ctx.Provider>
  );
}
