// Предпросмотр интерфейса в обычном браузере (только для разработки и визуальной проверки):
// IPC Tauri подменяется через официальный @tauri-apps/api/mocks тестовыми данными.
// Файл не входит в сборку приложения (vite build собирает только index.html).
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import React from "react";
import ReactDOM from "react-dom/client";
import type { Instance } from "./api";
import App from "./App";
import "./fonts";
import "./styles.css";
import { startGamepad } from "./gamepad";
// Кадр «из игры» для превью: небо и трава.

/** Простой скин 64×64 для превью: кожа, рубашка, штаны, глаза. */
function SKIN(shirt: string, pants: string, hair = "#3b2a1a", slim = false): string {
  const c = document.createElement("canvas");
  c.width = 64; c.height = 64;
  const g = c.getContext("2d")!;
  const r = (x: number, y: number, w: number, h: number, col: string) => { g.fillStyle = col; g.fillRect(x, y, w, h); };
  r(0, 0, 32, 16, "#c69c6d"); r(8, 0, 8, 8, hair); r(0, 8, 32, 2, hair); r(24, 8, 8, 6, hair);
  r(9, 12, 2, 1, "#ffffff"); r(10, 12, 1, 1, "#3b5bd6"); r(13, 12, 2, 1, "#ffffff"); r(13, 12, 1, 1, "#3b5bd6"); r(11, 14, 2, 1, "#8a5a3c");
  r(16, 16, 24, 16, shirt); r(40, 16, 16, 16, "#c69c6d"); r(40, 20, 16, 4, shirt); r(0, 16, 16, 16, pants); r(0, 28, 16, 4, "#555");
  r(16, 48, 16, 16, pants); r(16, 60, 16, 4, "#555"); r(32, 48, 16, 16, "#c69c6d"); r(32, 52, 16, 4, shirt);
  if (slim) { g.clearRect(54, 16, 2, 16); g.clearRect(46, 48, 2, 16); }
  return c.toDataURL("image/png");
}
function CAPE(col: string): string {
  const c = document.createElement("canvas");
  c.width = 64; c.height = 32;
  const g = c.getContext("2d")!;
  g.fillStyle = col; g.fillRect(0, 0, 22, 17);
  g.fillStyle = "#ffffff"; g.fillRect(4, 5, 4, 4);
  return c.toDataURL("image/png");
}
let SKINS: { id: string; name: string; slim: boolean; added: number; image: string }[] | null = null;
const skins = () => (SKINS ??= [
  { id: "s1", name: "Рыцарь", slim: false, added: 3, image: SKIN("#4a6fa5", "#2d3a55", "#222") },
  { id: "s2", name: "Лесничая", slim: true, added: 2, image: SKIN("#3e7b3a", "#5a4630", "#a0522d", true) },
  { id: "s3", name: "Повар", slim: false, added: 1, image: SKIN("#eeeeee", "#333333", "#f0d070") },
]);
const SHOT = (sky: string, grass: string) => "data:image/svg+xml," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><rect width="160" height="90" fill="${sky}"/><circle cx="125" cy="22" r="10" fill="#fff8d0"/><path d="M0 62 L40 48 L80 58 L120 44 L160 54 V90 H0Z" fill="${grass}"/></svg>`);


const now = Math.floor(Date.now() / 1000);
const instances: Instance[] = [
  { id: "tech", name: "Технология+", game_version: "26.3", loader: "fabric", loader_version: "0.19.5", created_at: now - 864000, favorite: true, group: "С друзьями", color: "#3b7dd8", auth_mode: "microsoft", settings: { max_memory_mb: 6144 }, pack_settings: {}, last_launch: { at: now - 86400, outcome: "success", duration_secs: 8040 }, shared_from: { room: "K7M2QX4WBN8T", host_id: "tech" } },
  { id: "shaders", name: "Шейдеры", game_version: "1.21.11", loader: "quilt", loader_version: "0.29.2", created_at: now - 864000, auth_mode: "microsoft", settings: {}, pack_settings: {}, last_launch: { at: now - 3600, outcome: "crashed", exit_code: -1, duration_secs: 31, message: "игра завершилась с кодом -1" } },
  { id: "vanilla", name: "Ванилла 26.3", game_version: "26.3", loader: "vanilla", created_at: now - 864000, auth_mode: "microsoft", settings: {}, pack_settings: {} },
  { id: "old", name: "Хардкор 1.16.5", game_version: "1.16.5", loader: "vanilla", created_at: now - 864000, auth_mode: "microsoft", settings: {}, pack_settings: {}, last_launch: { at: now - 3 * 86400, outcome: "failed_to_start", duration_secs: 0, message: "Нет аккаунта Microsoft. Войдите на экране «Аккаунты»" } },
];

const params = new URLSearchParams(location.search);
// ?shot — снимок для README: без тура знакомства.
if (params.has("shot")) { try { localStorage.setItem("axel.tourDone", "1"); } catch { /* без хранилища */ } }
// ?click=Моды,Каталог — для снимков: по очереди нажать элементы с такой подписью (текст или aria-label).
const clicks = params.get("click")?.split(",").filter(Boolean) ?? [];
if (clicks.length) {
  const find = (label: string) => [...document.querySelectorAll<HTMLElement>("button, [role=tab], a, [role=button]")]
    .find((e) => e.getClientRects().length && (e.textContent?.trim().startsWith(label) || e.getAttribute("aria-label") === label));
  (async () => {
    await new Promise((r) => setTimeout(r, 1500));
    for (const c of clicks) { find(decodeURIComponent(c))?.click(); await new Promise((r) => setTimeout(r, 900)); }
  })();
}
const withAccount = params.get("account") !== "none";

// Миры, которыми «делятся» в предпросмотре.
let shared: { id: unknown; folder: unknown; code: string; offer: object }[] = [];
const FIX = "/node_modules/axel-map-fixture";
let notes = { text: "Дом у реки, шахта на севере.", points: [{ name: "Шахта", dim: "minecraft:overworld", x: 60, y: 70, z: -40, color: "#f2bd4e" }] };

mockIPC((cmd, args) => {
  const a = args as Record<string, unknown>;
  switch (cmd) {
    case "app_info": return { curseforge: true, version: "1.0.0", dev_launch: params.has("dev"), data_dir: "/Users/player/.axel", microsoft_configured: params.has("ms"), os: "macos" };
    case "list_instances": return { instances, broken: [], running: [], mods: { tech: 87, shaders: 44 } };
    case "update_instance": return { ...instances.find((i) => i.id === a.id)!, ...((a.meta as object) ?? {}) };
    case "resources_list": if (a.kind === "datapack") return { game_format: 61, shader_loader: true, packs: [{ file_name: "Towers.zip", description: "Башни в мире", size: 340_000, is_dir: false, enabled: false, formats: [61, 61], compatible: true }] };
      return a.kind === "resourcepack"
      ? { game_format: 75, shader_loader: true, packs: [
        { file_name: "Faithful 32x.zip", description: "Те же текстуры, в два раза чётче", size: 9_400_000, is_dir: false, enabled: true, formats: [75, 75], compatible: true },
        { file_name: "Fresh Animations.zip", description: "Живые анимации мобов", size: 2_100_000, is_dir: false, enabled: true, formats: [70, 75], compatible: true },
        { file_name: "Old Pack.zip", description: "Для 1.20", size: 800_000, is_dir: false, enabled: false, formats: [15, 15], compatible: false },
      ] }
      : { shader_loader: true, weak_gpu: params.has("weak"), new_gl: ["BSL.zip"], packs: [
        { file_name: "ComplementaryReimagined.zip", description: "", size: 1_200_000, is_dir: false, enabled: true },
        { file_name: "BSL.zip", description: "", size: 900_000, is_dir: false, enabled: false },
      ] };
    case "mods_groups": return { names: ["Оптимизация", "Визуал", "Удобство", "Серверные", "Разработка"], groups: { "sodium.jar": "Оптимизация", "iris.jar": "Визуал", "indium.jar": "Визуал" } };
    case "configs_list": return [{ path: "config/iris.properties", size: 120, user_edited: false }, { path: "config/sodium-options.json", size: 840, user_edited: true }, { path: "options.txt", size: 4200, user_edited: false }];
    case "configs_search": return [{ path: "config/iris.properties", line: 2, text: "shaderPack=BSL.zip" }];
    case "config_read": return "{\n  \"quality\": {\n    \"weather_quality\": \"FAST\"\n  }\n}\n";
    case "config_history": return [{ at: Date.now() - 3600_000, size: 830 }];
    case "config_preview": return { diff: [{ kind: "=", text: "{" }, { kind: "-", text: "  \"fps\": 60" }, { kind: "+", text: "  \"fps\": 144" }, { kind: "=", text: "}" }] };
    case "memory_advice": return Number(a.maxMb) > 12_000 ? ["Отдано 14 из 16 ГБ памяти компьютера — системе и браузеру может не хватить, игра начнёт тормозить"] : [];
    case "graphics_suggest": return { tier: "medium", gpu: "Apple M4", memory_mb: 16384, changes: { renderDistance: "12", entityShadows: "true" } };
    case "options_view": return {
      entries: [["version", "4671"], ["renderDistance", "12"], ["simulationDistance", "8"], ["maxFps", "120"], ["fov", "0.25"], ["gamma", "0.5"], ["guiScale", "0"], ["enableVsync", "true"], ["fullscreen", "false"],
        ["soundCategory_master", "1.0"], ["soundCategory_music", "0.3"], ["key_key.jump", "key.keyboard.space"], ["key_key.drop", "key.keyboard.q"], ["key_key.sprint", "key.keyboard.q"], ["key_key.attack", "key.mouse.left"]],
      conflicts: [{ key: "key.keyboard.q", actions: ["key.drop", "key.sprint"] }],
      presets: [{ name: "Слабый ноутбук", category: "graphics", count: 6 }],
    };
    case "files_saved": return 734_003_200;
    case "storage_overview": return [{ label: "Профили (миры, моды, настройки)", size: 6_200_000_000, cleanable: false }, { label: "Библиотеки и ресурсы игры (общие для профилей)", size: 1_900_000_000, cleanable: false }, { label: "Временные файлы и кеш", size: 240_000_000, cleanable: true }];
    case "cache_clean": return 240_000_000;
    case "crash_reports": return [{ file: "crash-2026-10-21_09.30.00-client.txt", when: "2026-10-21 09:30:00", size: 18_000, description: "Rendering overlay" }];
    case "support_report_preview": return [{ name: "summary.txt", content: "Отчёт поддержки Axel'\n\nAxel': 1.0.0\nВерсия игры: 26.3" }, { name: "mods.txt", content: "[вкл] Sodium 0.8.14 (sodium.jar)" }];
    case "first_run_info": return { data_dir: "/Users/player/.axel", free_bytes: 84_000_000_000, javas: [{ path: "/usr/bin/java", major: 21, version: "21.0.4", arch: "aarch64" }] };
    case "first_run_done": return null;
    case "account_skin": return null;
    case "instance_covers": return localStorage.getItem("axel.preview.cover") === "off" ? {} : { tech: SHOT("#6aa7e8", "#4f8a3b"), shaders: SHOT("#f0a35c", "#3d5a2a") };
    case "instance_shots": return ["2026-12-07_20.11.03.png", "2026-12-06_18.40.12.png", "2026-12-01_09.02.55.png"];
    case "instance_shot_preview": return SHOT(["#6aa7e8", "#f0a35c", "#9b7fe0"][String(a.file).charCodeAt(9) % 3], "#4f8a3b");
    case "plugin:dialog|open": return "/preview/picked.png";
    case "plugin:dialog|save": return "/preview/out.axeltheme";
    case "theme_export": case "theme_import": return a.path ? JSON.parse(localStorage.getItem("axel.preview.themes") ?? "[]")[0] ?? null : null;
    case "news_minecraft": return [
      { id: "26-4-release-candidate-1", title: "Minecraft 26.4 Release Candidate 1", version: "26.4-rc-1", kind: "snapshot", date: "2026-12-03T12:29:10.000Z", short: "Today we're shipping the first release candidate for 26.4, the Deep Freeze game drop! We've fixed a few more bugs.\nHappy mining!" },
      { id: "26-3", title: "Minecraft Java Edition 26.3", version: "26.3", kind: "release", date: "2026-10-14T09:00:00.000Z", short: "The Copper Age game drop is here: copper golems, copper chests and new decorations." },
      { id: "26-3-snapshot-6", title: "Minecraft 26.3 Snapshot 6", version: "26.3-snapshot-6", kind: "snapshot", date: "2026-09-24T14:00:00.000Z", short: "More fixes and tweaks to copper golems." },
    ];
    case "news_minecraft_body": return { text: "Today we're shipping the first release candidate for 26.4, the Deep Freeze game drop!\n\nHappy mining!\n\nTechnical Changes\n• The Data Pack version is now 129.0\n\nFixed bugs in 26.4 Release Candidate 1\n• MC-313660 - Breaking a straw bed now plays the right sound\n• MC-313701 - The server becomes unresponsive when dispensers shoot projectiles with very high power", image: SHOT("#9fd3f0", "#e8f4ff") };
    case "news_axel": return "# Что нового в Axel'\n\n## 1.3.6-d (07.12.2026)\n\n### Изменено\n\n- **Помощник Mod Doctor понимает названия предметов.** Он берёт настоящие названия из файлов игры.\n- **Понятные карточки крафта.** Например «Крафт: 1 × Земля → 4 × Палка».\n\n## 1.3.5-d (07.12.2026)\n\n### Добавлено\n\n- **Помощник Mod Doctor.** На подвкладке `Моды → Помощник` можно спросить обычными словами.\n";
    case "skin_textures": return { skin: SKIN("#b8433a", "#3a4a8a"), slim: false, cape: String(a.key).startsWith("ely") ? CAPE("#6a3fb5") : null };
    case "skins_library": return skins();
    case "skin_add_file": case "skin_add_current": { const s = { id: `s${Date.now()}`, name: "Новый скин", slim: false, added: Date.now(), image: SKIN("#d08a2a", "#444") }; skins().unshift(s); return s; }
    case "skin_update": { const s = skins().find((x) => x.id === a.id)!; s.name = String(a.name); s.slim = Boolean(a.slim); return { ...s }; }
    case "skin_delete": SKINS = skins().filter((x) => x.id !== a.id); return null;
    case "skin_save_file": case "skin_set_cape": case "open_link": return null;
    case "skin_apply_microsoft": return { skin: skins().find((x) => x.id === a.id)!.image, slim: skins().find((x) => x.id === a.id)!.slim, cape: null };
    case "skin_capes": return [{ id: "c1", name: "Migrator", active: true, image: CAPE("#3a8a5a") }, { id: "c2", name: "Vanilla", active: false, image: CAPE("#c0a040") }];
    case "themes_list": return JSON.parse(localStorage.getItem("axel.preview.themes") ?? "[]");
    case "theme_save": {
      const list = JSON.parse(localStorage.getItem("axel.preview.themes") ?? "[]");
      const th = { ...(a.theme as object), id: (a.theme as { id: string }).id || `t${Date.now()}` } as { id: string };
      localStorage.setItem("axel.preview.themes", JSON.stringify([...list.filter((x: { id: string }) => x.id !== th.id), th]));
      return th;
    }
    case "theme_delete": localStorage.setItem("axel.preview.themes", JSON.stringify(JSON.parse(localStorage.getItem("axel.preview.themes") ?? "[]").filter((x: { id: string }) => x.id !== a.id))); return null;
    case "theme_image": return a.kind === "cursor" ? "data:image/svg+xml;base64," + btoa('<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="8" cy="8" r="7" fill="#ff5a36" stroke="#000"/></svg>') : SHOT("#6aa7e8", "#4f8a3b");
    case "instance_set_cover_file": return { ...instances.find((i) => i.id === a.id)!, cover: "custom" };
    case "profiles_compare": return { basics: [["Minecraft", "26.3", "1.21.11"], ["Загрузчик", "Fabric 0.19.5", "Quilt 0.29.2"]], only_a: ["Fabric API 0.120.0"], only_b: ["Iris Shaders 1.10.8"], versions: [["Sodium", "0.8.14", "0.7.2"]], settings: [["max_memory_mb", "6144", "4096"]], options: [["fov", "70", "90"]] };
    case "preview_command": return "java -Xms6144M -Xmx6144M -XX:+UseG1GC -cp …87 модов, библиотеки… net.fabricmc.loader.impl.launch.knot.KnotClient --username Steve_Builder --accessToken ‹скрыт›";
    case "servers_list": return [{ name: "Сервер с друзьями", ip: "mc.example.org" }, { name: "Локальный", ip: "127.0.0.1:25566" }];
    case "server_ping": return a.address === "mc.example.org"
      ? { version: "Paper 26.3", protocol: 800, online: 7, max: 50, motd: "Добро пожаловать!\nВыживание с друзьями", latency_ms: 38 }
      : Promise.reject("Сервер не ответил: Connection refused");
    case "servers_save": return null;
    case "room_create": case "room_new_code": return "K7M2QX4WBN8T";
    case "room_last_code": return null;
    case "room_offer": return { name: "Технология+", game_version: "26.3", loader: "fabric", loader_version: "0.19.5", mods: 87, resourcepacks: 3, shaders: 1, size: 1_480_000_000,
      groups: [{ group: "config", files: 214, size: 3_100_000 }, { group: "servers", files: 1, size: 900 }, { group: "scripts", files: 12, size: 64_000 }] };
    case "room_copy": return { instance: instances[0], missing: [], blocked: [] };
    case "room_join": return String(a.code).toUpperCase().replace(/-/g, "");
    case "room_changes": return instances.find((i) => i.id === a.instance)?.shared_from?.room === a.code ? { added: 3, removed: 1, order: true } : null;
    case "friends_info": return { uid: "K7M2QX4WBN8TR3D", book: {
      friends: [{ key: "k1", uid: "A1B2CD3EFG4HJ5K", nick: "Lena_Craft", at: 1764900000 }, { key: "k2", uid: "Z9Y8XW7VU6TS5RQ", nick: "Bobr", at: 1764800000 }],
      incoming: [{ key: "k3", uid: "QWERT2YUP3ASDFG", nick: "Steve_42", at: 1765000000 }],
      outgoing: [{ key: "k4", uid: "MNBVC2XZLK3JHGF", nick: "Alex", at: 1765000000 }],
      recent: [{ key: "k5", uid: "PLMKO2NJIB3HUVG", nick: "Notch_fan", at: 1764990000 }, { key: "k1", uid: "A1B2CD3EFG4HJ5K", nick: "Lena_Craft", at: 1764900000 }] } };
    case "friends_statuses": return [
      { key: "k1", online: true, playing: "Техно 1.21", server: "mc.example.org", known_server: "Наш сервер" },
      { key: "k2", online: false, playing: null, server: null, known_server: null }];
    case "friends_add": return { key: "k9", uid: "QQQQQ2WWWW3EEEE", nick: "Friend", at: 0 };
    case "friends_accept": case "friends_decline": case "friends_remove": case "friends_invite": return null;
    case "world_shares": return shared;
    case "backup_copy_pending": return false;
    case "world_notes": return notes;
    case "world_notes_save": notes = a.notes as typeof notes; return notes;
    // Карта: настоящие сетки, если их выгрузил тест ядра dump_for_preview, иначе пусто.
    case "map_open": return fetch(`${FIX}/info.json`).then((r) => r.json()).catch(() => ({ dims: [], markers: [], atlas: [16, 16] }));
    case "map_atlas": return fetch(`${FIX}/atlas.png`).then((r) => r.arrayBuffer());
    case "map_columns": return fetch(`${FIX}/c.${String(a.dim).replace(":", "_")}.${a.x}.${a.z}.bin`).then((r) => r.ok ? r.arrayBuffer() : Promise.reject(new Error("нет")));
    case "map_hires": return fetch(`${FIX}/h.${String(a.dim).replace(":", "_")}.${a.x}.${a.z}.bin`).then((r) => r.ok ? r.arrayBuffer() : new Uint32Array([0x31485841, 0, 0]).buffer);
    case "backup_copy_resolve": return null;
    case "world_share_start": { const s = { id: a.id, folder: a.folder, code: "K7M2QX4WBN8T", offer: { folder: a.folder, name: "Новый мир", version_name: "1.21.1", size: 48_000_000, sha256: "a".repeat(64) } }; shared = [...shared, s]; return s; }
    case "world_share_stop": shared = shared.filter((s) => s.folder !== a.folder); return null;
    case "world_peek": return { folder: "Остров", name: "Остров с другом", version_name: "1.20.1", size: 182_000_000, sha256: "b".repeat(64) };
    case "world_receive": return new Promise((r) => setTimeout(() => r("Остров"), 800));
    case "room_meet": return { key: "k5", uid: "PLMKO2NJIB3HUVG", nick: "Notch_fan", at: 0 };
    case "room_diagnose": return new Promise((ok) => setTimeout(() => ok({ lan: ["192.168.1.34"], vpn: ["utun4"], port: true, catalog: true, relay: false, windows: false }), 600));
    case "room_update": return { instance: instances[0], missing: [], blocked: [] };
    case "room_leave": return null;
    case "server_tags": return { "mc.example.org": ["друзья", "выживание"] };
    case "server_set_tags": return null;
    case "disk_usage": return { total: 1_480_000_000, parts: [{ label: "Миры", size: 820_000_000 }, { label: "Моды", size: 410_000_000 }, { label: "Ресурспаки и шейдеры", size: 160_000_000 }, { label: "Снимки модов", size: 70_000_000 }, { label: "Скриншоты", size: 20_000_000 }] };
    case "list_accounts": return withAccount ? [{ provider: "microsoft", uuid: "0123", name: "Steve_Builder", owns_java_edition: true, checked_at: now }, ...(params.has("ely") ? [{ provider: "elyby", uuid: "0456", name: "Alex_Ely", owns_java_edition: false, checked_at: now }] : [])] : [];
    case "global_settings": return { launch: {}, theme: params.get("theme") ?? "dark", streamer_mode: false, language: params.get("lang") ?? "ru", ui_scale: 100, compact: false, font: "system", first_run_done: !params.has("firstrun"), backup_before_risky_launch: true, backup_after_exit: false, backup_every_days: 0, backup_copy_every: 1, download_limit_kbps: 2048, check_launcher_updates: true, check_mod_updates: true, update_java: true, watch_smoothness: true, traffic_saver: "auto", shared_options: ["controls", "sound"], trash_days: 30, system_notifications: true, notification_sound: true, on_game_start: "ask", update_channel: "stable", show_presence: true };
    case "global_settings_default": return { launch: {}, theme: "dark", streamer_mode: false, language: "ru", ui_scale: 100, compact: false, font: "system", first_run_done: false, backup_before_risky_launch: true, backup_after_exit: false, backup_every_days: 0, backup_copy_every: 1, download_limit_kbps: 0, check_launcher_updates: true, check_mod_updates: true, update_java: true, watch_smoothness: true, traffic_saver: "auto", shared_options: ["controls", "sound"], trash_days: 30, system_notifications: true, notification_sound: true, on_game_start: "ask", update_channel: "stable", show_presence: true };
    case "save_global_settings": return null;
    case "launch_settings": {
      const i = instances.find((x) => x.id === a.id)!;
      return {
        resolved: {
          max_memory_mb: { value: i.settings.max_memory_mb ?? 4096, source: i.settings.max_memory_mb ? "profile" : "default" },
          min_memory_mb: { value: i.settings.max_memory_mb ?? 4096, source: "default" },
          java_path: { value: null, source: "default" }, jvm_args: { value: [], source: "default" }, resolution: { value: null, source: "default" },
        },
        profile: i.settings, global: {}, total_memory_mb: 16384, memory_range: [2048, 12288],
      };
    }
    case "java_update_check": return [];
    case "russify_find": return params.has("noru") ? [] : [
      { project_id: "ru1", slug: "dh-ru", title: "Distant Horizons: русский перевод", description: "Полный перевод меню и настроек Distant Horizons", downloads: 12400, author: "levixx", client_side: "required", categories: [] },
      { project_id: "ru2", slug: "rtf", title: "Russian Translations and Fixes", description: "Russian translations for mods, including Distant Horizons", downloads: 49027, author: "rtf", client_side: "required", categories: [] },
    ];
    case "assistant_status": return { installed: localStorage.getItem("axel.preview.asst") === "1", download_bytes: 2_740_937_888, unsupported: false, model: "Qwen3.5-4B-Q4_K_M", tier: "medium" };
    case "assistant_install": return new Promise((r) => setTimeout(() => { localStorage.setItem("axel.preview.asst", "1"); r(null); }, 1500));
    case "assistant_cancel": case "assistant_remove": return null;
    case "assistant_ask": return new Promise((r) => setTimeout(() => r({
      text: "Судя по отчёту о падении, игру роняет мод Iris: он не дружит с OptiFine, а в сборке стоят оба. Достаточно выключить один из них. Я бы оставил Iris, он новее и работает с Sodium.",
      proposals: [{ action: { kind: "set_mod_enabled", file_name: "OptiFine_1.21.1_HD_U_J1.jar", enabled: false }, title: "Выключить мод OptiFine_1.21.1_HD_U_J1.jar", reason: "Конфликтует с Iris, из-за этого игра падает при входе в мир." }],
    }), 1200));
    case "assistant_apply": return new Promise((r) => setTimeout(() => r("Выключить мод OptiFine_1.21.1_HD_U_J1.jar"), 600));
    case "translator_status": return { installed: false, download_bytes: 968_222_560, unsupported: false };
    case "translator_install": return new Promise((r) => setTimeout(() => r(null), 1500));
    case "translator_cancel": return null;
    case "russify_translate": return new Promise((r) => setTimeout(() => r({ strings: 489, translated: 472, kept_english: 9 }), 1500));
    case "optifine_find": return "/Users/player/Downloads/OptiFine_26.3_HD_U_J7.jar";
    case "optifine_add": return { edition: "HD U J7", needs_optifabric: true };
    case "traffic_saving": return params.has("metered");
    case "migrate_plan": return { game_version: a.gameVersion, loader_version: "0.19.5",
      updates: { changes: [{ kind: "update", title: "Sodium", old_version: "0.6.13", new_version: "0.8.14", reason: "версия для новой игры", size: 1 }, { kind: "update", title: "Lithium", old_version: "0.15.1", new_version: "0.18.0", reason: "версия для новой игры", size: 1 }], notes: ["Выключенные моды перенесутся как есть, выключенными: 1"] },
      same: ["Mod Menu", "Cloth Config"], missing: [{ file_name: "indium.jar", title: "Indium" }], unknown: [{ file_name: "my-tweaks.jar", title: "My Tweaks" }] };
    case "migrate_apply": return { ...instances[0], id: "mig", name: a.name, game_version: (a.plan as { game_version: string }).game_version };
    case "list_versions": return { versions: [{ id: "26.4-snapshot-2", type: "snapshot", releaseTime: "2026-11-12T10:00:00+00:00" }, { id: "26.3", type: "release", releaseTime: "2026-10-14T10:00:00+00:00" }, { id: "26.2", type: "release", releaseTime: "2026-07-01T10:00:00+00:00" }, { id: "1.21.11", type: "release", releaseTime: "2025-12-09T10:00:00+00:00" }, { id: "b1.7.3", type: "old_beta", releaseTime: "2011-07-08T10:00:00+00:00" }], latest_release: "26.3", offline: false };
    case "memory_suggestion": return 8192;
    case "smoothness_get": {
      const secs = 8040, n = 600;
      const points = Array.from({ length: n }, (_, i) => {
        const tt = Math.round((i / n) * secs);
        const dip = i === 212 || i === 390 || i === 391 ? 14 : 0;
        return { t: tt, fps: dip || Math.round(118 + 14 * Math.sin(i / 17) + (i % 7)), heap: Math.round(2400 + 1500 * ((i * 37) % 100) / 100 + (i > 380 && i < 395 ? 900 : 0)), ram: 5000 + (i % 40) * 5, cpu: 140 + (i % 9) * 6 };
      });
      return { at: 0, secs, points, fps_avg: 121, fps_low: 41, heap_max_mb: 4096, heap_peak_mb: 3980, ram_peak_mb: 5222,
        stutters: [{ t: 2848, fps: 14, cause: "gc" }, { t: 5226, fps: 14, cause: "memory" }],
        hints: ["Игре не хватало памяти: прибавьте ей 1–2 ГБ во вкладке «Запуск и память»", "Часть подтормаживаний без явной причины: так бывает при подгрузке новых мест или из-за тяжёлых модов"] };
    }
    case "launch_history": {
      if (params.has("nolaunch")) return [];
      const now = Math.floor(Date.now() / 1000);
      const runs = instances.filter((i) => i.last_launch).map((i) => ({ id: i.id, ...i.last_launch! }));
      runs.push({ id: instances[0].id, at: now - 26 * 3600, outcome: "success", duration_secs: 8040, peak_ram_mb: 5222, log_file: "game-1.log" } as never);
      runs.push({ id: instances[0].id, at: now - 30 * 3600, outcome: "crashed", duration_secs: 11, message: "Indium несовместим с новой версией Sodium", log_file: "game-0.log" } as never);
      return runs.sort((x, y) => y.at - x.at);
    }
    case "launcher_update": return params.has("update") ? { version: "0.2.0", tag: "v0.2.0", url: "https://github.com/Hewako/axel-launcher/releases", notes: "", download_url: "https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-macOS.dmg" } : null;
    case "version_info": return { java_major: 25, java_reason: "javaVersion.majorVersion = 25 в JSON версии" };
    case "loader_versions": return [{ version: "0.20.1", stable: false }, { version: "0.19.5", stable: true }];
    case "read_log_file": return ["[13:47:02] [main/INFO]: Loading Minecraft 1.21.11 with Quilt Loader 0.29.2", "[13:47:03] [main/WARN]: Mod distanthorizons recommends sodium >=0.7.3", "[13:47:04] [main/INFO]: Game directory: ‹HOME›/.axel/instances/shaders/game", "[13:47:33] [Render thread/ERROR]: Mixin apply for mod indium failed", "java.lang.RuntimeException: boom", "\tat a.b(C.java:1)"];
    case "launch_instance": {
      const id = a.id as string;
      setTimeout(async () => {
        await emit("launch-event", { id, event: { type: "stage", stage: "assets", label: "Ресурсы игры" } });
        await emit("launch-event", { id, event: { type: "progress", stage: "assets", progress: { files_total: 4231, files_done: 1730, bytes_total: 680_000_000, bytes_done: 270_000_000, retries: 0 } } });
        await emit("launch-event", { id, event: { type: "java", label: "Eclipse Adoptium 25.0.4.1 (aarch64)", reason: "нужна Java 25 (javaVersion.majorVersion = 25 в JSON версии) — найдена Eclipse Adoptium 25.0.4.1 (aarch64)" } });
        if (params.has("crash")) {
          const analysis = { title: "Indium несовместим с новой версией Sodium", explanation: "Indium добавлял Fabric Rendering API для Sodium до 0.6; в Sodium 0.8 этих классов больше нет.", confidence: "high", confidence_label: "высокая", evidence: ["Mixin apply for mod indium failed indium.mixins.json"], suspects: ["indium.jar"], actions: [{ kind: "disable_mod", file_name: "indium.jar" }, { kind: "safe_launch" }] };
          await emit("launch-event", { id, event: { type: "exited", info: { code: -1, duration_secs: 31, killed: false, crashed: true, log_file: "", tail: [], analysis } } });
          await emit("launch-finished", { id });
        }
        if (params.has("run")) {
          await new Promise((r) => setTimeout(r, 1500));
          await emit("launch-event", { id, event: { type: "started", command: "java …" } });
          for (const line of ["[14:02:21] [main/INFO]: Loading Minecraft 26.3 with Fabric Loader 0.19.5", "[14:02:23] [main/INFO]: Loading 86 mods", "[14:02:28] [main/WARN]: Mod distanthorizons recommends sodium >=0.7.3", "[14:02:31] [main/INFO]: Applying mixins…", "[14:02:36] [Render thread/INFO]: Setting user: Steve_Builder"]) await emit("launch-event", { id, event: { type: "log", line } });
        }
      }, 50);
      return null;
    }
    case "mods_view": {
      const dep = (id: string, kind = "required", range = "*") => ({ id, range, kind });
      const fm = (id: string, name: string, version: string, side: string, dependencies: { id: string; range: string; kind: string }[] = []) => [{ loader: "fabric", id, name, version, side, dependencies, mixins: [] }];
      const files = [
        { file_name: "sodium.jar", rel_path: "mods/sodium.jar", enabled: true, size: 1, sha1: "a", mods: fm("sodium", "Sodium", "0.8.14", "client"), russian: "builtin", source: { path: "mods/sodium.jar", sha1: "a", source: "modrinth", layer: "base" } },
        { file_name: "indium.jar", rel_path: "mods/indium.jar", enabled: true, size: 1, sha1: "b", mods: fm("indium", "Indium", "1.0.30", "client", [dep("sodium", "required", "<0.6"), dep("fabric-api")]), source: { path: "mods/indium.jar", sha1: "b", source: "modrinth", layer: "user" } },
        { file_name: "iris.jar", rel_path: "mods/iris.jar", enabled: true, size: 1, sha1: "c", mods: fm("iris", "Iris Shaders", "1.10.8", "client", [dep("sodium"), dep("fabric-api")]), source: { path: "mods/iris.jar", sha1: "c", source: "modrinth", layer: "base" } },
        { file_name: "fabric-api.jar", rel_path: "mods/fabric-api.jar", enabled: true, size: 1, sha1: "e", mods: fm("fabric-api", "Fabric API", "0.120.0", "both"), source: { path: "mods/fabric-api.jar", sha1: "e", source: "modrinth", layer: "base" } },
        { file_name: "dh.jar", rel_path: "mods/dh.jar", enabled: true, size: 1, sha1: "f", mods: fm("distanthorizons", "Distant Horizons", "2.3.4", "client", [dep("sodium", "optional"), dep("fabric-api")]), russian: "missing", source: { path: "mods/dh.jar", sha1: "f", source: "modrinth", layer: "user" } },
        { file_name: "old.jar.disabled", rel_path: "mods/old.jar.disabled", enabled: false, size: 1, sha1: "d", mods: [], read_error: "в файле нет метаданных мода" },
      ];
      return {
        files,
        report: {
          findings: [{ severity: "blocking", title: "Indium требует sodium <0.6, а стоит 0.8.14", detail: "Версии не подходят друг к другу, загрузчик остановит запуск.", evidence: "fabric.mod.json: зависимость sodium <0.6", files: ["indium.jar"], fixes: [{ kind: "disable", file_name: "indium.jar" }] }],
          mods: [
            { file_name: "sodium.jar", state: "ok", state_label: "конфликтов не найдено", notes: [] },
            { file_name: "indium.jar", state: "blocked", state_label: "блокирует запуск", notes: ["Indium требует sodium <0.6, а стоит 0.8.14"] },
            { file_name: "iris.jar", state: "ok", state_label: "конфликтов не найдено", notes: [] },
            { file_name: "old.jar", state: "disabled", state_label: "выключен", notes: [] },
          ],
          total: 4, ok: 2, warnings: 0, blocked: 1, can_launch: false,
        },
        journal: [{ at: now - 3600, action: "Установлено", what: "Iris Shaders 1.10.8", reason: "выбран вами", snapshot: "s1" }],
      };
    }
    case "snapshots_list": return [
      { id: "s2", reason: "Перед установкой Distant Horizons", created_at: now - 3600, pinned: false, auto: true, mods: 44, configs: 121 },
      { id: "s1", reason: "Чистая сборка 1.8", created_at: now - 9 * 86400, pinned: true, auto: false, mods: 42, configs: 118 },
    ];
    case "snapshot_diff": return { added: ["mods/DistantHorizons-2.3.4.jar"], removed: [], changed: [], options: [["renderDistance", "12", "16"]] };
    case "worlds_list": return [
      { folder: "New World", name: "База у реки", version_name: "26.3", data_version: 5023, game_mode: "выживание", hardcore: false, last_played: now - 3600, size: 21_000_000,
        backups: [{ world: "New World", file: "/b/New World-1.zip", size: 18_000_000, created_at: now - 7200 }, { world: "New World", file: "/b/New World-2.zip", size: 17_500_000, created_at: now - 86400 * 2 }] },
      { folder: "Creative", name: "Творческий", version_name: "26.4-snapshot-2", data_version: 5101, game_mode: "творчество", hardcore: true, last_played: now - 86400 * 9, size: 4_200_000, backups: [] },
    ];
    case "world_restore": return "New World";
    case "worlds_all": return [
      { owner_id: "tech", owner_name: "Технология+", line: "26.3", world: { folder: "New World", name: "База у реки", version_name: "26.3", data_version: 5023, game_mode: "выживание", hardcore: false, last_played: now - 3600, size: 21_000_000, backups: [] } },
      { owner_id: "old112", owner_name: null, line: "1.12", world: { folder: "Castle", name: "Замок 2019", version_name: "1.12.2", data_version: 1343, game_mode: "выживание", hardcore: false, last_played: now - 86400 * 400, size: 310_000_000, backups: [] } },
    ];
    case "history_items": return [
      { id: "tech", name: "Технология+", game_version: "26.3", loader: "fabric", entries: 4, last_at: now - 3600, alive: true },
      { id: "survival", name: "Выживание с друзьями", game_version: "1.20.1", loader: "forge", entries: 9, last_at: now - 86400 * 40, alive: false },
    ];
    case "history_timeline": return [
      { at: now - 86400 * 9, mods: 42, changes: [{ kind: "created", files: 48 }] },
      { at: now - 86400 * 6, mods: 43, changes: [{ kind: "added", folder: "mods", title: "Iris Shaders", version: "1.10.8" }, { kind: "configs", changed: 2 }] },
      { at: now - 86400 * 2, mods: 43, changes: [{ kind: "updated", folder: "mods", title: "Sodium", from: "0.8.12", to: "0.8.14" }, { kind: "disabled", title: "Indium" }] },
      { at: now - 3600, mods: 44, changes: [{ kind: "added", folder: "mods", title: "Distant Horizons", version: "2.3.4" }, { kind: "added", folder: "shaderpacks", title: "BSL" }, { kind: "removed", folder: "resourcepacks", title: "Old Pack" }, { kind: "settings" }] },
    ];
    case "history_compare": return [{ kind: "added", folder: "mods", title: "Iris Shaders", version: "1.10.8" }, { kind: "updated", folder: "mods", title: "Sodium", from: "0.8.12", to: "0.8.14" }];
    case "history_world_backups": return [{ world: "New World", file: "/backups/New World-1764100000.zip", size: 20_000_000, created_at: now - 86400 * 2 }];
    case "history_restore_worlds": return ["New World"];
    case "instance_stats": return { secs: 3600 * 41 + 1200, sessions: 37, crashes: 3, first_at: now - 86400 * 30, last_at: now - 3600, worlds: [["База у реки", 3600 * 30], ["Новый мир", 3600 * 11]] };
    case "stats_all": return [{ id: "tech", name: "Технология+", stats: { secs: 3600 * 41, sessions: 37, crashes: 3, worlds: [["База у реки", 3600 * 30]] } }];
    case "trash_list": return [{ key: "survival-1764100000", id: "survival", name: "Выживание с друзьями", game_version: "1.20.1", loader: "forge", deleted_at: now - 86400 * 3, size: 312_000_000 }];
    case "worlds_foreign": return [
      { owner_id: "old", owner_name: null, owner_loader: null, older: false, world: { folder: "Island", name: "Остров", version_name: "26.3", data_version: 5023, game_mode: "выживание", hardcore: false, last_played: now - 86400 * 20, size: 54_000_000, backups: [] } },
      { owner_id: "shaders", owner_name: "Шейдеры", owner_loader: "Quilt", older: true, world: { folder: "Old", name: "Старый город", version_name: "1.21.11", data_version: 4671, game_mode: "творчество", hardcore: false, last_played: now - 86400 * 90, size: 120_000_000, backups: [] } },
    ];
    case "import_sources": return { found: [
      { path: "/Users/player/Library/Application Support/PrismLauncher/instances/Tech", launcher: "prism", name: "Технология+ (1.21.11 · Fabric)" },
      { path: "/Users/player/Documents/curseforge/minecraft/Instances/ATM9", launcher: "curseforge", name: "All the Mods 9 (1.20.1 · Forge)" },
      { path: "/Users/player/Library/Application Support/.ftba/instances/skies", launcher: "ftb", name: "FTB Skies (1.19.2 · Forge)" },
    ], official: "/Users/player/Library/Application Support/minecraft" };
    case "mods_plan_fps": return { changes: [
      { kind: "add", title: "Lithium", new_version: "0.15.1", reason: "больше FPS", size: 742000 },
      { kind: "add", title: "FerriteCore", new_version: "8.0.0", reason: "больше FPS", size: 128000 },
      { kind: "add", title: "ImmediatelyFast", new_version: "1.6.7", reason: "больше FPS", size: 390000 },
    ], notes: ["Sodium уже стоит"] };
    case "mods_check_updates": return { changes: [{ kind: "update", title: "Sodium", old_version: "0.8.12", new_version: "0.8.14", reason: "новая версия", size: 1914874, version: { changelog: "## 0.8.14\n- **Исправлен** вылет вместе с Iris\n- Чанки грузятся быстрее\n\nПодробнее: [заметки](https://modrinth.com)" } }], notes: ["Моды, которых нет на Modrinth, проверить на обновления нельзя"] };
    case "catalog_installed": return [{ project_id: "AANobbMI", slug: "sodium", title: "Sodium", description: "Современный движок отрисовки, заметно поднимает FPS", downloads: 250585660, author: "", client_side: "required", categories: [] }];
    case "pack_download": return { path: "/tmp/fo.mrpack", version_id: "v1", version_number: "6.4.0" };
    case "mrpack_preview": return { name: "Fabulously Optimized", version: "6.4.0", game: "1.21.4", loader: "Fabric 0.16.10", optional: ["mods/zoomify.jar"], mods: ["Sodium", "Iris", "Lithium", "FerriteCore", "ImmediatelyFast", "Zoomify", "Mod Menu", "Entity Culling"], size: 41_000_000, free: 28_000_000_000, memory_mb: 4096, memory_set: 4096 };
    case "catalog_gallery": return ["/logo.png"];
    case "modpack_search": return { hits: [{ project_id: "1KVo5zza", slug: "fabulously-optimized", title: "Fabulously Optimized", description: "Простая сборка для быстрой и красивой игры", downloads: 12000000, author: "robotkoer", client_side: "required", categories: [] }], total_hits: 1 };
    case "catalog_search": return { hits: [
      { project_id: "AANobbMI", slug: "sodium", title: "Sodium", description: "Современный движок отрисовки, заметно поднимает FPS", downloads: 250585660, author: "jellysquid3", client_side: "required", categories: [] },
      { project_id: "YL57xq9U", slug: "iris", title: "Iris Shaders", description: "Шейдеры вместе с Sodium", downloads: 120000000, author: "coderbot", client_side: "required", categories: [] },
      { project_id: "gvQqBUqZ", slug: "lithium", title: "Lithium", description: "Оптимизация логики игры без изменения правил", downloads: 90000000, author: "jellysquid3", client_side: "optional", categories: [] },
    ], total_hits: 57 };
    case "__old_catalog_search": return { hits: [{ project_id: "AANobbMI", slug: "sodium", title: "Sodium", description: "Современный движок отрисовки, заметно поднимает FPS", downloads: 250585660, author: "jellysquid3", client_side: "required", categories: [] }], total_hits: 1 };
    default: return null;
  }
}, { shouldMockEvents: true });

startGamepad();
ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
