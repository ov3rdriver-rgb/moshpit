// Track: the easy tracker. Pick what to follow (a face, a colour, the brightest or darkest thing), then either
// hold it still, keep it centred, punch in on it, or mark it, and optionally pin another source (a sticker, a
// text generator) to it. Stateless: every frame finds the thing afresh, so scrubbing, parallel rendering and
// exports all agree, and nothing needs setting up beyond a click.
import { bool, color as colorP, defineEffect, enumP, num, source } from '../params';
import type { Canvas, EffectContext, Frame } from '../types';
import { components, hex2rgb, hsv } from '../util';
import { detectFaces } from './drawn';

type Pt = { x: number; y: number; w: number; h: number };

/** The centre of the largest blob of a kind (a colour, bright, dark), in pixels, or null. */
export function findBlob(img: Frame, kind: 'colour' | 'brightest' | 'darkest', hex: string, tol: number): Pt | null {
  const W = img.width, H = img.height, d = img.data;
  const s = Math.max(1, Math.round(Math.max(W, H) / 220)), gw = Math.floor(W / s), gh = Math.floor(H / s), m = new Uint8Array(gw * gh);
  const [th] = hsv(...hex2rgb(hex));
  for (let gy = 0; gy < gh; gy++)
    for (let gx = 0; gx < gw; gx++) {
      const i = (gy * s * W + gx * s) * 4, r = d[i], g = d[i + 1], b = d[i + 2];
      if (d[i + 3] < 128) continue;
      if (kind === 'colour') {
        const [h, sa, va] = hsv(r, g, b);
        if (sa >= 0.3 && va > 0.12) { const dh = Math.abs(h - th); m[gy * gw + gx] = Math.min(dh, 360 - dh) <= tol ? 1 : 0; }
      } else {
        const l = r * 0.299 + g * 0.587 + b * 0.114;
        m[gy * gw + gx] = (kind === 'brightest' ? l > 200 : l < 55) ? 1 : 0;
      }
    }
  const { lab, sizes } = components(m, gw, gh);
  let best = 0;
  for (let L = 1; L < sizes.length; L++) if (sizes[L] > sizes[best]) best = L;
  if (!best || sizes[best] < 3) return null;
  let sx = 0, sy = 0, n = 0, x0 = gw, x1 = 0, y0 = gh, y1 = 0;
  for (let i = 0; i < lab.length; i++)
    if (lab[i] === best) {
      const gx = i % gw, gy = (i / gw) | 0;
      sx += gx; sy += gy; n++;
      x0 = Math.min(x0, gx); x1 = Math.max(x1, gx); y0 = Math.min(y0, gy); y1 = Math.max(y1, gy);
    }
  return { x: ((sx / n) + 0.5) * s, y: ((sy / n) + 0.5) * s, w: (x1 - x0 + 1) * s, h: (y1 - y0 + 1) * s };
}

/** The face nearest the anchor: the host's detector, its landmarker, or the classic skin-blob finder. */
async function findFace(img: Frame, ctx: EffectContext, ax: number, ay: number): Promise<Pt | null> {
  const v = ctx.raster.vision;
  let boxes: { x: number; y: number; w: number; h: number }[] | null = null;
  if (v?.faceBoxes) boxes = await v.faceBoxes(img).catch(() => null);
  if (!boxes && v) boxes = (await v.faces(img).catch(() => null))?.map((f) => f.box) ?? null;
  if (!boxes) boxes = detectFaces(img).boxes;
  if (!boxes.length) return null;
  const centre = boxes.map((b) => ({ x: b.x + b.w / 2, y: b.y + b.h / 2, w: b.w, h: b.h }));
  return centre.sort((a, b) => Math.hypot(a.x - ax, a.y - ay) - Math.hypot(b.x - ax, b.y - ay))[0];
}

