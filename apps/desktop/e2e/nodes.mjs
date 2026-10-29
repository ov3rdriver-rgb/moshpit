// End-to-end node graph: open a clip as nodes (no pixel change), add a delay and a blend, wire them with the mouse
// into an echo, edit the stack from the rack, then try to go back to a stack (refused: it branches).
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-nodes-'));
const packaged = process.env.MOSHPIT_EXE;
const shots = process.env.MOSHPIT_SHOTS;
const app = await electron.launch({ ...(packaged ? { executablePath: packaged } : {}), args: packaged ? [] : [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir } });
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const run = (page, name, args) => page.evaluate(([n, a]) => window.__moshpitRun(n, a), [name, args]);
const rendered = (page) => page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
const t0 = Date.now();
try {
  const page = await app.firstWindow();
  page.on('console', (m) => m.type() === 'error' && console.log('renderer error:', m.text().slice(0, 300)));
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  await run(page, 'comp.set', { comp: await state(page, (s) => s.project.mainComp), frames: 30 });
  await rendered(page);
  const before = (await page.locator('#out').screenshot()).toString('base64');

  // Open as nodes from the rack: the Nodes view opens with the clip's linked nodes, and the picture is unchanged.
  await page.click('.srcactions button:has-text("Open as nodes")');
  await page.waitForSelector('.nodes .node');
  const kinds = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].graph.nodes.map((n) => n.kind));
  assert.ok(['mix', 'stack', 'output'].every((k) => kinds.includes(k)), kinds.join());
  // Compare at the same layout: the Nodes view shrinks the monitor.
  await page.click('.viewtabs button:has-text("Monitor")');
  await page.waitForTimeout(600);
  await rendered(page);
  assert.equal((await page.locator('#out').screenshot()).toString('base64'), before, 'opening as nodes changes nothing');
  await page.click('.viewtabs button:has-text("Nodes")');

  // Add a delay and a blend, then wire: stack → blend.0, stack → delay.0, delay → blend.1, blend → output.0.
  await page.click('.nodebar button:has-text("+ Delay")');
  await page.click('.nodebar button:has-text("+ Blend")');
  const g = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].graph);
  const id = (k) => g.nodes.find((n) => n.kind === k).id;
  // Spread them out so the drags don't overlap.
  for (const n of g.nodes.filter((x) => x.kind === 'source')) await run(page, 'node.move', { node: n.id, x: 10, y: 10 + g.nodes.indexOf(n) * 70 });
  await run(page, 'node.move', { node: id('mix'), x: 190, y: 10 });
  await run(page, 'node.move', { node: id('stack'), x: 190, y: 120 });
  await run(page, 'node.move', { node: id('delay'), x: 380, y: 170 });
  await run(page, 'node.move', { node: id('blend'), x: 380, y: 60 });
  await run(page, 'node.move', { node: id('output'), x: 570, y: 10 });
  await page.click('.nodebar button:has-text("Frame all")');
  const centre = async (sel) => { await page.locator(sel).scrollIntoViewIfNeeded(); const b = await page.locator(sel).boundingBox(); return [b.x + b.width / 2, b.y + b.height / 2]; };
  const wireUp = async (from, to, port) => {
    await page.locator(`[data-node="${to}"] [data-in="${port}"]`).scrollIntoViewIfNeeded();
    const [x0, y0] = await centre(`[data-node="${from}"] .port.out`), [x1, y1] = await centre(`[data-node="${to}"] [data-in="${port}"]`);
    await page.mouse.move(x0, y0);
    await page.mouse.down();
    await page.mouse.move(x1, y1, { steps: 8 });
    await page.mouse.up();
  };
  await wireUp(id('stack'), id('blend'), 0);
  await wireUp(id('stack'), id('delay'), 0);
  await wireUp(id('delay'), id('blend'), 1);
  await wireUp(id('blend'), id('output'), 0);
  const edges = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].graph.edges);
  const has = (from, to, port) => edges.some((e) => e.from === from && e.to === to && e.port === port);
  assert.ok(has(id('stack'), id('blend'), 0) && has(id('stack'), id('delay'), 0) && has(id('delay'), id('blend'), 1) && has(id('blend'), id('output'), 0), JSON.stringify(edges));

  // The rack still edits the clip as before: Add effect goes into the clip's own chain (the linked Clip chain node).
  await page.selectOption('[aria-label="Add effect"] >> nth=0', 'wave');
  const chain = await state(page, (s) => s.project.comps[0].tracks[0].clips[0].chain.map((f) => f.type));
  assert.ok(chain.includes('wave'), chain.join());
  assert.ok(await page.locator('.panel h2', { hasText: 'Effect chain' }).isVisible(), 'the usual panels stay');
  // Blend settings from the rack.
  await page.click(`[data-node="${id('blend')}"] header`);
  await page.selectOption('[aria-label="Blend mode"]', 'difference');
  assert.equal(await state(page, (s) => s.project.comps[0].tracks[0].clips[0].graph.nodes.find((n) => n.kind === 'blend').blend), 'difference');

  // It renders, frame 10 included (the delay reads frame 6).
  await page.evaluate(() => document.activeElement?.blur());
  for (let i = 0; i < 10; i++) await page.keyboard.press('ArrowRight');
  await page.waitForTimeout(400);
  await rendered(page);
  if (shots) await page.screenshot({ path: join(shots, 'nodes.png') });

  // Middle-drag pans the canvas; the wheel zooms.
  const world = () => page.locator('.nodeworld').evaluate((el) => el.style.transform);
  const t1 = await world();
  const box = await page.locator('.nodecanvas').boundingBox();
  await page.mouse.move(box.x + 40, box.y + box.height - 20);
  await page.mouse.down({ button: 'middle' });
  await page.mouse.move(box.x + 140, box.y + box.height - 60, { steps: 5 });
  await page.mouse.up({ button: 'middle' });
  const t2 = await world();
  assert.notEqual(t2, t1, 'middle-drag pans');
  await page.mouse.wheel(0, -300);
  await page.waitForTimeout(100);
  const scale = (t) => Number(t.match(/scale\(([\d.]+)\)/)[1]);
  assert.ok(scale(await world()) > scale(t2), 'wheel up zooms in');

  // Split the stack from the rack (between its effects), then join the halves back.
  await run(page, 'effect.add', { target: `node:${id('stack')}`, type: 'rgb' });
  await page.click('.nodebar button:has-text("Frame all")');
  await page.click(`[data-node="${id('stack')}"] header`);
  const nStacks = () => state(page, (s) => s.project.comps[0].tracks[0].clips[0].graph.nodes.filter((n) => n.kind === 'stack').length);
  await page.click('.viewtabs button:has-text("Nodes")');
  const before2 = await nStacks();
  await page.locator('.splitfx').last().click();
  assert.equal(await nStacks(), before2 + 1, 'split adds a stack');
  await page.click('.nodebar button:has-text("Frame all")');
  await page.click('button:has-text("Join next stack into the chain")');
  assert.equal(await nStacks(), before2, 'join merges them');

  // The graph can't be removed while it has extra nodes.
  await page.click('.nodebar button:has-text("Remove graph")');
  await page.waitForFunction(() => /extra nodes/.test(document.querySelector('#status')?.textContent ?? ''));
  assert.ok(await state(page, (s) => !!s.project.comps[0].tracks[0].clips[0].graph));
} finally {
  await app.close();
}
await rm(dir, { recursive: true, force: true });
console.log(`nodes e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
