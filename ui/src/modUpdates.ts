// Новые версии модов (идея 7): раз в сутки тихо проверяем каждую сборку с модами и сообщаем,
// только если появилось что-то новое. Ставятся обновления, как и раньше, по нажатию на «Моды».
import { api, mods, type Instance } from "./api";
import { pushNote, systemNotify } from "./notify";
import { src, t } from "./i18n";

const KEY = "axel.modUpdates";
const DAY = 24 * 3600_000;
type Seen = Record<string, { at: number; sig: string }>;

function load(): Seen {
  try { return JSON.parse(localStorage.getItem(KEY) ?? "{}") as Seen; } catch { return {}; }
}

let timer: number | undefined;

/** Запустить наблюдение: первая проверка через минуту после старта, потом раз в час
 *  смотрим, у каких сборок прошли сутки. `list` отдаёт текущие сборки. */
export function watchModUpdates(list: () => Instance[]) {
  window.clearInterval(timer);
  const tick = async () => {
    let on = true;
    try { on = (await api.globalSettings()).check_mod_updates; } catch { /* по умолчанию включено */ }
    if (!on) return;
    const seen = load();
    for (const inst of list()) {
      if (inst.loader === "vanilla" || Date.now() - (seen[inst.id]?.at ?? 0) < DAY) continue;
      let plan;
      try { plan = await mods.checkUpdates(inst.id); } catch { continue; } // нет сети — попробуем через час
      const names = plan.changes.map((c) => `${c.title} ${c.new_version ?? ""}`.trim()).sort();
      const sig = names.join("\n");
      const old = seen[inst.id]?.sig;
      seen[inst.id] = { at: Date.now(), sig };
      localStorage.setItem(KEY, JSON.stringify(seen));
      if (!names.length || sig === old) continue;
      const title = src("В «{0}» есть обновления модов: {1}", inst.name, names.length);
      const body = [...names.slice(0, 5), ...(names.length > 5 ? [t("и ещё {0}", names.length - 5)] : [])].join(", ");
      pushNote({ kind: "info", title, body, profile: inst.id });
      systemNotify(t("В «{0}» есть обновления модов: {1}", inst.name, names.length), body, { screen: "profile", id: inst.id });
    }
  };
  // Java, скачанная Axel': раз в неделю обновляется сама (проверка и ожидание — в ядре).
  const java = () => api.javaUpdateCheck().then((list) => {
    for (const j of list) pushNote({ kind: "info", title: src("Java {0} обновлена: {1} → {2}", j.major, j.from, j.to) });
  }).catch(() => { /* нет сети — в следующий раз */ });
  // На мобильном интернете (или в режиме «Всегда») фоновые проверки ждут до следующего часа.
  const both = async () => {
    if (await api.trafficSaving().catch(() => false)) return;
    tick(); java();
  };
  window.setTimeout(both, 60_000);
  timer = window.setInterval(both, 3600_000);
}
