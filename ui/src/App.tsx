import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errText, isPackPath, mb, mods, statusOf, type AccountRef, type AppInfo, type DoctorReport, type GlobalSettings, type Instance, type LauncherRelease, type SearchHit } from "./api";
import { isActive, launches, useLaunches } from "./launches";
import { Accounts } from "./screens/Accounts";
import { Catalog, type CatalogKind, type CatalogTarget } from "./screens/Catalog";
import { BuildPicker, buildOrder } from "./ui/BuildPicker";
import { Tour, tourDone } from "./ui/Tour";
import type { Section as SettingsSection } from "./screens/Settings";
import { AllProfiles } from "./screens/AllProfiles";
import { CreateInstance } from "./screens/CreateInstance";
import { ImportDialog } from "./screens/Import";
import { InstancePage, typing, type Tab } from "./screens/InstancePage";
import { Logs } from "./screens/Logs";
import { Settings } from "./screens/Settings";
import { FirstRun } from "./screens/FirstRun";
import { Avatar } from "./ui/Avatar";
import { PauseButton, progressOf } from "./ui/common";
import { Icon } from "./ui/icons";
import { UpdateNotice } from "./ui/UpdateNotice";
import { DialogProvider, useDialog } from "./ui/Dialog";
import { askCopyDir } from "./ui/BackupCopy";
import { nick, path, setStreamer, useStreamer } from "./streamer";
import { watchModUpdates } from "./modUpdates";
import { markRead, pushNote, setNotifyPrefs, useNotes, type JumpTarget } from "./notify";
import { useGameWindow } from "./ui/GameWindow";
import { src, syncLang, t, takeResume } from "./i18n";
import { ALT, MOD, isMod } from "./keys";
import { Friends } from "./screens/Friends";
import { News } from "./screens/News";
import { startFriendsPolling, useFriends } from "./friends";
import { applyTheme, inkFor, reloadThemes, themeAccent } from "./theme";

/** Профиль с вкладками или один из общих экранов, открытых с рельсы. */
type Screen = "profile" | "all" | "catalog" | "friends" | "news" | "logs" | "accounts" | "settings" | "new";

/** Акцентный цвет, масштаб и плотность интерфейса из настроек. */
const FONTS: Record<string, string> = {
  readable: 'Verdana, "DejaVu Sans", Tahoma, sans-serif',
  serif: 'Georgia, "Times New Roman", serif',
};

export function applyAppearance(g: Pick<GlobalSettings, "accent" | "ui_scale" | "compact" | "font">) {
  const root = document.documentElement;
  if (FONTS[g.font]) root.style.setProperty("--font", FONTS[g.font]); else root.style.removeProperty("--font");
  if (g.accent) {
    root.style.setProperty("--accent", g.accent);
    root.style.setProperty("--accent-ink", inkFor(g.accent));
  } else if (themeAccent()) {
    root.style.setProperty("--accent", themeAccent()!);
    root.style.setProperty("--accent-ink", inkFor(themeAccent()!));
  } else {
    root.style.removeProperty("--accent");
    root.style.removeProperty("--accent-ink");
  }
  // Масштаб окна, как ⌘+ в браузере: CSS zoom в WebKit растягивал 100vh, и низ окна уезжал за край.
  const scale = (g.ui_scale || 100) / 100;
  root.style.removeProperty("zoom");
  try {
    getCurrentWebview().setZoom(scale).catch(() => root.style.setProperty("zoom", `${scale}`));
  } catch {
    root.style.setProperty("zoom", `${scale}`); // предпросмотр в браузере, без Tauri
  }
  root.dataset.density = g.compact ? "compact" : "normal";
}


/** Подпись строки настроек (div.lbl) называет поле этой строки для экранных читалок. */
function useSettingLabels() {
  useEffect(() => {
    let n = 0;
    const link = () => document.querySelectorAll<HTMLElement>(".setting").forEach((row) => {
      const lbl = row.querySelector<HTMLElement>(".lbl");
      const field = row.querySelector<HTMLElement>("input:not([type=radio]), select, textarea");
      if (!lbl || !field || field.hasAttribute("aria-label") || field.hasAttribute("aria-labelledby")) return;
      lbl.id ||= `setting-lbl-${++n}`;
      field.setAttribute("aria-labelledby", lbl.id);
    });
    const obs = new MutationObserver(link);
    obs.observe(document.body, { childList: true, subtree: true });
    link();
    return () => obs.disconnect();
  }, []);
}

