// Копии бэкапов миров в папку игрока (облако): подпись ползунка, выбор папки и вопрос
// при первом бэкапе, если папка ещё не выбрана.
import { open } from "@tauri-apps/plugin-dialog";
import { api, snapshots } from "../api";
import { t } from "../i18n";
import type { useDialog } from "./Dialog";

export function copyEveryText(n: number): string {
  if (n <= 0) return t("Не копировать");
  if (n === 1) return t("Каждый бэкап");
  return t("Каждый {0}-й бэкап", n);
}

export async function pickCopyDir(): Promise<string | null> {
  const dir = await open({ directory: true, title: t("Папка для копий бэкапов") });
  return typeof dir === "string" ? dir : null;
}

let asking = false;

/** Спросить, куда копировать бэкапы, если был бэкап, а папка не выбрана. */
export async function askCopyDir(dialog: ReturnType<typeof useDialog>): Promise<void> {
  if (asking) return;
  asking = true;
  try {
    if (!(await snapshots.backupCopyPending())) return;
    const pick = await dialog.confirm({
      title: t("Куда копировать бэкапы?"),
      body: t("Лаунчер может класть копию каждого бэкапа мира в вашу папку, например в облако. Как часто копировать, можно поменять в настройках."),
      confirm: t("Выбрать папку…"),
      cancel: t("Не копировать"),
    });
    const g = await api.globalSettings();
    const dir = pick ? await pickCopyDir() : null;
    if (dir) await api.saveGlobalSettings({ ...g, backup_copy_dir: dir });
    else if (!pick) await api.saveGlobalSettings({ ...g, backup_copy_every: 0 });
    // Отменили выбор папки — спросим при следующем бэкапе.
    if (dir || !pick) await snapshots.backupCopyResolve(!!dir);
  } catch { /* вопрос не главное, бэкап уже сделан */ } finally {
    asking = false;
  }
}
