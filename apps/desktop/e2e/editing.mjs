// End-to-end editing tools (DaVinci Resolve style): selection/trim/blade tools, ripple, roll, slide, nudge,
// edit-point navigation, select forward, enable/disable, lock, the clip menu and colours, F9–F12, and J/K/L.
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-edit-'));
const packaged = process.env.MOSHPIT_EXE;
const shots = process.env.MOSHPIT_SHOTS;

const app = await electron.launch({
  ...(packaged ? { executablePath: packaged } : {}),
  args: packaged ? [] : [root],
  env: { ...process.env, MOSHPIT_E2E_DIR: dir },
});
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const run = (page, name, args) => page.evaluate(([n, a]) => window.__moshpitRun(n, a), [name, args]);
const menu = (app, cmd) => app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);
const t0 = Date.now();
try {
  const page = await app.firstWindow();
  page.on('console', (m) => m.type() === 'error' && console.log('renderer error:', m.text().slice(0, 300)));
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });

  // Three touching clips of the first sample image: [0,30) [30,60) [60,90) on a 120-frame comp.
  const comp = await state(page, (s) => s.project.mainComp);
  const img = await state(page, (s) => s.project.media[0].id);
  await run(page, 'comp.set', { comp, frames: 120 });
  const track = await state(page, (s) => s.project.comps[0].tracks[0].id);
  await run(page, 'clip.remove', { clip: await state(page, (s) => s.project.comps[0].tracks[0].clips[0].id) });
  const ids = [];
  for (const start of [0, 30, 60]) ids.push(await run(page, 'clip.addMedia', { track, start, source: { media: img }, length: 30 }));
  await page.click('.tlbar >> text=Fit');
  await page.selectOption('#snap', 'frames');
  const spans = () => state(page, (s) => s.project.comps[0].tracks[0].clips.map((k) => [k.start, k.length]));
  const zoom = await state(page, (s) => s.zoom);
  const clipBox = (id) => page.locator(`[data-clip="${id}"]`).boundingBox();
  const drag = async (x, y, dx, alt = false) => {
    if (alt) await page.keyboard.down('Alt');
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + dx, y, { steps: 6 });
    await page.mouse.up();
    if (alt) await page.keyboard.up('Alt');
  };
  await page.mouse.click(5, 5);

  // The info view explains whatever the pointer is over.
  await page.hover('.tools .tool >> nth=1');
  assert.match(await page.textContent('.infobody'), /ripple-trim/);

  // Trim tool (T): ripple the middle clip's end left by 10 frames: the last clip follows.
  await page.keyboard.press('t');
  assert.equal(await state(page, (s) => s.tool), 'trim');
  let b = await clipBox(ids[1]);
  await drag(b.x + b.width - 2, b.y + b.height / 2, -10 * zoom);
  assert.deepEqual(await spans(), [[0, 30], [30, 20], [50, 30]]);
  // Alt + edge rolls the edit point between the first two clips: nothing else moves.
  b = await clipBox(ids[0]);
  await drag(b.x + b.width - 2, b.y + b.height / 2, 5 * zoom, true);
  assert.deepEqual(await spans(), [[0, 35], [35, 15], [50, 30]]);
  // The bottom half slides the middle clip between its neighbours.
  b = await clipBox(ids[1]);
  await drag(b.x + b.width / 2, b.y + b.height * 0.8, -5 * zoom);
  assert.deepEqual(await spans(), [[0, 30], [30, 15], [45, 35]]);

  // Blade (B): click to cut.
  await page.keyboard.press('b');
  b = await clipBox(ids[2]);
  await page.mouse.click(b.x + 10 * zoom + 1, b.y + b.height / 2);
  assert.deepEqual(await spans(), [[0, 30], [30, 15], [45, 10], [55, 25]]);
  await page.keyboard.press('a');

  // Nudge with . and , ; Up/Down jump between edit points.
  await page.locator(`[data-clip="${ids[0]}"]`).click({ position: { x: 20, y: 10 } });
  await page.keyboard.press('Home');
  await page.keyboard.press('ArrowDown');
  assert.equal(await state(page, (s) => s.frame), 30);
  await page.keyboard.press('ArrowDown');
  assert.equal(await state(page, (s) => s.frame), 45);
  await page.keyboard.press('ArrowUp');
  assert.equal(await state(page, (s) => s.frame), 30);

  // Y selects forward from the playhead; D disables, again enables.
  await page.keyboard.press('y');
  assert.equal(await state(page, (s) => s.selected.length), 3);
  await page.keyboard.press('d');
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips.filter((k) => k.disabled).length), 3);
  await page.keyboard.press('d');
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips.filter((k) => k.disabled).length), 0);
  await page.locator(`[data-clip="${ids[0]}"]`).click({ position: { x: 20, y: 10 } });
  // Shift+. nudges 5 frames (overwriting the next clip's head), , nudges back 1.
  await page.keyboard.press('Shift+.');
  assert.deepEqual((await spans()).slice(0, 2), [[5, 30], [35, 10]]);
  await page.keyboard.press(',');
  assert.deepEqual((await spans()).slice(0, 2), [[4, 30], [35, 10]]);

  // Right-click menu: colour a clip teal.
  await page.locator(`[data-clip="${ids[1]}"]`).click({ button: 'right', position: { x: 10, y: 10 } });
  await page.click('.ctxmenu .swatch[data-color="teal"]');
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips.find((k) => k.color)?.color), 'teal');

  // Lock: drags do nothing, commands are refused.
  const before = await spans();
  await page.click('.thead button[title^="Lock"]');
  b = await clipBox(ids[1]);
  await drag(b.x + b.width / 2, b.y + b.height / 2, 20 * zoom);
  assert.deepEqual(await spans(), before);
  await page.click('.thead button[title^="Lock"]');

  // Auto-select (⇅ on the header): a second track and a song follow the ripple on the first; Ctrl+K cuts them all.
  {
    const spansOn = (i) => page.evaluate((i) => window.__moshpitState().project.comps[0].tracks[i].clips.map((k) => [k.start, k.length]), i);
    const t2 = await run(page, 'track.add', { comp, index: 1, name: 'Under' });
    await run(page, 'clip.addMedia', { track: t2, start: 0, source: { media: img }, length: 60 });
    const song = await state(page, (s) => s.project.media.find((m) => m.audio)?.id);
    const atrack = await run(page, 'audio.addTrack', { comp, name: 'Song' });
    if (song) await run(page, 'audio.addClip', { track: atrack, start: 0, media: song, length: 60 });
    await page.click(`[data-autoselect="${t2}"]`);
    await page.click(`[data-autoselect="${atrack}"]`);
    assert.deepEqual(await state(page, (s) => [s.project.comps[0].tracks[1].autoSelect, s.project.comps[0].audio[0].autoSelect]), [true, true]);
    const beforeA = await spansOn(0);
    // Shift+Delete ripple-deletes the second clip of the first track: the track under it loses the same frames.
    const second = await state(page, (s) => s.project.comps[0].tracks[0].clips[1]);
    await page.locator(`[data-clip="${second.id}"]`).click({ position: { x: 5, y: 10 } });
    await page.keyboard.press('Shift+Delete');
    assert.equal((await spansOn(0)).length, beforeA.length - 1);
    assert.deepEqual(await spansOn(1), [[0, second.start], [second.start, 60 - second.start - second.length]]);
    if (song) assert.deepEqual(await state(page, (s) => s.project.comps[0].audio[0].clips.map((k) => [k.start, k.length])), [[0, second.start], [second.start, 60 - second.start - second.length]]);
    // Ctrl+K with nothing selected cuts every auto-selected track at the playhead, in one undo step.
    await page.mouse.click(5, 5);
    await run(page, 'track.set', { track, autoSelect: true });
    // Frame 6 is inside the first clip of every track (the first track's starts at 4 after the nudges above).
    await page.evaluate(() => window.__moshpitSet({ frame: 6 }));
    const n0 = await state(page, (s) => [s.project.comps[0].tracks[0].clips.length, s.project.comps[0].tracks[1].clips.length, s.project.comps[0].audio[0].clips.length]);
    await page.keyboard.press('Control+k');
    assert.deepEqual(await state(page, (s) => [s.project.comps[0].tracks[0].clips.length, s.project.comps[0].tracks[1].clips.length, s.project.comps[0].audio[0].clips.length]), n0.map((n, i) => n + (i === 2 && !song ? 0 : 1)));
    await menu(app, 'undo');
    await page.waitForFunction((n) => window.__moshpitState().project.comps[0].tracks[0].clips.length === n, n0[0]);
    assert.deepEqual(await state(page, (s) => [s.project.comps[0].tracks[0].clips.length, s.project.comps[0].tracks[1].clips.length, s.project.comps[0].audio[0].clips.length]), n0);
    await run(page, 'track.set', { track, autoSelect: false });
    await run(page, 'track.remove', { track: t2 });
    await run(page, 'audio.removeTrack', { track: atrack });
    await page.mouse.click(5, 5);
  }

  // F9–F12 from the selected bin item.
  await page.click('[role="tab"] >> text=Media');
  await page.locator('.bitem[data-media]').nth(1).click();
  const endBefore = Math.max(...(await spans()).map(([s, l]) => s + l));
  await page.keyboard.press('Shift+F12');
  const last = (await spans()).at(-1);
  assert.equal(last[0], endBefore, 'append lands after the last clip');
  const tracks0 = await state(page, (s) => s.project.comps[0].tracks.length);
  await page.keyboard.press('Home');
  await page.keyboard.press('F12');
  assert.equal(await state(page, (s) => s.project.comps[0].tracks.length), tracks0 + 1, 'place on top adds a track');
  await page.keyboard.press('F11');
  if (shots) await page.screenshot({ path: join(shots, 'editing.png') });

  // J/K/L shuttle.
  await page.keyboard.press('l');
  await page.waitForFunction(() => window.__moshpitState().playing);
  await page.keyboard.press('l');
  await page.waitForFunction(() => window.__moshpitPlayer().speed === 2);
  await page.keyboard.press('k');
  await page.waitForFunction(() => !window.__moshpitState().playing);
  await page.keyboard.press('End');
  const end = await state(page, (s) => s.frame);
  await page.keyboard.press('j');
  await page.waitForTimeout(800);
  const back = await state(page, (s) => s.frame);
  await page.keyboard.press('k');
  console.log(`J played backwards from ${end} to ${back}`);
  assert.ok(back < end, 'J plays backwards');
} finally {
  await app.close();
}
await rm(dir, { recursive: true, force: true });
console.log(`editing e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
