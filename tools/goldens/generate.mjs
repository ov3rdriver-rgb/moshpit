// Renders golden PNGs from the reference prototype with headless Chromium.
// Usage: pnpm goldens      (writes packages/engine/test/goldens/)
//
// The prototype's effects live inside a closure, so we serve a copy of the HTML with a
// one-line hook that exposes its internals. prototype/moshpit.html itself is not modified.
import { chromium } from 'playwright';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const outDir = resolve(root, 'packages/engine/test/goldens');
mkdirSync(resolve(outDir, 'sources'), { recursive: true });

// cases.ts is plain enough to load by stripping its types.
const casesSrc = readFileSync(resolve(root, 'packages/engine/test/cases.ts'), 'utf8');
const { CASES, RECIPE_NAMES, SEED, LONG_SIDE, recipeId } = await import(
  'data:text/javascript,' + encodeURIComponent(stripTypes(casesSrc))
);
function stripTypes(s) {
  return s
    .replace(/^type [\s\S]*?;\n/gm, '')
    .replace(/^export interface [\s\S]*?\n}\n/gm, '')
    .replace(/: GoldenCase\[\]/g, '')
    .replace(/ as Stack/g, '')
    .replace(/\(n: string\)/g, '(n)');
}

const BOOT = 'renderAdd();syncTop();renderSources();renderBase();renderStack();doRender();';
let html = readFileSync(resolve(root, 'prototype/moshpit.html'), 'utf8');
if (!html.includes(BOOT)) throw new Error('Prototype boot line not found; update the hook.');
html = html.replace(
  BOOT,
  `window.__mp={state,EFFECTS,BASE,defaults,applyPreset,runPipeline,RECIPES,makeFx,toCanvas,mulberry32};`,
);

const browser = await chromium.launch();
const page = await browser.newPage();
// Fonts: block web fonts so the prototype and the engine tests use the same local fallbacks.
await page.route('**/*', (r) => (r.request().url().startsWith('https://') ? r.abort() : r.continue()));
await page.addInitScript(() => { delete window.FaceDetector; });
await page.route('http://moshpit.test/', (r) => r.fulfill({ contentType: 'text/html', body: html }));
await page.goto('http://moshpit.test/');
await page.waitForFunction(() => !!window.__mp);

const png = (dataUrl) => Buffer.from(dataUrl.split(',')[1], 'base64');

// Sources: the prototype's generated samples, as stored (before fitting to the frame).
const srcs = await page.evaluate(() => window.__mp.state.sources.map((s) => s.canvas.toDataURL('image/png')));
srcs.forEach((d, i) => writeFileSync(resolve(outDir, `sources/src${i}.png`), png(d)));

const render = (preset) =>
  page.evaluate(
    async ({ preset, seed, long }) => {
      const mp = window.__mp;
      mp.applyPreset(preset);
      const r = mp.mulberry32(1);
      Math.random = r; // the prototype's Delaunay jitter; the engine uses the same seeded stream
      const { img } = await mp.runPipeline(long, seed);
      return mp.toCanvas(img).toDataURL('image/png');
    },
    { preset, seed: SEED, long: LONG_SIDE },
  );

const manifest = [];
for (const c of CASES) {
  const preset = { app: 'moshpit', v: 1, seed: SEED, aspect: 'first image', bg: 'transparent', base: c.base, stack: c.stack.map(([type, p]) => ({ type, on: true, p })) };
  writeFileSync(resolve(outDir, `${c.id}.png`), png(await render(preset)));
  manifest.push({ id: c.id, preset });
  process.stdout.write('.');
}
for (const name of RECIPE_NAMES) {
  const preset = await page.evaluate((name) => {
    const R = window.__mp.RECIPES[name];
    return { app: 'moshpit', v: 1, seed: 0, aspect: 'first image', bg: R.bg, base: R.base, stack: R.stack.map(([type, p]) => ({ type, on: true, p })) };
  }, name);
  preset.seed = SEED;
  writeFileSync(resolve(outDir, `${recipeId(name)}.png`), png(await render(preset)));
  manifest.push({ id: recipeId(name), preset, recipe: name });
  process.stdout.write('.');
}
// Param schemas, so the engine's schema can be checked against the prototype's.
const schema = await page.evaluate(() => {
  const strip = (ps) => ps.map(({ k, t, min, max, step, d, o }) => ({ k, t, min, max, step, d, o }));
  const mp = window.__mp, out = { base: strip(mp.BASE.params), effects: {} };
  for (const [t, e] of Object.entries(mp.EFFECTS)) out.effects[t] = { label: e.label, params: strip(e.params) };
  return out;
});
writeFileSync(resolve(outDir, 'schema.json'), JSON.stringify(schema, null, 1));
writeFileSync(resolve(outDir, 'manifest.json'), JSON.stringify({ seed: SEED, longSide: LONG_SIDE, cases: manifest }, null, 1));
console.log(`\n${manifest.length} goldens written to ${outDir}`);
await browser.close();
