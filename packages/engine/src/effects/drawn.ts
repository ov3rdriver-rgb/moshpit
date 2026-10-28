// Effects that draw through the host Raster (Canvas 2D), ported from prototype/moshpit.html.
import { bool, color, defineEffect, enumP, num, source, text } from '../params';
import { mulberry32 } from '../rng';
import type { FaceMesh, Frame, Raster } from '../types';
import { clamp, COLOR_NAMES, COLORS, components, hex2rgb, hsv, isSkin, lumOf, rgb2hex, u32, wrap } from '../util';
import { sortRuns, sortScratch } from './pixel';

const BLENDS = ['difference', 'screen', 'lighter', 'exclusion', 'hue', 'overlay', 'color-dodge'] as const;

/* --- echo feedback --- */
export const echo = defineEffect({
  type: 'echo', label: 'Echo feedback', backend: 'cpu',
  params: {
    copies: num('Copies', 1, 12, 4),
    scale: num('Scale %/copy', -12, 12, 3, 0.1),
    rot: num('Rotate°/copy', -12, 12, 1.5, 0.1),
    dx: num('Drift X', -80, 80, 10),
    dy: num('Drift Y', -80, 80, 0),
    op: enumP('Blend', BLENDS, 'difference'),
    alpha: num('Opacity', 0, 1, 0.6, 0.01),
  },
  run(img, p, { k, raster }) {
    const W = img.width, H = img.height, c = raster.fromFrame(img), base = raster.fromFrame(img), x = raster.ctx(c);
    x.globalCompositeOperation = p.op;
    for (let i = 1; i <= p.copies; i++) {
      x.save();
      x.globalAlpha = p.alpha * (1 - (i - 1) / (p.copies + 1));
      x.translate(W / 2 + p.dx * k * i, H / 2 + p.dy * k * i);
      x.rotate((p.rot * i * Math.PI) / 180);
      const s = 1 + (p.scale / 100) * i;
      x.scale(s, s);
      x.drawImage(base, -W / 2, -H / 2);
      x.restore();
    }
    return raster.toFrame(c);
  },
});

/* --- type labels --- */
export const labels = defineEffect({
  type: 'labels', label: 'Type labels', backend: 'cpu',
  params: {
    text: text('Words', 'Ears, Neck, Hands, Skin, Hair, Head, Legs'),
    count: num('How many', 1, 40, 10),
    size: num('Size', 8, 160, 22),
    font: enumP('Face', ['grotesk', 'mono', 'serif'], 'grotesk'),
    color: enumP('Colour', COLOR_NAMES, 'black'),
    rot: num('Turn 90° chance', 0, 1, 0.3, 0.01),
    tag: bool('Tag background', false),
    glow: bool('Glow', false),
  },
  run(img, p, { rng, k, raster }) {
    const W = img.width, H = img.height;
    const words = String(p.text || '').split(',').map((s) => s.trim()).filter(Boolean);
    if (!words.length) return img;
    const c = raster.fromFrame(img), x = raster.ctx(c), sz = Math.max(6, p.size * k), col = COLORS[p.color];
    const fam = p.font === 'mono' ? '"IBM Plex Mono", ui-monospace, monospace'
      : p.font === 'serif' ? 'Georgia, "Times New Roman", serif'
      : '"Helvetica Neue", Helvetica, Arial, sans-serif';
    x.font = `${p.font === 'grotesk' ? 600 : 500} ${sz}px ${fam}`;
    x.textBaseline = 'middle';
    for (let i = 0; i < p.count; i++) {
      const w = words[Math.floor(rng() * words.length)], tw = x.measureText(w).width, turn = rng() < p.rot;
      const px = rng() * (W - (turn ? sz : tw)), py = rng() * (H - (turn ? tw : sz));
      x.save();
      x.translate(px + (turn ? sz / 2 : tw / 2), py + (turn ? tw / 2 : sz / 2));
      if (turn) x.rotate(rng() < 0.5 ? -Math.PI / 2 : Math.PI / 2);
      if (p.tag) { x.fillStyle = 'rgba(255,255,255,.72)'; x.fillRect(-tw / 2 - sz * 0.25, -sz * 0.62, tw + sz * 0.5, sz * 1.24); }
      if (p.glow) { x.shadowColor = col; x.shadowBlur = sz * 0.5; }
      x.fillStyle = col;
      x.textAlign = 'center';
      x.fillText(w, 0, 0);
      x.restore();
    }
    return raster.toFrame(c);
  },
});

/* --- face detection --- */
export type Box = { x: number; y: number; w: number; h: number };
/**
 * Skin-tone blob finder. The prototype's 'auto' mode used Chrome's FaceDetector
 * where present; the engine always uses this finder until MediaPipe (M6). See DECISIONS.md.
 */
