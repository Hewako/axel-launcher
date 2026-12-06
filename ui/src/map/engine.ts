// Движок 3D-карты мира на WebGL2, без библиотек. Три уровня детализации, как в BlueMap:
// вдали — регионы крупными плоскими блоками среднего цвета (склеены, не по одному блоку),
// ближе — те же столбцы мельче, у камеры — настоящие грани блоков с текстурами и анимацией.

export interface MapSource {
  atlas(): Promise<ArrayBuffer>;
  columns(dim: string, x: number, z: number): Promise<ArrayBuffer>;
  hires(dim: string, x: number, z: number): Promise<ArrayBuffer>;
}

export interface Camera { x: number; y: number; z: number; dist: number; yaw: number; pitch: number }

type Mesh = { vao: WebGLVertexArrayObject; buf: WebGLBuffer; quads: number; ox: number; oz: number; extra?: number };

const TILE = 32;
const HIRES_DIST = 260;
const HIRES_R = 3;

function compile(gl: WebGL2RenderingContext, vs: string, fs: string): WebGLProgram {
  const p = gl.createProgram()!;
  for (const [type, src] of [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]] as const) {
    const s = gl.createShader(type)!;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? "shader");
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p) ?? "link");
  return p;
}

const COL_VS = `#version 300 es
in vec3 aPos; in vec4 aCol;
uniform mat4 uMvp; uniform vec3 uOff;
out vec4 vCol; out float vDist; out vec2 vW;
void main() { vec3 p = aPos + uOff; vW = p.xz; gl_Position = uMvp * vec4(p, 1.0); vCol = aCol; vDist = gl_Position.w; }`;
const COL_FS = `#version 300 es
precision highp float;
in vec4 vCol; in float vDist; in vec2 vW;
uniform vec4 uHole; uniform vec3 uFog; uniform vec2 uFogR;
out vec4 o;
void main() {
  if (vW.x > uHole.x && vW.x < uHole.z && vW.y > uHole.y && vW.y < uHole.w) discard;
  float f = clamp((vDist - uFogR.x) / (uFogR.y - uFogR.x), 0.0, 1.0);
  o = vec4(mix(vCol.rgb, uFog, f), 1.0);
}`;
const HI_VS = `#version 300 es
in vec3 aPos; in vec2 aUv; in vec4 aCol; in vec2 aAnim;
uniform mat4 uMvp; uniform vec3 uOff; uniform float uTicks; uniform float uRows;
out vec2 vUv; out vec4 vCol; out float vDist;
void main() {
  gl_Position = uMvp * vec4(aPos + uOff, 1.0);
  float f = aAnim.x > 1.0 ? mod(floor(uTicks / max(aAnim.y, 1.0)), aAnim.x) : 0.0;
  vUv = aUv + vec2(0.0, f / uRows); vCol = aCol; vDist = gl_Position.w;
}`;
const HI_FS = `#version 300 es
precision highp float;
in vec2 vUv; in vec4 vCol; in float vDist;
uniform sampler2D uTex; uniform float uCut; uniform vec3 uFog; uniform vec2 uFogR;
out vec4 o;
void main() {
  vec4 t = texture(uTex, vUv);
  if (t.a < uCut) discard;
  vec4 c = t * vCol;
  float f = clamp((vDist - uFogR.x) / (uFogR.y - uFogR.x), 0.0, 1.0);
  o = vec4(mix(c.rgb, uFog, f), c.a);
}`;

