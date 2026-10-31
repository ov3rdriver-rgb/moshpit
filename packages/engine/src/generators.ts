// Generators: pictures made from settings instead of a file (a solid colour, a gradient, text). A generator
// is a media item with `generator` set; the host draws it at the comp's size through `drawGenerator`, and
// its hash follows its settings so every cache refreshes when they change.
import { color, enumP, num, resolveParams, text, type ParamSchema, type Resolved } from './params';
import { hashStr } from './rng';
import type { Ctx2D, Gradient2D } from './types';
import type { GeneratorSpec } from './timeline';

export interface GeneratorDef<P extends ParamSchema = ParamSchema> {
  type: string;
  label: string;
  params: P;
  /** Draw into a W×H context. `k` is the resolution scale (long side / 1024), as for effects. */
  draw(x: Ctx2D, W: number, H: number, p: Resolved<P>, k: number): void;
}

const define = <P extends ParamSchema>(d: GeneratorDef<P>): GeneratorDef<P> => d;

/** Fill the frame with a flat colour. */
export const solid = define({
  type: 'solid',
  label: 'Solid colour',
  params: { color: color('Colour', '#ff45d6'), alpha: num('Opacity', 0, 1, 1, 0.01) },
  draw(x, W, H, p) {
    x.globalAlpha = p.alpha;
    x.fillStyle = p.color;
    x.fillRect(0, 0, W, H);
  },
});

/** A two-colour gradient, linear at an angle or radial from a point. */
export const gradient = define({
  type: 'gradient',
  label: 'Gradient',
  params: {
    shape: enumP('Shape', ['linear', 'radial'], 'linear'),
    from: color('From', '#13163a'),
    to: color('To', '#ff8a5b'),
    angle: num('Angle°', 0, 360, 90, 1, { when: (p) => p.shape === 'linear' }),
    cx: num('Centre X', 0, 1, 0.5, 0.01, { when: (p) => p.shape === 'radial' }),
    cy: num('Centre Y', 0, 1, 0.5, 0.01, { when: (p) => p.shape === 'radial' }),
    radius: num('Radius', 0.05, 2, 0.7, 0.01, { when: (p) => p.shape === 'radial' }),
    mid: num('Midpoint', 0.05, 0.95, 0.5, 0.01),
  },
  draw(x, W, H, p) {
    let g: Gradient2D;
    if (p.shape === 'linear') {
      // The gradient line runs through the centre, long enough to cover the corners at any angle.
      const a = (p.angle * Math.PI) / 180,
        r = Math.hypot(W, H) / 2,
        dx = Math.cos(a) * r,
        dy = Math.sin(a) * r;
      g = x.createLinearGradient(W / 2 - dx, H / 2 - dy, W / 2 + dx, H / 2 + dy);
    } else g = x.createRadialGradient(p.cx * W, p.cy * H, 0, p.cx * W, p.cy * H, p.radius * Math.max(W, H));
    g.addColorStop(0, p.from);
    g.addColorStop(p.mid, mixHex(p.from, p.to, 0.5));
    g.addColorStop(1, p.to);
    x.fillStyle = g;
    x.fillRect(0, 0, W, H);
  },
});

const GENERIC_FONTS = new Set(['serif', 'sans-serif', 'monospace', 'cursive', 'fantasy', 'system-ui', 'ui-serif', 'ui-sans-serif', 'ui-monospace']);
/** A font name as CSS wants it: family names quoted (a comma-separated stack is passed through), generics bare. */
export function fontFamily(name: string) {
  const n = name.trim() || 'sans-serif';
  if (n.includes(',') || n.startsWith('"') || n.startsWith("'")) return n;
  return GENERIC_FONTS.has(n.toLowerCase()) ? n.toLowerCase() : `"${n.replace(/"/g, '')}"`;
}

/** Text on a transparent (or coloured) background. Lines break on newlines. */
export const textGen = define({
  type: 'text',
  label: 'Text',
  params: {
    text: text('Text', 'MOSHPIT', { multiline: true }),
    // Any installed font by name (the host offers the installed ones as completions).
    font: text('Font', 'Impact', { suggest: 'fonts' }),
    size: num('Size', 8, 600, 160, 1),
    weight: enumP('Weight', ['normal', 'bold'], 'normal'),
    color: color('Colour', '#ffffff'),
    align: enumP('Align', ['left', 'center', 'right'], 'center'),
    x: num('Position X', 0, 1, 0.5, 0.005),
    y: num('Position Y', 0, 1, 0.5, 0.005),
    spacing: num('Line spacing', 0.6, 2.5, 1.1, 0.05),
    tracking: num('Tracking', -0.2, 1, 0, 0.01),
    bg: color('Background', '#000000'),
    bgAlpha: num('Background opacity', 0, 1, 0, 0.01),
  },
  draw(x, W, H, p, k) {
    if (p.bgAlpha > 0) {
      x.globalAlpha = p.bgAlpha;
      x.fillStyle = p.bg;
      x.fillRect(0, 0, W, H);
      x.globalAlpha = 1;
    }
    const size = Math.max(1, p.size * k),
      lines = p.text.split('\n'),
      lh = size * p.spacing;
    x.font = `${p.weight} ${size}px ${fontFamily(p.font)}`;
    x.fillStyle = p.color;
    x.textAlign = p.align;
    x.textBaseline = 'middle';
    (x as unknown as { letterSpacing?: string }).letterSpacing = `${p.tracking * size}px`;
    const x0 = p.x * W,
      y0 = p.y * H - ((lines.length - 1) * lh) / 2;
    lines.forEach((line, i) => x.fillText(line, x0, y0 + i * lh));
  },
});

export const GENERATORS: Record<string, GeneratorDef> = {
  solid: solid as unknown as GeneratorDef,
  gradient: gradient as unknown as GeneratorDef,
  text: textGen as unknown as GeneratorDef,
};
export const GENERATOR_LIST = Object.values(GENERATORS);

/** A media hash for a generator: its settings and the size it was made at, so caches follow edits. */
export const generatorHash = (g: GeneratorSpec, w: number, h: number) =>
  `gen-${g.type}-${w}x${h}-${hashStr(JSON.stringify(resolveParams(GENERATORS[g.type]?.params ?? {}, g.params))).toString(16)}`;

/** Draw a generator into a W×H context (the host's canvas), at any size: settings are authored at 1024 px. */
export function drawGenerator(x: Ctx2D, W: number, H: number, g: GeneratorSpec) {
  const def = GENERATORS[g.type];
  if (!def) return;
  def.draw(x, W, H, resolveParams(def.params, g.params), Math.max(W, H) / 1024);
}

function mixHex(a: string, b: string, t: number) {
  const c = (h: string, i: number) => parseInt(h.slice(1 + i * 2, 3 + i * 2), 16) || 0;
  const v = (i: number) =>
    Math.round(c(a, i) * (1 - t) + c(b, i) * t)
      .toString(16)
      .padStart(2, '0');
  return `#${v(0)}${v(1)}${v(2)}`;
}