export function detectFaces(img: Frame): { how: string; boxes: Box[] } {
  const W = img.width, H = img.height, d = img.data;
  const s = Math.max(1, Math.round(Math.max(W, H) / 140)), gw = Math.floor(W / s), gh = Math.floor(H / s);
  const m = new Uint8Array(gw * gh);
  for (let gy = 0; gy < gh; gy++)
    for (let gx = 0; gx < gw; gx++) {
      const i = (gy * s * W + gx * s) * 4;
      m[gy * gw + gx] = isSkin(d[i], d[i + 1], d[i + 2]) ? 1 : 0;
    }
  const seen = new Uint8Array(m.length), q = new Int32Array(m.length);
  const comps: { n: number; x0: number; x1: number; y0: number; y1: number }[] = [];
  for (let i = 0; i < m.length; i++) {
    if (!m[i] || seen[i]) continue;
    let qh = 0, qt = 0, n = 0, x0 = gw, x1 = 0, y0 = gh, y1 = 0;
    q[qt++] = i;
    seen[i] = 1;
    while (qh < qt) {
      const c = q[qh++], cx = c % gw, cy = (c / gw) | 0;
      n++;
      if (cx < x0) x0 = cx; if (cx > x1) x1 = cx; if (cy < y0) y0 = cy; if (cy > y1) y1 = cy;
      const nb = [cx > 0 ? c - 1 : -1, cx < gw - 1 ? c + 1 : -1, cy > 0 ? c - gw : -1, cy < gh - 1 ? c + gw : -1];
      for (const t of nb) if (t >= 0 && m[t] && !seen[t]) { seen[t] = 1; q[qt++] = t; }
    }
    comps.push({ n, x0, x1, y0, y1 });
  }
  const minN = gw * gh * 0.006;
  const boxes = comps
    .filter((c) => { const bw = c.x1 - c.x0 + 1, bh = c.y1 - c.y0 + 1, asp = bh / bw; return c.n >= minN && c.n / (bw * bh) > 0.33 && asp > 0.55 && asp < 2.6; })
    .sort((a, b) => b.n - a.n).slice(0, 4)
    .map((c) => { const w = (c.x1 - c.x0 + 1) * s; let h = (c.y1 - c.y0 + 1) * s; h = Math.min(h, w * 1.4); return { x: c.x0 * s, y: c.y0 * s, w, h }; });
  return { how: 'skin-tone finder', boxes };
}

/** Put back the original pixels outside the faces' outlines (the 'face mesh' region shape). */
function keepOutlines(img: Frame, before: Uint8ClampedArray, meshes: FaceMesh[], raster: Raster): Frame {
  const c = raster.canvas(img.width, img.height), x = raster.ctx(c);
  x.fillStyle = '#fff';
  for (const m of meshes) {
    x.beginPath();
    m.outline.forEach(([px, py], i) => (i ? x.lineTo(px, py) : x.moveTo(px, py)));
    x.fill();
  }
  const mask = raster.toFrame(c).data, d = img.data;
  for (let i = 0; i < d.length; i += 4) if (mask[i + 3] < 128) { d[i] = before[i]; d[i + 1] = before[i + 1]; d[i + 2] = before[i + 2]; d[i + 3] = before[i + 3]; }
  return img;
}

/** The tracker's 'face mesh' mode: MediaPipe's 478-point mesh, its edges and a label per face. */
async function drawFaceMesh(img: Frame, raster: Raster, col: string, lw: number, fs: number, labels: boolean, note: (m: string) => void) {
  if (!raster.vision) {
    note('face mesh needs the app (no vision model here)');
    return img;
  }
  const meshes = await raster.vision.faces(img).catch((e: unknown) => {
    note(`face model unavailable: ${e instanceof Error ? e.message : e}`);
    return null;
  });
  if (!meshes) return img;
  const edges = raster.vision.meshEdges;
  note(`${meshes.length} face${meshes.length === 1 ? '' : 's'} · face mesh`);
  const c = raster.fromFrame(img), x = raster.ctx(c);
  x.strokeStyle = col; x.fillStyle = col; x.lineWidth = lw;
  x.font = `500 ${fs}px "IBM Plex Mono", ui-monospace, monospace`;
  x.textBaseline = 'top';
  meshes.forEach((m, n) => {
    x.beginPath();
    for (const [a, b] of edges) { x.moveTo(m.points[a][0], m.points[a][1]); x.lineTo(m.points[b][0], m.points[b][1]); }
    x.stroke();
    for (const [px, py] of m.points) x.fillRect(px - lw, py - lw, lw * 2, lw * 2);
    if (labels) x.fillText(`FACE ${String(n).padStart(2, '0')}`, m.box.x, m.box.y - fs - 2);
  });
  return raster.toFrame(c);
}

type Blob = { x: number; y: number; w: number; h: number; cx: number; cy: number; hex: string; line: string };

