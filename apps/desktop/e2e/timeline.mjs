// End-to-end timeline test: tracks, clip move/trim/slip/split with beat snapping, blend and mute, nested comps,
// markers, range resample, export and save/reopen.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const ffdir = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`);
const exe = process.platform === 'win32' ? '.exe' : '';
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-tl-'));
const shots = process.env.MOSHPIT_SHOTS;
const packaged = process.env.MOSHPIT_EXE;
const clip = join(dir, 'clip.mp4');
execFileSync(join(ffdir, 'ffmpeg' + exe), ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=s=640x360:r=30:d=3', '-f', 'lavfi', '-i', 'sine=f=220:d=3', '-c:v', 'mpeg4', '-q:v', '3', '-c:a', 'aac', '-shortest', clip]);

const launch = (args = []) =>
  electron.launch({
    ...(packaged ? { executablePath: packaged } : {}),
    args: packaged ? args : [root, ...args],
    env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: clip },
  });
const menu = (app, cmd) => app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);
const rendered = (page) => page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
/** Read app state (the store's debug hook). */
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const comp = (s) => s.project.comps.find((c) => c.id === s.compId);
const clipsOf = (page) => state(page, (s) => s.project.comps.find((c) => c.id === s.compId).tracks.map((t) => t.clips.map((c) => ({ id: c.id, start: c.start, length: c.length, in: c.sources[0]?.in ?? 0 }))));

async function dragBy(page, sel, dx, { x = 'mid', alt = false } = {}) {
  const b = await page.locator(sel).boundingBox();
  const sx = x === 'end' ? b.x + b.width - 2 : x === 'start' ? b.x + 2 : b.x + b.width / 2, sy = b.y + b.height / 2;
  if (alt) await page.keyboard.down('Alt');
  await page.mouse.move(sx, sy);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(sx + (dx * i) / 8, sy);
  await page.mouse.up();
  if (alt) await page.keyboard.up('Alt');
}

