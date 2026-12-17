// Типизированные обёртки над командами Tauri. Формы данных совпадают с serde в axel-core.
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { currentLang, t, tc } from "./i18n";
import { flushUnsaved } from "./unsaved";

/** Команды, после которых сборка изменилась: история сборки запишет её рецепт. */
const CHANGES_BUILD = new Set([
  "mods_toggle", "mods_remove", "mods_pin", "mods_add_files", "mods_apply", "mods_set_group", "mods_toggle_group",
  "mods_auto_groups", "snapshot_restore", "resources_set_enabled", "shader_set", "resource_remove", "resource_install",
  "config_save", "options_set", "options_preset_apply", "options_layout_import", "update_instance", "copy_between",
  "pack_update_apply",
]);

/** Вызов команды ядра; после изменения сборки — запись в историю (ядро соберёт правки подряд в одну). */
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const result = await tauriInvoke<T>(cmd, args);
  const id = args && (cmd === "copy_between" ? args.to : args.id);
  if (CHANGES_BUILD.has(cmd) && typeof id === "string") tauriInvoke("history_touch", { id }).catch(() => {});
  return result;
}

export type LoaderKind = "vanilla" | "fabric" | "quilt" | "neoforge" | "forge";
export type AuthMode = "microsoft" | "ely_by";
export type Source = "profile" | "pack" | "global" | "default";
export type Outcome = "success" | "crashed" | "killed" | "failed_to_start";
export type Provider = "microsoft" | "elyby";

export interface LaunchOverrides {
  max_memory_mb?: number;
  min_memory_mb?: number;
  java_path?: string;
  jvm_args?: string[];
  resolution?: [number, number];
  game_args?: string[];
  env?: Record<string, string>;
}

/** Запуск из журнала: профиль + итог. */
export type LaunchRun = LastLaunch & { id: string };

/** Отчёт «Плавность игры» после запуска (core::launch::smooth::Report). */
export interface SmoothReport {
  at: number;
  secs: number;
  points: { t: number; fps?: number; heap?: number; ram?: number; cpu?: number }[];
  fps_avg?: number;
  fps_low?: number;
  heap_max_mb?: number;
  heap_peak_mb?: number;
  ram_peak_mb?: number;
  stutters: { t: number; fps: number; cause: "gc" | "memory" | "cpu" | "other" }[];
  hints: string[];
}

/** Новая версия Axel' на GitHub (core::updates::Release). download_url — файл для этой системы. */
export interface LauncherRelease { version: string; tag: string; url: string; notes: string; download_url?: string | null }

export interface LastLaunch {
  prepare_secs?: number;
  peak_ram_mb?: number;
  cpu_percent?: number;
  at: number;
  outcome: Outcome;
  exit_code?: number;
  duration_secs: number;
  message?: string;
  log_file?: string;
}

export interface Instance {
  id: string;
  name: string;
  game_version: string;
  loader: LoaderKind;
  loader_version?: string;
  created_at: number;
  group?: string;
  description?: string;
  color?: string;
  /** Картинка значка: пусто — последний скриншот, "off", "shot:<файл>", "custom". */
  cover?: string;
  favorite?: boolean;
  own_options?: boolean;
  archived?: boolean;
  auth_mode: AuthMode;
  account?: string;
  settings: LaunchOverrides;
  pack_settings: LaunchOverrides;
  last_launch?: LastLaunch;
  external_game_dir?: string;
  pack?: { name: string; version: string; project_id?: string; version_id?: string; channel?: Channel; pinned?: boolean };
  hooks?: Hooks;
  /** Копия сборки хозяина комнаты. */
  shared_from?: { room: string; host_id: string };
}
export interface Hooks { pre?: string; post_exit?: string; post_crash?: string; wrapper?: string; approved?: string }

export interface ProfileMeta { group?: string; description?: string; color?: string; cover?: string; favorite: boolean; archived: boolean; own_options: boolean }
export interface CloneParts { mods: boolean; configs: boolean; resources: boolean; worlds: boolean }
export const metaOf = (i: Instance): ProfileMeta => ({ group: i.group, description: i.description, color: i.color, cover: i.cover, favorite: !!i.favorite, archived: !!i.archived, own_options: !!i.own_options });
/** Что можно перенести между профилями (совпадает с ядром, instance::ops::SHARABLE). */
export const SHARABLE: [string, string][] = [
  ["mods", t("Моды (только при том же загрузчике; уже имеющиеся не заменяются)")],
  ["launch", t("Настройки запуска (память, окно, аргументы; Java, если версия игры та же)")],
  ["options.txt", t("Настройки игры (управление, графика, звук)")],
  ["servers.dat", t("Список серверов")],
  ["resourcepacks", t("Ресурспаки")],
  ["shaderpacks", t("Шейдеры")],
  ["config", t("Настройки модов")],
  ["saves", t("Миры (копией, свои миры не заменяются)")],
  ["screenshots", t("Скриншоты")],
];

export interface Server { name: string; ip: string; icon?: string; accept_textures?: boolean }
export interface ServerStatus { version: string; protocol: number; online: number; max: number; motd: string; latency_ms: number; favicon?: string }

export interface PackInfo { file_name: string; description: string; size: number; is_dir: boolean; enabled: boolean; formats?: [number, number]; compatible?: boolean; icon?: string }
export type ResKind = "resourcepack" | "shader" | "datapack";

