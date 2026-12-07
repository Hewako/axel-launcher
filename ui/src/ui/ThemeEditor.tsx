// Темы в настройках: галерея (встроенные, готовые, свои) и простой редактор своей темы.
import { useEffect, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { api, errText, type Theme } from "../api";
import { Modal, useDialog } from "./Dialog";
import { t } from "../i18n";
import { PRESETS, blankTheme, contrast, inkFor, mix, myThemes, onThemesChange, reloadThemes, tokens } from "../theme";

const IMAGES = [{ name: t("Картинки"), extensions: ["png", "jpg", "jpeg", "webp"] }];
const FILE = [{ name: t("Тема Axel'"), extensions: ["axeltheme", "json"] }];

/** Образец темы: фон слева, карточка с акцентом справа. */
function Swatch({ bg, panel, accent }: { bg: string; panel: string; accent: string }) {
  return (
    <div className="sw" aria-hidden>
      <i style={{ background: bg }} />
      <i style={{ background: panel }}><b style={{ background: accent }} /></i>
    </div>
  );
}

const BUILTIN: [string, string, [string, string, string]][] = [
  ["dark", t("Тёмная"), ["#0b1110", "#121b19", "#52d6a0"]],
  ["light", t("Светлая"), ["#f2f6f4", "#ffffff", "#0c7a54"]],
  ["system", t("Как в системе"), ["#0b1110", "#ffffff", "#52d6a0"]],
];

/** Строка «Тема»: выбор темы и действия со своими темами. */
export function ThemeSetting({ theme, onTheme }: { theme: string; onTheme: (t: string) => void }) {
  const dialog = useDialog();
  const [mine, setMine] = useState(myThemes());
  const [editing, setEditing] = useState<Theme | null>(null);
  useEffect(() => onThemesChange(() => setMine(myThemes())), []);
  const own = theme.startsWith("custom:") ? mine.find((m) => m.id === theme.slice(7)) : undefined;

  const load = async () => {
    const file = await open({ title: t("Загрузить тему"), filters: FILE }).catch(() => null);
    if (typeof file !== "string") return;
    try { const th = await api.themeImport(file); await reloadThemes(); onTheme(`custom:${th.id}`); }
    catch (e) { await dialog.alert(t("Тема не загрузилась"), errText(e)); }
  };
  const share = async (th: Theme) => {
    const path = await save({ title: t("Сохранить тему в файл"), defaultPath: `${th.name}.axeltheme`, filters: FILE }).catch(() => null);
    if (!path) return;
    try { await api.themeExport(th.id, path); }
    catch (e) { await dialog.alert(t("Тема не сохранилась"), errText(e)); }
  };
  const remove = async (th: Theme) => {
    const ok = await dialog.confirm({ title: t("Удалить тему «{0}»?", th.name), body: t("Тема пропадёт из списка. Файлы, которыми вы уже поделились, останутся."), confirm: t("Удалить тему"), danger: true });
    if (!ok) return;
    try { await api.themeDelete(th.id); await reloadThemes(); if (theme === `custom:${th.id}`) onTheme("dark"); }
    catch (e) { await dialog.alert(t("Тема не удалилась"), errText(e)); }
  };

  const card = (value: string, name: string, [bg, panel, accent]: [string, string, string]) => (
    <button key={value} className="theme-card" role="radio" aria-checked={theme === value} onClick={() => onTheme(value)}>
      <Swatch bg={bg} panel={panel} accent={accent} />
      <span title={name}>{name}</span>
    </button>
  );

  return (
    <div style={{ width: "100%" }}>
      <div className="themes" role="radiogroup" aria-label={t("Тема")}>
        {BUILTIN.map(([v, n, c]) => card(v, n, c))}
        {PRESETS.map((p) => card(p.id, p.name, [p.colors.bg, p.colors.panel, p.colors.accent]))}
        {mine.map((m) => card(`custom:${m.id}`, m.name, [m.colors.bg, m.colors.panel, m.colors.accent]))}
      </div>
      <div className="theme-acts">
        <button className="btn" onClick={() => setEditing(blankTheme())}>{t("Создать свою")}</button>
        <button className="btn" onClick={load}>{t("Загрузить из файла…")}</button>
        {own && <>
          <button className="btn" onClick={() => setEditing(own)}>{t("Изменить")}</button>
          <button className="btn" onClick={() => share(own)}>{t("Сохранить в файл…")}</button>
          <button className="btn danger" onClick={() => remove(own)}>{t("Удалить")}</button>
        </>}
      </div>
      {editing && <ThemeEditor initial={editing} onClose={() => setEditing(null)}
        onSaved={(th) => { setEditing(null); onTheme(`custom:${th.id}`); }} />}
    </div>
  );
}

function Seg<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <div className="seg" role="radiogroup" aria-label={label}>
      {options.map(([v, l]) => <button key={v} role="radio" aria-checked={value === v} className={value === v ? "on" : ""} onClick={() => onChange(v)}>{l}</button>)}
    </div>
  );
}