/* --- face glitch --- */
export const face = defineEffect({
  type: 'face', label: 'Face glitch', backend: 'cpu', analysis: ['faces'],
  params: {
    method: enumP('Detector', ['auto', 'skin tone', 'face mesh'], 'auto'),
    action: enumP('Action', ['pixelate', 'melt', 'sort', 'swap', 'invert', 'ghost'], 'melt'),
    size: num('Strength', 2, 120, 40),
    pad: num('Padding %', 0, 80, 15),
    src: source('Swap source', 1, false, { when: (p) => p.action === 'swap' }),
    outline: bool('Show boxes', false),
  },
  async run(img, p, { rng, k, sources, raster, note }) {
    const W = img.width, H = img.height;
    // MediaPipe's face mesh where the host has it ('auto', as the prototype used a native detector where present);
    // 'face mesh' also limits the glitch to the face outline. Otherwise the skin-tone finder.
    // A model that can't load (no app resources) falls back to the skin-tone finder.
    // 'face mesh' needs the landmarker (the glitch stays inside the outline); 'auto' only needs boxes, which the
    // detector finds in a few milliseconds instead of the mesh's tens. No model at all: the skin-tone finder.
    const meshes = p.method === 'face mesh' && raster.vision ? await raster.vision.faces(img).catch(() => null) : null;
    const found = !meshes && p.method === 'auto' && raster.vision?.faceBoxes ? await raster.vision.faceBoxes(img).catch(() => null) : null;
    const fallbackMesh = !meshes && !found && p.method === 'auto' && raster.vision && !raster.vision.faceBoxes ? await raster.vision.faces(img).catch(() => null) : null;
    const { how, boxes } = meshes
      ? { how: 'face mesh', boxes: meshes.map((m) => m.box) }
      : found
        ? { how: 'face detector', boxes: found }
        : fallbackMesh
          ? { how: 'face mesh', boxes: fallbackMesh.map((m) => m.box) }
          : detectFaces(img);
    note(`${boxes.length} face${boxes.length === 1 ? '' : 's'} · ${how}${p.method === 'face mesh' && !meshes ? ' (no face mesh here)' : ''}`);
    if (!boxes.length) return img;
    const before = p.method === 'face mesh' && meshes ? img.data.slice() : null;
    let u = u32(img);
    const strength = Math.max(2, Math.round(p.size * k));
    const B = boxes.map((b) => {
      const px = (b.w * p.pad) / 100, py = (b.h * p.pad) / 100;
      const x0 = clamp(Math.round(b.x - px), 0, W - 1), y0 = clamp(Math.round(b.y - py), 0, H - 1);
      return { x0, y0, x1: clamp(Math.round(b.x + b.w + px), x0 + 1, W), y1: clamp(Math.round(b.y + b.h + py), y0 + 1, H) };
    });
    type R = (typeof B)[number];
    const inEll = (b: R, x: number, y: number) => {
      const cx = (b.x0 + b.x1) / 2, cy = (b.y0 + b.y1) / 2, rx = (b.x1 - b.x0) / 2, ry = (b.y1 - b.y0) / 2;
      const a = (x - cx) / rx, c = (y - cy) / ry;
      return a * a + c * c <= 1;
    };
    if (p.action === 'swap' || p.action === 'ghost') {
      const c = raster.fromFrame(img), x = raster.ctx(c), snap = raster.fromFrame(img);
      for (const b of B) {
        const bw = b.x1 - b.x0, bh = b.y1 - b.y0;
        x.save();
        x.beginPath();
        x.ellipse(b.x0 + bw / 2, b.y0 + bh / 2, bw / 2, bh / 2, 0, 0, Math.PI * 2);
        x.clip();
        if (p.action === 'swap' && sources.length) {
          const sc = sources[wrap(p.src, sources.length)].canvas;
          x.globalAlpha = clamp(0.35 + p.size / 120, 0, 1);
          x.drawImage(sc, 0, 0, W, H, b.x0, b.y0, bw, bh);
        } else {
          x.globalCompositeOperation = 'difference';
          for (let i = 1; i <= 4; i++) {
            x.globalAlpha = 0.55 - i * 0.1;
            x.drawImage(snap, b.x0, b.y0, bw, bh, b.x0 + i * strength * 0.4 * (rng() < 0.5 ? -1 : 1), b.y0, bw, bh);
          }
        }
        x.restore();
      }
      img = raster.toFrame(c);
      u = u32(img);
    } else {
      for (const b of B) {
        if (p.action === 'pixelate') {
          for (let y0 = b.y0; y0 < b.y1; y0 += strength)
            for (let x0 = b.x0; x0 < b.x1; x0 += strength) {
              const v = u[Math.min(H - 1, y0 + (strength >> 1)) * W + Math.min(W - 1, x0 + (strength >> 1))];
              for (let y = y0; y < Math.min(b.y1, y0 + strength); y++)
                for (let x = x0; x < Math.min(b.x1, x0 + strength); x++) if (inEll(b, x, y)) u[y * W + x] = v;
            }
        } else if (p.action === 'melt') {
          const bh = b.y1 - b.y0;
          for (let x = b.x0; x < b.x1; x++) {
            const start = b.y0 + Math.floor(bh * (0.25 + rng() * 0.35)), drip = Math.min(H, b.y1 + Math.floor(rng() * strength * 4)), v0 = start * W + x;
            for (let y = start + 1; y < drip; y++) {
              const t = (y - start) / (drip - start);
              const sy = start + Math.floor((y - start) * (1 - t) * 0.25);
              u[y * W + x] = u[sy * W + x] || u[v0];
            }
          }
        } else if (p.action === 'sort') {
          const L = b.y1 - b.y0, idx = new Int32Array(L), keys = new Uint8Array(L), buf = sortScratch(L);
          for (let x = b.x0; x < b.x1; x++) {
            for (let i = 0; i < L; i++) { idx[i] = (b.y0 + i) * W + x; keys[i] = lumOf(u[idx[i]]); }
            sortRuns(u, idx, keys, L, 0, 255, Math.max(2, strength * 3), rng, false, buf);
          }
        } else if (p.action === 'invert') {
          for (let y = b.y0; y < b.y1; y++)
            for (let x = b.x0; x < b.x1; x++) if (inEll(b, x, y)) { const i = y * W + x; u[i] = (u[i] ^ 0x00ffffff) >>> 0; }
        }
      }
    }
    if (p.outline) {
      const c = raster.fromFrame(img), x = raster.ctx(c);
      x.strokeStyle = '#3ee0ff';
      x.lineWidth = Math.max(1, 2 * k);
      for (const b of B) x.strokeRect(b.x0 + 0.5, b.y0 + 0.5, b.x1 - b.x0, b.y1 - b.y0);
      img = raster.toFrame(c);
    }
    if (before && meshes) img = keepOutlines(img, before, meshes, raster);
    return img;
  },
});