// --- матрицы 4×4 (по столбцам) ---
function perspective(fov: number, aspect: number, near: number, far: number): Float32Array {
  const f = 1 / Math.tan(fov / 2), nf = 1 / (near - far);
  return new Float32Array([f / aspect, 0, 0, 0, 0, f, 0, 0, 0, 0, (far + near) * nf, -1, 0, 0, 2 * far * near * nf, 0]);
}
function lookAt(e: number[], c: number[]): Float32Array {
  let zx = e[0] - c[0], zy = e[1] - c[1], zz = e[2] - c[2];
  let l = Math.hypot(zx, zy, zz); zx /= l; zy /= l; zz /= l;
  let xx = zz, xy = 0, xz = -zx; // up × z, up = (0,1,0)
  l = Math.hypot(xx, xy, xz) || 1; xx /= l; xy /= l; xz /= l;
  const yx = zy * xz - zz * xy, yy = zz * xx - zx * xz, yz = zx * xy - zy * xx;
  return new Float32Array([xx, yx, zx, 0, xy, yy, zy, 0, xz, yz, zz, 0,
    -(xx * e[0] + xy * e[1] + xz * e[2]), -(yx * e[0] + yy * e[1] + yz * e[2]), -(zx * e[0] + zy * e[1] + zz * e[2]), 1]);
}
function mul(a: Float32Array, b: Float32Array): Float32Array {
  const o = new Float32Array(16);
  for (let i = 0; i < 4; i++) for (let j = 0; j < 4; j++) {
    let s = 0;
    for (let k = 0; k < 4; k++) s += a[k * 4 + j] * b[i * 4 + k];
    o[i * 4 + j] = s;
  }
  return o;
}

/** Столбцы региона с шагом `s` → склеенные верхние прямоугольники и стенки на перепадах. */
export function columnMesh(raw: Uint8Array, s: number): { data: Float32Array; quads: number; heights: Int16Array } {
  const n = 512 / s;
  const EMPTY = -32768;
  const h = new Int16Array(n * n).fill(EMPTY);
  const col = new Uint32Array(n * n);
  const dv = new DataView(raw.buffer, raw.byteOffset + 4);
  for (let cz = 0; cz < n; cz++) for (let cx = 0; cx < n; cx++) {
    let top = EMPTY, r = 0, g = 0, b = 0, k = 0;
    for (let dz = 0; dz < s; dz++) for (let dx = 0; dx < s; dx++) {
      const i = ((cz * s + dz) * 512 + cx * s + dx) * 6;
      const y = dv.getInt16(i, true);
      if (y === EMPTY) continue;
      if (y > top) top = y;
      r += raw[4 + i + 2]; g += raw[4 + i + 3]; b += raw[4 + i + 4]; k++;
    }
    if (!k) continue;
    const c = cz * n + cx;
    h[c] = top;
    // Цвет чуть огрублён: соседние почти одинаковые столбцы склеиваются в один прямоугольник.
    col[c] = (((r / k) & 0xf8) << 16) | (((g / k) & 0xf8) << 8) | ((b / k) & 0xf8);
  }
  const out: number[] = [];
  const quad = (p: number[][], c: number, shade: number) => {
    const rr = ((c >> 16) & 255) * shade / 255, gg = ((c >> 8) & 255) * shade / 255, bb = (c & 255) * shade / 255;
    for (const v of p) out.push(v[0], v[1], v[2], rr, gg, bb);
  };
  // Верх: жадное склеивание одинаковых по высоте и цвету клеток.
  const used = new Uint8Array(n * n);
  for (let z = 0; z < n; z++) for (let x = 0; x < n; x++) {
    const i = z * n + x;
    if (used[i] || h[i] === EMPTY) continue;
    const same = (j: number) => !used[j] && h[j] === h[i] && col[j] === col[i];
    let w = 1;
    while (x + w < n && same(i + w)) w++;
    let d = 1;
    outer: while (z + d < n) {
      for (let k = 0; k < w; k++) if (!same(i + d * n + k)) break outer;
      d++;
    }
    for (let dz = 0; dz < d; dz++) for (let k = 0; k < w; k++) used[i + dz * n + k] = 1;
    const y = h[i], x0 = x * s, z0 = z * s, x1 = (x + w) * s, z1 = (z + d) * s;
    quad([[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]], col[i], 1);
  }
  // Стенки: где сосед ниже (или пуст — тогда стенка на 8 блоков вниз).
  const side = (x: number, z: number, dx: number, dz: number, shade: number) => {
    const i = z * n + x, y = h[i];
    const nx = x + dx, nz = z + dz;
    const inside = nx >= 0 && nz >= 0 && nx < n && nz < n;
    const ny = inside ? h[nz * n + nx] : EMPTY;
    if (ny !== EMPTY && ny >= y) return;
    const bottom = ny === EMPTY ? y - (inside ? 8 : 16) : ny;
    let a: number[], b: number[];
    if (dx === 1) { a = [(x + 1) * s, 0, z * s]; b = [(x + 1) * s, 0, (z + 1) * s]; }
    else if (dx === -1) { a = [x * s, 0, (z + 1) * s]; b = [x * s, 0, z * s]; }
    else if (dz === 1) { a = [(x + 1) * s, 0, (z + 1) * s]; b = [x * s, 0, (z + 1) * s]; }
    else { a = [x * s, 0, z * s]; b = [(x + 1) * s, 0, z * s]; }
    quad([[a[0], y, a[2]], [a[0], bottom, a[2]], [b[0], bottom, b[2]], [b[0], y, b[2]]], col[i], shade);
  };
  for (let z = 0; z < n; z++) for (let x = 0; x < n; x++) {
    if (h[z * n + x] === EMPTY) continue;
    side(x, z, 1, 0, 0.62); side(x, z, -1, 0, 0.62); side(x, z, 0, 1, 0.8); side(x, z, 0, -1, 0.8);
  }
  return { data: new Float32Array(out), quads: out.length / 24, heights: h };
}

