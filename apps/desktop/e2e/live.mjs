// End-to-end MIDI and OSC: learn a MIDI CC through the right-click menu (MIDI simulated: CI has no hardware),
// sweep a param with it, undo a knob burst in one step; learn and drive a param with real OSC over UDP; and fire
// live triggers from an OSC address and a MIDI note.
import assert from 'node:assert/strict';
import { createSocket } from 'node:dgram';
import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const osc = createRequire(join(root, 'package.json'))('osc/src/osc.js');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-live-'));
const packaged = process.env.MOSHPIT_EXE;
const port = 39000 + Math.floor(Math.random() * 2000);
const app = await electron.launch({ ...(packaged ? { executablePath: packaged } : {}), args: packaged ? [] : [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_OSC_PORT: String(port), MOSHPIT_BUG_DIR: join(dir, 'bugs') } });
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const run = (page, name, args) => page.evaluate(([n, a]) => window.__moshpitRun(n, a), [name, args]);
const midi = (page, e) => page.evaluate((x) => window.__moshpitControl(x), e);
const udp = createSocket('udp4');
const sendOsc = (address, ...args) => new Promise((res) => udp.send(Buffer.from(osc.writePacket({ address, args: args.map((v) => ({ type: 'f', value: v })) })), port, '127.0.0.1', res));
const menu = (cmd) => app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);
const t0 = Date.now();
try {
  const page = await app.firstWindow();
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  const fx = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').id);
  const rx = () => state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').params.rx);
  const bx = () => state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').params.bx);

  // MIDI learn from the right-click menu, then a CC sweeps Red X across its range.
  const card = page.locator('.fx[data-fx="rgb"]');
  await card.locator('.name').click();
  await card.locator('.prm', { has: page.locator('label', { hasText: 'Red X' }) }).click({ button: 'right' });
  await page.click('.ctxmenu button:has-text("Learn MIDI / OSC")');
  await page.waitForFunction(() => /^Learning/.test(document.querySelector('#status')?.textContent ?? ''));
  await midi(page, { kind: 'cc', channel: 1, number: 74, value: 0.3 });
  assert.deepEqual(await state(page, (s) => s.project.controls.map((c) => c.source)), [{ kind: 'cc', channel: 1, number: 74 }]);
  const before = await rx();
  for (const v of [0.2, 0.6, 1]) await midi(page, { kind: 'cc', channel: 1, number: 74, value: v });
  assert.equal(await rx(), 120, 'CC at the top is the max');
  await midi(page, { kind: 'cc', channel: 1, number: 74, value: 0 });
  assert.equal(await rx(), -120, 'CC at the bottom is the min');
  // The burst settles into one undo step.
  await page.waitForTimeout(600);
  await menu('undo');
  await page.waitForFunction((b) => window.__moshpitState().project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').params.rx === b, before, { timeout: 5000 });

  // OSC learn over real UDP, then an OSC value drives Blue X.
  await card.locator('.prm', { has: page.locator('label', { hasText: 'Blue X' }) }).click({ button: 'right' });
  await page.click('.ctxmenu button:has-text("Learn MIDI / OSC")');
  await sendOsc('/moshpit/bx', 0.5);
  await page.waitForFunction(() => window.__moshpitState().project.controls?.some((c) => c.source.kind === 'osc'), null, { timeout: 5000 });
  await sendOsc('/moshpit/bx', 1);
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').params.bx === 120, null, { timeout: 5000 });
  assert.equal(await bx(), 120);
  // The Controls panel (Comp tab) lists both mappings and the OSC port.
  await page.click('[role="tab"] >> text=Comp');
  await page.waitForSelector('.ctlmap:has-text("CC 74 · ch 1")');
  await page.waitForSelector('.ctlmap:has-text("OSC /moshpit/bx")');
  assert.match(await page.textContent('.controls .ph .aux'), new RegExp(`OSC on UDP ${port}`));

  // Live triggers: an OSC address toggles RGB split; a MIDI note reseeds it.
  const comp = await state(page, (s) => s.project.mainComp);
  await run(page, 'trigger.add', { comp, trigger: { source: 'osc', address: '/hit', action: 'toggle', effect: fx } });
  await sendOsc('/hit');
  await page.waitForFunction(() => !window.__moshpitState().project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').on, null, { timeout: 5000 });
  await run(page, 'trigger.add', { comp, trigger: { source: 'midi note', note: 36, action: 'reseed', effect: fx } });
  const key = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').seedKey ?? '');
  await midi(page, { kind: 'note', channel: 10, number: 37, on: true, value: 1 });
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').seedKey ?? ''), key, 'another note does nothing');
  await midi(page, { kind: 'note', channel: 10, number: 36, on: true, value: 1 });
  assert.notEqual(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb').seedKey ?? ''), key, 'note 36 reseeds');

  // Record hits: a live trigger hit also drops a marker at the playhead.
  await page.keyboard.press('Home');
  await page.evaluate(() => window.__moshpitSet?.({ recordHits: true }));
  await sendOsc('/hit');
  await page.waitForFunction(() => window.__moshpitState().project.markers.some((m) => /^hit · OSC \/hit/.test(m.name)), null, { timeout: 5000 });

  // Help → Report a bug writes the report folder.
  await menu('reportBug');
  await page.waitForFunction(() => /^Bug report saved/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
  const [report] = await readdir(join(dir, 'bugs'));
  const files = (await readdir(join(dir, 'bugs', report))).sort();
  for (const f of ['about.json', 'errors.log', 'frame.png', 'project.mosh', 'state.json', 'window.png']) assert.ok(files.includes(f), `${f} in ${files}`);
  assert.equal(JSON.parse(await readFile(join(dir, 'bugs', report, 'project.mosh'), 'utf8')).app, 'moshpit');
} finally {
  udp.close();
  await app.close();
}
await rm(dir, { recursive: true, force: true });
console.log(`live e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