/* --- tracking overlay: feature mesh or blob boxes --- */
type Pt = { x: number; y: number; r: number };
function featurePoints(img: Frame, n: number, ok: (x: number, y: number) => boolean): Pt[] {
  const W = img.width, H = img.height, d = img.data;
  const s = Math.max(1, Math.round(Math.max(W, H) / 320)), gw = Math.floor(W / s), gh = Math.floor(H / s), g = new Float32Array(gw * gh);
  for (let y = 0; y < gh; y++) for (let x = 0; x < gw; x++) { const i = (y * s * W + x * s) * 4; g[y * gw + x] = d[i] * 0.299 + d[i + 1] * 0.587 + d[i + 2] * 0.114; }
  const xx = new Float32Array(gw * gh), yy = new Float32Array(gw * gh), xy = new Float32Array(gw * gh);
  for (let y = 1; y < gh - 1; y++)
    for (let x = 1; x < gw - 1; x++) { const i = y * gw + x, ix = g[i + 1] - g[i - 1], iy = g[i + gw] - g[i - gw]; xx[i] = ix * ix; yy[i] = iy * iy; xy[i] = ix * iy; }
  const cand: Pt[] = [];
  for (let y = 2; y < gh - 2; y++)
    for (let x = 2; x < gw - 2; x++) {
      let a = 0, b = 0, c = 0;
      for (let v = -1; v <= 1; v++) for (let u = -1; u <= 1; u++) { const j = (y + v) * gw + x + u; a += xx[j]; b += yy[j]; c += xy[j]; }
      const r = a * b - c * c - 0.05 * (a + b) ** 2;
      if (r > 0) { const px = x * s + s / 2, py = y * s + s / 2; if (ok(px | 0, py | 0)) cand.push({ x: px, y: py, r }); }
    }
  cand.sort((a, b) => b.r - a.r);
  const rad = Math.max(W, H) / Math.sqrt(n) / 2.2, cell = rad, cols = Math.ceil(W / cell) + 1, grid = new Map<number, Pt[]>(), out: Pt[] = [];
  for (const c of cand) {
    if (out.length >= n) break;
    const cx = Math.floor(c.x / cell), cy = Math.floor(c.y / cell);
    let near = false;
    for (let v = -1; v <= 1 && !near; v++)
      for (let u = -1; u <= 1 && !near; u++) {
        const arr = grid.get((cy + v) * cols + cx + u);
        if (arr) for (const q of arr) if ((q.x - c.x) ** 2 + (q.y - c.y) ** 2 < rad * rad) { near = true; break; }
      }
    if (near) continue;
    out.push(c);
    const key = cy * cols + cx;
    if (!grid.has(key)) grid.set(key, []);
    grid.get(key)!.push(c);
  }
  return out;
}
/** Bowyer-Watson. The jitter that breaks collinear ties is seeded (the prototype used Math.random). */
function delaunay(P: { x: number; y: number }[]) {
  const n = P.length;
  if (n < 3) return [];
  const jitter = mulberry32(1);
  const pts = P.map((p) => ({ x: p.x + jitter() * 1e-3, y: p.y }));
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const p of pts) { x0 = Math.min(x0, p.x); y0 = Math.min(y0, p.y); x1 = Math.max(x1, p.x); y1 = Math.max(y1, p.y); }
  const dm = Math.max(x1 - x0, y1 - y0) * 20 + 10, mx = (x0 + x1) / 2, my = (y0 + y1) / 2;
  pts.push({ x: mx - dm, y: my - dm }, { x: mx, y: my + dm }, { x: mx + dm, y: my - dm });
  type C = { x: number; y: number; r: number };
  const circ = (a: number, b: number, c: number): C => {
    const A = pts[a], B = pts[b], Cc = pts[c], D = 2 * (A.x * (B.y - Cc.y) + B.x * (Cc.y - A.y) + Cc.x * (A.y - B.y));
    if (Math.abs(D) < 1e-12) return { x: 0, y: 0, r: Infinity };
    const a2 = A.x * A.x + A.y * A.y, b2 = B.x * B.x + B.y * B.y, c2 = Cc.x * Cc.x + Cc.y * Cc.y;
    const ux = (a2 * (B.y - Cc.y) + b2 * (Cc.y - A.y) + c2 * (A.y - B.y)) / D, uy = (a2 * (Cc.x - B.x) + b2 * (A.x - Cc.x) + c2 * (B.x - A.x)) / D;
    return { x: ux, y: uy, r: (A.x - ux) ** 2 + (A.y - uy) ** 2 };
  };
  type T = [number, number, number, C];
  let tris: T[] = [[n, n + 1, n + 2, circ(n, n + 1, n + 2)]];
  for (let i = 0; i < n; i++) {
    const p = pts[i], keep: T[] = [], edges = new Map<string, [number, number] | null>();
    for (const t of tris) {
      const c = t[3];
      if ((p.x - c.x) ** 2 + (p.y - c.y) ** 2 < c.r) {
        for (const [a, b] of [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]) {
          const key = a < b ? a + ',' + b : b + ',' + a;
          edges.set(key, edges.has(key) ? null : [a, b]);
        }
      } else keep.push(t);
    }
    for (const e of edges.values()) if (e) keep.push([e[0], e[1], i, circ(e[0], e[1], i)]);
    tris = keep;
  }
  return tris.filter((t) => t[0] < n && t[1] < n && t[2] < n);
}