export interface ConfigFile { path: string; size: number; user_edited: boolean }
export interface DiffLine { kind: "=" | "+" | "-"; text: string }
/** «5 модов» с правильным склонением (ru) или «5 mods» (en). */
export function modsLabel(n: number): string {
  if (currentLang() === "en") return `${n} ${n === 1 ? "mod" : "mods"}`;
  const d = n % 10, h = n % 100;
  return `${n} ${d === 1 && h !== 11 ? "мод" : d >= 2 && d <= 4 && (h < 12 || h > 14) ? "мода" : "модов"}`;
}

export const configs = {
  list: (id: string) => invoke<ConfigFile[]>("configs_list", { id }),
  search: (id: string, query: string) => invoke<{ path: string; line: number; text: string }[]>("configs_search", { id, query }),
  read: (id: string, path: string) => invoke<string>("config_read", { id, path }),
  preview: (id: string, path: string, text: string) => invoke<{ diff: DiffLine[]; error?: string }>("config_preview", { id, path, text }),
  save: (id: string, path: string, text: string) => invoke<void>("config_save", { id, path, text }),
  history: (id: string, path: string) => invoke<{ at: number; size: number }[]>("config_history", { id, path }),
  historyRead: (id: string, path: string, at: number) => invoke<string>("config_history_read", { id, path, at }),
};

export type OptCategory = "graphics" | "sound" | "controls";
export type HardwareTier = "low" | "medium" | "high";
export interface GraphicsSuggestion { tier: HardwareTier; gpu?: string; memory_mb?: number; changes: Record<string, string> }
export interface OptionsView { entries: [string, string][]; conflicts: { key: string; actions: string[] }[]; presets: { name: string; category: OptCategory; count: number }[] }
export const gameOptions = {
  view: (id: string) => invoke<OptionsView>("options_view", { id }),
  suggest: (id: string) => invoke<GraphicsSuggestion>("graphics_suggest", { id }),
  set: (id: string, changes: Record<string, string>) => invoke<void>("options_set", { id, changes }),
  savePreset: (id: string, name: string, category: OptCategory) => invoke<{ name: string }>("options_preset_save", { id, name, category }),
  applyPreset: (id: string, name: string) => invoke<void>("options_preset_apply", { id, name }),
  exportLayout: (id: string, path: string) => invoke<void>("options_layout_export", { id, path }),
  importLayout: (id: string, path: string) => invoke<number>("options_layout_import", { id, path }),
};

export const diagnostics = {
  crashReports: (id: string) => invoke<{ file: string; when: string; size: number; description: string }[]>("crash_reports", { id }),
  readCrash: (id: string, file: string) => invoke<string>("crash_report_read", { id, file }),
  reportPreview: (id: string) => invoke<{ name: string; content: string }[]>("support_report_preview", { id }),
  reportSave: (id: string, path: string) => invoke<void>("support_report_save", { id, path }),
  storage: () => invoke<{ label: string; size: number; cleanable: boolean }[]>("storage_overview"),
  filesSaved: () => invoke<number>("files_saved"),
  cleanCache: () => invoke<number>("cache_clean"),
};

export interface PackVersion { path?: string; version_id: string; version_number: string; changelog?: string }
export interface PackUpdatePlan { from: string; to: string; add: string[]; update: string[]; remove: string[]; kept_mods: string[]; kept_configs: string[]; merged: string[]; optional: string[]; game_change?: string }

export interface Bisect { suspects: string[]; disabled: string[]; half: string[]; round: number; snapshot: string }

export interface Resolved<T> { value: T; source: Source }
export interface ResolvedLaunch {
  max_memory_mb: Resolved<number>;
  min_memory_mb: Resolved<number>;
  java_path: Resolved<string | null>;
  jvm_args: Resolved<string[]>;
  resolution: Resolved<[number, number] | null>;
}

export interface AppInfo {
  version: string;
  dev_launch: boolean;
  curseforge: boolean;
  free_bytes?: number;
  data_dir: string;
  microsoft_configured: boolean;
  os: string;
  /** Портативная версия: данные в папке data рядом с программой. */
  portable?: boolean;
}

export interface VersionEntry { id: string; type: string; releaseTime: string }
export interface LoaderVersion { version: string; stable: boolean }
export interface AccountRef { provider: Provider; uuid: string; name: string; owns_java_edition: boolean; checked_at: number; skin_url?: string; skin_variant?: string }
export type SharedPart = "controls" | "sound" | "language" | "resourcepacks";
export interface GlobalSettings {
  launch: LaunchOverrides; theme: string; streamer_mode: boolean; default_account?: string;
  language: string; accent?: string; ui_scale: number; compact: boolean; font: string; first_run_done: boolean;
  backup_before_risky_launch: boolean; backup_after_exit: boolean; backup_every_days: number; backup_copy_every: number; backup_copy_dir?: string; download_limit_kbps: number; check_launcher_updates: boolean; check_mod_updates: boolean; update_java: boolean; watch_smoothness: boolean; traffic_saver: TrafficSaver; shared_options: SharedPart[]; trash_days: number; system_notifications: boolean; notification_sound: boolean; on_game_start: string; update_channel: string; show_presence: boolean;
}
export interface WorldBackup { world: string; file: string; size: number; created_at: number }
/** Строка различия: что, в первом профиле, во втором. */
export type DiffRow = [string, string, string];
export interface ProfileDiff { basics: DiffRow[]; only_a: string[]; only_b: string[]; versions: DiffRow[]; settings: DiffRow[]; options: DiffRow[] }
export interface WorldInfo {
  folder: string; name: string; version_name?: string; data_version?: number; game_mode: string; hardcore: boolean;
  last_played: number; size: number; backups: WorldBackup[];
}
/** Мир из хранилища другой сборки; `owner_name` пусто — ту сборку удалили. */
export interface ForeignWorld { owner_id: string; owner_name?: string | null; owner_loader?: string | null; older: boolean; world: WorldInfo }
/** Удалённая сборка в корзине; `key` — имя папки в корзине. */
export interface TrashEntry { key: string; id: string; name: string; game_version: string; loader: LoaderKind; deleted_at: number; size: number }
/** Сборка в истории; `alive` — есть сейчас, иначе удалена. */
export interface HistoryItem { id: string; name: string; game_version: string; loader: LoaderKind; entries: number; last_at: number; alive: boolean }
/** Что изменилось в записи истории по сравнению с предыдущей. */
export type HistoryChange =
  | { kind: "created"; files: number }
  | { kind: "added"; folder: string; title: string; version?: string | null }
  | { kind: "removed"; folder: string; title: string }
  | { kind: "updated"; folder: string; title: string; from?: string | null; to?: string | null }
  | { kind: "enabled"; title: string }
  | { kind: "disabled"; title: string }
  | { kind: "configs"; changed: number }
  | { kind: "game"; from: string; to: string }
  | { kind: "loader"; from: string; to: string }
  | { kind: "renamed"; from: string; to: string }
  | { kind: "settings" };
