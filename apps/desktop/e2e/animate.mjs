// End-to-end animators: the wave button on a setting adds an LFO, its panel edits it, the value sweeps over
// time, and it survives undo.
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-anim-'));
const packaged = process.env.MOSHPIT_EXE;
const shots = process.env.MOSHPIT_SHOTS;
const app = await electron.launch({
  ...(packaged ? { executablePath: packaged } : {}),
  args: packaged ? [] : [root],
  env: { ...process.env, MOSHPIT_E2E_DIR: dir },
});
const menu = (app, cmd) => app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const run = (page, name, args) => page.evaluate(([n, a]) => window.__moshpitRun(n, a), [name, args]);
const t0 = Date.now();
try {
  const page = await app.firstWindow();
  page.on('console', (m) => m.type() === 'error' && console.log('renderer error:', m.text().slice(0, 300)));
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  const comp = await state(page, (s) => s.project.mainComp);
  // A still comp (one frame) still shows Play; pressing it makes the comp 4 seconds long and plays.
  await run(page, 'comp.set', { comp, frames: 1 });
  await page.click('#play');
  await page.waitForFunction(() => window.__moshpitState().playing);
  assert.equal(await state(page, (s) => s.project.comps[0].frames), 120);
  await page.click('#play');
  await run(page, 'comp.set', { comp, frames: 60 });

  // The wave button on RGB split's Red X adds a sine animator and opens its panel.
  const rgb = page.locator('.fx[data-fx="rgb"]');
  await rgb.locator('.name').click();
  const row = rgb.locator('.pwrap', { has: page.locator('label', { hasText: 'Red X' }) });
  await row.locator('.wavebtn').click();
  const fx = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb'));
  assert.equal(fx.anim.rx.shape, 'sine');
  await row.locator('.lfo select').first().selectOption('saw');
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').anim.rx.shape), 'saw');

  // A saw over the clip sweeps the whole range: low at the start, middle halfway.
  const live = (f) => page.evaluate(([f, id]) => window.__moshpitLive(window.__moshpitState().project.comps[0], f, { effect: id, param: 'rx' }), [f, fx.id]);
  assert.equal(await live(0), -120);
  assert.ok(Math.abs((await live(30)) - 0) <= 5, `halfway ${await live(30)}`);
  // The badge shows the value at the playhead.
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press('Home');
  assert.match(await row.locator('.autobadge').textContent(), /-120/);
  if (shots) await page.screenshot({ path: join(shots, 'animate.png') });

  // Undo takes the shape back to sine; the ✕ removes the animator.
  await menu(app, 'undo');
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').anim.rx.shape === 'sine', null, { timeout: 5000 });
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').anim.rx.shape), 'sine');
  await row.locator('.lfo button', { hasText: '✕' }).click();
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').anim), undefined);

  // A moving still with feedback: a fresh clip with Transform (Move X on a saw) then Feedback, from the UI.
  for (const f of await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.map((x) => x.id))) await run(page, 'effect.remove', { effect: f });
  await page.selectOption('[aria-label="Add effect"]', 'transform');
  const tf = page.locator('.fx[data-fx="transform"]');
  await tf.locator('.pwrap', { has: page.locator('label', { hasText: 'Move X' }) }).locator('.wavebtn').click();
  await tf.locator('.lfo select').first().selectOption('saw');
  await page.selectOption('[aria-label="Add effect"]', 'feedback');
  const types = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.map((x) => x.type));
  assert.deepEqual(types, ['transform', 'feedback']);
  // Frame 20 renders its 8 frames of history without errors, and differs from frame 0.
  const rendered = () => page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
  const pixels = async () => (await page.locator('#out').screenshot()).toString('base64');
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press('Home');
  await page.waitForTimeout(500);
  await rendered();
  const first = await pixels();
  for (let i = 0; i < 20; i++) await page.keyboard.press('ArrowRight');
  await page.waitForTimeout(500);
  await rendered();
  const status = await page.textContent('#status');
  console.log(`frame 20 with feedback: ${status}`);
  assert.notEqual(await pixels(), first, 'the still moves');
  if (shots) await page.screenshot({ path: join(shots, 'feedback.png') });

  // Triggers on the Comp tab: a gate on the beat for the feedback, then a recipe trigger on the clip.
  await page.click('[role="tab"] >> text=Comp');
  await page.click('.triggers button:has-text("+ Trigger")');
  const trig = page.locator('.trig').first();
  await trig.locator('[aria-label="Action"]').selectOption('gate');
  const fbId = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'feedback').id);
  await trig.locator('[aria-label="Effect"]').selectOption(fbId);
  let t = await state(page, (s) => s.project.comps[0].triggers[0]);
  assert.deepEqual([t.source, t.action, t.effect, t.hold], ['beat', 'gate', fbId, 4]);
  await trig.locator('[aria-label="Action"]').selectOption('recipe');
  await trig.locator('[aria-label="Clip"]').selectOption({ index: 1 });
  await trig.locator('.trig-recipes label', { hasText: 'Classic mosh' }).locator('input').check();
  t = await state(page, (s) => s.project.comps[0].triggers[0]);
  assert.deepEqual(t.recipes, ['Classic mosh']);
  // A frame after the first beat renders with the recipe swapped in.
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press('ArrowRight');
  await page.waitForTimeout(500);
  await rendered();
  assert.match(await page.textContent('#status'), /^Rendered in/);
  if (shots) await page.screenshot({ path: join(shots, 'triggers.png') });
} finally {
  await app.close();
}
await rm(dir, { recursive: true, force: true });
console.log(`animate e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
