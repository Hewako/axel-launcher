// Вкладка «Профиль»: оформление, место на диске, копия профиля и перенос настроек из другого.
import { open, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errText, importer, loaderName, metaOf, snapshots, type Channel, sizeText, SHARABLE, type PackUpdatePlan, type CloneParts, type MigratePlan, type StuckMod, type VersionEntry, type DiffRow, type Instance, type ProfileDiff, type ProfileMeta } from "../api";
import { Modal, useDialog } from "../ui/Dialog";
import { CoverSetting } from "../ui/CoverSetting";
import { path, useStreamer } from "../streamer";
import { t, tc } from "../i18n";

const COLORS = ["#4f8a5b", "#3b7dd8", "#8b5cf6", "#d0703a", "#c2415d", "#2a9d8f", "#a3a3a3"];

function CloneDialog({ inst, onClose, onDone }: { inst: Instance; onClose: () => void; onDone: (i: Instance) => void }) {
  const dialog = useDialog();
  const [name, setName] = useState(t("{0} (копия)", inst.name));
  const [parts, setParts] = useState<CloneParts>({ mods: true, configs: true, resources: true, worlds: false });
  const [busy, setBusy] = useState(false);
  const opts: [keyof CloneParts, string][] = [
    ["mods", t("Моды")],
    ["configs", t("Настройки модов и игры, список серверов")],
    ["resources", t("Ресурспаки и шейдеры")],
    ["worlds", t("Миры (займёт больше места)")],
  ];
  const go = async () => {
    setBusy(true);
    try { onDone(await api.cloneInstance(inst.id, name, parts)); } catch (e) { await dialog.alert(t("Копия не создана"), errText(e)); } finally { setBusy(false); }
  };
  return (
    <Modal title={t("Копия сборки")} onClose={onClose}>
      <label className="small muted" htmlFor="clone-name">{t("Имя новой копии")}</label>
      <input id="clone-name" className="field" style={{ width: "100%" }} value={name} onChange={(e) => setName(e.target.value)} />
      <p className="small muted">{t("Версия игры, загрузчик и настройки запуска копируются всегда. Что ещё взять:")}</p>
      {opts.map(([k, label]) => (
        <label key={k} className="row"><input type="checkbox" checked={parts[k]} onChange={(e) => setParts({ ...parts, [k]: e.target.checked })} /> {label}</label>
      ))}
      <div className="acts">
        <button className="btn" onClick={onClose}>{t("Отмена")}</button>
        <button className="btn pri" disabled={busy || !name.trim()} onClick={go}>{busy ? t("Копируем…") : t("Создать копию")}</button>
      </div>
    </Modal>
  );
}