export interface HistoryCrash { title: string; count: number; fixed_at?: number | null }
export interface HistoryPoint { at: number; changes: HistoryChange[]; mods: number; crash?: HistoryCrash }
/** «12 ч 30 мин», «45 мин», «меньше минуты». */
export const playTime = (secs: number) => {
  const m = Math.floor(secs / 60), h = Math.floor(m / 60);
  return h ? t("{0} ч {1} мин", h, m % 60) : m ? t("{0} мин", m) : t("меньше минуты");
};
/** Статистика сборки (1.2.0): секунды игры, сессии, падения, миры [название, секунды]. */
export interface Stats { secs: number; sessions: number; crashes: number; first_at?: number | null; last_at?: number | null; worlds: [string, number][] }
/** Мир в общем хранилище; `owner_name` пусто — сборку удалили. */
export interface StoredWorld { owner_id: string; owner_name?: string | null; line?: string | null; world: WorldInfo }
export interface DeviceCode { device_code: string; user_code: string; verification_uri: string; expires_in: number; interval: number; message: string }

export type QuickPlay = { kind: "singleplayer" | "multiplayer" | "realms"; target: string };

export interface Progress { files_total: number; files_done: number; bytes_total: number; bytes_done: number; retries: number }
export interface ExitInfo { code?: number; duration_secs: number; killed: boolean; crashed: boolean; crash_report?: string; log_file: string; tail: string[]; analysis?: CrashAnalysis }
export type Stage = "metadata" | "libraries" | "assets" | "natives" | "java" | "loader";

export type LaunchEvent =
  | { type: "stage"; stage: Stage; label: string }
  | { type: "progress"; stage: Stage; progress: Progress }
  | { type: "account"; provider: string; name: string }
  | { type: "java"; label: string; reason: string }
  | { type: "warning"; message: string }
  | { type: "started"; pid?: number; command: string }
  | { type: "log"; line: string }
  | { type: "exited"; info: ExitInfo };

export const accountKey = (a: AccountRef) => `${a.provider}:${a.uuid}`;

