// Окно 3D-карты мира внутри лаунчера: небольшое, разворачивается на весь экран.
import { useEffect, useRef, useState } from "react";
import { errText, worldMap, type MapInfo, type MapMarker, type WorldNotes } from "../api";
import { MapEngine } from "../map/engine";
import { t } from "../i18n";

const DIM_NAMES: Record<string, string> = {
  "minecraft:overworld": "Верхний мир",
  "minecraft:the_nether": "Нижний мир",
  "minecraft:the_end": "Край",
};

const COLORS = ["#52d6a0", "#f2bd4e", "#6bb6ff", "#ff8585", "#a78bfa"];

const MARKER_NAMES: Record<MapMarker["kind"], string> = {
  player: "Игрок",
  spawn: "Точка возрождения",
  death: "Место смерти",
};

export function dimName(id: string): string {
  return DIM_NAMES[id] ? t(DIM_NAMES[id]) : id.split(":")[1] ?? id;
}

export function WorldMap({ instId, world, worldName, onClose }: { instId: string; world: string; worldName: string; onClose: () => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const layer = useRef<HTMLDivElement>(null);
  const engine = useRef<MapEngine | null>(null);
  const [info, setInfo] = useState<MapInfo | null>(null);
  const [dim, setDim] = useState("");
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(0);
  const [full, setFull] = useState(false);
  const [notes, setNotes] = useState<WorldNotes>({ text: "", points: [] });
  const [adding, setAdding] = useState<{ name: string; color: string } | null>(null);
  const saveNotes = (n: WorldNotes) => {
    setNotes(n);
    worldMap.saveNotes(instId, world, n).then(setNotes).catch((er) => setError(errText(er)));
  };

  useEffect(() => { worldMap.notes(instId, world).then(setNotes).catch(() => {}); }, [instId, world]);

  useEffect(() => {
    let e: MapEngine | null = null;
    let gone = false;
    worldMap.open(instId, world).then(async (i) => {
      if (gone || !canvas.current) return;
      if (i.dims.length === 0) { setError(t("В мире ещё нет сохранённых чанков.")); return; }
      try {
        e = new MapEngine(canvas.current, {
          atlas: () => worldMap.atlas(instId),
          columns: (d, x, z) => worldMap.columns(instId, world, d, x, z),
          hires: (d, x, z) => worldMap.hires(instId, world, d, x, z),
        });
      } catch {
        setError(t("Карте нужен WebGL 2, а он недоступен на этом компьютере."));
        return;
      }
      engine.current = e;
      if (import.meta.env.DEV) (window as unknown as { axelMap: MapEngine }).axelMap = e;
      e.onProgress = (n) => setLoading(n);
      await e.init();
      if (gone) return;
      setInfo(i);
      const player = i.markers.find((m) => m.kind === "player");
      setDim(player && i.dims.some((d) => d.id === player.dim) ? player.dim : i.dims[0].id);
    }).catch((er) => setError(errText(er)));
    return () => { gone = true; e?.destroy(); engine.current = null; };
  }, [instId, world]);

  // Смена измерения: камера к игроку, к точке возрождения или к первому региону.
  useEffect(() => {
    const e = engine.current;
    const d = info?.dims.find((x) => x.id === dim);
    if (!e || !info || !d) return;
    e.setDim(d.id, d.regions);
    const here = info.markers.filter((m) => m.dim === d.id);
    const to = here.find((m) => m.kind === "player") ?? here.find((m) => m.kind === "spawn");
    const [rx, rz] = d.regions[Math.floor(d.regions.length / 2)];
    Object.assign(e.cam, to ? { x: to.x, y: to.y, z: to.z } : { x: rx * 512 + 256, y: 64, z: rz * 512 + 256 }, { dist: 180 });
    e.touch();
  }, [dim, info]);

  // Метки поверх холста: позиции обновляются после каждого кадра без перерисовки React.
  useEffect(() => {
    const e = engine.current;
    if (!e || !info) return;
    const update = () => {
      for (const el of Array.from(layer.current?.children ?? []) as HTMLElement[]) {
        const p = e.project(Number(el.dataset.x), Number(el.dataset.y) + 1.8, Number(el.dataset.z));
        el.style.display = p ? "" : "none";
        if (p) el.style.transform = `translate(${p[0]}px, ${p[1]}px)`;
      }
    };
    e.onDraw = update;
    update();
  }, [info, dim, notes.points]);

  useEffect(() => {
    if (!full) return;
    const k = (ev: KeyboardEvent) => { if (ev.key === "Escape") { ev.stopPropagation(); setFull(false); } };
    window.addEventListener("keydown", k, true);
    return () => window.removeEventListener("keydown", k, true);
  }, [full]);

  const drag = useRef<{ x: number; y: number; rotate: boolean } | null>(null);
  const pan = (dx: number, dy: number) => {
    const e = engine.current!;
    const c = e.cam, k = c.dist * 0.0016;
    const sy = Math.sin(c.yaw), cy = Math.cos(c.yaw);
    c.x -= (cy * dx + sy * dy) * k;
    c.z -= (-sy * dx + cy * dy) * k;
    e.touch();
  };
  const turn = (dx: number, dy: number) => {
    const e = engine.current!;
    e.cam.yaw -= dx * 0.006;
    e.cam.pitch = Math.min(1.55, Math.max(0.12, e.cam.pitch + dy * 0.005));
    e.touch();
  };
  const zoom = (f: number) => {
    const e = engine.current!;
    e.cam.dist = Math.min(9000, Math.max(6, e.cam.dist * f));
    e.touch();
  };
  const here = info?.markers.filter((m) => m.dim === dim) ?? [];
  const player = here.find((m) => m.kind === "player");
  const points = notes.points.map((p, i) => ({ ...p, i })).filter((p) => p.dim === dim);
  const fly = (x: number, y: number, z: number) => {
    const e = engine.current;
    if (!e) return;
    Object.assign(e.cam, { x, y, z, dist: Math.min(e.cam.dist, 120) });
    e.touch();
  };
  const addPoint = () => {
    const e = engine.current;
    if (!e || !adding) return;
    const { x, z } = e.cam;
    const y = e.groundAt(x, z) ?? e.cam.y;
    saveNotes({ ...notes, points: [...notes.points, { name: adding.name.trim() || t("Точка"), dim, x: Math.round(x), y: Math.round(y), z: Math.round(z), color: adding.color }] });
    setAdding(null);
  };

  return (
    <div className={full ? "map-box full" : "map-box"} role="region" aria-label={t("Карта мира «{0}»", worldName)}>
      <div className="map-bar">
        {info && info.dims.length > 1 && (
          <div className="seg" role="group" aria-label={t("Измерение")}>
            {info.dims.map((d) => (
              <button key={d.id} className={d.id === dim ? "on" : ""} aria-pressed={d.id === dim} onClick={() => setDim(d.id)}>{dimName(d.id)}</button>
            ))}
          </div>
        )}
        <span className="muted small grow" aria-live="polite">{loading > 0 ? t("Загружаем карту…") : ""}</span>
        {player && <button className="btn small" onClick={() => fly(player.x, player.y, player.z)}>{t("К игроку")}</button>}
        <button className="btn small" aria-pressed={full} onClick={() => setFull(!full)}>{full ? t("Свернуть") : t("Развернуть")}</button>
        <button className="btn small" onClick={onClose}>{t("Закрыть карту")}</button>
      </div>
      <div className="map-view">
        {error ? <div className="alert err" style={{ margin: 12 }}>{error}</div> : (
          <canvas ref={canvas} tabIndex={0} aria-label={t("3D-карта: стрелки или WASD двигают, Q и E поворачивают, плюс и минус приближают")}
            onContextMenu={(ev) => ev.preventDefault()}
            onPointerDown={(ev) => { ev.currentTarget.setPointerCapture(ev.pointerId); drag.current = { x: ev.clientX, y: ev.clientY, rotate: ev.button === 2 || ev.shiftKey }; }}
            onPointerMove={(ev) => {
              const d = drag.current;
              if (!d || !engine.current) return;
              const dx = ev.clientX - d.x, dy = ev.clientY - d.y;
              d.x = ev.clientX; d.y = ev.clientY;
              if (d.rotate) turn(dx, dy); else pan(dx, dy);
            }}
            onPointerUp={() => { drag.current = null; }}
            onWheel={(ev) => { if (engine.current) zoom(Math.exp(ev.deltaY * (ev.ctrlKey ? 0.01 : 0.0015))); }}
            onKeyDown={(ev) => {
              if (!engine.current) return;
              const step = 40;
              const k = ev.key.toLowerCase();
              if (k === "arrowleft" || k === "a") pan(step, 0);
              else if (k === "arrowright" || k === "d") pan(-step, 0);
              else if (k === "arrowup" || k === "w") pan(0, step);
              else if (k === "arrowdown" || k === "s") pan(0, -step);
              else if (k === "q") turn(-40, 0);
              else if (k === "e") turn(40, 0);
              else if (k === "+" || k === "=") zoom(0.8);
              else if (k === "-") zoom(1.25);
              else return;
              ev.preventDefault();
            }} />
        )}
        <div className="map-marks" ref={layer} aria-hidden="true">
          {here.map((m, i) => (
            <div key={i} className={`map-mark ${m.kind}`} data-x={m.x} data-y={m.y} data-z={m.z}>
              <span>{t(MARKER_NAMES[m.kind])}</span>
            </div>
          ))}
          {points.map((p) => (
            <div key={`p${p.i}`} className="map-mark point" style={{ "--c": p.color || "var(--cta)" } as React.CSSProperties} data-x={p.x} data-y={p.y} data-z={p.z}>
              <span>{p.name}</span>
            </div>
          ))}
        </div>
        {adding && <div className="map-center" aria-hidden="true" />}
      </div>
      <div className="map-notes">
        <label className="grow">
          <span className="small muted">{t("Заметка к миру")}</span>
          <textarea className="field" rows={3} value={notes.text} maxLength={20000} placeholder={t("Где база, что строили, куда идти дальше")}
            onChange={(ev) => setNotes({ ...notes, text: ev.target.value })} onBlur={() => saveNotes(notes)} />
        </label>
        <div className="map-points">
          <span className="small muted">{t("Точки: {0}", points.length)}</span>
          {points.length > 0 && (
            <ul>
              {points.map((p) => (
                <li key={p.i}>
                  <i style={{ background: p.color || "var(--cta)" }} aria-hidden="true" />
                  <button className="btn link small grow" title={t("Показать на карте")} onClick={() => fly(p.x, p.y, p.z)}>{p.name}</button>
                  <span className="mono small muted">{p.x} {p.y} {p.z}</span>
                  <button className="btn link small" aria-label={t("Убрать точку «{0}»", p.name)} onClick={() => saveNotes({ ...notes, points: notes.points.filter((_, j) => j !== p.i) })}>{t("Убрать")}</button>
                </li>
              ))}
            </ul>
          )}
          {adding ? (
            <form className="row" onSubmit={(ev) => { ev.preventDefault(); addPoint(); }}>
              <input className="field grow" autoFocus maxLength={80} aria-label={t("Название точки")} placeholder={t("Название, например «Шахта»")} value={adding.name} onChange={(ev) => setAdding({ ...adding, name: ev.target.value })} />
              <div className="swatches" role="radiogroup" aria-label={t("Цвет точки")}>
                {COLORS.map((c) => (
                  <button key={c} type="button" role="radio" aria-checked={adding.color === c} aria-label={c} style={{ background: c }} onClick={() => setAdding({ ...adding, color: c })} />
                ))}
              </div>
              <button className="btn pri small" type="submit">{t("Сохранить")}</button>
              <button className="btn small" type="button" onClick={() => setAdding(null)}>{t("Отмена")}</button>
            </form>
          ) : (
            <button className="btn small" disabled={!info} onClick={() => setAdding({ name: "", color: COLORS[1] })}>{t("Поставить точку в центре карты")}</button>
          )}
        </div>
      </div>
      <p className="muted small map-hint">{t("Тяните мышью, чтобы двигать карту. Правая кнопка или Shift поворачивают, колесо приближает и отдаляет.")}</p>
    </div>
  );
}
