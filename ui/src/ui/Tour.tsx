// Знакомство при первом запуске (идея 35): подсказки поверх настоящих элементов окна.
// На шаге про Mod Doctor тур предлагает скачать переводчик модов (решение владельца 5).
// Подсказка, чьего элемента сейчас нет на экране (например, сборок ещё нет), пропускается.
// Пройденный тур запоминается в этом окне; «Пропустить» и Esc закрывают его сразу.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { assistant, errText, mods, sizeText, type AssistantStatus, type TranslatorStatus } from "../api";
import { currentLang, t } from "../i18n";
import { MOD } from "../keys";
import { pushNote } from "../notify";

const KEY = "axel.tourDone";

export function tourDone(): boolean {
  try { return localStorage.getItem(KEY) === "1"; } catch { return false; }
}
function markDone() {
  try { localStorage.setItem(KEY, "1"); } catch { /* без хранилища тур покажется ещё раз — не страшно */ }
}

type Step = { at: string; title: string; text: string; offer?: "translator" };

const STEPS = (): Step[] => [
  { at: "builds", title: t("Сборки"), text: t("Здесь все ваши сборки. В этом же разделе миры, корзина и история изменений.") },
  { at: "catalog", title: t("Каталог"), text: t("Моды, модпаки, шейдеры и ресурспаки с Modrinth и CurseForge.") },
  { at: "switch", title: t("Быстрый переход"), text: t("Нажмите на название, чтобы открыть другую сборку. Из любого места: {0} K.", MOD) },
  { at: "mods", title: "Mod Doctor", text: t("На вкладке «Моды» Mod Doctor проверяет моды перед запуском, а после краша подсказывает, какой мод виноват."), offer: "translator" },
  { at: "play", title: t("Играть"), text: t("Запуск игры. {0} Enter делает то же самое.", MOD) },
  { at: "account", title: t("Аккаунт"), text: t("Вход через Microsoft или Ely.by и скины.") },
];

const target = (at: string) => {
  const mark = document.querySelector<HTMLElement>(`[data-tour="${at}"]`);
  // Метка может стоять на подписи внутри кнопки: обводим всю кнопку.
  const el = mark?.closest<HTMLElement>("button, [role=tab]") ?? mark;
  return el && el.getClientRects().length ? el : null;
};