/** Перенос на новую версию игры: копия сборки, моды подобраны под новую версию, старая не меняется. */
function MigrateDialog({ inst, onClose, onDone }: { inst: Instance; onClose: () => void; onDone: (i: Instance) => void }) {
  const dialog = useDialog();
  const [versions, setVersions] = useState<VersionEntry[] | null>(null);
  const [target, setTarget] = useState("");
  const [plan, setPlan] = useState<MigratePlan | null>(null);
  const [off, setOff] = useState<Set<string>>(new Set());
  const [name, setName] = useState("");
  const [worlds, setWorlds] = useState(true);
  const [busy, setBusy] = useState<"" | "check" | "make">("");
  const [error, setError] = useState("");
  useEffect(() => {
    api.listVersions(false, false).then(({ versions: all, latest_release }) => {
      const cur = all.find((v) => v.id === inst.game_version)?.releaseTime ?? "";
      const newer = all.filter((v) => v.type === "release" && v.releaseTime > cur);
      setVersions(newer);
      setTarget(newer.some((v) => v.id === latest_release) ? latest_release : newer[0]?.id ?? "");
    }).catch((e) => setError(errText(e)));
  }, [inst.game_version]);
  const check = async () => {
    setBusy("check"); setError(""); setPlan(null);
    try {
      const p = await api.migratePlan(inst.id, target);
      setPlan(p);
      // Моды без версии для новой игры по умолчанию выключаются: иначе игра, скорее всего, не запустится.
      setOff(new Set(p.missing.map((m) => m.file_name)));
      setName(`${inst.name} ${target}`);
    } catch (e) { setError(errText(e)); } finally { setBusy(""); }
  };
  const make = async () => {
    if (!plan) return;
    setBusy("make");
    try { onDone(await api.migrateApply(inst.id, plan, name.trim(), [...off], worlds)); }
    catch (e) { await dialog.alert(t("Сборка не создана"), errText(e)); }
    finally { setBusy(""); }
  };
  const toggle = (f: string, on: boolean) => { const n = new Set(off); if (on) n.add(f); else n.delete(f); setOff(n); };
  const stuck = (title: string, hint: string, list: StuckMod[]) => list.length > 0 && (
    <>
      <h3 className="subhead">{title}</h3>
      <p className="small muted" style={{ marginTop: 0 }}>{hint}</p>
      {list.map((m) => (
        <label key={m.file_name} className="row"><input type="checkbox" checked={off.has(m.file_name)} onChange={(e) => toggle(m.file_name, e.target.checked)} /> {t("Выключить «{0}»", m.title)}</label>
      ))}
    </>
  );
  return (
    <Modal title={t("Перенести на другую версию игры")} onClose={onClose} wide>
      <p className="small muted" style={{ marginTop: 0 }}>{t("Появится новая сборка на выбранной версии, «{0}» останется как есть.", inst.name)}</p>
      {versions === null && !error && <p className="muted"><span className="spinner" /> {t("Загружаем версии…")}</p>}
      {versions?.length === 0 && <p className="muted">{t("Новее Minecraft {0} версий пока нет.", inst.game_version)}</p>}
      {!!versions?.length && (
        <div className="row">
          <label className="small muted" htmlFor="mig-ver">{t("Версия игры")}</label>
          <select id="mig-ver" className="field auto" value={target} onChange={(e) => { setTarget(e.target.value); setPlan(null); }}>
            {versions.map((v) => <option key={v.id} value={v.id}>{v.id}</option>)}
          </select>
          <button className="btn" disabled={!target || !!busy} onClick={check}>{busy === "check" ? t("Проверяем моды…") : t("Проверить моды")}</button>
        </div>
      )}
      {error && <div className="alert err"><span>{error}</span></div>}
      {plan && (
        <div style={{ maxHeight: "50vh", overflow: "auto" }}>
          {plan.updates.changes.length > 0 && (
            <>
              <h3 className="subhead">{t("Обновятся под {0}: {1}", plan.game_version, plan.updates.changes.length)}</h3>
              <p className="small">{plan.updates.changes.map((c) => `${c.title} ${c.old_version ?? ""} → ${c.new_version ?? ""}`).join(", ")}</p>
            </>
          )}
          {plan.same.length > 0 && <><h3 className="subhead">{t("Подходят как есть: {0}", plan.same.length)}</h3><p className="small">{plan.same.join(", ")}</p></>}
          {stuck(t("Нет версии для {0}: {1}", plan.game_version, plan.missing.length), t("С ними игра, скорее всего, не запустится. Их можно выключить и включить, когда авторы выпустят версию."), plan.missing)}
          {stuck(t("Не проверить: {0}", plan.unknown.length), t("Этих модов нет на Modrinth и CurseForge, поэтому неизвестно, работают ли они на новой версии."), plan.unknown)}
          {plan.updates.notes.map((n) => <p key={n} className="small muted">{tc(n)}</p>)}
          <label className="small muted" htmlFor="mig-name" style={{ display: "block", marginTop: 12 }}>{t("Название новой сборки")}</label>
          <input id="mig-name" className="field" style={{ width: "100%" }} value={name} onChange={(e) => setName(e.target.value)} />
          <label className="row"><input type="checkbox" checked={worlds} onChange={(e) => setWorlds(e.target.checked)} /> {t("Скопировать миры")}</label>
          <p className="small muted" style={{ marginTop: 0 }}>{t("Мир, открытый в новой версии, в старой уже не откроется, поэтому в новую сборку идут копии.")}</p>
        </div>
      )}
      <div className="acts">
        <button className="btn" onClick={onClose}>{t("Отмена")}</button>
        <button className="btn pri" disabled={!plan || !name.trim() || !!busy} onClick={make}>{busy === "make" ? t("Создаём…") : t("Создать сборку на {0}", plan?.game_version ?? target)}</button>
      </div>
    </Modal>
  );
}