export const track = defineEffect({
  type: 'track', label: 'Track', backend: 'cpu', analysis: ['faces'],
  params: {
    what: enumP('Follow', ['face', 'colour', 'brightest', 'darkest'], 'face'),
    target: colorP('Colour', '#ff2a2a', { when: (p) => p.what === 'colour' }),
    tol: num('Hue range °', 2, 90, 22, 1, { when: (p) => p.what === 'colour' }),
    x: num('Anchor X', 0, 1, 0.5, 0.005, { pick: 'x' }),
    y: num('Anchor Y', 0, 1, 0.5, 0.005, { pick: 'y' }),
    action: enumP('Then', ['hold still', 'centre', 'zoom in', 'mark', 'nothing'], 'hold still'),
    zoom: num('Zoom', 1, 6, 2, 0.05, { when: (p) => p.action === 'zoom in' }),
    edge: enumP('Edges', ['clear', 'wrap'], 'clear', { when: (p) => p.action === 'hold still' || p.action === 'centre' }),
    pinOn: bool('Pin a source to it', false),
    pin: source('Pinned source', 1, false, { when: (p) => !!p.pinOn }),
    pinSize: num('Pin size', 0.05, 2, 0.4, 0.01, { when: (p) => !!p.pinOn }),
    pinX: num('Pin offset X', -1, 1, 0, 0.01, { when: (p) => !!p.pinOn }),
    pinY: num('Pin offset Y', -1, 1, 0, 0.01, { when: (p) => !!p.pinOn }),
  },
  async run(img, p, ctx) {
    const W = img.width, H = img.height, { raster, k, note, sources } = ctx, ax = p.x * W, ay = p.y * H;
    const found = p.what === 'face' ? await findFace(img, ctx, ax, ay) : findBlob(img, p.what, p.target, p.tol);
    if (!found) {
      note(p.what === 'face' ? 'no face found' : 'nothing to follow');
      return img;
    }
    note(`${p.what} at ${Math.round((100 * found.x) / W)}%, ${Math.round((100 * found.y) / H)}%`);
    const c = raster.canvas(W, H), x = raster.ctx(c), srcC = raster.fromFrame(img);
    // Where the tracked point ends up after the action (the pin goes there).
    let px = found.x, py = found.y;
    if (p.action === 'hold still' || p.action === 'centre') {
      const tx = p.action === 'centre' ? W / 2 : ax, ty = p.action === 'centre' ? H / 2 : ay;
      const dx = Math.round(tx - found.x), dy = Math.round(ty - found.y);
      if (p.edge === 'wrap') for (let j = -1; j <= 1; j++) for (let i = -1; i <= 1; i++) x.drawImage(srcC, dx + i * W, dy + j * H);
      else x.drawImage(srcC, dx, dy);
      px = found.x + dx; py = found.y + dy;
    } else if (p.action === 'zoom in') {
      x.save();
      x.translate(found.x, found.y);
      x.scale(p.zoom, p.zoom);
      x.translate(-found.x, -found.y);
      x.drawImage(srcC, 0, 0);
      x.restore();
    } else {
      x.drawImage(srcC, 0, 0);
      if (p.action === 'mark') {
        const r = Math.max(found.w, found.h) / 2 + 6 * k;
        x.strokeStyle = '#39ff6a'; x.lineWidth = Math.max(1, 1.5 * k);
        x.beginPath(); x.arc(found.x, found.y, r, 0, Math.PI * 2); x.stroke();
        x.beginPath(); x.moveTo(found.x - r * 1.4, found.y); x.lineTo(found.x + r * 1.4, found.y); x.moveTo(found.x, found.y - r * 1.4); x.lineTo(found.x, found.y + r * 1.4); x.stroke();
      }
    }
    if (p.pinOn && sources.length) {
      // The pinned source, scaled to a fraction of the frame width (keeping its shape), centred on the point.
      const s = sources[((Math.round(p.pin) % sources.length) + sources.length) % sources.length], sc = s.canvas as Canvas;
      const pw = p.pinSize * W, ph = (pw * sc.height) / Math.max(1, sc.width);
      x.drawImage(sc, px + p.pinX * W - pw / 2, py + p.pinY * H - ph / 2, pw, ph);
    }
    return raster.toFrame(c);
  },
});