export const tracker = defineEffect({
  type: 'tracker', label: 'Tracking overlay', backend: 'cpu', analysis: ['faces'],
  // Blob trails read earlier frames (0 frames: none, exactly the prototype's overlay).
  temporal: true, maxHistory: 16,
  historyFor: (p) => (p.mode === 'blobs' ? Math.max(0, Math.round(Number(p.trail) || 0)) : 0),
  params: {
    mode: enumP('Mode', ['mesh', 'blobs', 'points + lines', 'face mesh'], 'mesh'),
    region: enumP('Region', ['whole frame', 'faces only', 'cut-out only'], 'whole frame'),
    points: num('Points', 8, 300, 90, 1, { when: (p) => p.mode !== 'blobs' }),
    link: num('Max line length', 20, 700, 170, 1, { when: (p) => p.mode !== 'blobs' }),
    from: enumP('Blobs from', ['bright', 'dark', 'skin', 'colour', 'every colour', 'cut-out'], 'bright', { when: (p) => p.mode === 'blobs' }),
    target: color('Track colour', '#ff2a2a', { when: (p) => p.mode === 'blobs' && p.from === 'colour' }),
    tol: num('Hue range °', 2, 90, 22, 1, { when: (p) => p.mode === 'blobs' && p.from === 'colour' }),
    groups: num('Colour groups', 2, 12, 6, 1, { when: (p) => p.mode === 'blobs' && p.from === 'every colour' }),
    sat: num('Min saturation', 0, 1, 0.3, 0.01, { when: (p) => p.mode === 'blobs' && (p.from === 'colour' || p.from === 'every colour') }),
    minSize: num('Min blob size', 1, 200, 6, 1, { when: (p) => p.mode === 'blobs' }),
    thr: num('Blob threshold', 0, 255, 175, 1, { when: (p) => p.mode === 'blobs' && (p.from === 'bright' || p.from === 'dark') }),
    count: num('Max blobs', 1, 30, 8, 1, { when: (p) => p.mode === 'blobs' }),
    invert: bool('Invert inside boxes', true, { when: (p) => p.mode === 'blobs' }),
    color: enumP('Line colour', [...COLOR_NAMES, 'blob colour'], 'green'),
    width: num('Line width', 0.5, 6, 1.5, 0.1),
    labels: bool('ID labels', true),
    trail: num('Trail frames', 0, 16, 0, 1, { when: (p) => p.mode === 'blobs' }),
    gate: num('Max jump', 4, 400, 80, 1, { when: (p) => p.mode === 'blobs' && Number(p.trail) > 0 }),
    smooth: num('Smoothing', 0, 4, 1, 1, { when: (p) => p.mode === 'blobs' && Number(p.trail) > 0 }),
  },
  async run(img, p, { k, raster, note, history }) {
    const W = img.width, H = img.height, d = img.data;
    const col: string = p.color === 'blob colour' ? '#39ff6a' : COLORS[p.color];
    const lw = Math.max(0.5, p.width * k), fs = Math.max(9, Math.round(12 * k));
    if (p.mode === 'face mesh') return drawFaceMesh(img, raster, col, lw, fs, p.labels, note);
    let boxes: Box[] | null = null;
    if (p.region === 'faces only') {
      boxes = detectFaces(img).boxes;
      if (!boxes.length) { note('no faces found'); return img; }
    }
    const ok = (x: number, y: number) => {
      if (p.region === 'cut-out only') return d[(y * W + x) * 4 + 3] > 127;
      if (boxes) return boxes.some((b) => x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h);
      return true;
    };
    const c = raster.fromFrame(img), x = raster.ctx(c);
    x.strokeStyle = col; x.fillStyle = col; x.lineWidth = lw;
    x.font = `500 ${fs}px "IBM Plex Mono", ui-monospace, monospace`;
    x.textBaseline = 'top';
    if (p.mode === 'blobs') {
      const findBlobs = (img: Frame) => {
        const d = img.data;
        const s = Math.max(1, Math.round(Math.max(W, H) / 220)), gw = Math.floor(W / s), gh = Math.floor(H / s), m = new Uint8Array(gw * gh);
        const [th] = hsv(...hex2rgb(p.target)), G = p.groups;
        for (let gy = 0; gy < gh; gy++)
          for (let gx = 0; gx < gw; gx++) {
            const i = (gy * s * W + gx * s) * 4, r = d[i], g = d[i + 1], b = d[i + 2], l = r * 0.299 + g * 0.587 + b * 0.114;
            let v = 0;
            if (p.from === 'colour' || p.from === 'every colour') {
              const [h, sa, va] = hsv(r, g, b);
              if (sa >= p.sat && va > 0.12) {
                if (p.from === 'colour') { const dh = Math.abs(h - th); v = Math.min(dh, 360 - dh) <= p.tol ? 1 : 0; }
                else v = 1 + Math.floor((((h + 180 / G) % 360) / 360) * G);
              }
            } else v = (p.from === 'bright' ? l > p.thr : p.from === 'dark' ? l < 255 - p.thr : p.from === 'skin' ? isSkin(r, g, b) : d[i + 3] > 127) ? 1 : 0;
            if (v && !ok(gx * s, gy * s)) v = 0;
            m[gy * gw + gx] = v;
          }
        const { lab, sizes } = components(m, gw, gh), minN = Math.max(1, p.minSize ?? 4);
        type O = { x0: number; x1: number; y0: number; y1: number; sx: number; sy: number; n: number; r: number; g: number; b: number; grp: number };
        const bb = new Map<number, O>();
        for (let i = 0; i < lab.length; i++) {
          const L = lab[i];
          if (!L || !m[i] || sizes[L] < minN) continue;
          const gx = i % gw, gy = (i / gw) | 0;
          let o = bb.get(L);
          if (!o) { o = { x0: gx, x1: gx, y0: gy, y1: gy, sx: 0, sy: 0, n: 0, r: 0, g: 0, b: 0, grp: m[i] }; bb.set(L, o); }
          const j = (gy * s * W + gx * s) * 4;
          o.r += d[j]; o.g += d[j + 1]; o.b += d[j + 2];
          o.x0 = Math.min(o.x0, gx); o.x1 = Math.max(o.x1, gx); o.y0 = Math.min(o.y0, gy); o.y1 = Math.max(o.y1, gy);
          o.sx += gx; o.sy += gy; o.n++;
        }
        const blobs = [...bb.values()].sort((a, b) => b.n - a.n).slice(0, p.count).map((o) => {
          const r = o.r / o.n, g = o.g / o.n, b = o.b / o.n, [h, sa] = hsv(r, g, b);
          const hue = p.from === 'every colour' ? ((o.grp - 1) / G) * 360 : h;
          return {
            x: o.x0 * s, y: o.y0 * s, w: (o.x1 - o.x0 + 1) * s, h: (o.y1 - o.y0 + 1) * s, cx: (o.sx / o.n) * s, cy: (o.sy / o.n) * s,
            hex: rgb2hex(r, g, b), line: sa < 0.12 && p.from !== 'every colour' ? '#ffffff' : `hsl(${Math.round(hue)},100%,58%)`,
          };
        });
        return blobs;
      };
      let blobs: Blob[] = findBlobs(img);
      // Trails: chain each blob back through earlier frames by nearest centroid within the gate.
      const trailN = Math.max(0, Math.round(p.trail ?? 0));
      const ghosts: { b: Blob; age: number }[] = [];
      const chains = new Map<Blob, Blob[]>();
      let ids = blobs.map((_, i) => i + 1), availN = 0;
      if (trailN > 0 && history) {
        const past: Blob[][] = [];
        for (let n = 1; n <= trailN; n++) {
          const f = await history(n);
          if (f) {
            past.push(findBlobs(f));
            availN++;
          } else past.push([]);
        }
        const gate = Math.max(1, (p.gate ?? 80) * k);
        const link = (from: Blob[], to: Blob[]) => {
          const used = new Set<Blob>(), out = new Map<Blob, Blob>();
          for (const a of from) {
            let best: Blob | null = null, bd = gate;
            for (const b of to) {
              const dd = Math.hypot(a.cx - b.cx, a.cy - b.cy);
              if (!used.has(b) && dd < bd) { bd = dd; best = b; }
            }
            if (best) { used.add(best); out.set(a, best); }
          }
          return out;
        };
        // Back-links frame to frame: now → 1 back → 2 back …
        const back: Map<Blob, Blob>[] = [];
        let prev = blobs;
        for (const fr of past) { const l = link(prev, fr); back.push(l); prev = fr; }
        for (const b of blobs) {
          const chain = [b];
          let cur: Blob | undefined = b;
          for (const l of back) { cur = cur && l.get(cur); if (!cur) break; chain.push(cur); }
          chains.set(b, chain);
        }
        // IDs: blobs alive across the whole window are numbered by where they were at its start; newer ones after.
        const order = [...blobs].sort((a, b2) => {
          const ca = chains.get(a)!, cb = chains.get(b2)!;
          return cb.length - ca.length || ca[ca.length - 1].cx - cb[cb.length - 1].cx;
        });
        ids = blobs.map((b) => order.indexOf(b) + 1);
        // Smoothing: average the last few positions.
        const sm = Math.max(0, Math.round(p.smooth ?? 0));
        if (sm > 0)
          blobs = blobs.map((b) => {
            const c = chains.get(b)!.slice(0, sm + 1), dx = c.reduce((t, q) => t + q.cx, 0) / c.length - b.cx, dy = c.reduce((t, q) => t + q.cy, 0) / c.length - b.cy;
            const nb = { ...b, cx: b.cx + dx, cy: b.cy + dy, x: b.x + dx, y: b.y + dy };
            chains.set(nb, chains.get(b)!);
            return nb;
          });
        // Deaths: blobs from 1–3 frames back that no current blob links to fade out as ghosts.
        const linked = new Set([...chains.values()].flatMap((c) => c.slice(1)));
        past.slice(0, 3).forEach((fr, i) => fr.forEach((b) => !linked.has(b) && ghosts.push({ b, age: i + 1 })));
      }
      note(`${blobs.length} blob${blobs.length === 1 ? '' : 's'}${p.from === 'colour' ? ' · ' + p.target : ''}`);
      const byColour = p.color === 'blob colour';
      if (p.invert) {
        x.save(); x.globalCompositeOperation = 'difference'; x.fillStyle = '#fff';
        for (const b of blobs) x.fillRect(b.x, b.y, b.w, b.h);
        x.restore();
      }
      // Trails (fading back in time) and ghosts of lost blobs.
      for (const [b, chain] of chains) {
        if (chain.length < 2) continue;
        const lc = byColour ? b.line : col;
        x.strokeStyle = lc;
        for (let i = 1; i < chain.length; i++) {
          x.globalAlpha = 0.8 * (1 - i / (chain.length + 1));
          x.beginPath();
          x.moveTo(i === 1 ? b.cx : chain[i - 1].cx, i === 1 ? b.cy : chain[i - 1].cy);
          x.lineTo(chain[i].cx, chain[i].cy);
          x.stroke();
        }
      }
      for (const g of ghosts) {
        x.globalAlpha = 0.5 * (1 - g.age / 4);
        x.strokeStyle = byColour ? g.b.line : col;
        x.strokeRect(g.b.x + 0.5, g.b.y + 0.5, g.b.w, g.b.h);
      }
      x.globalAlpha = 1;
      x.strokeStyle = col;
      const sorted = [...blobs].sort((a, b) => a.cx - b.cx);
      x.globalAlpha = 0.7;
      x.beginPath();
      sorted.forEach((b, i) => (i ? x.lineTo(b.cx, b.cy) : x.moveTo(b.cx, b.cy)));
      x.stroke();
      x.globalAlpha = 1;
      blobs.forEach((b, i) => {
        const lc = byColour ? b.line : col;
        // Births fade in over the first few frames of a trail.
        // (Only a blob earlier frames show it wasn't in; at a clip's start nothing is new.)
        const seen = chains.get(b)?.length ?? 1;
        x.globalAlpha = trailN > 0 && seen - 1 < Math.min(availN, 2) ? Math.min(1, seen / 3) : 1;
        x.strokeStyle = lc; x.fillStyle = lc;
        x.strokeRect(b.x + 0.5, b.y + 0.5, b.w, b.h);
        const ch = Math.max(4, 6 * k);
        x.beginPath(); x.moveTo(b.cx - ch, b.cy); x.lineTo(b.cx + ch, b.cy); x.moveTo(b.cx, b.cy - ch); x.lineTo(b.cx, b.cy + ch); x.stroke();
        if (p.labels) {
          const colourTag = p.from === 'colour' || p.from === 'every colour' ? '  ' + b.hex.toUpperCase() : '';
          const t = `ID ${String(ids[i]).padStart(2, '0')}${colourTag}  ${Math.round(b.cx)},${Math.round(b.cy)}`;
          const ly = b.y - fs - 4 < 0 ? b.y + b.h : b.y - fs - 4;
          x.fillRect(b.x, ly, x.measureText(t).width + 8, fs + 4);
          x.fillStyle = lc === '#000000' ? '#fff' : '#000';
          x.fillText(t, b.x + 4, ly + 2);
        }
      });
      x.globalAlpha = 1;
      x.strokeStyle = col; x.fillStyle = col;
    } else {
      const pts = featurePoints(img, p.points, ok), maxL = p.link * k;
      note(`${pts.length} points`);
      x.beginPath();
      if (p.mode === 'mesh') {
        const seen = new Set<string>();
        for (const t of delaunay(pts))
          for (const [a, b] of [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]) {
            const key = a < b ? a + ',' + b : b + ',' + a;
            if (seen.has(key)) continue;
            seen.add(key);
            const A = pts[a], Bp = pts[b];
            if (Math.hypot(A.x - Bp.x, A.y - Bp.y) > maxL) continue;
            x.moveTo(A.x, A.y); x.lineTo(Bp.x, Bp.y);
          }
      } else {
        for (let i = 0; i < pts.length; i++) {
          let best = -1, bd = Infinity;
          for (let j = 0; j < pts.length; j++) {
            if (i === j) continue;
            const dd = Math.hypot(pts[i].x - pts[j].x, pts[i].y - pts[j].y);
            if (dd < bd && dd < maxL) { bd = dd; best = j; }
          }
          if (best >= 0) { x.moveTo(pts[i].x, pts[i].y); x.lineTo(pts[best].x, pts[best].y); }
        }
      }
      x.stroke();
      const r = Math.max(2, 3.2 * k);
      pts.forEach((q, i) => {
        x.beginPath();
        x.arc(q.x, q.y, r, 0, Math.PI * 2);
        if (p.mode === 'mesh') x.stroke(); else x.fill();
        if (p.labels && p.mode !== 'mesh') x.fillText(String(i).padStart(3, '0'), q.x + r + 2, q.y + r);
      });
    }
    return raster.toFrame(c);
  },
});

