// End-to-end performance mode with Chromium's fake camera and microphone: the output window mirrors the monitor,
// a camera goes in the bin and renders live, the audio input's level moves and its onsets fire a live trigger,
// recipe keys work while performing, and Esc closes the output.
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-perform-'));
const packaged = process.env.MOSHPIT_EXE;
const app = await electron.launch({ ...(packaged ? { executablePath: packaged } : {}), args: packaged ? [] : [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_FAKE_MEDIA: '1' } });
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const run = (page, name, args) => page.evaluate(([n, a]) => window.__moshpitRun(n, a), [name, args]);
const t0 = Date.now();
try {
  const page = await app.firstWindow();
  page.on('console', (m) => m.type() === 'error' && !/XNNPACK/.test(m.text()) && console.log('renderer error:', m.text().slice(0, 300)));
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  await page.click('[role="tab"] >> text=Comp');
  await page.waitForSelector('.perform');

  // The output window opens and gets the monitor's picture.
  const opened = app.waitForEvent('window');
  await page.click('.perform button:has-text("Open output")');
  const out = await opened;
  await page.waitForFunction(() => window.__moshpitState().performing);
  await run(page, 'comp.set', { comp: await state(page, (s) => s.project.mainComp), seed: 123 });
  await page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
  await out.waitForFunction(() => (document.querySelector('canvas')?.width ?? 0) > 16, null, { timeout: 30000 });
  const [ow, mw] = [await out.evaluate(() => document.querySelector('canvas').width), await page.evaluate(() => document.querySelector('#out').width)];
  assert.equal(ow, mw, 'the output mirrors the monitor');

  // A fake camera goes in the bin as live media and renders on a track.
  await page.waitForFunction(() => document.querySelectorAll('[aria-label="Camera"] option').length > 1, null, { timeout: 10000 });
  await page.click('.perform button:has-text("Add to bin")');
  await page.waitForFunction(() => window.__moshpitState().project.media.some((m) => m.origin === 'live'), null, { timeout: 15000 });
  const cam = await state(page, (s) => s.project.media.find((m) => m.origin === 'live'));
  assert.ok(cam.width > 0 && cam.video.frames > 1000, JSON.stringify(cam));
  const track = await state(page, (s) => s.project.comps[0].tracks[0].id);
  await run(page, 'clip.addMedia', { track, start: 0, source: { media: cam.id }, length: 30 });
  await page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });

  // The audio input: its level moves, and its onsets fire a live trigger (toggle RGB split).
  await page.click('.perform button:has-text("Listen")');
  await page.waitForFunction(() => window.__moshpitState().liveAudio, null, { timeout: 10000 });
  await page.waitForFunction(() => window.__moshpitState().liveLevel > 0.05, null, { timeout: 10000 });
  const fx = await run(page, 'effect.add', { target: await state(page, (s) => s.project.comps[0].tracks[0].clips.at(-1).id), type: 'rgb' });
  await run(page, 'trigger.add', { comp: await state(page, (s) => s.project.mainComp), trigger: { source: 'onset', track: 'live', action: 'toggle', effect: fx } });
  const on0 = await state(page, (s) => s.project.comps[0].tracks[0].clips.flatMap((k) => k.chain).find((f) => f.type === 'rgb' && f.id).on);
  await page.waitForFunction(([id, was]) => window.__moshpitState().project.comps[0].tracks[0].clips.flatMap((k) => k.chain).find((f) => f.id === id)?.on !== was, [fx, on0], { timeout: 15000 });

  // Recipe keys while performing: 2 loads the second recipe onto the selected clip.
  const clip = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].id);
  await page.locator(`[data-clip="${clip}"]`).click({ position: { x: 8, y: 8 } });
  await page.evaluate(() => document.activeElement?.blur());
  // The status says "Recipe 2: …" until the render that follows replaces it, so judge by the chain instead.
  const chain0 = JSON.stringify(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.map((f) => f.type)));
  await page.keyboard.press('2');
  await page.waitForFunction((was) => JSON.stringify(window.__moshpitState().project.comps[0].tracks[0].clips[0].chain.map((f) => f.type)) !== was, chain0, { timeout: 5000 });

  // Spout/Syphon: frames reach a sender named Moshpit that other apps can see.
  await page.click('[role="tab"] >> text=Comp');
  const st0 = await page.evaluate(() => window.moshpit.spoutStatus());
  if (st0.available) {
    await page.click('.perform button:has-text("Send")');
    await page.waitForFunction(() => window.__moshpitState().spouting);
    await run(page, 'comp.set', { comp: await state(page, (s) => s.project.mainComp), seed: 321 });
    for (let i = 0; i < 60 && !((await page.evaluate(() => window.moshpit.spoutStatus())).frames > 0); i++) await page.waitForTimeout(250);
    const st = await page.evaluate(() => window.moshpit.spoutStatus());
    console.log(`spout: ${st.frames} frames sent, ${st.dropped} dropped, senders: ${st.senders.join(', ')}`);
    assert.ok(st.senders.includes('Moshpit'), `senders ${st.senders}`);
    await page.click('.perform button:has-text("Stop sending")');
    for (let i = 0; i < 20 && (await page.evaluate(() => window.moshpit.spoutStatus())).running; i++) await page.waitForTimeout(250);
    assert.equal((await page.evaluate(() => window.moshpit.spoutStatus())).running, false);
  } else console.log('spout: not available here, skipped');

  // Esc in the output window closes it.
  // (The window closes during the key press, so the press itself may report the page gone.)
  await out.keyboard.press('Escape').catch(() => {});
  await page.waitForFunction(() => !window.__moshpitState().performing, null, { timeout: 5000 });
  await page.click('[role="tab"] >> text=Comp');
  await page.click('.perform button:has-text("Stop")');
  await page.waitForFunction(() => !window.__moshpitState().liveAudio);
} finally {
  await app.close();
}
await rm(dir, { recursive: true, force: true });
console.log(`perform e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