export function Tour({ onClose }: { onClose: () => void }) {
  // Шаги выбираются, когда окно уже отрисовано: сразу после запуска сборки ещё грузятся.
  const [steps, setSteps] = useState<Step[] | null>(null);
  useEffect(() => {
    const id = setTimeout(() => setSteps(STEPS().filter((s) => target(s.at))), 600);
    return () => clearTimeout(id);
  }, []);
  const [i, setI] = useState(0);
  const [rect, setRect] = useState<DOMRect | null>(null);
  const next = useRef<HTMLButtonElement>(null);
  const step = steps?.[i];
  const finish = () => { markDone(); onClose(); };
  // Переводчик предлагается только тем, кто играет по-русски, и если его ещё нет.
  const [translator, setTranslator] = useState<TranslatorStatus | null>(null);
  const [downloading, setDownloading] = useState(false);
  useEffect(() => {
    if (currentLang() === "ru") mods.translatorStatus().then(setTranslator).catch(() => {});
  }, []);
  const getTranslator = () => {
    setDownloading(true);
    // Скачивание идёт и после закрытия тура; итог приходит в уведомления.
    mods.translatorInstall()
      .then(() => pushNote({ kind: "info", title: t("Переводчик модов скачан"), body: t("Кнопка «Русифицировать» у модов без русского языка теперь переводит сразу.") }))
      .catch((e) => pushNote({ kind: "warn", title: t("Переводчик модов не скачался"), body: errText(e) }));
  };
  const offerTranslator = step?.offer === "translator" && translator && !translator.installed && !translator.unsupported;
  // Помощник Mod Doctor предлагается на том же шаге, на любом языке.
  const [helper, setHelper] = useState<AssistantStatus | null>(null);
  const [helperLoading, setHelperLoading] = useState(false);
  useEffect(() => { assistant.status().then(setHelper).catch(() => {}); }, []);
  const getHelper = () => {
    setHelperLoading(true);
    assistant.install()
      .then(() => pushNote({ kind: "info", title: t("Помощник Mod Doctor скачан"), body: t("Спрашивайте его на вкладке «Моды → Помощник».") }))
      .catch((e) => pushNote({ kind: "warn", title: t("Помощник Mod Doctor не скачался"), body: errText(e) }));
  };
  const offerHelper = step?.offer === "translator" && helper && !helper.installed && !helper.unsupported;

  useLayoutEffect(() => {
    if (!step) return;
    const place = () => setRect(target(step.at)?.getBoundingClientRect() ?? null);
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [step]);
  const shown = !!rect;
  useEffect(() => { next.current?.focus(); }, [i, shown]);
  // Показывать нечего — закрыть, но не запоминать: тур покажется в следующий раз.
  useEffect(() => { if (steps && steps.length === 0) onClose(); }, [steps, onClose]);

  if (!steps || !step || !rect) return null;
  const last = i === steps.length - 1;
  // Элементы рельсы — подсказка справа от них, остальное — под элементом, не выходя за окно.
  const W = 300;
  const inRail = rect.right < 90;
  const leftHalf = rect.left + rect.width / 2 < window.innerWidth / 2;
  const clampX = (x: number) => Math.min(Math.max(8, x), window.innerWidth - W - 8);
  const style = inRail
    ? { left: rect.right + 14, top: Math.min(Math.max(8, rect.top - 6), window.innerHeight - 190) }
    : { left: clampX(leftHalf ? rect.left : rect.right - W), top: rect.bottom + 12 };
  return (
    <div className="tour" onKeyDown={(e) => {
      if (e.key === "Escape") { e.stopPropagation(); finish(); }
      else if (e.key === "Tab") {
        // Фокус не уходит из подсказки, пока она открыта.
        const b = [...e.currentTarget.querySelectorAll<HTMLElement>(".tour-card button")];
        const k = b.indexOf(document.activeElement as HTMLElement);
        e.preventDefault();
        b[(k + (e.shiftKey ? b.length - 1 : 1)) % b.length]?.focus();
      }
      else if (e.key === "ArrowRight" && !last) setI(i + 1);
      else if (e.key === "ArrowLeft" && i > 0) setI(i - 1);
    }}>
      <div className="tour-ring" aria-hidden style={{ left: rect.left - 4, top: rect.top - 4, width: rect.width + 8, height: rect.height + 8 }} />
      <div className="tour-card" role="dialog" aria-modal="true" aria-labelledby="tour-title" aria-describedby="tour-text" style={{ ...style, width: W }}>
        <div className="muted small">{t("{0} из {1}", i + 1, steps.length)}</div>
        <h2 id="tour-title">{step.title}</h2>
        <p id="tour-text">{step.text}</p>
        {offerTranslator && (
          <div className="tour-offer">
            <p className="small">{t("Моды без русского языка можно перевести прямо на компьютере, без интернета. Для этого один раз скачивается переводчик, {0}.", sizeText(translator.download_bytes))}</p>
            {downloading
              ? <p className="muted small">{t("Скачивается в фоне, можно продолжать. Когда закончится, придёт уведомление.")}</p>
              : <button className="btn" onClick={getTranslator}>{t("Скачать переводчик")}</button>}
          </div>
        )}
        {offerHelper && (
          <div className="tour-offer">
            <p className="small">{t("Помощник Mod Doctor отвечает на вопросы о сборке своими словами и предлагает исправления, но ничего не меняет без вашего «Да». Работает на компьютере, скачивается один раз, {0}.", sizeText(helper.download_bytes))}</p>
            {helperLoading
              ? <p className="muted small">{t("Скачивается в фоне, можно продолжать. Когда закончится, придёт уведомление.")}</p>
              : <button className="btn" onClick={getHelper}>{t("Скачать помощника")}</button>}
          </div>
        )}
        <div className="tour-acts">
          <button className="btn link" onClick={finish}>{t("Пропустить")}</button>
          <span style={{ flex: 1 }} />
          {i > 0 && <button className="btn" onClick={() => setI(i - 1)}>{t("Назад")}</button>}
          <button ref={next} className="btn pri" onClick={() => (last ? finish() : setI(i + 1))}>{last ? t("Готово") : t("Дальше")}</button>
        </div>
      </div>
    </div>
  );
}