/* --- JPEG byte corruption --- */
async function jpegInner(img: Frame, raster: Raster, rng: () => number, p: { quality: number; hits: number; passes: number }) {
  // Encode at 1024 px on the long side at most (the size everything is authored at): the 8 px blocks then
  // scale with k like every other size, and a 4K frame pays for a quarter of its pixels.
  const full = Math.max(img.width, img.height), down = full > JPEG_WORK ? JPEG_WORK / full : 1;
  const W = Math.max(1, Math.round(img.width * down)), H = Math.max(1, Math.round(img.height * down));
  let c = raster.fromFrame(img);
  if (down < 1) {
    const small = raster.canvas(W, H);
    raster.ctx(small).drawImage(c, 0, 0, W, H);
    c = small;
  }
  for (let pass = 0; pass < p.passes; pass++) {
    const src = await raster.encodeJpeg(c, p.quality);
    if (!src) break;
    let start = 0;
    for (let i = 0; i < src.length - 3; i++) if (src[i] === 0xff && src[i + 1] === 0xda) { start = i + 2 + ((src[i + 2] << 8) | src[i + 3]); break; }
    if (!start) break;
    let hits = Math.round(p.hits), ok = false;
    for (let a = 0; a < 5 && !ok; a++) {
      const b: Uint8Array = src.slice(), end: number = b.length - 2;
      for (let h = 0; h < hits; h++) {
        const pos = start + Math.floor(rng() * (end - start));
        if (b[pos] === 0xff || b[pos - 1] === 0xff) continue;
        b[pos] = Math.floor(rng() * 255);
      }
      try {
        const im = await raster.decodeImage(b);
        const nc = raster.canvas(W, H), x = raster.ctx(nc);
        x.fillStyle = '#7f7f7f';
        x.fillRect(0, 0, W, H);
        x.drawImage(im, 0, 0, W, H);
        c = nc;
        ok = true;
      } catch {
        hits = Math.max(1, hits >> 1);
      }
    }
  }
  if (down < 1) {
    const big = raster.canvas(img.width, img.height);
    raster.ctx(big).drawImage(c, 0, 0, img.width, img.height);
    c = big;
  }
  return raster.toFrame(c);
}
const JPEG_WORK = 1024;
export const jpeg = defineEffect({
  type: 'jpeg', label: 'JPEG corrupt', backend: 'cpu',
  params: {
    quality: num('Quality', 0.05, 0.95, 0.45, 0.01),
    hits: num('Byte hits', 1, 120, 10),
    passes: num('Passes', 1, 4, 1),
  },
  async run(img, p, { rng, raster }) {
    const n = img.width * img.height, alpha = new Uint8ClampedArray(n);
    let hasA = false;
    for (let i = 0; i < n; i++) { alpha[i] = img.data[i * 4 + 3]; if (alpha[i] < 255) hasA = true; }
    const out = await jpegInner(img, raster, rng, p);
    if (hasA) for (let i = 0; i < n; i++) out.data[i * 4 + 3] = alpha[i];
    return out;
  },
});
