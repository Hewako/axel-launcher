// Новости: выпуски и снапшоты Minecraft, что нового в модах сборок, что нового в Axel'.
// Только чтение: никаких кнопок вроде «Создать сборку на этой версии» (решение владельца).
import { Fragment, useEffect, useState, type ReactNode } from "react";
import { api, mods, errText, type Instance, type NewsBody, type NewsEntry } from "../api";
import { t } from "../i18n";

type Tab = "minecraft" | "mods" | "axel";

function day(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" });
}

/** Простой текст из Markdown автора мода: без разметки, ссылки остаются словами. */
export function plainMd(md: string): string {
  return md
    .replace(/\r/g, "")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/<[^>]+>/g, "")
    .replace(/^#{1,6}\s*/gm, "")
    .replace(/^\s*[-*+]\s+/gm, "• ")
    .replace(/(\*\*|__|`)/g, "")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** Жирный текст и `код` из CHANGELOG Axel' — без HTML, только React. */
function inline(s: string): ReactNode[] {
  return s.replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").split(/(\*\*[^*]+\*\*|`[^`]+`)/g).map((p, i) =>
    p.startsWith("**") ? <b key={i}>{p.slice(2, -2)}</b> : p.startsWith("`") ? <code key={i}>{p.slice(1, -1)}</code> : <Fragment key={i}>{p}</Fragment>);
}

/** Длинный текст: сначала несколько строк, дальше по нажатию. */
function LongText({ text }: { text: string }) {
  const [all, setAll] = useState(false);
  const long = text.split("\n").length > 8 || text.length > 700;
  return (
    <>
      <div className={`news-text ${long && !all ? "cut" : ""}`}>{text}</div>
      {long && <button className="btn link small" aria-expanded={all} onClick={() => setAll(!all)}>{all ? t("Свернуть") : t("Показать полностью")}</button>}
    </>
  );
}

function MinecraftItem({ e }: { e: NewsEntry }) {
  const [open, setOpen] = useState(false);
  const [body, setBody] = useState<NewsBody | null | undefined>(undefined);
  const [err, setErr] = useState("");
  const toggle = () => {
    setOpen(!open);
    if (!open && body === undefined) api.newsMinecraftBody(e.id).then(setBody).catch((x) => { setBody(null); setErr(errText(x)); });
  };
  return (
    <article className="card news-item">
      <div className="news-head">
        <span className={`badge ${e.kind === "release" ? "ok" : ""}`}>{e.kind === "release" ? t("Выпуск") : t("Снапшот")}</span>
        <h2>{e.title}</h2>
        <time className="muted small" dateTime={e.date}>{day(e.date)}</time>
      </div>
      {!open && e.short && <p className="news-short">{e.short}</p>}
      {open && (body === undefined ? <p className="muted"><span className="spinner" /> {t("Загружаем…")}</p>
        : body === null ? <p className="muted small">{t("Описание не загрузилось: {0}", err)}</p>
        : <>
          {body.image && <img className="news-img" src={body.image} alt="" />}
          <div className="news-text">{body.text}</div>
        </>)}
      <button className="btn link small" aria-expanded={open} onClick={toggle}>{open ? t("Свернуть") : t("Что нового в версии")}</button>
    </article>
  );
}

function MinecraftNews() {
  const [list, setList] = useState<NewsEntry[] | null>(null);
  const [err, setErr] = useState("");
  const [only, setOnly] = useState<"all" | "release" | "snapshot">("all");
  useEffect(() => { api.newsMinecraft().then(setList).catch((e) => { setList([]); setErr(errText(e)); }); }, []);
  if (list === null) return <p className="muted"><span className="spinner" /> {t("Загружаем новости Minecraft…")}</p>;
  if (err) return <div className="alert warn"><div className="h">{t("Новости не загрузились")}</div><span className="small">{err}</span></div>;
  const shown = list.filter((e) => only === "all" || e.kind === only);
  return (
    <>
      <div className="seg" role="radiogroup" aria-label={t("Какие версии")}>
        {([["all", t("Все")], ["release", t("Выпуски")], ["snapshot", t("Снапшоты")]] as const).map(([v, l]) => (
          <button key={v} role="radio" aria-checked={only === v} className={only === v ? "on" : ""} onClick={() => setOnly(v)}>{l}</button>
        ))}
      </div>
      {shown.map((e) => <MinecraftItem key={e.id} e={e} />)}
    </>
  );
}

// Что нового в модах: результат проверки обновлений по сборкам, кеш на 6 часов.
type ModNews = { id: string; name: string; changes: { title: string; from?: string; to?: string; text?: string; cf?: [number, number] }[] };
const MOD_KEY = "axel.modNews";
const MOD_TTL = 6 * 3600_000;

function CfText({ ids }: { ids: [number, number] }) {
  const [text, setText] = useState<string | null | undefined>(undefined);
  useEffect(() => { mods.cfChangelog(ids[0], ids[1]).then(setText).catch(() => setText(null)); }, [ids[0], ids[1]]);
  if (text === undefined) return <p className="muted small"><span className="spinner" /> {t("Загружаем…")}</p>;
  return text ? <LongText text={text} /> : <p className="muted small">{t("Автор мода не написал, что изменилось.")}</p>;
}

function ModsNews({ instances }: { instances: Instance[] }) {
  const [data, setData] = useState<ModNews[] | null>(null);
  const [now, setNow] = useState("");
  const [failed, setFailed] = useState(0);
  useEffect(() => {
    let alive = true;
    const cached = (() => { try { return JSON.parse(localStorage.getItem(MOD_KEY) ?? "null") as { at: number; ids: string; list: ModNews[] } | null; } catch { return null; } })();
    const targets = instances.filter((i) => i.loader !== "vanilla" && !i.archived);
    const ids = targets.map((i) => i.id).sort().join(",");
    if (cached && cached.ids === ids && Date.now() - cached.at < MOD_TTL) { setData(cached.list); return; }
    (async () => {
      const out: ModNews[] = [];
      let failed = 0;
      for (const inst of targets) {
        if (!alive) return;
        setNow(inst.name);
        try {
          const plan = await mods.checkUpdates(inst.id);
          const changes = plan.changes.filter((c) => c.kind === "update").map((c) => ({
            title: c.title, from: c.old_version, to: c.new_version,
            text: c.version?.changelog ? plainMd(c.version.changelog) : undefined,
            cf: c.cf_file ? [c.cf_file.mod_id, c.cf_file.id] as [number, number] : undefined,
          }));
          if (changes.length) out.push({ id: inst.id, name: inst.name, changes });
        } catch { failed++; /* нет сети или сборка недоступна */ }
      }
      if (!alive) return;
      // Неполный ответ не запоминаем: без сети иначе 6 часов показывали бы «всё свежее».
      if (failed === 0) localStorage.setItem(MOD_KEY, JSON.stringify({ at: Date.now(), ids, list: out }));
      setFailed(failed);
      setData(out);
    })();
    return () => { alive = false; };
  }, [instances]);

  if (data === null) return <p className="muted"><span className="spinner" /> {now ? t("Смотрим моды в «{0}»…", now) : t("Загружаем…")}</p>;
  if (data.length === 0 && failed > 0) return <p className="muted">{t("Не удалось проверить моды: нет связи с Modrinth и CurseForge. Загляните сюда позже.")}</p>;
  if (data.length === 0) return <p className="muted">{t("В сборках стоят последние версии модов. Когда авторы выпустят новые, здесь появится, что в них изменилось.")}</p>;
  return (
    <>
      <p className="muted small">{t("Обновить моды можно во вкладке «Моды» нужной сборки.")}</p>
      {data.map((b) => (
        <section className="card news-item" key={b.id} aria-label={b.name}>
          <h2>{b.name}</h2>
          {b.changes.map((c, i) => (
            <div className="news-mod" key={i}>
              <div><b>{c.title}</b> <span className="muted small">{c.from ? `${c.from} → ${c.to}` : c.to}</span></div>
              {c.text ? <LongText text={c.text} /> : c.cf ? <CfText ids={c.cf} /> : <p className="muted small">{t("Автор мода не написал, что изменилось.")}</p>}
            </div>
          ))}
        </section>
      ))}
    </>
  );
}

type Section = { title: string; groups: { name: string; items: string[] }[] };

/** Разбор CHANGELOG.md: «## версия», «### Добавлено», «- пункт». */
export function parseChangelog(md: string): Section[] {
  const out: Section[] = [];
  for (const line of md.split("\n")) {
    if (line.startsWith("## ")) out.push({ title: line.slice(3).trim(), groups: [] });
    else if (!out.length) continue;
    else if (line.startsWith("### ")) out[out.length - 1].groups.push({ name: line.slice(4).trim(), items: [] });
    else if (/^\s*[-*] /.test(line)) {
      const s = out[out.length - 1];
      if (!s.groups.length) s.groups.push({ name: "", items: [] });
      s.groups[s.groups.length - 1].items.push(line.replace(/^\s*[-*] /, "").trim());
    } else if (line.trim()) {
      const gs = out[out.length - 1].groups;
      const g = gs[gs.length - 1];
      if (g?.items.length) g.items[g.items.length - 1] += " " + line.trim();
    }
  }
  return out;
}

function AxelNews() {
  const [list, setList] = useState<Section[] | null>(null);
  const [more, setMore] = useState(3);
  const [error, setError] = useState("");
  const load = () => { setError(""); setList(null); api.newsAxel().then((md) => setList(parseChangelog(md))).catch((e) => { setError(errText(e)); setList([]); }); };
  useEffect(load, []);
  if (list === null) return <p className="muted"><span className="spinner" /> {t("Загружаем…")}</p>;
  if (error) return (
    <div>
      <div className="alert err" role="alert">{t("Новости Axel' не загрузились: {0}", error)}</div>
      <button className="btn" onClick={load}>{t("Повторить")}</button>
    </div>
  );
  if (list.length === 0) return <p className="muted">{t("Новостей пока нет.")}</p>;
  return (
    <>
      {list.slice(0, more).map((s) => (
        <article className="card news-item" key={s.title}>
          <h2>{s.title}</h2>
          {s.groups.map((g, i) => (
            <div key={i}>
              {g.name && <h3>{g.name}</h3>}
              <ul className="news-list">{g.items.map((it, j) => <li key={j}>{inline(it)}</li>)}</ul>
            </div>
          ))}
        </article>
      ))}
      {more < list.length && <button className="btn" onClick={() => setMore(more + 5)}>{t("Показать более ранние")}</button>}
    </>
  );
}

export function News({ instances }: { instances: Instance[] }) {
  const [tab, setTab] = useState<Tab>("minecraft");
  return (
    <>
      <div className="shead">
        <div>
          <h1>{t("Новости")}</h1>
          <p className="sub">{t("Что вышло в Minecraft, что изменилось в модах ваших сборок и в самом Axel'.")}</p>
        </div>
      </div>
      <div className="seg" role="tablist" aria-label={t("Новости")} style={{ margin: "14px 0" }}>
        {([["minecraft", "Minecraft"], ["mods", t("Мои моды")], ["axel", "Axel'"]] as const).map(([v, l]) => (
          <button key={v} role="tab" aria-selected={tab === v} className={tab === v ? "on" : ""} onClick={() => setTab(v)}>{l}</button>
        ))}
      </div>
      <div className="news" role="tabpanel">
        {tab === "minecraft" && <MinecraftNews />}
        {tab === "mods" && <ModsNews instances={instances} />}
        {tab === "axel" && <AxelNews />}
      </div>
    </>
  );
}
