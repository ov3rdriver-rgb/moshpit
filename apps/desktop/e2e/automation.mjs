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
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  await rendered(page);
  const comp = await state(page, (s) => s.project.mainComp);
  await run(page, 'comp.set', { comp, frames: 60 });

  // Right-click RGB split's Red X: automate it with a curve. The new clip is selected, ready to edit on the timeline.
  const rgb = page.locator('.fx[data-fx="rgb"]');
  await rgb.locator('.name').click();
  const rx = rgb.locator('.prm', { has: page.locator('label', { hasText: 'Red X' }) });
  await rx.click({ button: 'right' });
  await page.click('.ctxmenu >> text=Automate with a curve');
  await page.waitForSelector('.autoclip.edit');
  assert.equal(await page.locator('[role="dialog"]').count(), 0, 'no pop-up editor');
  const clip = await state(page, (s) => s.project.comps[0].automation[0].clips[0]);
  assert.deepEqual([clip.start, clip.length, clip.kind], [0, 60, 'curve']);
  assert.equal(await state(page, (s) => s.project.comps[0].automation[0].name), 'RGB split › Red X');

  // Lanes: the curve shows as a lane under the picture track it drives, not as a row at the bottom; the toggle
  // moves it to the bottom and back; "+ setting…" on the lane bar makes another lane.
  {
    const track0 = await state(page, (s) => s.project.comps[0].tracks[0].id);
    assert.equal(await page.locator(`.lanes[data-lanes="${track0}"] .trow.auto.lane-row .autoclip`).count(), 1, 'the clip is a lane under its track');
    assert.equal(await page.locator('.trow.auto:not(.lane-row)').count(), 0, 'no automation rows at the bottom');
    await page.click('#autoLanes');
    assert.equal(await page.locator('.trow.auto:not(.lane-row) .autoclip').count(), 1, 'rows at the bottom when lanes are off');
    await page.click('#autoLanes');
    await page.locator(`.lanes[data-lanes="${track0}"] select[aria-label="Automate a setting"]`).selectOption({ label: 'Track › opacity' });
    await page.waitForFunction((t) => document.querySelectorAll(`.lanes[data-lanes="${t}"] .trow.auto.lane-row`).length === 2, track0);
    assert.equal(await state(page, (s) => s.project.comps[0].automation.length), 2);
    await page.evaluate(() => window.__moshpitRun('auto.removeTrack', { track: window.__moshpitState().project.comps[0].automation[1].id }));
    // Back to the first clip for the editing steps below.
    await page.locator('.autoclip').first().click({ position: { x: 4, y: 6 } });
    await page.waitForSelector('.autoclip.edit');
  }

  // Ramp up over the clip from the Clip panel's presets.
  await page.selectOption('#preset', 'ramp up');
  await page.selectOption('[aria-label="Cycle"]', 'null');
  await page.click('.curvetools >> text=Apply');
  const pattern = () => state(page, (s) => s.project.patterns[s.project.comps[0].automation[0].clips[0].pattern]);
  const pts = async () => (await pattern()).points.length;
  assert.equal(await pts(), 2);

  // Inline on the timeline: click in the clip to add a point, drag it, bend a segment, delete with right-click and double-click.
  const ac = page.locator('.autoclip.edit');
  const box = await ac.boundingBox();
  const undo0 = await state(page, (s) => s.past.length);
  await page.mouse.move(box.x + box.width * 0.5, box.y + box.height * 0.3);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.5, box.y + 15, { steps: 4 });
  await page.mouse.up();
  assert.equal(await pts(), 3);
  assert.equal(await state(page, (s) => s.past.length), undo0 + 1, 'add + drag is one undo step');
  const mid = (await pattern()).points[1];
  assert.ok(mid.v > 0.9 && Math.abs(mid.t - 30) <= 1, `dragged point near the top middle: ${JSON.stringify(mid)}`);

  const centre = async (sel, n) => {
    const b = await page.locator(sel).nth(n).boundingBox();
    return [b.x + b.width / 2, b.y + b.height / 2];
  };
  const [sx, sy] = await centre('.autoclip.edit circle.seg', 0);
  await page.mouse.move(sx, sy);
  await page.mouse.down();
  await page.mouse.move(sx, sy - 25, { steps: 4 });
  await page.mouse.up();
  const bent = (await pattern()).points[0];
  assert.equal(bent.shape, 'curve');
  assert.ok(bent.tension < 0, `rising segment dragged up eases out: ${bent.tension}`);
  await page.mouse.click(...(await centre('.autoclip.edit circle.seg', 0)), { button: 'right' });
  assert.equal((await pattern()).points[0].shape, 'hold');

  const [px, py] = await centre('.autoclip.edit circle.pt', 1);
  await page.mouse.click(px, py, { button: 'right' });
  assert.equal(await pts(), 2);
  await page.mouse.click(box.x + box.width * 0.25, box.y + box.height * 0.6);
  assert.equal(await pts(), 3);
  await page.mouse.dblclick(...(await centre('.autoclip.edit circle.pt', 1)));
  assert.equal(await pts(), 2);
  // The pencil (P): a stroke across the lower half draws hold steps on the beat grid (16ths at snap beats), one undo step.
  {
    await page.keyboard.press('p');
    assert.equal(await state(page, (s) => s.tool), 'draw');
    const undo1 = await state(page, (s) => s.past.length);
    await page.mouse.move(box.x + box.width * 0.2, box.y + box.height * 0.8);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.6, box.y + box.height * 0.6, { steps: 12 });
    await page.mouse.up();
    const drawn = (await pattern()).points.filter((q) => q.shape === 'hold');
    const q = await state(page, (s) => (s.project.comps[0].fps * 60) / s.project.tempo.bpm / 4);
    assert.ok(drawn.length >= 5, `drew ${drawn.length} steps`);
    assert.ok(drawn.every((p) => Math.abs(p.t / q - Math.round(p.t / q)) < 1e-6 && p.v < 0.5), `steps on the grid, in the lower half: ${JSON.stringify(drawn)}`);
    assert.equal(await state(page, (s) => s.past.length), undo1 + 1, 'a stroke is one undo step');
    await page.keyboard.press('a');
    assert.equal(await state(page, (s) => s.tool), 'select');
  }
  // The rest of the test wants a straight ramp.
  await page.selectOption('#preset', 'ramp up');
  await page.click('.curvetools >> text=Apply');
  if (shots) await page.screenshot({ path: join(shots, 'curve-inline.png') });

  // The slider is marked automated and shows its value at the playhead; the render follows the curve.
  const badge = rx.locator('xpath=..').locator('.autobadge');
  await page.evaluate(() => window.__moshpitState && 0);
  // The status line already says "Rendered in" from the last edit, so blank it first: the wait then sees the seek's own render.
  const freshRender = async (keys) => {
    await page.evaluate(() => { const el = document.querySelector('#status'); if (el) el.textContent = 'seeking'; });
    for (const k of keys) await page.keyboard.press(k);
    await rendered(page);
  };
  await freshRender(['Home']);
  const at0 = (await badge.textContent()).trim();
  const img0 = await page.evaluate(() => document.querySelector('#out').toDataURL());
  await freshRender(['End', ...Array(6).fill('Shift+ArrowRight')]);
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

  // Modulation on the lanes: the follower draws as a band with the envelope it follows; an LFO animator gets a
  // lane of its own, dimmed where a curve overrides it; a follower on a curve's setting bands the curve.
  {
    const track0 = await state(page, (s) => s.project.comps[0].tracks[0].id);
    const lanes = page.locator(`.lanes[data-lanes="${track0}"]`);
    await lanes.locator('.autoclip.audio svg.mod polygon.band').waitFor();
    const env = await lanes.locator('.autoclip.audio svg.mod polyline.env').getAttribute('points');
    const ys = env.split(' ').map((p) => +p.split(',')[1]);
    assert.ok(Math.max(...ys) - Math.min(...ys) > 2, 'the envelope line moves with the clicks');
    // ∿ on Grain: an LFO, and a modulation lane for it. Red X has a curve clip, so its lane would be overridden.
    await grainRow.locator('..').locator('.wavebtn').click();
    await lanes.locator('.trow.mod svg.mod path.wave').waitFor();
    assert.equal(await lanes.locator('.trow.mod').count(), 1, 'one modulation lane for the animator');
    assert.equal(await lanes.locator('.trow.mod svg.mod rect.over').count(), 0, 'nothing overrides it');
    const grainFx = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((x) => x.type === 'noise').id);
    await run(page, 'auto.addClip', { track: (await state(page, (s) => s.project.comps[0].automation[0].id)), start: 10, length: 20, target: { effect: grainFx, param: 'grain' }, kind: 'curve', preset: 'flat' });
    await lanes.locator('.trow.mod svg.mod rect.over').waitFor();
    await menu(app, 'undo');
    await page.waitForFunction((t) => document.querySelectorAll(`.lanes[data-lanes="${t}"] .trow.mod rect.over`).length === 0, track0);
    await run(page, 'param.animate', { effect: grainFx, param: 'grain', lfo: null });
    await page.waitForFunction((t) => document.querySelectorAll(`.lanes[data-lanes="${t}"] .trow.mod`).length === 0, track0);
    // A follower on Red X: its curve clip shows the band the follower can push it through.
    await rx.click({ button: 'right' });
    await page.click('.ctxmenu >> text=Automate from audio');
    await page.waitForSelector('#adfeat');
    await lanes.locator('.autoclip.curve svg.curve polygon.band').waitFor();
    await menu(app, 'undo');
    await page.waitForFunction((t) => document.querySelectorAll(`.lanes[data-lanes="${t}"] .autoclip.curve polygon.band`).length === 0, track0);
  }

  // Macros: right-click Grain → map it to a new macro; the Comp tab shows the macro with the mapping; moving the
  // macro turns Grain (the render reads it); a range narrows it; unmapping from the param menu frees it.
  {
    await page.click('[role="tab"] >> text=Clip');
    await grainRow.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    await grainRow.click({ button: 'right' });
    await page.click('.ctxmenu >> text=Map to a new macro');
    await page.waitForSelector('.macro[data-macro]');
    const macroId = await state(page, (s) => s.project.comps[0].macros[0].id);
    assert.equal(await page.locator(`.macro[data-macro="${macroId}"] .macro-map`).count(), 1, 'the mapping is listed');
    assert.match(await page.locator(`.macro[data-macro="${macroId}"] .mtarget`).textContent(), /Grain/);
    const grainFx2 = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((x) => x.type === 'noise').id);
    const grainAt = () => page.evaluate((id) => window.__moshpitLive(window.__moshpitState().project.comps[0], 0, { effect: id, param: 'grain' }), grainFx2);
    await page.locator(`.macro[data-macro="${macroId}"] .mval`).fill('1');
    const hi = await grainAt();
    await page.locator(`.macro[data-macro="${macroId}"] .mval`).fill('0');
    const lo = await grainAt();
    assert.ok(hi > lo, `the macro turns Grain (${lo} → ${hi})`);
    await page.locator(`.macro[data-macro="${macroId}"] .macro-map input[aria-label="High end"]`).fill('50');
    await page.locator(`.macro[data-macro="${macroId}"] .mval`).fill('1');
    const mid = await grainAt();
    assert.ok(mid < hi && mid > lo, `the range caps the macro's reach (${mid})`);
    // The param shows it is turned by the macro; the menu now offers to unmap.
    await page.click('[role="tab"] >> text=Clip');
    await grainRow.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    assert.equal(await grainRow.locator('..').locator('.autobadge').count(), 1, 'the param wears the macro badge');
    await grainRow.click({ button: 'right' });
    await page.click('.ctxmenu >> text=Unmap from macro');
    assert.equal(await state(page, (s) => s.project.comps[0].macros[0].maps.length), 0);
    await run(page, 'macro.remove', { macro: macroId });
  }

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