const SETTING_NAMES: Record<string, string> = { max_memory_mb: t("Память, МБ"), min_memory_mb: t("Память, МБ"), java_path: "Java", jvm_args: t("Аргументы JVM"), resolution: t("Размер окна игры"), game_args: t("Аргументы игры"), env: t("Переменные окружения") };

/** Сравнение с другим профилем: версия, моды, настройки запуска, options.txt. */
function CompareDialog({ inst, instances, onClose }: { inst: Instance; instances: Instance[]; onClose: () => void }) {
  const others = instances.filter((i) => i.id !== inst.id);
  const [other, setOther] = useState(others[0]?.id ?? "");
  const [d, setD] = useState<ProfileDiff | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!other) return;
    setD(null); setError("");
    api.compareProfiles(inst.id, other).then(setD).catch((e) => setError(errText(e)));
  }, [inst.id, other]);
  const b = others.find((i) => i.id === other);
  const table = (title: string, rows: DiffRow[]) => rows.length > 0 && (
    <>
      <h3 className="subhead">{title}</h3>
      <table className="cmp"><thead><tr><th /><th>{inst.name}</th><th>{b?.name}</th></tr></thead>
        <tbody>{rows.map(([k, x, y]) => <tr key={k}><td>{tc(k)}</td><td className="mono">{x || "—"}</td><td className="mono">{y || "—"}</td></tr>)}</tbody>
      </table>
    </>
  );
  const list = (title: string, items: string[]) => items.length > 0 && <><h3 className="subhead">{title}</h3><p className="small">{items.join(", ")}</p></>;
  const same = d && !d.basics.length && !d.only_a.length && !d.only_b.length && !d.versions.length && !d.settings.length && !d.options.length;
  return (
    <Modal title={t("Сравнить «{0}» с другой сборкой", inst.name)} onClose={onClose} wide>
      {others.length === 0 ? <p className="muted">{t("Других сборок нет.")}</p> : (
        <>
          <select className="field" aria-label={t("С какой сборкой сравнить")} value={other} onChange={(e) => setOther(e.target.value)}>
            {others.map((i) => <option key={i.id} value={i.id}>{i.name} · {i.game_version}</option>)}
          </select>
          {error && <div className="alert err"><span>{error}</span></div>}
          {!d && !error && <p className="muted"><span className="spinner" /> {t("Сравниваем…")}</p>}
          {same && <p className="muted">{t("Сборки одинаковые: версия, моды и настройки совпадают.")}</p>}
          {d && (
            <div style={{ maxHeight: "60vh", overflow: "auto" }}>
              {table(t("Версия"), d.basics)}
              {list(t("Моды только в «{0}»", inst.name), d.only_a)}
              {list(t("Моды только в «{0}»", b?.name ?? ""), d.only_b)}
              {table(t("Моды разных версий"), d.versions)}
              {table(t("Настройки запуска"), d.settings.map(([k, x, y]) => [SETTING_NAMES[k] ?? k, x, y] as DiffRow))}
              {table(t("Настройки игры (options.txt)"), d.options)}
            </div>
          )}
        </>
      )}
      <div className="acts"><button className="btn" onClick={onClose}>{t("Закрыть")}</button></div>
    </Modal>
  );
}

