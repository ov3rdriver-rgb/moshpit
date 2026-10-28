// Hotspots: time every effect on its own, every track blend, and the temporal effects playing in order, on a
// 1080p clip at the 540p preview, and compare with the recorded baseline (`pnpm hotspots`; `--baseline` records).
// Anything over 25 ms a frame alone can't hold 30 fps on one worker and is flagged; a cost more than 25 % + 3 ms
// above its baseline is a regression and fails the run. Numbers come from the rack's own per-effect trace.
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const here = dirname(fileURLToPath(import.meta.url)), root = join(here, '..');
const ff = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`, 'ffmpeg' + (process.platform === 'win32' ? '.exe' : ''));
const baselineFile = join(here, 'hotspots.json');
const record = process.argv.includes('--baseline');
const HOT = 25, HOT_BLEND = 15, MIN_FPS = 28;

const dir = await mkdtemp(join(tmpdir(), 'moshpit-hot-'));
const clip = join(dir, 'clip.mp4');
execFileSync(ff, ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=s=1920x1080:r=30:d=5', '-c:v', 'mpeg4', '-q:v', '4', clip]);
const app = await electron.launch({ args: [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: clip, MOSHPIT_CONTROL_FILE: join(dir, 'control.json') } });
const menu = (c) => app.evaluate(({ BrowserWindow }, cmd) => BrowserWindow.getAllWindows()[0].webContents.send('menu', cmd), c);
const results = [];
try {
  const page = await app.firstWindow();
  const st = (fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
  const run = (n, a) => page.evaluate(([x, y]) => window.__moshpitRun(x, y), [n, a]);
  await page.waitForFunction(() => /^Rendered/.test(document.querySelector('#status')?.textContent ?? ''));
  await menu('addImages');
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].frames > 1, null, { timeout: 30000 });
  await page.selectOption('#size', '1920x1080');
  await page.selectOption('#preview', '960');
  await page.waitForFunction(() => !document.querySelector('.transport .tag'), null, { timeout: 120000 });
  const comp = await st((s) => s.project.mainComp), clipId = await st((s) => s.project.comps[0].tracks[0].clips[0].id);
  const clearChain = async () => {
    const ids = await st((s) => s.project.comps[0].tracks[0].clips[0].chain.map((f) => f.id));
    for (const id of ids) await run('effect.remove', { effect: id });
  };
  /** Render frames 5–7 one by one through the preview path (one worker) and return the median of a trace key. */
  const scrub = async (key) => {
    const vals = [];
    for (const f of [5, 6, 7]) {
      await page.evaluate((fr) => window.__moshpitSet({ frame: fr, status: { text: 'Rendering…', kind: 'busy' } }), f);
      await page.keyboard.press('ArrowRight');
      await page.waitForFunction((fr) => window.__moshpitState().frame === fr + 1 && /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), f, { timeout: 60000 });
      vals.push((await st((s) => s.times))[key] ?? 0);
    }
    return vals.sort((a, b) => a - b)[1];
  };
  const note = (name, ms, limit) => {
    results.push({ name, ms: +ms.toFixed(1), limit });
    console.log(`${name.padEnd(44)} ${ms.toFixed(1).padStart(7)} ms${ms > limit ? '  ← hot' : ''}`);
  };

  // Every effect alone, default settings.
  const types = await page.evaluate(() => [...document.querySelectorAll('[aria-label="Add effect"] option')].map((o) => o.value).filter(Boolean));
  for (const type of types) {
    await clearChain();
    const id = await run('effect.add', { target: clipId, type });
    note(`effect: ${type}`, await scrub(id), HOT);
  }
  await clearChain();
  note('mix: single video source', await scrub('_mix'), HOT);

  // Blends: the clip on a second track over the first, each mode.
  {
    const media = await st((s) => s.project.media.find((m) => m.video).id), frames = await st((s) => s.project.comps[0].frames);
    const track = await run('track.add', { comp, index: 0 });
    await run('clip.addMedia', { track, start: 0, source: { media }, length: frames });
    for (const blend of ['normal', 'screen', 'multiply', 'difference', 'exclusion', 'overlay', 'hard-light', 'lighter', 'hue', 'color-dodge']) {
      await run('track.set', { track, blend });
      note(`blend: ${blend}`, await scrub('_blend'), HOT_BLEND);
    }
    await run('track.remove', { track });
  }

  // Temporal effects playing in order: fps shown, after a transform (so each frame's input differs).
  const playFor = async (label) => {
    await page.keyboard.press('Home');
    await page.waitForTimeout(300);
    await page.click('#play');
    await page.waitForTimeout(1500);
    const read = () => page.evaluate(() => ({ f: window.__moshpitState().frame, d: window.__moshpitState().dropped, t: performance.now() }));
    const a = await read();
    await page.waitForTimeout(3000);
    const b = await read();
    await page.keyboard.press(' ');
    const fps = (b.f - a.f - (b.d - a.d)) / ((b.t - a.t) / 1000);
    results.push({ name: label, fps: +fps.toFixed(1), limit: MIN_FPS });
    console.log(`${label.padEnd(44)} ${fps.toFixed(1).padStart(7)} fps${fps < MIN_FPS ? '  ← hot' : ''}`);
  };
  for (const type of ['feedback', 'bleed', 'slitscan', 'stutter', 'flowsort', 'vectors']) {
    await clearChain();
    await run('effect.add', { target: clipId, type: 'transform' });
    await run('effect.add', { target: clipId, type });
    await playFor(`play: transform + ${type}`);
  }
} finally {
  await app.close();
}

// Baseline: regressions fail; --baseline records.
const base = existsSync(baselineFile) ? JSON.parse(await readFile(baselineFile, 'utf8')) : {};
const regressions = [];
for (const r of results) {
  const b = base[r.name];
  if (b === undefined) continue;
  if (r.ms !== undefined && r.ms > b * 1.25 + 3) regressions.push(`${r.name}: ${r.ms} ms, was ${b}`);
  if (r.fps !== undefined && r.fps < b * 0.8 - 1) regressions.push(`${r.name}: ${r.fps} fps, was ${b}`);
}
const hot = results.filter((r) => (r.ms !== undefined ? r.ms > r.limit : r.fps < r.limit));
console.log(`\n${hot.length} hot spot${hot.length === 1 ? '' : 's'}: ${hot.map((r) => r.name.replace(/^\w+: /, '')).join(', ') || 'none'}`);
if (record) {
  await writeFile(baselineFile, JSON.stringify(Object.fromEntries(results.map((r) => [r.name, r.ms ?? r.fps])), null, 2) + '\n');
  console.log(`baseline recorded: ${baselineFile}`);
} else if (regressions.length) {
  console.log(`\nREGRESSIONS:\n  ${regressions.join('\n  ')}`);
  process.exit(1);
} else console.log(Object.keys(base).length ? 'no regressions against the baseline' : 'no baseline yet: run with --baseline to record one');