export type TrafficSaver = "off" | "auto" | "on";
const lastLaunch = new Map<string, { quickPlay?: QuickPlay; fullVerify: boolean; safeMode: boolean }>();

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  listInstances: () => invoke<{ instances: Instance[]; broken: { dir: string; reason: string }[]; running: string[]; mods: Record<string, number> }>("list_instances"),
  createInstance: (name: string, gameVersion: string, loader: LoaderKind, loaderVersion?: string) =>
    invoke<Instance>("create_instance", { name, gameVersion, loader, loaderVersion: loaderVersion ?? null }),
  trashInstance: (id: string) => invoke<string>("trash_instance", { id }),
  trashList: () => invoke<TrashEntry[]>("trash_list"),
  trashRestore: (key: string) => invoke<Instance>("trash_restore", { key }),
  trashDelete: (key: string) => invoke<void>("trash_delete", { key }),
  historyItems: () => invoke<HistoryItem[]>("history_items"),
  historyTimeline: (id: string) => invoke<HistoryPoint[]>("history_timeline", { id }),
  historyRestore: (id: string, at: number) => invoke<{ instance: Instance; missing: string[] }>("history_restore", { id, at }),
  historyCompare: (id: string, a: number, b: number) => invoke<HistoryChange[]>("history_compare", { id, a, b }),
  historyWorldBackups: (id: string, at: number) => invoke<WorldBackup[]>("history_world_backups", { id, at }),
  historyRestoreWorlds: (from: string, to: string, files: string[]) => invoke<string[]>("history_restore_worlds", { from, to, files }),
  stats: (id: string) => invoke<Stats>("instance_stats", { id }),
  statsAll: () => invoke<{ id: string; name: string; stats: Stats }[]>("stats_all"),
  updateInstance: (id: string, patch: { name?: string; settings?: LaunchOverrides; authMode?: AuthMode; account?: string | null; meta?: ProfileMeta; hooks?: Hooks }) =>
    invoke<Instance>("update_instance", {
      id,
      name: patch.name ?? null,
      settings: patch.settings ?? null,
      authMode: patch.authMode ?? null,
      // "" — аккаунт по умолчанию, null — не менять.
      account: patch.account === undefined ? null : (patch.account ?? ""),
      meta: patch.meta ?? null,
      hooks: patch.hooks ?? null,
    }),
  cloneInstance: (id: string, name: string, parts: CloneParts) => invoke<Instance>("clone_instance", { id, name, parts }),
  javaUpdateCheck: () => invoke<{ major: number; from: string; to: string }[]>("java_update_check"),
  migratePlan: (id: string, gameVersion: string) => invoke<MigratePlan>("migrate_plan", { id, gameVersion }),
  migrateApply: (id: string, plan: MigratePlan, name: string, disable: string[], worlds: boolean) =>
    invoke<Instance>("migrate_apply", { id, plan, name, disable, worlds }),
  diskUsage: (id: string) => invoke<{ parts: { label: string; size: number }[]; total: number }>("disk_usage", { id }),
  copyBetween: (from: string, to: string, items: string[]) => invoke<void>("copy_between", { from, to, items }),
  moveGameDir: (id: string, target: string | null) => invoke<string>("move_game_dir", { id, target }),
  resources: (id: string, kind: ResKind, world?: string) => invoke<{ packs: PackInfo[]; game_format?: number; shader_loader: boolean; weak_gpu?: boolean; new_gl?: string[] }>("resources_list", { id, kind, world: world ?? null }),
  setResourcePacks: (id: string, enabled: string[]) => invoke<void>("resources_set_enabled", { id, enabled }),
  setShader: (id: string, shader: string | null) => invoke<void>("shader_set", { id, shader }),
  removeResource: (id: string, kind: ResKind, file: string, world?: string) => invoke<void>("resource_remove", { id, kind, file, world: world ?? null }),
  installResource: (id: string, project: string, kind: ResKind, world?: string, source: CatalogSource = "modrinth") => invoke<string>("resource_install", { id, project, kind, world: world ?? null, source }),
  servers: (id: string) => invoke<Server[]>("servers_list", { id }),
  saveServers: (id: string, servers: Server[]) => invoke<void>("servers_save", { id, servers }),
  serverTags: (id: string) => invoke<Record<string, string[]>>("server_tags", { id }),
  setServerTags: (id: string, ip: string, tags: string[]) => invoke<void>("server_set_tags", { id, ip, tags }),
  pingServer: (address: string) => invoke<ServerStatus>("server_ping", { address }),
  /** Что будет, если сделать папкой данных `path`. */
  dataDirCheck: (path: string) => invoke<DataDirCheck>("data_dir_check", { path }),
  /** Сменить папку данных; после этого лаунчер перезапускается. */
  dataDirChange: (target: string, mode: "move" | "empty" | "use_existing") => invoke<void>("data_dir_change", { target, mode }),
  firstRunInfo: () => invoke<{ data_dir: string; free_bytes?: number; javas: { path: string; major: number; version: string; arch: string }[] }>("first_run_info"),
  firstRunDone: (language: string) => invoke<void>("first_run_done", { language }),
  launcherCanSelfUpdate: () => invoke<boolean>("launcher_can_self_update"),
  launcherInstallUpdate: (tag: string) => invoke<void>("launcher_install_update", { tag }),
  launcherUpdate: () => invoke<LauncherRelease | null>("launcher_update"),
  pauseDownloads: (paused: boolean) => invoke<void>("downloads_pause", { paused }),
  memoryAdvice: (maxMb: number, packMb?: number) => invoke<string[]>("memory_advice", { maxMb, packMb: packMb ?? null }),
  launchSettings: (id: string) =>
    invoke<{ resolved: ResolvedLaunch; profile: LaunchOverrides; global: LaunchOverrides; total_memory_mb?: number; memory_range?: [number, number] | null }>("launch_settings", { id }),
  globalSettings: () => invoke<GlobalSettings>("global_settings"),
  globalSettingsDefault: () => invoke<GlobalSettings>("global_settings_default"),
  saveGlobalSettings: (settings: GlobalSettings) => invoke<void>("save_global_settings", { settings }),
  listVersions: (snapshots: boolean, old: boolean) =>
    invoke<{ versions: VersionEntry[]; latest_release: string; offline: boolean }>("list_versions", { snapshots, old }),
  versionInfo: (id: string) => invoke<{ java_major: number; java_reason: string }>("version_info", { id }),
  loaderVersions: (loader: LoaderKind, gameVersion: string) => invoke<LoaderVersion[]>("loader_versions", { loader, gameVersion }),
  launch: async (id: string, quickPlay?: QuickPlay, fullVerify = false, safeMode = false, allowMetered = false) => {
    // Правки во вкладках сборки сначала сохраняются, иначе игра пошла бы со старыми настройками.
    if (!(await flushUnsaved())) throw new Error(t("Настройки сборки не сохранились, запуск отменён"));
    lastLaunch.set(id, { quickPlay, fullVerify, safeMode });
    return invoke<void>("launch_instance", { id, quickPlay: quickPlay ?? null, fullVerify, safeMode, allowMetered });
  },
  /** Повторить последний запуск сборки, разрешив загрузку через мобильный интернет. */
  launchAllowingMetered: (id: string) => {
    const l = lastLaunch.get(id) ?? { fullVerify: false, safeMode: false };
    return api.launch(id, l.quickPlay, l.fullVerify, l.safeMode, true);
  },
  /** Экономит ли Axel' трафик прямо сейчас: мобильный интернет или режим «Всегда». */
  trafficSaving: () => invoke<boolean>("traffic_saving"),
  stop: (id: string) => invoke<boolean>("stop_instance", { id }),
  compareProfiles: (a: string, b: string) => invoke<ProfileDiff>("profiles_compare", { a, b }),
  previewCommand: (id: string) => invoke<string>("preview_command", { id }),
  openFolder: (id: string, sub?: string) => invoke<void>("open_instance_folder", { id, sub: sub ?? null }),
  readLog: (id: string) => invoke<string[]>("read_log_file", { id, file: null }),
  /** Лог конкретного запуска — по имени файла из истории. */
  readLogFile: (id: string, file: string) => invoke<string[]>("read_log_file", { id, file }),
  launchHistory: () => invoke<LaunchRun[]>("launch_history"),
  listAccounts: () => invoke<AccountRef[]>("list_accounts"),
  removeAccount: (key: string) => invoke<void>("remove_account", { key }),
  accountAvatar: (key: string) => invoke<string | null>("account_avatar", { key }),
  accountSkin: (key: string) => invoke<string | null>("account_skin", { key }),
  instanceCovers: () => invoke<Record<string, string>>("instance_covers"),
  instanceShots: (id: string) => invoke<string[]>("instance_shots", { id }),
  instanceShotPreview: (id: string, file: string) => invoke<string>("instance_shot_preview", { id, file }),
  instanceSetCoverFile: (id: string, path: string) => invoke<Instance>("instance_set_cover_file", { id, path }),
  newsMinecraft: () => invoke<NewsEntry[]>("news_minecraft"),
  newsMinecraftBody: (id: string) => invoke<NewsBody>("news_minecraft_body", { id }),
  newsAxel: () => invoke<string>("news_axel"),
  skinTextures: (key: string) => invoke<SkinTextures>("skin_textures", { key }),
  skinsLibrary: () => invoke<LibSkin[]>("skins_library"),
  skinAddFile: (path: string) => invoke<LibSkin>("skin_add_file", { path }),
  skinAddCurrent: (key: string) => invoke<LibSkin>("skin_add_current", { key }),
  skinUpdate: (id: string, name: string, slim: boolean) => invoke<LibSkin>("skin_update", { id, name, slim }),
  skinDelete: (id: string) => invoke<void>("skin_delete", { id }),
  skinSaveFile: (id: string, path: string) => invoke<void>("skin_save_file", { id, path }),
  skinApplyMicrosoft: (key: string, id: string) => invoke<SkinTextures>("skin_apply_microsoft", { key, id }),
  smoothnessGet: (id: string, at: number) => invoke<SmoothReport | null>("smoothness_get", { id, at }),
  memorySuggestion: (id: string) => invoke<number>("memory_suggestion", { id }),
  skinCapes: (key: string) => invoke<Cape[]>("skin_capes", { key }),
  skinSetCape: (key: string, id: string | null) => invoke<void>("skin_set_cape", { key, id }),
  themesList: () => invoke<Theme[]>("themes_list"),
  themeSave: (theme: Theme) => invoke<Theme>("theme_save", { theme }),
  themeDelete: (id: string) => invoke<void>("theme_delete", { id }),
  themeImport: (path: string) => invoke<Theme>("theme_import", { path }),
  themeExport: (id: string, path: string) => invoke<void>("theme_export", { id, path }),
  themeImage: (path: string, kind: "background" | "cursor") => invoke<string>("theme_image", { path, kind }),
  setDefaultAccount: (key: string) => invoke<void>("set_default_account", { key }),
  microsoftStart: () => invoke<DeviceCode>("microsoft_start"),
  microsoftFinish: (code: DeviceCode) => invoke<AccountRef>("microsoft_finish", { code }),
  elyLogin: () => invoke<AccountRef>("ely_login"),
  elyLoginPassword: (login: string, password: string, totp?: string) =>
    invoke<{ account?: AccountRef; need_totp: boolean }>("ely_login_password", { login, password, totp: totp ?? null }),
  cancelLogin: () => invoke<void>("cancel_login"),
  openLink: (url: string) => invoke<void>("open_link", { url }),
};

