// Несохранённые правки во вкладках сборки («Запуск и память», «Игра»): при уходе с вкладки,
// смене сборки и перед запуском игры они сохраняются сами, а не пропадают молча.
import { useEffect, useRef } from "react";

const flushers = new Set<() => Promise<boolean>>();

/** `save` возвращает false, если сохранить не вышло (ошибку он показывает сам). */
export function useAutosave(dirty: boolean, save: () => Promise<boolean>) {
  const s = useRef(save);
  s.current = save;
  const d = useRef(dirty);
  d.current = dirty;
  useEffect(() => {
    const flush = async () => {
      if (!d.current) return true;
      d.current = false;
      return s.current();
    };
    flushers.add(flush);
    return () => { flushers.delete(flush); void flush(); };
  }, []);
}

/** Сохранить все открытые правки. false — что-то не сохранилось. */
export async function flushUnsaved(): Promise<boolean> {
  const results = await Promise.all([...flushers].map((f) => f()));
  return results.every(Boolean);
}
