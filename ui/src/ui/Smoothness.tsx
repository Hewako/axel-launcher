import { useEffect, useState } from "react";
import { api, duration, type SmoothReport } from "../api";
import { t, tc } from "../i18n";

const W = 600;
const H = 96;
const gb = (mb: number) => (mb / 1024).toLocaleString(undefined, { maximumFractionDigits: 1 });

/** Линия ряда: пропуски (нет замера) рвут линию. */
function path(xs: number[], ys: (number | undefined)[], max: number): string {
  let d = "";
  let pen = false;
  ys.forEach((y, i) => {
    if (y === undefined) { pen = false; return; }
    const py = H - 4 - (Math.min(y, max) / max) * (H - 8);
    d += `${pen ? "L" : "M"}${xs[i].toFixed(1)} ${py.toFixed(1)}`;
    pen = true;
  });
  return d;
}

function Chart({ label, xs, ys, max, unit, marks, tone }: { label: string; xs: number[]; ys: (number | undefined)[]; max: number; unit: string; marks?: number[]; tone: string }) {
  return (
    <figure className="smchart">
      <figcaption className="small muted">{label}<span>{t("до {0}", `${Math.round(max).toLocaleString()} ${unit}`)}</span></figcaption>
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={label}>
        <line x1="0" x2={W} y1={H / 2} y2={H / 2} className="grid" />
        {marks?.map((x, i) => <line key={i} x1={x} x2={x} y1="0" y2={H} className="mark" />)}
        <path d={path(xs, ys, max)} style={{ stroke: tone }} vectorEffect="non-scaling-stroke" />
      </svg>
    </figure>
  );
}

/** «Плавность игры» после запуска: FPS (у сборок с загрузчиком), память, подтормаживания и подсказки. */
export function Smoothness({ id, at }: { id: string; at: number }) {
  const [r, setR] = useState<SmoothReport | null | undefined>(undefined);
  useEffect(() => {
    let live = true;
    setR(undefined);
    api.smoothnessGet(id, at).then((x) => live && setR(x)).catch(() => live && setR(null));
    return () => { live = false; };
  }, [id, at]);
  if (!r || r.points.length < 2) return null;

  const span = Math.max(1, r.secs, r.points[r.points.length - 1].t);
  const xs = r.points.map((p) => (p.t / span) * W);
  const fps = r.points.map((p) => p.fps);
  const hasFps = fps.some((f) => f !== undefined);
  const heap = r.points.some((p) => p.heap !== undefined);
  const mem = r.points.map((p) => (heap ? p.heap : p.ram));
  const memMax = (heap ? r.heap_max_mb : undefined) ?? Math.max(...mem.map((m) => m ?? 0), 1);
  const fpsMax = Math.max(30, ...fps.map((f) => f ?? 0)) * 1.1;
  const marks = r.stutters.map((s) => (s.t / span) * W);

  const facts = [
    r.fps_avg !== undefined && t("В среднем {0} кадров в секунду", r.fps_avg),
    r.fps_low !== undefined && t("в худшие моменты {0}", r.fps_low),
    r.heap_peak_mb !== undefined && r.heap_max_mb ? t("памяти занято до {0} из {1} ГБ", gb(r.heap_peak_mb), gb(r.heap_max_mb)) : r.ram_peak_mb ? t("памяти занято до {0} ГБ", gb(r.ram_peak_mb)) : "",
  ].filter(Boolean).join(" · ");

  return (
    <section className="card smooth">
      <h2>{t("Плавность игры")}</h2>
      <p className="muted small" style={{ marginTop: 0 }}>{facts}</p>
      {hasFps && <Chart label={t("Кадры в секунду")} xs={xs} ys={fps} max={fpsMax} unit="FPS" marks={marks} tone="var(--accent)" />}
      <Chart label={heap ? t("Память игры") : t("Память процесса")} xs={xs} ys={mem} max={memMax * (heap ? 1 : 1.1)} unit={t("МБ")} marks={hasFps ? undefined : marks} tone="var(--info, var(--blue))" />
      <div className="smaxis small muted"><span>0</span><span>{duration(span)}</span></div>
      {r.stutters.length > 0 && (
        <p className="small">{t("Подтормаживаний: {0}", r.stutters.length)}{" · "}{r.stutters.slice(0, 4).map((s) => `${duration(s.t)} (${causeText(s.cause)})`).join(", ")}{r.stutters.length > 4 ? "…" : ""}</p>
      )}
      {!hasFps && <p className="small muted">{t("Для ванильной игры видны только память и процессор.")}</p>}
      {r.hints.length > 0 && <ul className="smhints">{r.hints.map((h) => <li key={h}>{tc(h)}</li>)}</ul>}
    </section>
  );
}

function causeText(c: SmoothReport["stutters"][number]["cause"]): string {
  switch (c) {
    case "gc": return t("уборка памяти");
    case "memory": return t("мало памяти");
    case "cpu": return t("процессор занят");
    case "other": return t("без явной причины");
  }
}