function CopyFromDialog({ inst, instances, onClose, onChanged }: { inst: Instance; instances: Instance[]; onClose: () => void; onChanged: (i: Instance) => void }) {
  const dialog = useDialog();
  const others = instances.filter((i) => i.id !== inst.id);
  const [from, setFrom] = useState(others[0]?.id ?? "");
  const [items, setItems] = useState<string[]>(["options.txt"]);
  const [busy, setBusy] = useState(false);
  const go = async () => {
    setBusy(true);
    try {
      await api.copyBetween(from, inst.id, items);
      // Настройки запуска лежат в самом профиле — берём его свежую копию.
      if (items.includes("launch")) { const fresh = (await api.listInstances()).instances.find((i) => i.id === inst.id); if (fresh) onChanged(fresh); }
      onClose();
      await dialog.alert(t("Перенесено"), t("Перед переносом сохранён снимок, вернуть как было можно на вкладке «Откат»."));
    } catch (e) { await dialog.alert(t("Не перенесено"), errText(e)); } finally { setBusy(false); }
  };
  return (
    <Modal title={t("Перенести в «{0}»", inst.name)} onClose={onClose}>
      {others.length === 0 ? <p className="muted">{t("Других сборок нет.")}</p> : (
        <>
          <label className="small muted" htmlFor="copy-from">{t("Из сборки")}</label>
          <select id="copy-from" className="field" style={{ width: "100%" }} value={from} onChange={(e) => setFrom(e.target.value)}>
            {others.map((i) => <option key={i.id} value={i.id}>{i.name} · {i.game_version} · {loaderName[i.loader]}</option>)}
          </select>
          <p className="small muted">{t("Файлы с такими же именами заменятся. Ресурспаки, шейдеры и настройки модов добавятся к уже имеющимся.")}</p>
          {SHARABLE.map(([k, label]) => (
            <label key={k} className="row">
              <input type="checkbox" checked={items.includes(k)} onChange={(e) => setItems(e.target.checked ? [...items, k] : items.filter((x) => x !== k))} /> {label}
            </label>
          ))}
        </>
      )}
      <div className="acts">
        <button className="btn" onClick={onClose}>{t("Отмена")}</button>
        <button className="btn pri" disabled={busy || !from || items.length === 0} onClick={go}>{busy ? t("Переносим…") : t("Перенести")}</button>
      </div>
    </Modal>
  );
}