export function errText(e: unknown): string {
  return tc(typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
}

export const loaderName: Record<LoaderKind, string> = {
  vanilla: "Vanilla", fabric: "Fabric", quilt: "Quilt", neoforge: "NeoForge", forge: "Forge",
};

export const sourceName: Record<Source, string> = {
  profile: t("сборка"), pack: t("модпак"), global: t("глобально"), default: t("по умолчанию"),
};

export function relTime(unix: number): string {
  if (!unix) return "—";
  const d = new Date(unix * 1000);
  const now = new Date();
  const days = Math.floor((new Date(now.toDateString()).getTime() - new Date(d.toDateString()).getTime()) / 86_400_000);
  const hm = d.toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" });
  if (days === 0) return t("сегодня, {0}", hm);
  if (days === 1) return t("вчера, {0}", hm);
  if (days < 7) return t("{0} дн. назад", days);
  return d.toLocaleDateString("ru-RU", { day: "2-digit", month: "2-digit" });
}

export function duration(secs: number): string {
  if (secs < 60) return t("{0} с", secs);
  const m = Math.floor(secs / 60);
  if (m < 60) return t("{0} мин", m);
  return t("{0} ч {1} мин", Math.floor(m / 60), m % 60);
}

export function mb(bytes: number): string {
  return (bytes / 1_048_576).toFixed(1).replace(".", ",");
}

/** Статус сборки по последнему настоящему запуску (разбор игрока, п. 4). */
/** Сборка или папка, а не мод: .mrpack, .zip или путь без расширения. */
export const isPackPath = (p: string) => /\.(mrpack|zip)$/i.test(p) || !/\.[^/\\]+$/.test(p);

export function statusOf(i: Instance, phase?: "preparing" | "running" | "done" | "failed"): { text: string; cls: "ok" | "warn" | "err" | "" } {
  if (phase === "preparing") return { text: t("подготовка…"), cls: "warn" };
  if (phase === "running") return { text: t("игра запущена"), cls: "ok" };
  const l = i.last_launch;
  if (!l) return { text: t("ещё не запускался"), cls: "warn" };
  switch (l.outcome) {
    case "success": return { text: t("запуск успешен · {0}", relTime(l.at)), cls: "ok" };
    case "killed": return { text: t("остановлен · {0}", relTime(l.at)), cls: "" };
    case "crashed": return { text: t("упал · {0}", relTime(l.at)), cls: "err" };
    case "failed_to_start": return { text: t("не запустился · {0}", relTime(l.at)), cls: "err" };
  }
}

// ---------- Моды, каталог, снимки, импорт ----------

export type Side = "client" | "server" | "both" | "unknown";
export interface ModMeta { loader: string; id: string; name: string; version: string; side: Side; dependencies: { id: string; range: string; kind: string }[]; mixins: string[] }
export interface LockEntry { path: string; sha1: string; source: "modrinth" | "curseforge" | "import" | "manual"; project_id?: string; version_number?: string; title?: string; layer: "base" | "user"; pinned?: boolean }
export interface ModFile { file_name: string; rel_path: string; enabled: boolean; size: number; sha1: string; mods: ModMeta[]; read_error?: string; source?: LockEntry; world_content: boolean; icon?: string; russian?: "no_text" | "builtin" | "pack" | "missing" }
export interface AssistantStatus { installed: boolean; download_bytes: number; unsupported: boolean; model: string; tier: HardwareTier }
export interface AssistantMsg { role: "user" | "assistant"; content: string }
export type AssistantAction =
  | { kind: "set_mod_enabled"; file_name: string; enabled: boolean }
  | { kind: "remove_mod"; file_name: string }
  | { kind: "install_mod"; project: string }
  | { kind: "update_mod"; file_name: string }
  | { kind: "edit_config"; path: string; find: string; replace: string }
  | { kind: "set_memory"; max_mb: number }
  | { kind: "set_jvm_args"; args: string[] }
  | { kind: "reset_java" }
  | { kind: "datapack_file"; path: string; content: string };
export interface AssistantProposal { action: AssistantAction; title: string; reason: string }
export interface AssistantReply { text: string; proposals: AssistantProposal[] }

export const assistant = {
  status: () => invoke<AssistantStatus>("assistant_status"),
  /** Скачать помощника; прогресс — событие `assistant-download` [готово, всего]. */
  install: () => invoke<void>("assistant_install"),
  /** Отменить скачивание или ответ. */
  cancel: () => invoke<void>("assistant_cancel"),
  remove: () => invoke<void>("assistant_remove"),
  ask: (id: string, english: boolean, history: AssistantMsg[], question: string) =>
    invoke<AssistantReply>("assistant_ask", { id, english, history, question }),
  /** Применить предложение после «Да»; итог простыми словами. */
  apply: (id: string, proposal: AssistantProposal) => invoke<string>("assistant_apply", { id, proposal }),
};

export interface TranslatorStatus { installed: boolean; download_bytes: number; unsupported: boolean }
export interface TranslateReport { strings: number; translated: number; kept_english: number }
export type ModState = "ok" | "warning" | "blocked" | "disabled" | "unknown";
export type Fix = { kind: "install"; mod_id: string } | { kind: "disable"; file_name: string } | { kind: "keep_one"; file_names: string[] };
export interface Finding { severity: "blocking" | "warning"; title: string; detail: string; evidence: string; files: string[]; fixes: Fix[] }
export interface DoctorReport { findings: Finding[]; mods: { file_name: string; state: ModState; state_label: string; notes: string[] }[]; total: number; ok: number; warnings: number; blocked: number; can_launch: boolean }
export interface JournalEntry { at: number; action: string; what: string; reason: string; snapshot?: string }
export interface Change { kind: "add" | "update" | "remove"; title: string; file_name?: string; old_file?: string; old_version?: string; new_version?: string; reason: string; size: number; version?: { changelog?: string | null; [k: string]: unknown }; cf_file?: { id: number; mod_id: number; [k: string]: unknown } }
export interface Plan { changes: Change[]; notes: string[] }
export interface StuckMod { file_name: string; title: string }
/** Перенос на другую версию игры: что станет с модами. */
export interface MigratePlan { game_version: string; loader_version?: string | null; updates: Plan; same: string[]; missing: StuckMod[]; unknown: StuckMod[] }
export interface SnapshotInfo { id: string; reason: string; created_at: number; pinned: boolean; auto: boolean; mods: number; configs: number }
export interface SnapshotDiff { added: string[]; removed: string[]; changed: string[]; options: [string, string, string][] }
export interface SearchHit { project_id: string; slug: string; title: string; description: string; downloads: number; icon_url?: string; author: string; client_side: string; categories: string[] }
export type Channel = "auto" | "release" | "beta" | "alpha";
export type CatalogSource = "modrinth" | "curseforge";
export type DataDirCheck = { target: string; has_data: boolean; size: number; free?: number | null };
export type ProjectKind = "mod" | "resourcepack" | "shader" | "datapack";
export type CatalogSort = "relevance" | "downloads" | "newest" | "updated";
/** Нужен ли проект на стороне клиента или сервера; пусто — любой. */
export type CatalogSide = "" | "required" | "optional" | "unsupported";
export type CatalogFilters = { category?: string | null; sort?: CatalogSort; client?: string | null; server?: string | null };
export interface ImportResult { instance: Instance; manual: { project_id: number; file_id: number; url: string }[]; notes: string[] }
export type CrashAction = { kind: "disable_mod"; file_name: string } | { kind: "increase_memory" } | { kind: "update_drivers" } | { kind: "open_mod_doctor" } | { kind: "safe_launch" };
export interface CrashAnalysis { title: string; explanation: string; confidence: "high" | "medium" | "low"; confidence_label: string; evidence: string[]; suspects: string[]; actions: CrashAction[] }

export const mods = {
  view: (id: string) => invoke<{ files: ModFile[]; report: DoctorReport; journal: JournalEntry[] }>("mods_view", { id }),
  toggle: (id: string, file: string, enabled: boolean) => invoke<void>("mods_toggle", { id, file, enabled }),
  remove: (id: string, file: string) => invoke<SnapshotInfo>("mods_remove", { id, file }),
  pin: (id: string, file: string, pinned: boolean) => invoke<void>("mods_pin", { id, file, pinned }),
  cfChangelog: (modId: number, fileId: number) => invoke<string>("cf_changelog", { modId, fileId }),
  optifineFind: (id: string, sinceMs: number) => invoke<string | null>("optifine_find", { id, sinceMs }),
  /** Готовые русификаторы мода с Modrinth для версии игры профиля. */
  russifyFind: (id: string, name: string, modId: string) => invoke<SearchHit[]>("russify_find", { id, name, modId }),
  /** Скачан ли машинный переводчик и сколько осталось скачать. */
  translatorStatus: () => invoke<TranslatorStatus>("translator_status"),
  /** Скачать переводчик; прогресс — событие `translator-download` [готово, всего]. */
  translatorInstall: () => invoke<void>("translator_install"),
  translatorCancel: () => invoke<void>("translator_cancel"),
  /** Перевести мод машиной в ресурспак сборки; прогресс — событие `russify-progress`. */
  russifyTranslate: (id: string, fileName: string) => invoke<TranslateReport>("russify_translate", { id, fileName }),
  optifineAdd: (id: string, path: string) => invoke<{ edition: string; needs_optifabric: boolean }>("optifine_add", { id, path }),
  addFiles: (id: string, paths: string[]) => invoke<{ file_name: string; title: string; known: boolean }[]>("mods_add_files", { id, paths }),
  search: (id: string, query: string, kind: ProjectKind, offset = 0, filters: CatalogFilters = {}, source: CatalogSource = "modrinth") =>
    invoke<{ hits: SearchHit[]; total_hits: number }>("catalog_search", { id, query, kind, offset, filters, source }),
  /** Что из каталога уже стоит в профиле (моды, ресурспаки, шейдеры). */
  installed: (id: string, kind: ProjectKind) => invoke<SearchHit[]>("catalog_installed", { id, kind }),
  bisectStatus: (id: string) => invoke<Bisect | null>("bisect_status", { id }),
  bisectStep: (id: string, action: "start" | "answer" | "cancel", crashed?: boolean) =>
    invoke<{ kind: "next"; state: Bisect } | { kind: "found"; file: string } | null>("bisect_step", { id, action, crashed: crashed ?? null }),
  groups: (id: string) => invoke<{ names: string[]; groups: Record<string, string> }>("mods_groups", { id }),
  setGroup: (id: string, file: string, group: string | null) => invoke<void>("mods_set_group", { id, file, group }),
  toggleGroup: (id: string, group: string, enabled: boolean) => invoke<string[]>("mods_toggle_group", { id, group, enabled }),
  autoGroups: (id: string) => invoke<number>("mods_auto_groups", { id }),
  planFps: (id: string) => invoke<Plan>("mods_plan_fps", { id }),
  planInstall: (id: string, project: string, channel: Channel = "auto", source: CatalogSource = "modrinth") =>
    invoke<Plan>("mods_plan_install", { id, project, channel, source }),
  checkUpdates: (id: string) => invoke<Plan>("mods_check_updates", { id }),
  apply: (id: string, plan: Plan, reason: string) => invoke<SnapshotInfo>("mods_apply", { id, plan, reason }),
};

export interface MapDimension { id: string; regions: [number, number][] }
export interface MapMarker { kind: "player" | "spawn" | "death"; dim: string; x: number; y: number; z: number }
export interface MapInfo { dims: MapDimension[]; markers: MapMarker[]; atlas: [number, number] }

/** Карта мира: сетки приходят двоичными данными. */
export const worldMap = {
  open: (id: string, world: string) => invoke<MapInfo>("map_open", { id, world }),
  atlas: (id: string) => invoke<ArrayBuffer>("map_atlas", { id }),
  columns: (id: string, world: string, dim: string, x: number, z: number) => invoke<ArrayBuffer>("map_columns", { id, world, dim, x, z }),
  hires: (id: string, world: string, dim: string, x: number, z: number) => invoke<ArrayBuffer>("map_hires", { id, world, dim, x, z }),
  notes: (id: string, world: string) => invoke<WorldNotes>("world_notes", { id, world }),
  saveNotes: (id: string, world: string, notes: WorldNotes) => invoke<WorldNotes>("world_notes_save", { id, world, notes }),
};
export interface MapPoint { name: string; dim: string; x: number; y: number; z: number; color: string }
export interface WorldNotes { text: string; points: MapPoint[] }

export const snapshots = {
  list: (id: string) => invoke<SnapshotInfo[]>("snapshots_list", { id }),
  create: (id: string, reason: string) => invoke<SnapshotInfo>("snapshot_create", { id, reason }),
  diff: (id: string, snapshot: string) => invoke<SnapshotDiff>("snapshot_diff", { id, snapshot }),
  restore: (id: string, snapshot: string) => invoke<SnapshotInfo>("snapshot_restore", { id, snapshot }),
  pin: (id: string, snapshot: string, pinned: boolean) => invoke<void>("snapshot_pin", { id, snapshot, pinned }),
  worlds: (id: string) => invoke<WorldInfo[]>("worlds_list", { id }),
  /** Миры других сборок (и удалённых), которые подходят этой. */
  foreignWorlds: (id: string) => invoke<ForeignWorld[]>("worlds_foreign", { id }),
  adoptWorld: (id: string, from: string, world: string) => invoke<string>("world_adopt", { id, from, world }),
  /** Все миры всех сборок, в том числе удалённых (раздел «Миры»). */
  allWorlds: () => invoke<StoredWorld[]>("worlds_all"),
  backupWorld: (id: string, world: string) => invoke<WorldBackup>("world_backup", { id, world }),
  backupCopyPending: () => invoke<boolean>("backup_copy_pending"),
  backupCopyResolve: (copy: boolean) => invoke<void>("backup_copy_resolve", { copy }),
  restoreWorld: (id: string, file: string) => invoke<string>("world_restore", { id, file }),
};

/** Мир по коду (1.1.2): что получатель видит до «Принять». */
export interface WorldOffer { folder: string; name: string; version_name?: string | null; data_version?: number | null; size: number; sha256: string }
export interface SharedWorld { id: string; folder: string; code: string; offer: WorldOffer }
export const worldShare = {
  start: (id: string, folder: string) => invoke<SharedWorld>("world_share_start", { id, folder }),
  stop: (id: string, folder: string) => invoke<void>("world_share_stop", { id, folder }),
  list: () => invoke<SharedWorld[]>("world_shares"),
  peek: (code: string) => invoke<WorldOffer>("world_peek", { code }),
  receive: (id: string, code: string, label: string) => invoke<string>("world_receive", { id, code, label }),
};

export type OtherLauncher = "prism" | "curseforge" | "atlauncher" | "technic" | "ftb";
export interface ImportSources { found: { path: string; launcher: OtherLauncher; name: string }[]; official?: string }
export interface PackPreview { name: string; version: string; game: string; loader: string; optional: string[]; mods: string[]; size: number; free?: number | null; memory_mb: number; memory_set?: number | null }
export const importer = {
  sources: () => invoke<ImportSources>("import_sources"),
  path: (path: string, skipOptional: string[] = [], projectId?: string, versionId?: string) =>
    invoke<ImportResult>("import_path", { path, skipOptional, projectId: projectId ?? null, versionId: versionId ?? null }),
  searchPacks: (query: string, offset = 0, filters: CatalogFilters = {}) => invoke<{ hits: SearchHit[]; total_hits: number }>("modpack_search", { query, offset, filters }),
  download: (projectId: string, versionId?: string, channel?: Channel) =>
    invoke<PackVersion>("pack_download", { projectId, versionId: versionId ?? null, channel: channel ?? null }),
  check: (id: string) => invoke<PackVersion | null>("pack_check", { id }),
  settings: (id: string, channel: Channel, pinned: boolean) => invoke<Instance>("pack_settings", { id, channel, pinned }),
  preview: (path: string) => invoke<PackPreview>("mrpack_preview", { path }),
  gallery: (projectId: string) => invoke<string[]>("catalog_gallery", { projectId }),
  updatePlan: (id: string, path: string) => invoke<PackUpdatePlan>("pack_update_plan", { id, path }),
  /** .mrpack или .zip CurseForge — по расширению пути. */
  exportPack: (id: string, path: string, name: string, version: string) =>
    invoke<{ linked: number; bundled: string[]; report_path: string }>("export_pack", { id, path, name, version }),
  updateApply: (id: string, path: string, skipOptional: string[], versionId?: string) =>
    invoke<SnapshotInfo>("pack_update_apply", { id, path, skipOptional, versionId: versionId ?? null }),
  link: (path: string, name: string, gameVersion: string, loader: LoaderKind) => invoke<ImportResult>("link_minecraft", { path, name, gameVersion, loader }),
};

export const sizeText = (b: number) =>
  b >= 10 * 1_073_741_824 ? t("{0} ГБ", Math.round(b / 1_073_741_824))
  : b >= 1_073_741_824 ? t("{0} ГБ", (b / 1_073_741_824).toFixed(1).replace(".", ","))
  : b > 1_048_576 ? t("{0} МБ", mb(b)) : t("{0} КБ", Math.max(1, Math.round(b / 1024)));

/** Своя тема лаунчера: один файл, им можно поделиться. */
export interface Theme {
  format?: number;
  id: string;
  name: string;
  author?: string;
  base: "dark" | "light";
  colors: { bg: string; panel: string; text: string; accent: string };
  background?: { image: string; dim: number; blur: number };
  cursor: string;
  radius: "sharp" | "normal" | "round";
}

/** Скин и плащ аккаунта (data URL); скина нет — Steve или Alex. */
export interface SkinTextures { skin?: string | null; slim: boolean; cape?: string | null }
/** Скин из библиотеки лаунчера. */
export interface LibSkin { id: string; name: string; slim: boolean; added: number; image: string }
/** Плащ аккаунта Microsoft. */
export interface Cape { id: string; name: string; active: boolean; image?: string | null }

/** Выпуск или снапшот Minecraft. */
export interface NewsEntry { id: string; title: string; version: string; kind: "release" | "snapshot"; date: string; short: string }
export interface NewsBody { text: string; image?: string | null }