export class MapEngine {
  private gl: WebGL2RenderingContext;
  private colProg: WebGLProgram;
  private hiProg: WebGLProgram;
  private tex: WebGLTexture | null = null;
  private rows = 64;
  private index: WebGLBuffer;
  private indexQuads = 0;
  private regions = new Map<string, Mesh & { s: number }>();
  private heights = new Map<string, { s: number; h: Int16Array }>();
  private tiles = new Map<string, Mesh>();
  private pending = new Set<string>();
  private failed = new Set<string>();
  private gen = 0;
  private frame = 0;
  private dirty = true;
  private hole: number[] | null = null;
  private fog = [0.04, 0.07, 0.06];
  dim = "minecraft:overworld";
  regionList: [number, number][] = [];
  cam: Camera = { x: 0, y: 64, z: 0, dist: 300, yaw: 0.6, pitch: 0.9 };
  onChange?: () => void;
  onProgress?: (loading: number) => void;
  onDraw?: () => void;

  constructor(private canvas: HTMLCanvasElement, private src: MapSource) {
    const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
    if (!gl) throw new Error("webgl2");
    this.gl = gl;
    this.colProg = compile(gl, COL_VS, COL_FS);
    this.hiProg = compile(gl, HI_VS, HI_FS);
    this.index = gl.createBuffer()!;
    const bg = getComputedStyle(canvas).getPropertyValue("--bg").trim();
    const m = /^#([0-9a-f]{6})$/i.exec(bg);
    if (m) { const v = parseInt(m[1], 16); this.fog = [(v >> 16) / 255, ((v >> 8) & 255) / 255, (v & 255) / 255]; }
  }

