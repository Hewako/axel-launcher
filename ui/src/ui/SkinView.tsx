// 3D-просмотр скина и плаща на CSS 3D: каждая часть тела — коробка из 6 граней, грань — кусок
// текстуры скина. Без WebGL и сторонних библиотек; вращается мышью, пальцем и стрелками.
import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { t } from "../i18n";

type Box = { w: number; h: number; d: number; u: number; v: number };

/** Грани коробки: кусок текстуры (x, y, ширина, высота) и поворот на место. */
function faces(b: Box, px: number): [number, number, number, number, string][] {
  const [W, H, D] = [b.w * px, b.h * px, b.d * px];
  return [
    [b.u + b.d, b.v, b.w, b.d, `rotateX(90deg) translateZ(${H / 2}px)`],
    [b.u + b.d + b.w, b.v, b.w, b.d, `rotateX(-90deg) translateZ(${H / 2}px)`],
    [b.u, b.v + b.d, b.d, b.h, `rotateY(-90deg) translateZ(${W / 2}px)`],
    [b.u + b.d, b.v + b.d, b.w, b.h, `translateZ(${D / 2}px)`],
    [b.u + b.d + b.w, b.v + b.d, b.d, b.h, `rotateY(90deg) translateZ(${W / 2}px)`],
    [b.u + 2 * b.d + b.w, b.v + b.d, b.w, b.h, `rotateY(180deg) translateZ(${D / 2}px)`],
  ];
}

function Part({ box, tex, px, size, at, scale = 1, extra = "" }: { box: Box; tex: string; px: number; size: [number, number]; at: [number, number, number]; scale?: number; extra?: string }) {
  const style: CSSProperties = { transform: `translate3d(${at[0] * px}px, ${-at[1] * px}px, ${at[2] * px}px) ${extra} scale3d(${scale}, ${scale}, ${scale})` };
  return (
    <div className="sv-part" style={style}>
      {faces(box, px).map(([x, y, w, h, tr], i) => (
        <i key={i} style={{
          width: w * px, height: h * px, left: (-w * px) / 2, top: (-h * px) / 2, transform: tr,
          backgroundImage: `url("${tex}")`, backgroundSize: `${size[0] * px}px ${size[1] * px}px`, backgroundPosition: `${-x * px}px ${-y * px}px`,
        }} />
      ))}
    </div>
  );
}

/** Части тела: коробка, слой поверх, центр (x вправо от зрителя, y вверх от середины фигуры). */
function body(slim: boolean): [Box, Box | null, [number, number, number], number][] {
  const aw = slim ? 3 : 4;
  return [
    [{ w: 8, h: 8, d: 8, u: 0, v: 0 }, { w: 8, h: 8, d: 8, u: 32, v: 0 }, [0, 12, 0], 1.125],
    [{ w: 8, h: 12, d: 4, u: 16, v: 16 }, { w: 8, h: 12, d: 4, u: 16, v: 32 }, [0, 2, 0], 1.08],
    [{ w: aw, h: 12, d: 4, u: 40, v: 16 }, { w: aw, h: 12, d: 4, u: 40, v: 32 }, [-(4 + aw / 2), 2, 0], 1.08],
    [{ w: aw, h: 12, d: 4, u: 32, v: 48 }, { w: aw, h: 12, d: 4, u: 48, v: 48 }, [4 + aw / 2, 2, 0], 1.08],
    [{ w: 4, h: 12, d: 4, u: 0, v: 16 }, { w: 4, h: 12, d: 4, u: 0, v: 32 }, [-2, -10, 0], 1.08],
    [{ w: 4, h: 12, d: 4, u: 16, v: 48 }, { w: 4, h: 12, d: 4, u: 0, v: 48 }, [2, -10, 0], 1.08],
  ];
}

/** Фигура в 3D. `px` — размер пикселя скина на экране; `still` — без вращения (миниатюры). */
export function SkinView({ skin, slim, cape, px = 7, still, label }: { skin: string; slim: boolean; cape?: string | null; px?: number; still?: boolean; label?: string }) {
  const [yaw, setYaw] = useState(-28);
  const [pitch, setPitch] = useState(-8);
  const drag = useRef<{ x: number; y: number; yaw: number; pitch: number } | null>(null);
  const [touched, setTouched] = useState(false);
  const reduce = typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

  // Медленное вращение, пока игрок сам не повернул фигуру.
  useEffect(() => {
    if (still || touched || reduce) return;
    let raf = 0, last = performance.now();
    const tick = (now: number) => { setYaw((y) => y + (now - last) * 0.02); last = now; raf = requestAnimationFrame(tick); };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [still, touched, reduce]);

  const down = (e: PointerEvent) => {
    if (still) return;
    (e.target as Element).setPointerCapture?.(e.pointerId);
    drag.current = { x: e.clientX, y: e.clientY, yaw, pitch };
    setTouched(true);
  };
  const move = (e: PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    setYaw(d.yaw + (e.clientX - d.x) * 0.6);
    setPitch(Math.max(-40, Math.min(40, d.pitch - (e.clientY - d.y) * 0.4)));
  };
  const key = (e: KeyboardEvent) => {
    const step = { ArrowLeft: [-15, 0], ArrowRight: [15, 0], ArrowUp: [0, 8], ArrowDown: [0, -8] }[e.key];
    if (!step) return;
    e.preventDefault();
    setTouched(true);
    setYaw((y) => y + step[0]);
    setPitch((p) => Math.max(-40, Math.min(40, p + step[1])));
  };

  const h = 32 * px;
  return (
    <div className={`sv ${still ? "still" : ""}`} style={{ width: 20 * px, height: h + 4 * px }}
      role="img" aria-label={label ?? t("Скин в 3D")} tabIndex={still ? -1 : 0}
      onPointerDown={down} onPointerMove={move} onPointerUp={() => (drag.current = null)} onPointerCancel={() => (drag.current = null)} onKeyDown={key}>
      <div className="sv-stage" style={{ transform: `rotateX(${pitch}deg) rotateY(${yaw}deg)` }}>
        {body(slim).map(([box, over, at, k], i) => (
          <div key={i} className="sv-group">
            <Part box={box} tex={skin} px={px} size={[64, 64]} at={at} />
            {over && <Part box={over} tex={skin} px={px} size={[64, 64]} at={at} scale={k} />}
          </div>
        ))}
        {cape && <Part box={{ w: 10, h: 16, d: 1, u: 0, v: 0 }} tex={cape} px={px} size={[64, 32]} at={[0, 0, -2.6]} extra={`translateY(${-8 * px}px) rotateX(-10deg) translateY(${8 * px}px) rotateY(180deg)`} />}
      </div>
    </div>
  );
}
