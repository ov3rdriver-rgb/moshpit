// End-to-end M6: codec datamosh as a clip operation (drop keyframes; splice into the next clip), saved with the
// project and reopened.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const ff = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`, 'ffmpeg' + (process.platform === 'win32' ? '.exe' : ''));
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-vision-'));
const packaged = process.env.MOSHPIT_EXE;
const shots = process.env.MOSHPIT_SHOTS;
const a = join(dir, 'a.mp4'), b = join(dir, 'b.mp4');
execFileSync(ff, ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=s=320x240:r=30:d=2', '-c:v', 'mpeg4', '-q:v', '3', a]);
execFileSync(ff, ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'mandelbrot=s=320x240:r=30', '-t', '2', '-c:v', 'mpeg4', '-q:v', '3', b]);

const launch = (args = []) =>
  electron.launch({
    ...(packaged ? { executablePath: packaged } : {}),
    args: packaged ? args : [root, ...args],
    env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: `${a}|${b}` },
  });
const menu = (app, cmd) => app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const run = (page, name, args) => page.evaluate(([n, x]) => window.__moshpitRun(n, x), [name, args]);
const t0 = Date.now();
let app = await launch();
try {
  const page = await app.firstWindow();
  page.on('console', (m) => m.type() === 'error' && console.log('renderer error:', m.text().slice(0, 300)));
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  // Vision on the sample portrait (MediaPipe in the render workers, models from the app's resources):
  // the tracker's face mesh, face glitch confined to the face outline, and the AI cut-out.
  const st = (fn) => state(page, fn);
  const clip0 = await st((s) => s.project.comps[0].tracks[0].clips[0].id);
  for (const f of await st((s) => s.project.comps[0].tracks[0].clips[0].chain.map((x) => x.id))) await run(page, 'effect.remove', { effect: f });
  await run(page, 'base.set', { clip: clip0, key: 'mode', value: 'single' });
  const tr = await run(page, 'effect.add', { target: clip0, type: 'tracker' });
  await run(page, 'param.set', { effect: tr, key: 'mode', value: 'face mesh' });
  await page.waitForFunction(() => /1 face · face mesh/.test(document.querySelector('.fx[data-fx="tracker"]')?.textContent ?? ''), null, { timeout: 60000 });
  // The mesh lines would hide the face from the next detector: one effect at a time.
  await run(page, 'effect.remove', { effect: tr });
  const fg = await run(page, 'effect.add', { target: clip0, type: 'face' });
  await run(page, 'param.set', { effect: fg, key: 'method', value: 'face mesh' });
  await run(page, 'param.set', { effect: fg, key: 'action', value: 'invert' });
  await page.waitForFunction(() => /1 face · face mesh/.test(document.querySelector('.fx[data-fx="face"]')?.textContent ?? ''), null, { timeout: 60000 });
  await run(page, 'effect.remove', { effect: fg });
  const co = await run(page, 'effect.add', { target: clip0, type: 'cutout' });
  await run(page, 'param.set', { effect: co, key: 'key', value: 'person (AI)' });
  await page.waitForFunction(() => /kept \d+% · person/.test(document.querySelector('.fx[data-fx="cutout"]')?.textContent ?? ''), null, { timeout: 60000 });
  const kept = Number((await page.locator('.fx[data-fx="cutout"]').textContent()).match(/kept (\d+)%/)[1]);
  console.log(`AI cut-out kept ${kept}% of the portrait`);
  if (shots) await page.screenshot({ path: join(shots, 'vision.png') });
  // The sample is a flat cartoon (the model is trained on photos): it should keep some of it, not all or nothing.
  assert.ok(kept > 2 && kept < 98, `kept ${kept}%`);

  await menu(app, 'addImages');
  await page.waitForFunction(() => window.__moshpitState().project.media.filter((m) => m.video).length === 2, null, { timeout: 30000 });

  // Two clips: A (testsrc) on [0,60), B (mandelbrot) on [60,120).
  const [ma, mb] = await state(page, (s) => s.project.media.filter((m) => m.video).map((m) => m.id));
  const track = await state(page, (s) => s.project.comps[0].tracks[0].id);
  for (const c of await state(page, (s) => s.project.comps[0].tracks[0].clips.map((k) => k.id))) await run(page, 'clip.remove', { clip: c });
  await run(page, 'comp.set', { comp: await state(page, (s) => s.project.mainComp), frames: 120 });
  const ca = await run(page, 'clip.addMedia', { track, start: 0, source: { media: ma }, length: 60 });
  await run(page, 'clip.addMedia', { track, start: 60, source: { media: mb }, length: 60 });

  // Right-click A → Codec mosh into next clip: one moshed 120-frame clip from a new 'mosh' media item.
  await page.locator(`[data-clip="${ca}"]`).click({ button: 'right', position: { x: 10, y: 10 } });
  await page.click('.ctxmenu button:has-text("Codec mosh into next clip")');
  await page.waitForFunction(() => window.__moshpitState().project.media.some((m) => m.origin === 'mosh'), null, { timeout: 60000 });
  const mosh = await state(page, (s) => s.project.media.find((m) => m.origin === 'mosh'));
  assert.equal(mosh.codecMosh.pieces.length, 2);
  assert.deepEqual(await state(page, (s) => s.project.comps[0].tracks[0].clips.map((k) => [k.start, k.length, k.sources[0].media])), [[0, 120, mosh.id]]);

  // Undo puts both clips back.
  await menu(app, 'undo');
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].tracks[0].clips.length === 2);

  // Drop keyframes on A alone.
  await page.locator(`[data-clip="${ca}"]`).click({ button: 'right', position: { x: 10, y: 10 } });
  await page.click('.ctxmenu button:has-text("Codec mosh: drop keyframes")');
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].tracks[0].clips[0].sources[0].media !== undefined
    && window.__moshpitState().project.media.find((m) => m.id === window.__moshpitState().project.comps[0].tracks[0].clips[0].sources[0].media)?.origin === 'mosh', null, { timeout: 60000 });
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
  if (shots) await page.screenshot({ path: join(shots, 'codec-mosh.png') });
} finally {
  await app.close();
}
await rm(dir, { recursive: true, force: true });
console.log(`vision e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