/** Редактор своей темы: слева поля, справа живой образец. */
export function ThemeEditor({ initial, onClose, onSaved }: { initial: Theme; onClose: () => void; onSaved: (th: Theme) => void }) {
  const dialog = useDialog();
  const [th, setTh] = useState<Theme>(initial);
  const [busy, setBusy] = useState(false);
  const c = th.colors;
  const color = (k: keyof Theme["colors"], v: string) => setTh({ ...th, colors: { ...c, [k]: v } });

  const pick = async (kind: "background" | "cursor") => {
    const file = await open({ title: kind === "background" ? t("Картинка фона") : t("Свой курсор"), filters: IMAGES }).catch(() => null);
    if (typeof file !== "string") return;
    try {
      const url = await api.themeImage(file, kind);
      setTh((x) => kind === "background" ? { ...x, background: { image: url, dim: x.background?.dim ?? 40, blur: x.background?.blur ?? 0 } } : { ...x, cursor: url });
    } catch (e) { await dialog.alert(t("Картинка не подошла"), errText(e)); }
  };
  const submit = async () => {
    setBusy(true);
    try { const saved = await api.themeSave(th); await reloadThemes(); onSaved(saved); }
    catch (e) { await dialog.alert(t("Тема не сохранилась"), errText(e)); }
    finally { setBusy(false); }
  };

  const warns = [
    contrast(c.text, c.panel) < 4.5 && t("Текст плохо читается на карточках."),
    contrast(c.text, c.bg) < 4.5 && t("Текст плохо читается на фоне."),
    contrast(c.accent, c.panel) < 3 && t("Акцент сливается с карточками."),
  ].filter(Boolean) as string[];

  const tk = tokens(th);
  const bg = th.background;
  const fields: [keyof Theme["colors"], string][] = [["bg", t("Фон")], ["panel", t("Карточки")], ["text", t("Текст")], ["accent", t("Акцент")]];
  const cursor = th.cursor === "system" || th.cursor === "pixel" ? th.cursor : "own";

  return (
    <Modal title={initial.id ? t("Изменить тему") : t("Новая тема")} onClose={onClose} wide>
      <div className="theme-ed">
        <div className="fields">
          <div className="f">
            <label htmlFor="th-name">{t("Название")}</label>
            <input id="th-name" className="field" maxLength={40} value={th.name} onChange={(e) => setTh({ ...th, name: e.target.value })} />
          </div>
          <div className="f">
            <span className="lab">{t("Основа")}</span>
            <Seg label={t("Основа")} value={th.base} options={[["dark", t("Тёмная")], ["light", t("Светлая")]]} onChange={(v) => setTh({ ...th, base: v })} />
          </div>
          <div className="f">
            <span className="lab">{t("Цвета")}</span>
            <div className="colors">
              {fields.map(([k, l]) => (
                <label key={k} className="color">
                  <input type="color" value={c[k]} onChange={(e) => color(k, e.target.value)} aria-label={l} />
                  <span>{l}</span><code>{c[k]}</code>
                </label>
              ))}
            </div>
            {warns.map((w) => <span key={w} className="note" role="status">{w}</span>)}
          </div>
          <div className="f">
            <span className="lab">{t("Картинка фона")}</span>
            <div className="row">
              <button className="btn" onClick={() => pick("background")}>{bg ? t("Другая картинка…") : t("Выбрать…")}</button>
              {bg && <button className="btn" onClick={() => setTh({ ...th, background: undefined })}>{t("Убрать")}</button>}
            </div>
            {bg && <>
              <label className="slider">{t("Затемнение")}
                <input type="range" min={0} max={90} value={bg.dim} onChange={(e) => setTh({ ...th, background: { ...bg, dim: Number(e.target.value) } })} />
                <span>{bg.dim}%</span>
              </label>
              <label className="slider">{t("Размытие")}
                <input type="range" min={0} max={20} value={bg.blur} onChange={(e) => setTh({ ...th, background: { ...bg, blur: Number(e.target.value) } })} />
                <span>{bg.blur}</span>
              </label>
            </>}
          </div>
          <div className="f">
            <span className="lab">{t("Курсор")}</span>
            <Seg label={t("Курсор")} value={cursor} options={[["system", t("Обычный")], ["pixel", t("Пиксельный")], ["own", t("Свой…")]]}
              onChange={(v) => (v === "own" ? pick("cursor") : setTh({ ...th, cursor: v }))} />
          </div>
          <div className="f">
            <span className="lab">{t("Углы")}</span>
            <Seg label={t("Углы")} value={th.radius} options={[["sharp", t("Острые")], ["normal", t("Обычные")], ["round", t("Круглые")]]} onChange={(v) => setTh({ ...th, radius: v })} />
          </div>
        </div>
        <div className="theme-prev" aria-label={t("Так будет выглядеть")} role="img" style={{ background: c.bg, color: c.text, borderRadius: tk["--radius"] }}>
          {bg && <>
            <div className="pv-bg" style={{ backgroundImage: `url("${bg.image}")`, filter: `blur(${bg.blur / 2}px)` }} />
            <div className="pv-dim" style={{ background: c.bg, opacity: bg.dim / 100 }} />
          </>}
          <div className="pv">
            <div className="pv-rail" style={{ background: tk["--rail"] }}>
              <i style={{ background: c.accent }} /><i style={{ background: tk["--panel2"] }} /><i style={{ background: tk["--panel2"] }} />
            </div>
            <div className="pv-main">
              <b style={{ fontSize: 14 }}>{th.name || t("Моя тема")}</b>
              <div className="pv-card" style={{ background: c.panel, borderColor: tk["--line"], borderRadius: tk["--radius"] }}>
                <b>{t("Сборка")}</b>
                <span style={{ color: tk["--muted"] }}>Fabric 1.21.4 · 86 {t("модов")}</span>
                <span className="pv-btn" style={{ background: c.accent, color: inkFor(c.accent), borderRadius: tk["--radius-sm"] }}>{t("Играть")}</span>
              </div>
              <div className="pv-card" style={{ background: tk["--panel2"], borderColor: tk["--line"], borderRadius: tk["--radius"], color: tk["--muted"] }}>
                {t("Второстепенный текст")}
                <span style={{ display: "block", height: 4, borderRadius: 2, background: mix(c.panel, c.accent, 0.6), width: "60%" }} />
              </div>
            </div>
          </div>
        </div>
      </div>
      <div className="row" style={{ justifyContent: "flex-end", marginTop: 16 }}>
        <button className="btn" onClick={onClose}>{t("Отмена")}</button>
        <button className="btn pri" disabled={busy || !th.name.trim()} onClick={submit}>{t("Сохранить тему")}</button>
      </div>
    </Modal>
  );
}