function Shell() {
  const dialog = useDialog();
  useSettingLabels();
  const streamer = useStreamer();
  const states = useLaunches();
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [infoError, setInfoError] = useState("");
  const [instances, setInstances] = useState<Instance[]>([]);
  const instRef = useRef(instances);
  instRef.current = instances;
  const [broken, setBroken] = useState<{ dir: string; reason: string }[]>([]);
  const [modsCount, setModsCount] = useState<Record<string, number>>({});
  const [accounts, setAccounts] = useState<AccountRef[]>([]);
  // После смены языка окно открывается там же, где был игрок.
  const [resume] = useState(takeResume);
  const [selectedId, setSelectedId] = useState<string | undefined>(resume?.selected);
  const [screen, setScreen] = useState<Screen>((resume?.screen as Screen | undefined) ?? "profile");
  const [profileTab, setProfileTab] = useState<Tab | undefined>();
  const [theme, setTheme] = useState("dark");
  const [loadError, setLoadError] = useState("");
  const [firstRun, setFirstRun] = useState(false);
  const [release, setRelease] = useState<LauncherRelease | null>(null);
  // «Позже» прячет только ленту — в «Настройки → О Axel'» новая версия остаётся видна.
  const [releaseHidden, setReleaseHidden] = useState(false);
  const notes = useNotes();
  const fr = useFriends();
  // Точка на «Друзьях»: заявки и приглашения, которые ждут ответа.
  const friendsBadge = fr.book.incoming.length + fr.invites.length;
  useEffect(() => startFriendsPolling(), []);
  // Сборку можно бросить в любое место окна: откроется «Новый профиль» с импортом (моды ловит ModsTab).
  const [dragging, setDragging] = useState(false);
  const [dropped, setDropped] = useState<{ path: string; n: number } | null>(null);
  // Каталог: с чем открыт и откуда (из профиля — есть кнопка «К профилю»); сборка из каталога.
  const [catalogAt, setCatalogAt] = useState<CatalogTarget | undefined>();
  const [catalogFromProfile, setCatalogFromProfile] = useState(false);
  const [pack, setPack] = useState<{ hit: SearchHit; n: number } | null>(null);
  const [picker, setPicker] = useState(false);
  // Тур по экранам: после окна первого запуска, один раз.
  const [settingsRead, setSettingsRead] = useState(false);
  const [tour, setTour] = useState(() => !tourDone());
  useEffect(() => {
    let off: (() => void) | undefined;
    let alive = true;
    let webview: ReturnType<typeof getCurrentWebview>;
    try { webview = getCurrentWebview(); } catch { return; } // в предпросмотре без Tauri окна нет
    webview.onDragDropEvent((e) => {
      if (e.payload.type === "over" || e.payload.type === "enter") setDragging(true);
      else if (e.payload.type === "leave") setDragging(false);
      else if (e.payload.type === "drop") {
        setDragging(false);
        const pack = e.payload.paths.find(isPackPath);
        if (pack) { setScreen("new"); setDropped({ path: pack, n: Date.now() }); }
      }
    }).then((u) => { if (alive) off = u; else u(); }).catch(() => {});
    return () => { alive = false; off?.(); };
  }, []);
  // Вердикт Mod Doctor по профилям для точек на рельсе.
  const [doctors, setDoctors] = useState<Record<string, { blocked: number; warnings: number }>>({});
  const noteDoctor = useCallback((id: string, r: DoctorReport) => {
    const count = (s: string) => r.findings.filter((f) => f.severity === s).length;
    setDoctors((d) => ({ ...d, [id]: { blocked: count("blocking"), warnings: count("warning") } }));
  }, []);

  const refresh = useCallback(async () => {
    try {
      const r = await api.listInstances();
      setInstances(r.instances);
      setBroken(r.broken);
      setModsCount(r.mods ?? {});
      setSelectedId((cur) => (cur && r.instances.some((i) => i.id === cur) ? cur : r.instances[0]?.id));
      setLoadError("");
    } catch (e) {
      setLoadError(String(e));
    }
  }, []);
  const [defaultKey, setDefaultKey] = useState<string | undefined>();
  const refreshAccounts = useCallback(() => {
    api.listAccounts().then(setAccounts).catch(() => setAccounts([]));
    api.globalSettings().then((g) => { setDefaultKey(g.default_account); setStreamer(g.streamer_mode); }).catch(() => {});
  }, []);

  useEffect(() => {
    launches.start();
    watchModUpdates(() => instRef.current);
    api.appInfo().then(setInfo).catch((e) => setInfoError(errText(e)));
    Promise.all([api.globalSettings(), reloadThemes()]).then(([g]) => { setTheme(g.theme); applyTheme(g.theme); applyAppearance(g); setFirstRun(!g.first_run_done); syncLang(g.language); setSettingsRead(true); setNotifyPrefs(g); }).catch(() => applyTheme("dark"));
    refresh();
    refreshAccounts();
    api.launcherUpdate().then((r) => {
      if (!r) return;
      setRelease(r);
      pushNote({ kind: "info", title: src("Вышла новая версия Axel' {0}", r.version) });
    }).catch(() => {});
    const off = listen("launch-finished", () => { refresh(); askCopyDir(dialog); });
    // Esc — назад к профилю. Enter (играть) — ниже, ему нужен выбранный профиль.
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !typing(e)) setScreen("profile");
    };
    window.addEventListener("keydown", onKey);
    return () => { off.then((f) => f()); window.removeEventListener("keydown", onKey); };
  }, [refresh, refreshAccounts, dialog]);

  // Окно во время игры, уведомления системы и трей.
  const jumpTo = useCallback((j: JumpTarget) => {
    if (j.screen === "logs") setScreen("logs");
    else { setSelectedId(j.id); setScreen("profile"); }
  }, []);
  const gameWindowDialog = useGameWindow(instances, jumpTo);

  const changeTheme = (t: string) => {
    setTheme(t);
    applyTheme(t);
    api.globalSettings().then((g) => { applyAppearance(g); return api.saveGlobalSettings({ ...g, theme: t }); }).catch(() => {});
  };

  // Проверяем профили по очереди: у больших сборок чтение модов занимает заметное время.
  const instanceIds = instances.filter((i) => i.loader !== "vanilla" && !i.archived).map((i) => i.id).join("\n");
  useEffect(() => {
    let alive = true;
    (async () => {
      for (const id of instanceIds.split("\n").filter(Boolean)) {
        if (!alive) return;
        await mods.view(id).then((v) => noteDoctor(id, v.report)).catch(() => {});
      }
    })();
    return () => { alive = false; };
  }, [instanceIds, noteDoctor]);

  const selected = instances.find((i) => i.id === selectedId);
  // states — одна и та же Map, которая меняется на месте: считаем на каждой отрисовке, без useMemo.
  let downloading: { name: string; s: NonNullable<ReturnType<typeof states.get>> } | null = null;
  for (const [id, s] of states) {
    if (s.phase === "preparing" && s.progress && s.progress.files_total > 0) {
      downloading = { name: instances.find((i) => i.id === id)?.name ?? id, s };
      break;
    }
  }
  const runningCount = [...states.values()].filter(isActive).length;
  const msAll = accounts.filter((a) => a.provider === "microsoft");
  const ms = msAll.find((a) => `${a.provider}:${a.uuid}` === defaultKey) ?? msAll[0];

  // ⌘/Ctrl K — быстрый переход к сборке; ⌘/Ctrl 1–9 — сразу первые девять сборок (как в списке перехода).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!isMod(e) || document.querySelector("[role=dialog]")) return;
      if (e.code === "KeyK") { e.preventDefault(); setPicker(true); return; }
      const n = /^Digit([1-9])$/.exec(e.code);
      const target = n && buildOrder(instances)[Number(n[1]) - 1];
      if (target) { e.preventDefault(); setSelectedId(target.id); setProfileTab(undefined); setScreen("profile"); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [instances]);

  // Ctrl Enter (⌘ Enter на Mac) — главная кнопка в шапке профиля («Играть» или «Починить и играть»), но не из поля и не из диалога.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Enter" || !isMod(e) || typing(e) || screen !== "profile" || !selectedId || isActive(states.get(selectedId))) return;
      e.preventDefault();
      document.querySelector<HTMLButtonElement>(".phead .play .go")?.click();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [screen, selectedId, states]);

  if (!info) {
    if (!infoError) return <div className="content muted">{t("Загрузка…")}</div>;
    return (
      <div className="content">
        <div className="alert err" role="alert">{t("Не удалось загрузить данные Axel': {0}", infoError)}</div>
        <button className="btn pri" onClick={() => { setInfoError(""); api.appInfo().then(setInfo).catch((e) => setInfoError(errText(e))); }}>{t("Повторить")}</button>
      </div>
    );
  }
  const open = (id: string, tab?: Tab) => { setSelectedId(id); setProfileTab(tab); setScreen("profile"); };
  const openCatalog = (id: string | undefined, kind: CatalogKind, query: string) => {
    setCatalogAt({ id, kind, query, n: Date.now() });
    setCatalogFromProfile(!!id);
    setScreen("catalog");
  };
  const status = (i: Instance) => {
    const st = states.get(i.id);
    const s = statusOf(i, isActive(st) ? st!.phase : undefined);
    if (isActive(st)) return s;
    const d = doctors[i.id];
    if (d?.blocked) return { text: t("мешает запуску: {0}", d.blocked), cls: "err" as const };
    if (s.cls === "err") return s;
    if (d?.warnings) return { text: t("есть замечания: {0}", d.warnings), cls: "warn" as const };
    // Пустое кольцо — только «новый, ещё не запускался»; остановленная игра — обычный «готов».
    return { ...s, cls: i.last_launch ? s.cls || ("ok" as const) : ("idle" as const) };
  };
  const selStatus = selected ? status(selected) : null;
  const dlPct = progressOf(downloading?.s).pct;

  return (
    <div className="app">
      <a href="#main" className="skip">{t("Перейти к содержимому")}</a>
      <nav className="rail" aria-label={t("Разделы")}>
        <div className="rail-logo" title={`Axel' ${info.version}`}><img src="/logo.png" alt="" width={34} height={34} /></div>
        <div className="rail-div" aria-hidden />
        {/* Сборки (профили) — отдельным экраном, на рельсе их больше нет. */}
        <button className={`rail-btn ${screen === "all" || screen === "profile" || screen === "new" ? "on" : ""}`} data-tour="builds" aria-label={t("Сборки")} title={t("Сборки")}
          aria-current={screen === "all" ? "page" : undefined} onClick={() => setScreen("all")}><Icon name="grid" size={20} /><span className="rail-lbl" aria-hidden>{t("Сборки")}</span></button>
        <button className={`rail-btn ${screen === "catalog" ? "on" : ""}`} data-tour="catalog" aria-label={t("Каталог")} title={t("Каталог")} aria-current={screen === "catalog" ? "page" : undefined}
          onClick={() => { setCatalogFromProfile(false); setScreen("catalog"); }}><Icon name="search" size={20} /><span className="rail-lbl" aria-hidden>{t("Каталог")}</span></button>
        <button className={`rail-btn ${screen === "friends" ? "on" : ""}`} aria-label={t("Друзья{0}", friendsBadge ? t(": новых {0}", friendsBadge) : "")} title={t("Друзья")} aria-current={screen === "friends" ? "page" : undefined}
          onClick={() => setScreen("friends")}><Icon name="users" size={20} />{friendsBadge > 0 && <span className="adot" aria-hidden />}<span className="rail-lbl" aria-hidden>{t("Друзья")}</span></button>
        <button className={`rail-btn ${screen === "news" ? "on" : ""}`} aria-label={t("Новости")} title={t("Новости")} aria-current={screen === "news" ? "page" : undefined}
          onClick={() => setScreen("news")}><Icon name="news" size={20} /><span className="rail-lbl" aria-hidden>{t("Новости")}</span></button>
        <div className="rail-space" />
        <div className="rail-div" aria-hidden />
        <div className="rail-tools">
          <button aria-current={screen === "logs" ? "page" : undefined} className={`rail-btn ${screen === "logs" ? "on" : ""}`} aria-label={t("Логи и краши{0}", notes.unread ? t(": новых {0}", notes.unread) : "")} title={t("Логи и краши")}
            onClick={() => { markRead(); setScreen("logs"); }}>
            <Icon name="bell" size={20} />{notes.unread > 0 && <span className="adot" aria-hidden />}<span className="rail-lbl" aria-hidden>{t("Логи")}</span>
          </button>
          <button aria-current={screen === "settings" ? "page" : undefined} className={`rail-btn ${screen === "settings" ? "on" : ""}`} aria-label={t("Настройки")} title={t("Настройки")} onClick={() => setScreen("settings")}><Icon name="gear" size={20} /><span className="rail-lbl" aria-hidden>{t("Настройки")}</span></button>
          <button aria-current={screen === "accounts" ? "page" : undefined} data-tour="account" className={`rail-btn avatar ${screen === "accounts" ? "on" : ""}`} aria-label={t("Аккаунты и скины: {0}", ms ? nick(ms.name, streamer) : t("нет аккаунта"))} title={t("Аккаунты и скины")} onClick={() => setScreen("accounts")}>
            <Avatar account={ms} />
            <span className="rail-lbl" aria-hidden>{t("Аккаунт")}</span>
          </button>
        </div>
      </nav>

      <div className="main">
        <main className="content" id="main" tabIndex={-1}>
          {loadError && <div className="alert err"><div className="h">{t("Не удалось прочитать сборки")}</div><span>{loadError}</span></div>}
          {broken.length > 0 && (
            <div className="alert warn"><div className="h">{t("Не удалось прочитать сборки:")} {broken.length}</div>
              {broken.map((b) => <span key={b.dir} className="small mono">{path(b.dir, streamer)}</span>)}
            </div>
          )}
          {screen === "profile" && (selected ? (
            <InstancePage key={selected.id} inst={selected} mods={modsCount[selected.id]} instances={instances} state={states.get(selected.id)} accounts={accounts} defaultKey={defaultKey} initialTab={profileTab}
              onCloned={async (i) => { await refresh(); open(i.id, "profile"); }}
              onChanged={(i) => setInstances((list) => list.map((x) => (x.id === i.id ? i : x)))}
              onTrashed={() => { refresh(); setProfileTab(undefined); }} onLogs={() => setScreen("logs")} onNew={() => setScreen("new")} onDoctor={noteDoctor}
              onCatalog={(kind, query) => openCatalog(selected.id, kind, query)} onSwitch={() => setPicker(true)} />
          ) : (
            <div className="card empty">
              <p>{t("Сборок нет.")}</p>
              <div className="row" style={{ justifyContent: "center" }}>
                <button className="btn pri" onClick={() => setScreen("new")}>{t("+ Новая сборка")}</button>
              </div>
            </div>
          ))}
          {screen === "all" && <AllProfiles instances={instances} mods={modsCount} states={states} status={status} onOpen={(id) => open(id)} onNew={() => setScreen("new")}
            onRestored={(i) => refresh().then(() => open(i.id))} />}
          {screen === "catalog" && (
            <Catalog instances={instances} target={catalogAt ?? (selectedId ? { id: selectedId, kind: "mod", query: "", n: 0 } : undefined)}
              onPack={(hit) => { setPack({ hit, n: Date.now() }); setScreen("new"); }} onNew={() => setScreen("new")}
              onBack={catalogFromProfile ? () => setScreen("profile") : undefined} />
          )}
          {screen === "friends" && <Friends />}
          {screen === "news" && <News instances={instances} />}
          {screen === "logs" && <Logs instances={instances} states={states} id={selectedId} onPick={setSelectedId} />}
          {screen === "accounts" && <Accounts info={info} accounts={accounts} defaultKey={defaultKey} onChanged={refreshAccounts} instances={instances} onInstance={(i) => setInstances((list) => list.map((x) => (x.id === i.id ? i : x)))} />}
          {screen === "new" && (
            <>
              <div className="shead">
                <div>
                  <h1>{t("Новая сборка")}</h1>
                  <p className="sub">{t("Создать с нуля или из готового модпака.")}</p>
                </div>
                {/* Главная кнопка экрана — в шапке; отправляет форму «Создать с нуля». */}
                <button type="submit" form="create-form" className="btn cta"><Icon name="plus" size={16} /> {t("Создать")}</button>
              </div>
              <div className="split2">
                <CreateInstance onCreated={(i) => refresh().then(() => open(i.id))} />
                <div className="stack">
                  <ImportDialog dragging={dragging} dropped={dropped} pack={pack} onDone={(i) => refresh().then(() => open(i.id))} />
                  <section className="card">
                    <h2>{t("Что появится")}</h2>
                    <ul className="facts">
                      <li>{t("Папка сборки появится сразу, а файлы игры скачаются при первом запуске.")}</li>
                      <li>{t("Java подберётся по версии игры, при необходимости скачается.")}</li>
                      <li>{t("Первый снимок сохранится сам перед первым изменением модов.")}</li>
                    </ul>
                  </section>
                </div>
              </div>
            </>
          )}
          {screen === "settings" && <Settings info={info} theme={theme} onTheme={changeTheme} onAppearance={applyAppearance} release={release} initialSection={resume?.section as SettingsSection | undefined} />}
        </main>

        {/* Лента внизу, а не над содержимым: шапка профиля и «Играть» не сдвигаются, когда она появляется. */}
        {release && !releaseHidden && <UpdateNotice release={release} variant="ribbon" onLater={() => setReleaseHidden(true)} />}

        <footer className="bottombar">
          <span className="keys">
            {screen === "profile" && selected && <span className="hint-wide"><kbd>{ALT} 1–4</kbd> {t("вкладки")}<kbd>{MOD} Enter</kbd> {t("играть")}</span>}
            {screen !== "profile" && <><kbd>Esc</kbd> {t("назад")}</>}
          </span>
          <span className="status" aria-live="polite">
            {downloading && (
              <span className="dl">
                <Icon name="download" size={14} />
                <span title={`${downloading.s.progress!.files_done}/${downloading.s.progress!.files_total} · ${mb(downloading.s.progress!.bytes_done)} ${t("МБ")}`}>{downloading.name}: {t(downloading.s.stageLabel)}</span>
                <span className="dlbar" role="progressbar" aria-label={t("Загрузка: {0}", downloading.name)} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(dlPct)}><i style={{ width: `${dlPct}%` }} /></span>
                <span className="mono">{Math.round(dlPct)}%</span>
              </span>
            )}
            {screen === "profile" && selected && selStatus ? t("Сборка «{0}»: {1}", selected.name, selStatus.text)
              : runningCount > 0 ? t("Запущено сборок: {0}", runningCount)
              : t("Сборок: {0}, требуют внимания: {1}", instances.filter((i) => !i.archived).length, instances.filter((i) => !i.archived && ["err", "warn"].includes(status(i).cls ?? "")).length)}
            <PauseButton downloading={progressOf(downloading?.s).downloading} />
          </span>
        </footer>
      </div>

      {gameWindowDialog}
      {picker && <BuildPicker instances={instances} current={screen === "profile" ? selectedId : undefined} onPick={(id) => open(id)} onClose={() => setPicker(false)} />}

      {tour && settingsRead && !firstRun && !picker && <Tour onClose={() => setTour(false)} />}

      {firstRun && (
        <FirstRun onDone={(next) => {
          setFirstRun(false);
          if (next === "accounts") setScreen("accounts");
          else if (next === "create" || next === "import") setScreen("new");
        }} />
      )}

    </div>
  );
}

export default function App() {
  return (
    <DialogProvider>
      <Shell />
    </DialogProvider>
  );
}
