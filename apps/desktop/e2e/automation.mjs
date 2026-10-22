// End-to-end automation test: right-click a slider to automate it, edit the curve, presets, linked copies,
// audio-driven automation from a click track, musical seed modes, and save/reopen.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const ffdir = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`);
const ffmpeg = join(ffdir, 'ffmpeg' + (process.platform === 'win32' ? '.exe' : ''));
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-auto-'));
const packaged = process.env.MOSHPIT_EXE;
const shots = process.env.MOSHPIT_SHOTS;

// 4 s of clicks at 120 BPM (a beat every 0.5 s).
const click = join(dir, 'click.wav');
execFileSync(ffmpeg, ['-v', 'error', '-y', '-f', 'lavfi', '-i', "aevalsrc='0.8*sin(2*PI*1000*t)*lt(mod(t,0.5),0.03)':s=48000:d=4", click]);

const launch = (args = []) =>
  electron.launch({
    ...(packaged ? { executablePath: packaged } : {}),
    args: packaged ? args : [root, ...args],
    env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: click },
  });
const menu = (app, cmd) => app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const run = (page, name, args) => page.evaluate(([n, a]) => window.__moshpitRun(n, a), [name, args]);
const rendered = (page) => page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
const t0 = Date.now();
let app = await launch();
try {
  const page = await app.firstWindow();
  page.on('console', (m) => m.type() === 'error' && console.log('renderer error:', m.text().slice(0, 300)));
  await page.waitForFunction(() => window.__moshpitState?.().project.media.length >= 3, null, { timeout: 30000 });
  await rendered(page);
  const comp = await state(page, (s) => s.project.mainComp);
  await run(page, 'comp.set', { comp, frames: 60 });

  // Right-click RGB split's Red X: automate it with a curve. The editor opens on a flat curve at the current value.
  const rgb = page.locator('.fx[data-fx="rgb"]');
  await rgb.locator('.name').click();
  const rx = rgb.locator('.prm', { has: page.locator('label', { hasText: 'Red X' }) });
  await rx.click({ button: 'right' });
  await page.click('.ctxmenu >> text=Automate with a curve');
  await page.waitForSelector('.curveedit');
  const clip = await state(page, (s) => s.project.comps[0].automation[0].clips[0]);
  assert.deepEqual([clip.start, clip.length, clip.kind], [0, 60, 'curve']);
  assert.equal(await state(page, (s) => s.project.comps[0].automation[0].name), 'RGB split › Red X');

  // Ramp up over the clip, then add a point by clicking, delete it by double-clicking.
  await page.selectOption('#preset', 'ramp up');
  await page.selectOption('[aria-label="Cycle"]', 'null');
  await page.click('.curvebar >> text=Apply');
  const pts = () => state(page, (s) => s.project.patterns[s.project.comps[0].automation[0].clips[0].pattern].points.length);
  assert.equal(await pts(), 2);
  const box = await page.locator('.curvesvg').boundingBox();
  await page.mouse.click(box.x + box.width * 0.5, box.y + box.height * 0.2);
  assert.equal(await pts(), 3);
  await page.locator('.curvesvg circle').nth(1).dblclick();
  assert.equal(await pts(), 2);
  if (shots) await page.screenshot({ path: join(shots, 'curve-editor.png') });
  await page.keyboard.press('Escape');

  // The slider is marked automated and shows its value at the playhead; the render follows the curve.
  const badge = rx.locator('xpath=..').locator('.autobadge');
  await page.evaluate(() => window.__moshpitState && 0);
  await page.keyboard.press('Home');
  await rendered(page);
  const at0 = (await badge.textContent()).trim();
  const img0 = await page.evaluate(() => document.querySelector('#out').toDataURL());
  await page.keyboard.press('End');
  for (let i = 0; i < 6; i++) await page.keyboard.press('Shift+ArrowRight');
  await rendered(page);
  const atEnd = (await badge.textContent()).trim();
  const img1 = await page.evaluate(() => document.querySelector('#out').toDataURL());
  console.log(`Red X: ${at0} at the start, ${atEnd} near the end`);
  assert.equal(at0, '◆ -120');
  assert.ok(Number(atEnd.replace('◆ ', '')) > 90, atEnd);
  assert.notEqual(img0, img1, 'the render follows the automation');

  // A linked copy shares the curve.
  await page.locator('.autoclip').first().click({ position: { x: 4, y: 8 } });
  await page.click('button:text-is("Linked copy")');
  assert.deepEqual(await state(page, (s) => { const c = s.project.comps[0].automation[0].clips; return [c.length, c[0].pattern === c[1].pattern]; }), [2, true]);
  await menu(app, 'undo');

  // Audio automation: grain follows the click track's onsets.
  await menu(app, 'addImages');
  await page.waitForFunction(() => window.__moshpitState().project.media.some((m) => m.audio));
  await page.waitForFunction(() => Object.keys(window.__moshpitState().audioReady).length === 1, null, { timeout: 30000 });
  const song = await state(page, (s) => s.project.media.find((m) => m.audio).id);
  const atrack = await run(page, 'audio.addTrack', { comp });
  await run(page, 'audio.addClip', { track: atrack, start: 0, media: song });
  await page.click('[role="tab"] >> text=Clip');
  const noise = page.locator('.fx[data-fx="noise"]');
  await noise.locator('.name').click();
  const grainRow = noise.locator('.prm', { has: page.locator('label', { hasText: 'Grain' }) }).first();
  await grainRow.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await grainRow.click({ button: 'right' });
  await page.click('.ctxmenu >> text=Automate from audio');
  await page.waitForSelector('#adfeat');
  await page.selectOption('#adfeat', 'onsets');
  // Compare the automated grain on a beat (frame 15 = 0.5 s at 30 fps) and between beats (frame 25).
  const live = (f) => page.evaluate((frame) => {
    const s = window.__moshpitState(), c = s.project.comps[0];
    const fx = c.tracks[0].clips[0].chain.find((x) => x.type === 'noise');
    return window.__moshpitLive(c, frame, { effect: fx.id, param: 'grain' });
  }, f);
  const onBeat = await live(16), offBeat = await live(27);
  console.log(`grain on a beat ${onBeat}, between beats ${offBeat}`);
  assert.ok(onBeat > offBeat + 0.1, 'audio automation follows the onsets');

  // Musical seed mode: every beat.
  await noise.locator('select[id$="-seedmode"]').selectOption('everyBeat');
  assert.deepEqual(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((x) => x.type === 'noise').seedMode), { kind: 'everyBeat' });

  // The mod list shows both routings.
  await page.click('[role="tab"] >> text=Comp');
  assert.equal(await page.locator('.modrow').count(), 2);

  await menu(app, 'save');
  await page.waitForFunction(() => /^Saved/.test(document.querySelector('#status')?.textContent ?? ''));
  const file = JSON.parse(await readFile(join(dir, 'Untitled.mosh'), 'utf8'));
  assert.equal(file.version, 6);
  assert.equal(Object.keys(file.patterns).length, 1);
} finally {
  await app.close();
}

app = await launch([join(dir, 'Untitled.mosh')]);
try {
  const page = await app.firstWindow();
  await page.waitForFunction(() => document.querySelectorAll('.autoclip').length === 2, null, { timeout: 30000 });
  await rendered(page);
  assert.deepEqual(await state(page, (s) => s.project.comps[0].automation.map((t) => t.clips[0].kind)), ['curve', 'audio']);
} finally {
  await app.close();
}

await rm(dir, { recursive: true, force: true });
console.log(`automation e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