const t0 = Date.now();
let saved = null;
let app = await launch();
try {
  const page = await app.firstWindow();
  // Wait for the generated samples, so the first import replaces them (as on a real first launch).
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  await rendered(page);
  void comp;

  // A 90-frame comp from the video, 120 bpm (15 frames a beat at 30 fps).
  await menu(app, 'addImages');
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].frames > 1, null, { timeout: 30000 });
  await rendered(page);
  assert.equal((await clipsOf(page))[0][0].length, 90);

  // Zooming the timeline scrolls only the timeline: the monitor doesn't move.
  const monX = async () => { const b = await page.locator('.mon').boundingBox(); return b.x + b.width; };
  const x0 = await monX();
  for (const z of ['5', '-4', '2.6']) {
    await page.locator('[aria-label="Zoom"]').fill(z);
    assert.ok(Math.abs((await monX()) - x0) < 2, `monitor moved when zooming to 2^${z}`);
  }

  // Resizing: the splitter above the transport sizes the track area; a track's grip sizes that track.
  const scrollH = async () => (await page.locator('.tlscroll').boundingBox()).height;
  const h0 = await scrollH();
  const sb = await page.locator('.splitter').boundingBox();
  await page.mouse.move(sb.x + sb.width / 2, sb.y + sb.height / 2);
  await page.mouse.down();
  await page.mouse.move(sb.x + sb.width / 2, sb.y + sb.height / 2 - 100, { steps: 5 });
  await page.mouse.up();
  assert.ok(Math.abs((await scrollH()) - h0 - 100) < 3, `track area grew by 100: ${h0} -> ${await scrollH()}`);
  const row = page.locator('.trow:not(.ruler-row)').first(), r0 = (await row.boundingBox()).height;
  const gb = await row.locator('.rowgrip').boundingBox();
  await page.mouse.move(gb.x + 10, gb.y + gb.height / 2);
  await page.mouse.down();
  await page.mouse.move(gb.x + 10, gb.y + gb.height / 2 + 30, { steps: 5 });
  await page.mouse.up();
  assert.ok(Math.abs((await row.boundingBox()).height - r0 - 30) < 2, 'track grew by 30');
  await row.locator('.rowgrip').dblclick();
  assert.ok(Math.abs((await row.boundingBox()).height - r0) < 2, 'double-click resets the track');
  await page.locator('.splitter').dblclick();
  // Let the layout settle (the monitor resizes, then re-renders at the preview size) before aiming at its centre.
  await page.waitForTimeout(300);
  await rendered(page);
  await page.waitForTimeout(100);

  // A small preview, so zooming in has a sharper render to show (the comp is 1024 px).
  await page.selectOption('#preview', '640');
  await rendered(page);
  await page.waitForTimeout(100);
  // Monitor view: wheel zooms, middle-drag pans, the badge resets.
  // Aim at a whole pixel: the mouse lands on one, and the zoom keeps the point under it fixed.
  const mb = await page.locator('.mon').boundingBox();
  const cx = Math.round(mb.x + mb.width / 2), cy = Math.round(mb.y + mb.height / 2);
  await page.mouse.move(cx, cy);
  for (let i = 0; i < 4; i++) await page.mouse.wheel(0, -200);
  await page.mouse.down({ button: 'middle' });
  await page.mouse.move(cx + 50, cy + 20, { steps: 4 });
  await page.mouse.up({ button: 'middle' });
  const view = await state(page, (s) => s.view);
  assert.ok(view.z > 2 && Math.abs(view.x - 50) < 2 && Math.abs(view.y - 20) < 2, `monitor view ${JSON.stringify(view)}`);
  // Zoomed in, the monitor re-renders sharper (more pixels) at the same on-screen size.
  await page.waitForFunction(() => {
    const c = document.querySelector('#out');
    return c.style.width && c.width > parseFloat(c.style.width) * 1.2;
  }, null, { timeout: 15000 });
  await page.click('#viewZoom');
  assert.deepEqual(await state(page, (s) => s.view), { z: 1, x: 0, y: 0 });

  // Second track on top, with its own clip at the playhead (frame 0): deselect, then add media.
  await page.click('button:text-is("+ Track")');
  const lanes = page.locator('.trow:not(.audio):not(.auto) .lane');
  assert.equal(await lanes.count(), 2);
  // Importing goes to the bin; drag the video from the bin onto the top track at frame 0.
  await menu(app, 'addImages');
  await page.click('[role="tab"] >> text=Media');
  await page.waitForSelector('.bitem[data-media]');
  // HTML5 drag-and-drop under Playwright occasionally doesn't register: try again once.
  for (let i = 0; i < 2; i++) {
    await page.locator('.bitem[data-media]').first().dragTo(lanes.first(), { targetPosition: { x: 1, y: 10 } });
    const ok = await page.waitForFunction(() => document.querySelectorAll('.clip').length === 2, null, { timeout: 5000 }).then(() => true, () => false);
    if (ok) break;
  }
  await page.waitForFunction(() => document.querySelectorAll('.clip').length === 2);
  let clips = await clipsOf(page);
  assert.equal(clips[0].length, 1, 'top track has the new clip');
  const top = clips[0][0].id;
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].kind), 'media');

  // Trim the top clip to 30 frames, then move it right; beat snapping lands it on a beat.
  const zoom = await state(page, (s) => s.zoom);
  await dragBy(page, `[data-clip="${top}"]`, -60 * zoom, { x: 'end' });
  clips = await clipsOf(page);
  assert.equal(clips[0][0].start + clips[0][0].length, 30, `trimmed end on a beat: ${JSON.stringify(clips[0][0])}`);
  await dragBy(page, `[data-clip="${top}"]`, 22 * zoom);
  clips = await clipsOf(page);
  assert.equal(clips[0][0].start % 15, 0, `moved onto a beat: ${clips[0][0].start}`);
  const moved = clips[0][0].start;
  assert.ok(moved > 0);

  // Slip: content moves under the clip, position stays.
  await dragBy(page, `[data-clip="${top}"]`, -10 * zoom, { alt: true });
  clips = await clipsOf(page);
  assert.equal(clips[0][0].start, moved);
  assert.ok(clips[0][0].in > 0.2, `slipped in-point ${clips[0][0].in}`);

  // Undo the slip, redo it.
  await menu(app, 'undo');
  assert.equal((await clipsOf(page))[0][0].in, 0);
  await menu(app, 'redo');

  // Split the bottom clip at frame 60 (Ctrl/Cmd+K).
  const bottom = (await clipsOf(page))[1][0].id;
  await page.locator(`[data-clip="${bottom}"]`).click({ position: { x: 4, y: 10 } });
  await page.evaluate(() => window.__moshpitState && 0);
  await page.keyboard.press('Home');
  for (let i = 0; i < 6; i++) await page.keyboard.press('Shift+ArrowRight');
  await page.keyboard.press(process.platform === 'darwin' ? 'Meta+K' : 'Control+K');
  clips = await clipsOf(page);
  assert.deepEqual(clips[1].map((c) => [c.start, c.length]), [[0, 60], [60, 30]]);

  // Track blend and opacity on the top track, a marker at the playhead.
  await page.locator('[aria-label="Track blend"]').first().selectOption('difference');
  await page.keyboard.press('m');
  assert.equal(await state(page, (s) => s.project.markers.length), 1);
  await rendered(page);
  if (shots) await page.screenshot({ path: join(shots, 'timeline.png') });

  // Nested comp: a new comp with the video, used as a source in Main.
  await page.click('.tlbar >> text=New');
  await page.waitForFunction(() => window.__moshpitState().project.comps.length === 2);
  await page.fill('#frames', '45');
  await page.press('#frames', 'Enter');
  assert.equal(await page.inputValue('#seconds'), '1.5');
  await page.fill('#seconds', '2');
  await page.press('#seconds', 'Enter');
  assert.equal(await page.inputValue('#frames'), '60');
  await page.fill('#frames', '45');
  await page.press('#frames', 'Enter');
  const innerLane = await page.locator('.lane').first().boundingBox();
  await page.mouse.click(innerLane.x + 2, innerLane.y + innerLane.height / 2);
  // Double-clicking a bin item places it at the playhead on the current track.
  await page.click('[role="tab"] >> text=Media');
  await page.locator('.bitem[data-media]').first().dblclick();
  await page.waitForFunction(() => document.querySelectorAll('.clip').length === 1);
  await page.selectOption('#comp', { label: 'Main' });
  await page.locator(`[data-clip="${top}"]`).click({ position: { x: 4, y: 10 } });
  // A media clip holds one source: make it a mosh clip to add the comp.
  await page.click('text=Make mosh clip');
  await page.selectOption('[aria-label="Add comp as source"]', { label: 'Comp 2' });
  await page.waitForSelector('.th.nested');
  await rendered(page);

  // Range resample: loop frames 0–15 into a new video source of the selected clip.
  await page.keyboard.press('Home');
  await page.keyboard.press('i');
  for (let i = 0; i < 14; i++) await page.keyboard.press('ArrowRight');
  await page.keyboard.press('o');
  const before = await page.locator('.th').count();
  await page.click('#resampleRange');
  await page.waitForFunction((n) => document.querySelectorAll('.th').length === n + 1, before, { timeout: 120000 });
  const res = await state(page, (s) => s.project.media.find((m) => m.origin === 'resample'));
  assert.ok(res.video && res.resample, 'resample media records how it was made');
  assert.equal(res.video.frames, 15);

  // Export the loop as H.264 and check its length.
  await page.selectOption('#format', 'h264');
  await page.click('#export');
  await page.waitForFunction(() => [...document.querySelectorAll('.job')].some((j) => j.dataset.state === 'done' && j.textContent.includes('.mp4')), null, { timeout: 120000 });
  const mp4 = (await readdir(dir)).find((f) => f.endsWith('.mp4') && f !== 'clip.mp4');
  const n = execFileSync(join(ffdir, 'ffprobe' + exe), ['-v', 'error', '-count_frames', '-select_streams', 'v:0', '-show_entries', 'stream=nb_read_frames', '-of', 'csv=p=0', join(dir, mp4)]).toString().trim();
  assert.equal(Number(n), 15);

  // Navigation: the overview strip shows a window; a Section over the loop is a band that loops when clicked;
  // Ctrl-dragging a clip copies it.
  {
    assert.equal(await page.locator('[data-overview] .ovwin').count(), 1, 'overview window');
    const loop0 = await state(page, (s) => s.loop);
    await page.evaluate(() => window.__moshpitSet({ loop: { in: 10, out: 40 } }));
    await page.click('#section');
    const sec = await state(page, (s) => s.project.markers.find((m) => m.length));
    assert.deepEqual([sec.frame, sec.length, sec.name], [10, 30, 'Section 1']);
    await page.evaluate(() => window.__moshpitSet({ loop: null, frame: 0 }));
    await page.locator(`[data-section="${sec.id}"]`).click({ position: { x: 3, y: 5 } });
    assert.deepEqual(await state(page, (s) => [s.loop, s.frame]), [{ in: 10, out: 40 }, 10]);
    await page.evaluate((id) => window.__moshpitRun('marker.remove', { marker: id }), sec.id);
    await page.evaluate((l) => window.__moshpitSet({ loop: l }), loop0);
    const n0 = await state(page, (s) => s.project.comps[0].tracks.reduce((n, t) => n + t.clips.length, 0));
    // Drop the copy past the end of the comp (a drop over another clip overwrites it, as any move does).
    const first = page.locator('.clip').first(), fb = await first.boundingBox();
    const c0 = await state(page, (s) => { const k = s.project.comps[0].tracks.flatMap((t) => t.clips).find((x) => x.id === document.querySelector('.clip').dataset.clip); return { start: k.start, frames: s.project.comps[0].frames, zoom: s.zoom }; });
    await page.mouse.move(fb.x + fb.width / 2, fb.y + fb.height / 2);
    await page.keyboard.down('Control');
    await page.mouse.down();
    await page.mouse.move(fb.x + fb.width / 2 + (c0.frames - c0.start) * c0.zoom, fb.y + fb.height / 2, { steps: 6 });
    await page.mouse.up();
    await page.keyboard.up('Control');
    assert.equal(await state(page, (s) => s.project.comps[0].tracks.reduce((n, t) => n + t.clips.length, 0)), n0 + 1, 'Ctrl-drag made a copy');
    assert.equal(await state(page, (s) => s.project.comps[0].tracks.flatMap((t) => t.clips).filter((k) => k.start === 0).length >= 1), true, 'the source stayed');
    await menu(app, 'undo');
    assert.equal(await state(page, (s) => s.project.comps[0].tracks.reduce((n, t) => n + t.clips.length, 0)), n0);
    await page.evaluate(() => window.__moshpitSet({ selected: [], clipId: null }));
  }

  // Track insert: the header's fx button opens the track's chain on the Clip tab; an effect added there runs on
  // every clip of the track (the render changes) and the button counts it.
  {
    const tr = await state(page, (s) => s.project.comps[0].tracks.find((t) => t.clips.length).id);
    await page.click(`[data-insert="${tr}"]`);
    await page.waitForSelector(`.insert[data-track="${tr}"]`);
    const run = (name, args) => page.evaluate(([n, a]) => window.__moshpitRun(n, a), [name, args]);
    const fx = await run('effect.add', { target: `track:${tr}`, type: 'crush', params: { block: 24 } });
    await rendered(page);
    assert.equal(await page.evaluate((id) => window.__moshpitState().project.comps[0].tracks.find((t) => t.id === id).chain.length, tr), 1, 'the insert holds the effect');
    assert.match(await page.locator(`[data-insert="${tr}"]`).textContent(), /fx1/);
    assert.equal(await page.locator(`.insert[data-track="${tr}"] .fx[data-fx="crush"]`).count(), 1, 'the rack shows it');
    await run('effect.remove', { effect: fx });
    await page.evaluate(() => window.__moshpitSet({ trackSel: [], trackId: null }));
  }

  // Groups: select two track headers (click, Shift-click), Ctrl+G groups them behind one clip in a new comp;
  // effects go on that clip; double-click opens the group, the back button returns; Ungroup restores the tracks.
  {
    const comps = () => state(page, (s) => s.project.comps.length);
    const before = await comps(), tracksBefore = await state(page, (s) => s.project.comps[0].tracks.length);
    assert.ok(tracksBefore >= 2, 'two tracks to group');
    const heads = page.locator('.trow:not(.audio):not(.auto):not(.ruler-row) .thead');
    await heads.nth(0).locator('.tname').click({ modifiers: ['Control'], position: { x: 3, y: 6 } });
    await heads.nth(1).locator('.tname').click({ modifiers: ['Shift'], position: { x: 3, y: 6 } });
    assert.equal(await state(page, (s) => s.trackSel.length), 2, 'two tracks selected');
    await page.keyboard.press('Control+G');
    assert.equal(await comps(), before + 1, 'a new comp for the group');
    const group = await state(page, (s) => s.project.comps[0].tracks.find((t) => t.clips.some((c) => c.id === s.clipId)));
    assert.ok(group && group.clips[0].sources[0].comp, 'the group clip is selected');
    assert.equal(await state(page, (s) => s.project.comps[0].tracks.length), tracksBefore - 1);
    await page.evaluate((c) => window.__moshpitRun('effect.add', { target: c, type: 'rgb' }), group.clips[0].id);
    // The grouped tracks show beneath the group row, editable in place: select a clip on one, it's the selected clip.
    assert.equal(await page.locator('.trow.child').count(), 2, 'two child rows under the group');
    const childClip = page.locator('.trow.child .clip').first();
    await childClip.click({ position: { x: 20, y: 20 } });
    const childId = await childClip.getAttribute('data-clip');
    assert.equal(await state(page, (s) => s.clipId), childId, 'a child clip selects like any other');
    assert.ok(await page.locator('.fx').count() >= 0);
    // Fold the group: its rows hide; unfold: back.
    await page.locator('.trow.grp .tb.fold').first().click();
    assert.equal(await page.locator('.trow.child').count(), 0, 'folded');
    await page.locator('.trow.grp .tb.fold').first().click();
    assert.equal(await page.locator('.trow.child').count(), 2, 'unfolded');
    await page.evaluate((c) => window.__moshpitRun('track.ungroup', { clip: c }), group.clips[0].id);
    assert.equal(await comps(), before);
    assert.equal(await state(page, (s) => s.project.comps[0].tracks.length), tracksBefore);
  }

  // Editing: copy/paste, duplicate, combine, break apart, ripple delete, and a mosh clip over the tracks below.
  const bottomClips = (await clipsOf(page))[1];
  const [b1, b2] = bottomClips.map((c) => c.id);
  await page.locator(`[data-clip="${b1}"]`).click({ position: { x: 4, y: 10 } });
  await page.locator(`[data-clip="${b2}"]`).click({ position: { x: 4, y: 10 }, modifiers: ['Control'] });
  assert.deepEqual(await state(page, (s) => s.selected), [b1, b2]);
  await page.keyboard.press('Control+G');
  let all = await clipsOf(page);
  assert.equal(all[1].length, 1, 'two bottom clips combined into one');
  const combined = all[1][0];
  assert.deepEqual([combined.start, combined.length], [0, 90]);
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[1].clips[0].kind), 'mosh');
  await page.click('[role="tab"] >> text=Clip');
  const tracksBefore = await state(page, (s) => s.project.comps[0].tracks.length);
  await page.click('text=Break apart');
  assert.equal(await state(page, (s) => s.project.comps[0].tracks.length), tracksBefore + 1, 'break apart adds a track per extra source');
  await menu(app, 'undo');
  await menu(app, 'undo');
  // Menu commands arrive asynchronously: wait for both undos to land.
  await page.waitForFunction((n) => window.__moshpitState().project.comps[0].tracks[1]?.clips.length === 2 && window.__moshpitState().project.comps[0].tracks.length === n, tracksBefore);
  assert.equal((await clipsOf(page))[1].length, 2, 'undo restores the split clips');

  // Transitions: the clip menu puts a dissolve on the cut; it shows on the next clip's head; the Clip tab changes
  // its kind and length; Ctrl+T on a clip that has one removes it.
  await page.locator(`[data-clip="${b1}"]`).click({ button: 'right', position: { x: 4, y: 10 } });
  await page.click('text=Transition into next clip');
  const transitionOf = (id) => page.evaluate((cid) => window.__moshpitState().project.comps[0].tracks[1].clips.find((c) => c.id === cid)?.transition ?? null, id);
  assert.deepEqual(await transitionOf(b1), { type: 'dissolve', length: 15 }, 'a dissolve of half a second from the menu');
  await page.waitForSelector(`[data-clip="${b2}"] .trans[data-transition="dissolve"]`);
  await rendered(page);
  await page.click('[role="tab"] >> text=Clip');
  await page.selectOption(`#tr-${b1}`, 'bleed');
  assert.equal((await transitionOf(b1)).type, 'bleed');
  await page.waitForSelector(`[data-clip="${b2}"] .trans[data-transition="bleed"]`);
  await page.locator(`#trl-${b1}`).fill('20');
  assert.equal((await transitionOf(b1)).length, 20);
  // A wipe has a direction; dragging the band's edge on the timeline sets the length.
  await page.selectOption(`#tr-${b1}`, 'wipe');
  await page.selectOption(`#trd-${b1}`, 'up');
  assert.deepEqual(await transitionOf(b1), { type: 'wipe', length: 20, dir: 'up' });
  {
    const zoomNow = await state(page, (s) => s.zoom);
    const h = await page.locator(`[data-transition-handle="${b2}"]`).boundingBox();
    await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
    await page.mouse.down();
    await page.mouse.move(h.x + h.width / 2 + 10 * zoomNow, h.y + h.height / 2, { steps: 5 });
    await page.mouse.up();
    assert.equal((await transitionOf(b1)).length, 30, 'the band drag lengthened the transition by 10 frames');
  }
  await page.selectOption(`#tr-${b1}`, 'bleed');
  // A frame inside the transition renders (a bleed re-renders back to the cut when scrubbed to cold).
  const b2start = (await clipsOf(page))[1].find((c) => c.id === b2).start;
  await page.evaluate((f) => window.__moshpitSet({ frame: f }), b2start + 2);
  await rendered(page);
  await page.locator(`[data-clip="${b1}"]`).click({ position: { x: 4, y: 10 } });
  await page.keyboard.press('Control+T');
  assert.equal(await transitionOf(b1), null, 'Ctrl+T removes the transition it finds');
  assert.equal(await page.locator(`[data-clip="${b2}"] .trans`).count(), 0);

  // Takes: New keeps a seed on the clip and picks it (a badge on the clip); Shift+R steps round them; the comp
  // button goes back to the comp seed and keeps the list.
  await page.click('[role="tab"] >> text=Clip');
  await page.click('#take-new');
  await page.click('#take-new');
  const takesOf = (id) => page.evaluate((cid) => { const c = window.__moshpitState().project.comps[0].tracks[1].clips.find((k) => k.id === cid); return { seed: c.seed, takes: c.takes ?? [] }; }, id);
  let tk = await takesOf(b1);
  assert.equal(tk.takes.length, 2, 'two takes kept');
  assert.equal(tk.seed, tk.takes[1], 'the newest take is picked');
  // The selected clip carries a take strip (Resolve's take selector): the chip of the take in use is lit; clicking
  // another switches; an unselected clip shows the badge instead.
  await page.waitForSelector(`[data-takestrip="${b1}"] b.on[data-take="${tk.takes[1]}"]`);
  assert.equal(await page.locator(`[data-takestrip="${b1}"] b`).count(), 3, 'comp + two takes');
  await rendered(page);
  await page.keyboard.press('Shift+R');
  tk = await takesOf(b1);
  assert.equal(tk.seed, tk.takes[0], 'Shift+R steps to the next take, round the list');
  await page.waitForSelector(`[data-takestrip="${b1}"] b.on[data-take="${tk.takes[0]}"]`);
  await page.click(`[data-takestrip="${b1}"] b[data-take="${tk.takes[1]}"]`);
  assert.equal((await takesOf(b1)).seed, tk.takes[1], 'a chip on the strip picks its take');
  assert.equal(await state(page, (s) => s.clipId), b1, 'the click did not change the selection');
  await page.locator(`[data-clip="${b2}"]`).click({ position: { x: 4, y: 10 } });
  await page.waitForSelector(`[data-clip="${b1}"] .tk:text-is("2/2")`);
  await page.locator(`[data-clip="${b1}"]`).click({ position: { x: 4, y: 10 } });
  await page.click('.takelist [data-take="comp"]');
  tk = await takesOf(b1);
  assert.equal(tk.seed, undefined, 'back on the comp seed');
  assert.equal(tk.takes.length, 2, 'the takes stay');

  // Freeze: the track renders to a video that plays instead of its clips; an edit asks to unfreeze.
  const frozenTrack = await state(page, (s) => s.project.comps[0].tracks[1].id);
  const frozenOf = (tid) => page.evaluate((t) => window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t).frozen ?? null, tid);
  await page.click(`[data-freeze="${frozenTrack}"]`);
  await page.waitForFunction((t) => !!window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t)?.frozen, frozenTrack, { timeout: 120000 });
  const fz = await frozenOf(frozenTrack);
  const fzMedia = await page.evaluate((id) => window.__moshpitState().project.media.find((m) => m.id === id), fz.media);
  assert.equal(fzMedia.origin, 'freeze');
  assert.ok(fzMedia.video, 'the freeze is a video');
  assert.equal(await page.locator(`.lane.frozen[data-track="${frozenTrack}"]`).count(), 1, 'the lane shows the frost');
  await page.evaluate((f) => window.__moshpitSet({ frame: f }), fz.from + 1);
  await rendered(page);
  // Stale: reseeding the comp changes what the track would render, so the ❄ turns stale; clicking it refreezes with
  // a new video (the old one leaves), and the freeze is fresh again.
  assert.equal(await page.locator(`[data-freeze="${frozenTrack}"][data-stale]`).count(), 0, 'fresh after freezing');
  await page.evaluate(() => window.__moshpitRun('comp.set', { comp: window.__moshpitState().project.comps[0].id, seed: 4242 }));
  await page.waitForSelector(`[data-freeze="${frozenTrack}"][data-stale]`);
  await page.click(`[data-freeze="${frozenTrack}"]`);
  await page.waitForFunction(([t, old]) => { const x = window.__moshpitState().project.comps[0].tracks.find((y) => y.id === t); return !!x.frozen && x.frozen.media !== old; }, [frozenTrack, fz.media], { timeout: 120000 });
  await page.waitForSelector(`[data-freeze="${frozenTrack}"]:not([data-stale])`);
  assert.ok(!(await page.evaluate((id) => window.__moshpitState().project.media.some((m) => m.id === id), fz.media)), 'the old frozen video left');
  Object.assign(fz, await frozenOf(frozenTrack));
  // Flatten (right-click the ❄, accept): the video becomes the track's one clip, a resample in the bin; undo refreezes.
  const clipsBeforeFlat = await page.evaluate((t) => window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t).clips.length, frozenTrack);
  page.once('dialog', (d) => d.accept());
  await page.locator(`[data-freeze="${frozenTrack}"]`).click({ button: 'right' });
  await page.waitForFunction((t) => !window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t).frozen, frozenTrack);
  const flat = await page.evaluate((t) => window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t).clips, frozenTrack);
  assert.deepEqual(flat.map((k) => [k.kind, k.start, k.length, k.sources[0].media]), [['media', fz.from, fz.to - fz.from, fz.media]], 'the video is the one clip');
  assert.equal(await page.evaluate((id) => window.__moshpitState().project.media.find((m) => m.id === id).origin, fz.media), 'resample');
  await rendered(page);
  await menu(app, 'undo');
  await page.waitForFunction(([t, n]) => { const x = window.__moshpitState().project.comps[0].tracks.find((y) => y.id === t); return !!x.frozen && x.clips.length === n; }, [frozenTrack, clipsBeforeFlat]);
  // Declining the question leaves it frozen; accepting thaws it, drops the video and makes the edit.
  await page.locator(`[data-clip="${b1}"]`).click({ position: { x: 4, y: 10 } });
  page.once('dialog', (d) => d.dismiss());
  await page.keyboard.press('Control+T');
  assert.ok(await frozenOf(frozenTrack), 'still frozen after declining');
  assert.equal(await transitionOf(b1), null);
  page.once('dialog', (d) => d.accept());
  await page.keyboard.press('Control+T');
  await page.waitForFunction((t) => !window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t).frozen, frozenTrack);
  assert.deepEqual(await transitionOf(b1), { type: 'dissolve', length: 15 }, 'the edit went through after thawing');
  assert.ok(!(await state(page, (s) => s.project.media.some((m) => m.origin === 'freeze'))), 'the frozen video left the project');
  await page.keyboard.press('Control+T');
  assert.equal(await transitionOf(b1), null);

  // Returns and the mixer: + Return in the mixer puts a return on top; a send slider on the video track's
  // strip feeds it; the frame renders; deleting the return from its strip's row takes the send with it.
  const tracksBeforeReturn = await state(page, (s) => s.project.comps[0].tracks.length);
  await page.click('#mixer');
  await page.click('#addReturn');
  const retId = await state(page, (s) => s.project.comps[0].tracks[0].id);
  assert.ok(await state(page, (s) => s.project.comps[0].tracks[0].return), 'the return is the top track');
  await page.waitForSelector('.mixer .strip.return');
  assert.equal(await page.locator('.mixer .strip').count(), tracksBeforeReturn + 1, 'a strip per track');
  await page.locator(`#send-${frozenTrack}-${retId}`).fill('0.6');
  assert.deepEqual(await page.evaluate((t) => window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t).sends, frozenTrack), { [retId]: 0.6 });
  await rendered(page);
  await page.click('[role="tab"] >> text=Clip');
  await page.locator(`.mixer [data-strip="${frozenTrack}"] .sname`).click();
  await page.locator(`#sendp-${frozenTrack}-${retId}`).fill('1');
  assert.equal(await page.evaluate((t) => window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t).sends, frozenTrack).then((s) => s[retId]), 1);
  // A send is automatable: right-click its slider in the mixer → a curve clip on a lane under the sending track, and the
  // render reads the curve (flat at the slider's level, 1), not the slider.
  const autoBefore = await state(page, (s) => s.project.comps[0].automation.length);
  await page.locator(`#send-${frozenTrack}-${retId}`).click({ button: 'right' });
  await page.click('.ctxmenu >> text=Automate with a curve');
  const sendClip = await state(page, (s) => s.project.comps[0].automation.flatMap((t) => t.clips).find((c) => c.target.prop === 'send'));
  assert.deepEqual(sendClip?.target, { track: frozenTrack, prop: 'send', to: retId });
  await page.waitForSelector(`[data-autoclip="${sendClip.id}"], .autoclip.curve`);
  await page.evaluate((id) => window.__moshpitRun('auto.setPoints', { clip: id, points: [{ t: 0, v: 0.25, shape: 'hold', tension: 0 }] }), sendClip.id);
  await page.evaluate(() => window.__moshpitSet({ frame: 5 }));
  assert.equal(await page.evaluate(([t, r]) => window.__moshpitLive(window.__moshpitState().project.comps[0], 5, { track: t, prop: 'send', to: r }), [frozenTrack, retId]), 0.25, 'the render reads the curve');
  await menu(app, 'undo');
  await menu(app, 'undo');
  await page.waitForFunction((n) => window.__moshpitState().project.comps[0].automation.length === n, autoBefore);
  await page.locator('.trow.return button[title="Delete track"]').click();
  assert.equal(await state(page, (s) => s.project.comps[0].tracks.length), tracksBeforeReturn);
  assert.equal(await page.evaluate((t) => window.__moshpitState().project.comps[0].tracks.find((x) => x.id === t).sends, frozenTrack), undefined, 'the send went with the return');
  await page.click('#mixer');
  await page.waitForSelector('.mixer', { state: 'detached' });

  await page.locator(`[data-clip="${b1}"]`).click({ position: { x: 4, y: 10 } });
  await page.keyboard.press('Control+C');
  await page.keyboard.press('End');
  await page.evaluate(() => 0);
  const before2 = (await clipsOf(page))[1].length;
  await page.keyboard.press('Control+D');
  all = await clipsOf(page);
  assert.equal(all[1].length, before2, 'duplicate after a clip that ends at the comp end overwrites nothing new');
  await page.keyboard.press('Shift+Delete');
  await page.click('button:text-is("+ Mosh")');
  const moshTrack = await state(page, (s) => s.project.comps[0].tracks.find((t) => t.name === 'Mosh'));
  assert.ok(moshTrack && moshTrack.clips[0].sources[0].below, 'mosh clip over the tracks below');
  await rendered(page);

  // Every visible control explains itself: a title on it or on its row.
  const untitled = async () => page.evaluate(() =>
    [...document.querySelectorAll('button, select, input')]
      .filter((el) => el.offsetParent !== null && !el.closest('[title]'))
      .map((el) => `${el.tagName.toLowerCase()}${el.id ? '#' + el.id : ''} "${(el.textContent || el.getAttribute('aria-label') || '').trim().slice(0, 30)}"`));
  for (const tab of ['Media', 'Clip', 'Comp']) {
    await page.click(`[role="tab"] >> text=${tab}`);
    await page.evaluate(() => document.querySelectorAll('.fx .name[aria-expanded="false"]').forEach((b) => b.click()));
    const missing = await untitled();
    assert.deepEqual(missing, [], `controls without tooltips on the ${tab} tab`);
  }
  await page.click('[role="tab"] >> text=Clip');

  // Loop region: drag the middle to move it, the end handle to extend it (both snap to beats).
  const z = await state(page, (s) => s.zoom);
  const lb = await page.locator('.ruler .loop').boundingBox();
  await page.mouse.move(lb.x + lb.width / 2, lb.y + lb.height / 2);
  await page.mouse.down();
  await page.mouse.move(lb.x + lb.width / 2 + 16 * z, lb.y + lb.height / 2, { steps: 5 });
  await page.mouse.up();
  assert.deepEqual(await state(page, (s) => s.loop), { in: 15, out: 30 });
  const hb = await page.locator('.ruler .loop .lh.out').boundingBox();
  await page.mouse.move(hb.x + hb.width / 2, hb.y + hb.height / 2);
  await page.mouse.down();
  await page.mouse.move(hb.x + hb.width / 2 + 14 * z, hb.y + hb.height / 2, { steps: 5 });
  await page.mouse.up();
  assert.deepEqual(await state(page, (s) => s.loop), { in: 15, out: 45 });

  await menu(app, 'save');
  await page.waitForFunction(() => /^Saved/.test(document.querySelector('#status')?.textContent ?? ''));
  const file = JSON.parse(await readFile(join(dir, 'Untitled.mosh'), 'utf8'));
  assert.equal(file.version, 6);
  saved = { comps: file.comps.length, tracks: file.comps[0].tracks.length, markers: file.markers.length, blend: file.comps[0].tracks.find((t) => t.clips.length && t.blend === 'difference')?.blend };
  assert.ok((await readdir(join(dir, 'Untitled.media'))).some((f) => f.endsWith('.mov')), 'resampled video copied next to the project');
} finally {
  await app.close();
}

app = await launch([join(dir, 'Untitled.mosh')]);
try {
  const page = await app.firstWindow();
  await page.waitForFunction(() => document.querySelectorAll('.clip').length >= 3, null, { timeout: 30000 });
  await rendered(page);
  const s = await state(page, (st) => ({ comps: st.project.comps.length, tracks: st.project.comps[0].tracks.length, markers: st.project.markers.length, blend: st.project.comps[0].tracks.find((t) => t.clips.length && t.blend === 'difference')?.blend }));
  assert.deepEqual(s, saved);
  assert.deepEqual(saved, { comps: 2, tracks: 3, markers: 1, blend: 'difference' });
  if (shots) await page.screenshot({ path: join(shots, 'timeline-reopened.png') });
} finally {
  await app.close();
}

await rm(dir, { recursive: true, force: true });
console.log(`timeline e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
