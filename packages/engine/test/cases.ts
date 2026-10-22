// Golden cases. Each is a prototype v1 preset; the generator renders it in the prototype,
// the golden test renders it in the engine. Shared by tools/goldens/generate.mjs (via JSON).
type Stack = [string, Record<string, unknown>][];
export interface GoldenCase {
  id: string;
  base: Record<string, unknown>;
  stack: Stack;
}

const SINGLE = { mode: 'single', a: 0 };
const EFFECT_TYPES = [
  'cutout', 'quad', 'drag', 'tracker', 'labels', 'face', 'datamosh', 'jpeg', 'pixelsort', 'rgb', 'slices', 'mirror', 'echo', 'crush', 'noise',
];

export const SEED = 4417;
export const LONG_SIDE = 512;

export const CASES: GoldenCase[] = [
  // Every effect alone, default params.
  ...EFFECT_TYPES.map((t) => ({ id: `fx-${t}`, base: SINGLE, stack: [[t, {}]] as Stack })),
  // Every base-mix mode alone.
  ...['strips', 'blocks', 'collage', 'layer', 'luma key', 'single'].map((m) => ({ id: `base-${m.replace(' ', '-')}`, base: { mode: m }, stack: [] })),
  // Extra coverage for modes the defaults don't reach.
  { id: 'x-cutout-drip', base: SINGLE, stack: [['cutout', {}], ['drag', { dir: 'all four' }]] },
  { id: 'x-face-pixelate', base: SINGLE, stack: [['face', { action: 'pixelate' }]] },
  { id: 'x-face-sort', base: SINGLE, stack: [['face', { action: 'sort' }]] },
  { id: 'x-face-swap', base: SINGLE, stack: [['face', { action: 'swap', outline: true }]] },
  { id: 'x-face-invert', base: SINGLE, stack: [['face', { action: 'invert' }]] },
  { id: 'x-face-ghost', base: SINGLE, stack: [['face', { action: 'ghost' }]] },
  { id: 'x-tracker-points', base: SINGLE, stack: [['tracker', { mode: 'points + lines' }]] },
  { id: 'x-tracker-blobs', base: { mode: 'single', a: 2 }, stack: [['tracker', { mode: 'blobs', from: 'every colour', color: 'blob colour' }]] },
  { id: 'x-tracker-colour', base: { mode: 'single', a: 1 }, stack: [['tracker', { mode: 'blobs', from: 'colour', target: '#ff45d6' }]] },
  { id: 'x-mirror-kaleido', base: SINGLE, stack: [['mirror', { mode: 'kaleido', rot: 30 }]] },
  { id: 'x-slices-rgb', base: SINGLE, stack: [['slices', { mode: 'rgb split' }]] },
  { id: 'x-slices-smear', base: SINGLE, stack: [['slices', { mode: 'smear' }]] },
  { id: 'x-sort-hue', base: { mode: 'single', a: 1 }, stack: [['pixelsort', { key: 'hue', dir: 'horizontal', chunk: 120, rev: true }]] },
  { id: 'x-crush', base: SINGLE, stack: [['crush', { block: 8, levels: 5, mono: true }]] },
  { id: 'x-labels-glow', base: SINGLE, stack: [['labels', { font: 'mono', tag: true, glow: true, color: 'magenta' }]] },
  { id: 'x-jpeg-heavy', base: SINGLE, stack: [['jpeg', { quality: 0.2, hits: 40, passes: 3 }]] },
  { id: 'x-datamosh-src', base: SINGLE, stack: [['datamosh', { motion: 1 }]] },
];

/** Recipes are rendered in full by the generator under id `recipe-<n>`. */
export const RECIPE_NAMES = [
  'Mosaic drip portrait', 'Body-part collage', 'Landmark mesh', 'Blob tracker', 'Colour blob tracker', 'Classic mosh',
];
export const recipeId = (n: string) => 'recipe-' + n.toLowerCase().replace(/[^a-z]+/g, '-');
