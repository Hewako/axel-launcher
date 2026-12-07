import { useEffect, useState } from "react";
import { api } from "./api";

// Картинки значков сборок (кадры из их игры). Одна загрузка на всё окно; обновляется, когда
// игрок возвращается в лаунчер (после игры могли появиться новые скриншоты) и после выбора картинки.
let covers: Record<string, string> = {};
let loading: Promise<void> | null = null;
const listeners = new Set<() => void>();

export function refreshCovers(): Promise<void> {
  loading ??= api.instanceCovers()
    .then((c) => { covers = c; listeners.forEach((f) => f()); })
    .catch(() => {})
    .finally(() => { loading = null; });
  return loading;
}

let started = false;
export function useCover(id: string): string | undefined {
  const [, tick] = useState(0);
  useEffect(() => {
    const f = () => tick((n) => n + 1);
    listeners.add(f);
    if (!started) { started = true; refreshCovers(); window.addEventListener("focus", () => refreshCovers()); }
    return () => { listeners.delete(f); };
  }, []);
  return covers[id];
}