  async init() {
    const buf = await this.src.atlas();
    const bmp = await createImageBitmap(new Blob([buf], { type: "image/png" }));
    const gl = this.gl;
    this.tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.tex);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, bmp);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    this.rows = bmp.height / 16;
    bmp.close();
    this.loop();
  }

  setDim(dim: string, regions: [number, number][]) {
    this.dim = dim;
    this.regionList = regions;
    this.gen++;
    for (const m of [...this.regions.values(), ...this.tiles.values()]) this.free(m);
    this.regions.clear(); this.tiles.clear(); this.heights.clear(); this.pending.clear(); this.failed.clear();
    this.hole = null;
    this.dirty = true;
  }

  destroy() {
    cancelAnimationFrame(this.frame);
    this.gen++;
    for (const m of [...this.regions.values(), ...this.tiles.values()]) this.free(m);
    this.gl.getExtension("WEBGL_lose_context")?.loseContext();
  }

  touch() { this.dirty = true; this.onChange?.(); }

  /** Высота земли в точке (по загруженной дальней карте). */
  groundAt(x: number, z: number): number | null {
    const rx = Math.floor(x / 512), rz = Math.floor(z / 512);
    const e = this.heights.get(`${rx},${rz}`);
    if (!e) return null;
    const n = 512 / e.s;
    const cx = Math.floor((x - rx * 512) / e.s), cz = Math.floor((z - rz * 512) / e.s);
    const v = e.h[cz * n + cx];
    return v === -32768 ? null : v;
  }

  private free(m: Mesh) { this.gl.deleteVertexArray(m.vao); this.gl.deleteBuffer(m.buf); }

  private ensureIndex(quads: number) {
    if (quads <= this.indexQuads) return;
    const n = Math.max(quads, this.indexQuads * 2, 65536);
    const idx = new Uint32Array(n * 6);
    for (let q = 0; q < n; q++) {
      const v = q * 4, i = q * 6;
      idx[i] = v; idx[i + 1] = v + 1; idx[i + 2] = v + 2; idx[i + 3] = v; idx[i + 4] = v + 2; idx[i + 5] = v + 3;
    }
    const gl = this.gl;
    gl.bindVertexArray(null);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.index);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, idx, gl.STATIC_DRAW);
    this.indexQuads = n;
    // Индексный буфер привязан к каждому VAO: обновить у всех.
    for (const m of [...this.regions.values(), ...this.tiles.values()]) {
      gl.bindVertexArray(m.vao);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.index);
    }
    gl.bindVertexArray(null);
  }

  private colMesh(data: Float32Array, quads: number, ox: number, oz: number): Mesh {
    const gl = this.gl;
    this.ensureIndex(quads);
    const vao = gl.createVertexArray()!, buf = gl.createBuffer()!;
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
    const pos = gl.getAttribLocation(this.colProg, "aPos"), colr = gl.getAttribLocation(this.colProg, "aCol");
    gl.enableVertexAttribArray(pos); gl.vertexAttribPointer(pos, 3, gl.FLOAT, false, 24, 0);
    gl.enableVertexAttribArray(colr); gl.vertexAttribPointer(colr, 3, gl.FLOAT, false, 24, 12);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.index);
    gl.bindVertexArray(null);
    return { vao, buf, quads, ox, oz };
  }

  private hiMesh(bytes: ArrayBuffer, ox: number, oz: number): Mesh | null {
    const dv = new DataView(bytes);
    if (bytes.byteLength < 12 || dv.getUint32(0, true) !== 0x31485841) return null; // "AXH1"
    const op = dv.getUint32(4, true), tr = dv.getUint32(8, true);
    const quads = (op + tr) / 4;
    if (bytes.byteLength !== 12 + (op + tr) * 24) return null;
    const gl = this.gl;
    this.ensureIndex(quads);
    const vao = gl.createVertexArray()!, buf = gl.createBuffer()!;
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Uint8Array(bytes, 12), gl.STATIC_DRAW);
    const p = this.hiProg, at = (n: string) => gl.getAttribLocation(p, n);
    gl.enableVertexAttribArray(at("aPos")); gl.vertexAttribPointer(at("aPos"), 3, gl.FLOAT, false, 24, 0);
    gl.enableVertexAttribArray(at("aUv")); gl.vertexAttribPointer(at("aUv"), 2, gl.UNSIGNED_SHORT, true, 24, 12);
    gl.enableVertexAttribArray(at("aCol")); gl.vertexAttribPointer(at("aCol"), 4, gl.UNSIGNED_BYTE, true, 24, 16);
    gl.enableVertexAttribArray(at("aAnim")); gl.vertexAttribPointer(at("aAnim"), 2, gl.UNSIGNED_BYTE, false, 24, 20);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.index);
    gl.bindVertexArray(null);
    return { vao, buf, quads: op / 4, extra: tr / 4, ox, oz };
  }

  /** Что подгрузить: регионы вокруг камеры (ближние подробнее) и плитки у самой камеры. */
  private schedule() {
    const c = this.cam;
    const radius = Math.max(1024, Math.min(16000, c.dist * 5));
    const want: { key: string; d: number; run: () => Promise<void> }[] = [];
    for (const [rx, rz] of this.regionList) {
      const d = Math.hypot(rx * 512 + 256 - c.x, rz * 512 + 256 - c.z);
      const key = `${rx},${rz}`;
      if (d > radius * 1.5) {
        const m = this.regions.get(key);
        if (m) { this.free(m); this.regions.delete(key); this.heights.delete(key); this.dirty = true; }
        continue;
      }
      if (d > radius) continue;
      const s = d < 1100 && c.dist < 900 ? 2 : 8;
      if (this.regions.get(key)?.s === s || this.failed.has(`c${key}`)) continue;
      // Регион без дальней карты — первым: сначала общий вид, потом подробности.
      want.push({
        key: `c${key}:${s}`, d: this.regions.has(key) ? d : d - 1e6, run: async () => {
          const gen = this.gen;
          const raw = new Uint8Array(await this.src.columns(this.dim, rx, rz));
          if (gen !== this.gen || raw.length !== 4 + 512 * 512 * 6) return;
          const { data, quads, heights } = columnMesh(raw, s);
          const old = this.regions.get(key);
          if (old) this.free(old);
          this.regions.set(key, { ...this.colMesh(data, quads, rx * 512, rz * 512), s });
          const prev = this.heights.get(key);
          if (!prev || prev.s >= s) this.heights.set(key, { s, h: heights });
        },
      });
    }
    // Ближние плитки.
    let hole: number[] | null = null;
    if (c.dist < HIRES_DIST) {
      const tx = Math.floor(c.x / TILE), tz = Math.floor(c.z / TILE);
      let all = true;
      for (let dz = -HIRES_R; dz <= HIRES_R; dz++) for (let dx = -HIRES_R; dx <= HIRES_R; dx++) {
        const x = tx + dx, z = tz + dz, key = `${x},${z}`;
        if (this.tiles.has(key) || this.failed.has(`h${key}`)) continue;
        all = false;
        want.push({
          key: `h${key}`, d: Math.hypot(dx, dz) * TILE, run: async () => {
            const gen = this.gen;
            const b = await this.src.hires(this.dim, x, z);
            if (gen !== this.gen) return;
            const m = this.hiMesh(b, x * TILE, z * TILE);
            if (m) this.tiles.set(key, m); else this.failed.add(`h${key}`);
          },
        });
      }
      if (all) hole = [(tx - HIRES_R) * TILE, (tz - HIRES_R) * TILE, (tx + HIRES_R + 1) * TILE, (tz + HIRES_R + 1) * TILE];
      for (const [key, m] of this.tiles) {
        const [x, z] = key.split(",").map(Number);
        if (Math.abs(x - tx) > HIRES_R + 2 || Math.abs(z - tz) > HIRES_R + 2) { this.free(m); this.tiles.delete(key); }
      }
    }
    if (hole || c.dist >= HIRES_DIST) this.hole = hole;
    want.sort((a, b) => a.d - b.d);
    for (const w of want) {
      if (this.pending.size >= 4) break;
      if (this.pending.has(w.key)) continue;
      this.pending.add(w.key);
      w.run()
        .catch(() => this.failed.add(w.key.split(":")[0]))
        .finally(() => { this.pending.delete(w.key); this.dirty = true; this.onProgress?.(this.pending.size); });
    }
    this.onProgress?.(this.pending.size);
  }

  private lastSchedule = 0;
  private loop = () => {
    this.frame = requestAnimationFrame(this.loop);
    const now = performance.now();
    if (now - this.lastSchedule > 200) { this.lastSchedule = now; this.schedule(); }
    // Цель камеры плавно садится на землю.
    const g = this.groundAt(this.cam.x, this.cam.z);
    if (g !== null && Math.abs(g - this.cam.y) > 0.3) { this.cam.y += (g - this.cam.y) * 0.25; this.dirty = true; }
    // Анимация воды и огня — только у камеры; без неё кадр рисуется при изменениях.
    if (!this.dirty && !(this.hole && this.tiles.size)) return;
    this.dirty = false;
    this.draw(now);
  };

  private draw(now: number) {
    const gl = this.gl, cv = this.canvas;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.round(cv.clientWidth * dpr)), h = Math.max(1, Math.round(cv.clientHeight * dpr));
    if (cv.width !== w || cv.height !== h) { cv.width = w; cv.height = h; }
    gl.viewport(0, 0, w, h);
    gl.clearColor(this.fog[0], this.fog[1], this.fog[2], 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.disable(gl.CULL_FACE);
    const c = this.cam;
    // Начало координат — у камеры: числа во float остаются маленькими даже далеко от центра мира.
    const ox = Math.floor(c.x), oz = Math.floor(c.z);
    const eye = [
      c.x - ox + c.dist * Math.cos(c.pitch) * Math.sin(c.yaw),
      c.y + c.dist * Math.sin(c.pitch),
      c.z - oz + c.dist * Math.cos(c.pitch) * Math.cos(c.yaw),
    ];
    const proj = perspective(0.9, w / h, Math.max(0.5, c.dist * 0.01), c.dist * 12 + 6000);
    const mvp = mul(proj, lookAt(eye, [c.x - ox, c.y, c.z - oz]));
    const fogR = [c.dist * 3 + 800, c.dist * 10 + 5000];

    gl.useProgram(this.colProg);
    const cu = (n: string) => gl.getUniformLocation(this.colProg, n);
    gl.uniformMatrix4fv(cu("uMvp"), false, mvp);
    const hole = this.hole ? [this.hole[0] - ox, this.hole[1] - oz, this.hole[2] - ox, this.hole[3] - oz] : [0, 0, 0, 0];
    gl.uniform4fv(cu("uHole"), hole);
    gl.uniform3fv(cu("uFog"), this.fog);
    gl.uniform2fv(cu("uFogR"), fogR);
    for (const m of this.regions.values()) {
      gl.uniform3f(cu("uOff"), m.ox - ox, 0, m.oz - oz);
      gl.bindVertexArray(m.vao);
      gl.drawElements(gl.TRIANGLES, m.quads * 6, gl.UNSIGNED_INT, 0);
    }
    if (this.hole && this.tex) {
      gl.useProgram(this.hiProg);
      const hu = (n: string) => gl.getUniformLocation(this.hiProg, n);
      gl.uniformMatrix4fv(hu("uMvp"), false, mvp);
      gl.uniform1f(hu("uTicks"), now / 50);
      gl.uniform1f(hu("uRows"), this.rows);
      gl.uniform3fv(hu("uFog"), this.fog);
      gl.uniform2fv(hu("uFogR"), fogR);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, this.tex);
      gl.uniform1i(hu("uTex"), 0);
      const [hx0, hz0, hx1, hz1] = this.hole;
      const inside = (m: Mesh) => m.ox >= hx0 && m.oz >= hz0 && m.ox < hx1 && m.oz < hz1;
      gl.uniform1f(hu("uCut"), 0.5);
      for (const m of this.tiles.values()) {
        if (!m.quads || !inside(m)) continue;
        gl.uniform3f(hu("uOff"), m.ox - ox, 0, m.oz - oz);
        gl.bindVertexArray(m.vao);
        gl.drawElements(gl.TRIANGLES, m.quads * 6, gl.UNSIGNED_INT, 0);
      }
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
      gl.depthMask(false);
      gl.uniform1f(hu("uCut"), 0.01);
      for (const m of this.tiles.values()) {
        if (!m.extra || !inside(m)) continue;
        gl.uniform3f(hu("uOff"), m.ox - ox, 0, m.oz - oz);
        gl.bindVertexArray(m.vao);
        gl.drawElements(gl.TRIANGLES, m.extra * 6, gl.UNSIGNED_INT, m.quads * 6 * 4);
      }
      gl.depthMask(true);
      gl.disable(gl.BLEND);
    }
    gl.bindVertexArray(null);
    this.mvp = mvp;
    this.origin = [ox, oz];
    this.onDraw?.();
  }

  private mvp: Float32Array | null = null;
  private origin = [0, 0];

  /** Точка мира → пиксели окна (или null, если за камерой). */
  project(x: number, y: number, z: number): [number, number] | null {
    const m = this.mvp;
    if (!m) return null;
    const px = x - this.origin[0], pz = z - this.origin[1];
    const cx = m[0] * px + m[4] * y + m[8] * pz + m[12];
    const cy = m[1] * px + m[5] * y + m[9] * pz + m[13];
    const cw = m[3] * px + m[7] * y + m[11] * pz + m[15];
    if (cw <= 0) return null;
    return [(cx / cw * 0.5 + 0.5) * this.canvas.clientWidth, (1 - (cy / cw * 0.5 + 0.5)) * this.canvas.clientHeight];
  }
}