export function ProfileTab({ inst, instances, running, onChanged, onCloned, onTrash, action }: {
  inst: Instance;
  instances: Instance[];
  running: boolean;
  onChanged: (i: Instance) => void;
  onCloned: (i: Instance) => void;
  onTrash: () => void;
  /** Просьба из меню «Ещё» в шапке профиля: открыть копирование или начать экспорт. */
  action?: { kind: "clone" | "export"; n: number } | null;
}) {
  const dialog = useDialog();
  const [meta, setMeta] = useState<ProfileMeta>(metaOf(inst));
  const [name, setName] = useState(inst.name);
  const [usage, setUsage] = useState<{ parts: { label: string; size: number }[]; total: number } | null>(null);
  const [modal, setModal] = useState<"" | "clone" | "migrate" | "copy" | "compare">("");
  const [moving, setMoving] = useState(false);
  const [update, setUpdate] = useState<{ path: string; plan: PackUpdatePlan; off: string[]; versionId?: string; changelog?: string } | null>(null);
  const [checking, setChecking] = useState(false);
  const checkPack = async () => {
    setChecking(true);
    try {
      const v = await importer.check(inst.id);
      if (!v) { await dialog.alert(t("Обновлений нет"), t("Установлена последняя версия модпака в выбранном канале.")); return; }
      const d = await importer.download(inst.pack!.project_id!, v.version_id);
      setUpdate({ path: d.path!, plan: await importer.updatePlan(inst.id, d.path!), off: [], versionId: v.version_id, changelog: v.changelog });
    } catch (e) { await dialog.alert(t("Модпак не обновить"), errText(e)); } finally { setChecking(false); }
  };
  const packSettings = async (channel: Channel, pinned: boolean) => {
    try { onChanged(await importer.settings(inst.id, channel, pinned)); } catch (e) { await dialog.alert(t("Не сохранено"), errText(e)); }
  };
  const [updating, setUpdating] = useState(false);
  const exportPack = async (cf = false) => {
    const path = await saveDialog(cf
      ? { title: t("Экспорт в .zip CurseForge"), defaultPath: `${inst.name}.zip`, filters: [{ name: ".zip CurseForge", extensions: ["zip"] }] }
      : { title: t("Экспорт в .mrpack"), defaultPath: `${inst.name}.mrpack`, filters: [{ name: ".mrpack", extensions: ["mrpack"] }] }).catch(() => null);
    if (!path) return;
    try {
      const r = await importer.exportPack(inst.id, path, inst.pack?.name ?? inst.name, inst.pack?.version ?? "1.0");
      await dialog.alert(t("Модпак сохранён"), <>
        <p>{cf ? t("Модов ссылками на CurseForge: {0}. Рядом сохранён отчёт с лицензиями:", r.linked) : t("Модов ссылками на Modrinth: {0}. Рядом сохранён отчёт с лицензиями:", r.linked)} <span className="mono small">{r.report_path}</span></p>
        {r.bundled.length > 0 && <p className="small" style={{ color: "var(--warn)" }}>{t("В архиве есть файлы без источника. Перед публикацией проверьте их лицензии:")} {r.bundled.map((b) => b.split("/").pop()).join(", ")}</p>}
      </>);
    } catch (e) { await dialog.alert(t("Не сохранено"), errText(e)); }
  };
  useEffect(() => {
    if (action?.kind === "clone") setModal("clone");
    else if (action?.kind === "export") exportPack();
  }, [action?.n]);
  const pickUpdate = async () => {
    const path = await open({ title: t("Новая версия модпака"), filters: [{ name: ".mrpack", extensions: ["mrpack"] }] }).catch(() => null);
    if (typeof path !== "string") return;
    try { setUpdate({ path, plan: await importer.updatePlan(inst.id, path), off: [] }); } catch (e) { await dialog.alert(t("Модпак не обновить"), errText(e)); }
  };
  const applyUpdate = async () => {
    if (!update) return;
    setUpdating(true);
    try {
      await importer.updateApply(inst.id, update.path, update.off, update.versionId);
      setUpdate(null);
      onChanged({ ...inst, pack: inst.pack && { ...inst.pack, version: update.plan.to, version_id: update.versionId ?? inst.pack.version_id } });
      await dialog.alert(t("Модпак обновлён"), t("Перед обновлением сохранён снимок, вернуть как было можно на вкладке «Откат»."));
    } catch (e) { await dialog.alert(t("Модпак не обновить"), errText(e)); } finally { setUpdating(false); }
  };
  const streamer = useStreamer();
  const groups = [...new Set(instances.map((i) => i.group).filter(Boolean))] as string[];

  useEffect(() => { api.diskUsage(inst.id).then(setUsage).catch(() => setUsage(null)); }, [inst.id]);
  const [snapCount, setSnapCount] = useState<number | null>(null);
  useEffect(() => { snapshots.list(inst.id).then((l) => setSnapCount(l.length)).catch(() => setSnapCount(null)); }, [inst.id]);

  const save = async (patch: Partial<ProfileMeta> = {}, newName = name) => {
    const next = { ...meta, ...patch };
    try {
      onChanged(await api.updateInstance(inst.id, { name: newName, meta: next }));
      setMeta(next);
    } catch (e) { await dialog.alert(t("Не сохранено"), errText(e)); }
  };

  const move = async (toAxel: boolean) => {
    let target: string | null = null;
    if (!toAxel) {
      const picked = await open({ directory: true, title: t("Куда перенести папку игры") }).catch(() => null);
      if (typeof picked !== "string") return;
      target = picked;
    }
    const ok = await dialog.confirm({
      title: toAxel ? t("Вернуть папку игры в Axel'?") : t("Перенести папку игры?"),
      body: toAxel
        ? t("Миры, моды и настройки переедут обратно в папку данных Axel'.")
        : <>{t("Миры, моды и настройки переедут в")} <span className="mono">{target}</span>{t(". На другой диск это займёт время; исходная папка удалится только после полной проверки копии.")}</>,
      confirm: t("Перенести"),
    });
    if (!ok) return;
    setMoving(true);
    try {
      const path = await api.moveGameDir(inst.id, target);
      onChanged({ ...inst, external_game_dir: toAxel ? undefined : path });
      await dialog.alert(t("Перенесено"), <>{t("Папка игры теперь здесь:")} <span className="mono">{path}</span></>);
    } catch (e) { await dialog.alert(t("Не перенесено"), errText(e)); } finally { setMoving(false); }
  };

  return (
    <div className="ov">
    <div className="stack">
      <section className="card psec" aria-labelledby="ps-about">
        <h2 id="ps-about">{t("О сборке «{0}»", inst.name)}</h2>
        <dl className="kv">
          <dt>{t("Создан")}</dt><dd>{inst.created_at ? new Date(inst.created_at * 1000).toLocaleDateString() : "—"}{inst.pack ? `, ${t("модпак {0}", inst.pack.name)}` : ""}</dd>
          <dt>{t("Игра и загрузчик")}</dt><dd>Minecraft {inst.game_version}, {loaderName[inst.loader]}{inst.loader_version ? ` ${inst.loader_version}` : ""}</dd>
          <dt>{t("Размер на диске")}</dt><dd>{usage ? sizeText(usage.total) : "—"}</dd>
          <dt>{t("Снимков")}</dt><dd>{snapCount ?? "—"}</dd>
        </dl>
      </section>
      <section className="card psec" aria-labelledby="ps-profile">
        <h2 id="ps-profile">{t("Сборка")}</h2>
        <div className="setting">
          <div className="lbl">{t("Название")}</div>
          <input className="field" value={name} maxLength={64} onChange={(e) => setName(e.target.value)} onBlur={() => name.trim() && name !== inst.name && save()} />
          <span />
        </div>
        <div className="setting">
          <div className="lbl">{t("Группа")}<span className="hint">{t("видна в списке сборок")}</span></div>
          <input className="field" list="groups" placeholder={t("Без группы")} value={meta.group ?? ""} maxLength={40}
            onChange={(e) => setMeta({ ...meta, group: e.target.value })} onBlur={() => save()} />
          <datalist id="groups">{groups.map((g) => <option key={g} value={g} />)}</datalist>
          <span />
        </div>
        <div className="setting">
          <div className="lbl">{t("Заметка")}</div>
          <input className="field" placeholder={t("Например: сервер с друзьями")} value={meta.description ?? ""} maxLength={300}
            onChange={(e) => setMeta({ ...meta, description: e.target.value })} onBlur={() => save()} />
          <span />
        </div>
        <CoverSetting inst={inst} meta={meta} save={save} onChanged={onChanged} />
        <div className="setting">
          <div className="lbl">{t("Цвет значка")}</div>
          <div className="row" role="radiogroup" aria-label={t("Цвет значка")}>
            <button className={`swatch auto ${!meta.color ? "on" : ""}`} role="radio" aria-checked={!meta.color} title={t("Автоматически")} onClick={() => save({ color: undefined })}>A</button>
            {COLORS.map((c) => (
              <button key={c} className={`swatch ${meta.color === c ? "on" : ""}`} role="radio" aria-checked={meta.color === c} aria-label={c} style={{ background: c }} onClick={() => save({ color: c })} />
            ))}
          </div>
          <span />
        </div>
        <div className="setting">
          <div className="lbl">{t("Избранное")}<span className="hint">{t("показывается первым")}</span></div>
          <label className="row"><input type="checkbox" checked={meta.favorite} onChange={(e) => save({ favorite: e.target.checked })} /></label>
          <span />
        </div>
      </section>

      <section className="card psec" aria-labelledby="ps-disk">
        <h2 id="ps-disk">{t("Место на диске")}{usage ? ` · ${sizeText(usage.total)}` : ""}</h2>
        {!usage ? <p className="muted" style={{ margin: 0 }}><span className="spinner" /> {t("Считаем…")}</p> : usage.parts.length === 0 ? <p className="muted" style={{ margin: 0 }}>{t("Сборка пока пустая.")}</p> : (
          <div className="usage">
            {usage.parts.map((p) => (
              <div key={p.label} className="urow">
                <span>{tc(p.label)}</span>
                <div className="bar"><i style={{ width: `${Math.max(1, (p.size / usage.total) * 100)}%` }} /></div>
                <span className="muted small">{sizeText(p.size)}</span>
              </div>
            ))}
          </div>
        )}
      </section>

      {inst.pack && (
        <section className="card psec" aria-labelledby="ps-pack">
          <h2 id="ps-pack">{t("Модпак")}</h2>
          <div className="row">
            <span><b>{inst.pack.name}</b> {inst.pack.version}</span>
            <span style={{ flex: 1 }} />
            {inst.pack.project_id && (
              <>
                <select className="field auto" aria-label={t("Какие версии модпака предлагать")} value={inst.pack.channel ?? "auto"} onChange={(e) => packSettings(e.target.value as Channel, !!inst.pack?.pinned)}>
                  <option value="auto">{t("Стабильная, если есть")}</option>
                  <option value="release">{t("Только стабильные")}</option>
                  <option value="beta">{t("Бета и стабильные")}</option>
                </select>
                <label className="row small"><input type="checkbox" checked={!!inst.pack.pinned} onChange={(e) => packSettings(inst.pack?.channel ?? "auto", e.target.checked)} /> {t("закрепить версию")}</label>
                <button className="btn" disabled={running || checking || !!inst.pack.pinned} onClick={checkPack}>{checking ? t("Проверяем…") : t("Проверить обновление")}</button>
              </>
            )}
            <button className="btn" disabled={running} onClick={pickUpdate}>{t("Обновить из файла .mrpack…")}</button>
          </div>
        </section>
      )}

      <section className="card psec" aria-labelledby="ps-copy">
        <h2 id="ps-copy">{t("Копия и перенос")}</h2>
        <div className="row" style={{ margin: "8px 0 14px" }}>
          <button className="btn" onClick={() => setModal("clone")}>{t("Сделать копию сборки…")}</button>
          <button className="btn" onClick={() => setModal("migrate")}>{t("Перенести на другую версию игры…")}</button>
          <button className="btn" onClick={() => exportPack()}>{t("Экспорт в .mrpack…")}</button>
          <button className="btn" onClick={() => exportPack(true)}>{t("Экспорт в .zip CurseForge…")}</button>
          <button className="btn" disabled={running} onClick={() => setModal("copy")}>{t("Перенести настройки из другой сборки…")}</button>
          <button className="btn" onClick={() => setModal("compare")}>{t("Сравнить с другой сборкой…")}</button>
        </div>
        <div className="lbl" style={{ fontWeight: 500 }}>{t("Где лежит папка игры")}</div>
        <p className="small" style={{ marginTop: 0 }}>
          {inst.external_game_dir ? <span className="mono" style={{ userSelect: "text" }}>{path(inst.external_game_dir, streamer)}</span> : t("В папке данных Axel'.")}
        </p>
        <div className="row">
          <button className="btn" disabled={running || moving} onClick={() => move(false)}>{moving ? t("Переносим…") : t("Перенести в другую папку или на другой диск…")}</button>
          {inst.external_game_dir && <button className="btn" disabled={running || moving} onClick={() => move(true)}>{t("Вернуть в Axel'")}</button>}
        </div>
      </section>

      <section className="card psec danger" aria-labelledby="ps-danger">
        <h2 id="ps-danger">{t("Архив и удаление")}</h2>
        <div className="setting">
          <div className="lbl">{t("Архив")}<span className="hint">{t("Сборка уйдёт в конец списка, файлы останутся")}</span></div>
          <label className="row"><input type="checkbox" checked={meta.archived} onChange={(e) => save({ archived: e.target.checked })} /></label>
          <span />
        </div>
        <div className="setting">
          <div className="lbl">{t("В корзину")}<span className="hint">{t("Вернуть можно из корзины, миры останутся")}</span></div>
          <span />
          <button className="btn danger" disabled={running} onClick={onTrash}>{t("В корзину")}</button>
        </div>
      </section>
      {update && (
        <Modal title={t("Обновить модпак {0} → {1}?", update.plan.from || "?", update.plan.to)} onClose={() => setUpdate(null)} wide>
          {update.changelog && (
            <details open><summary>{t("Что нового в версии")}</summary><pre className="cfgdiff" style={{ whiteSpace: "pre-wrap", userSelect: "text" }}>{update.changelog}</pre></details>
          )}
          {update.plan.game_change && <div className="alert warn"><span>{t("Модпак меняет версию:")} {tc(update.plan.game_change)}</span></div>}
          <div className="diff cfgdiff">
            {update.plan.add.map((f) => <span key={f} className="add">+ {f}</span>)}
            {update.plan.update.map((f) => <span key={f} className="chg">~ {f}</span>)}
            {update.plan.remove.map((f) => <span key={f} className="del">− {f}</span>)}
            {update.plan.add.length + update.plan.update.length + update.plan.remove.length === 0 && <span className="muted">{t("Файлы модов не меняются.")}</span>}
          </div>
          {update.plan.kept_mods.length > 0 && <p className="small">{t("Ваши моды останутся:")} {update.plan.kept_mods.map((m) => m.split("/").pop()).join(", ")}</p>}
          {update.plan.kept_configs.length > 0 && <p className="small">{t("Ваши конфиги не заменятся:")} {update.plan.kept_configs.join(", ")}</p>}
          {update.plan.merged.length > 0 && <p className="small">{t("В ваши конфиги добавятся правки автора, ваши изменения останутся:")} {update.plan.merged.join(", ")}</p>}
          {update.plan.optional.map((f) => (
            <label key={f} className="row small">
              <input type="checkbox" checked={!update.off.includes(f)} onChange={(e) => setUpdate({ ...update, off: e.target.checked ? update.off.filter((x) => x !== f) : [...update.off, f] })} />
              {t("необязательно:")} <span className="mono">{f.split("/").pop()}</span>
            </label>
          ))}
          <div className="acts">
            <button className="btn" onClick={() => setUpdate(null)}>{t("Отмена")}</button>
            <button className="btn pri" disabled={updating} onClick={applyUpdate}>{updating ? t("Обновляем…") : t("Обновить")}</button>
          </div>
        </Modal>
      )}
      {modal === "compare" && <CompareDialog inst={inst} instances={instances} onClose={() => setModal("")} />}
      {modal === "migrate" && <MigrateDialog inst={inst} onClose={() => setModal("")} onDone={(i) => { setModal(""); onCloned(i); }} />}
      {modal === "clone" && <CloneDialog inst={inst} onClose={() => setModal("")} onDone={(i) => { setModal(""); onCloned(i); }} />}
      {modal === "copy" && <CopyFromDialog inst={inst} instances={instances} onClose={() => setModal("")} onChanged={onChanged} />}
    </div>
    <aside className="stack">
      <section className="card">
        <h2>{t("Что входит в экспорт")}</h2>
        <p className="muted">{t("Моды и их настройки из папки config: моды с Modrinth записываются ссылками, остальные кладутся файлами. Настройки игры, миры и данные входа не входят. Рядом с файлом сохраняется отчёт с лицензиями модов.")}</p>
      </section>
    </aside>
    </div>
  );
}
