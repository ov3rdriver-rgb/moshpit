// End-to-end smoke test of the built app (run `pnpm e2e`): launch, render, edit, undo, export, save, reopen.
import assert from 'node:assert/strict';
import { mkdtemp, readFile, readdir, rm, stat } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-'));
const shots = process.env.MOSHPIT_SHOTS;

// MOSHPIT_EXE runs the test against a packaged build instead of out/.
const exe = process.env.MOSHPIT_EXE;
const launch = (args = [], extraEnv = {}) =>
  electron.launch({
    ...(exe ? { executablePath: exe } : {}),
    args: exe ? args : [root, ...args],
    env: { ...process.env, MOSHPIT_E2E_DIR: dir, ...extraEnv },
  });
const rendered = (page) =>
  page.waitForFunction(
    () => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''),
    null,
    { timeout: 30000 },
  );
const status = (page) => page.textContent('#status');
const menu = (app, cmd) =>
  app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);

function pngInfo(b) {
  assert.equal(b.subarray(1, 4).toString(), 'PNG');
  return { width: b.readUInt32BE(16), height: b.readUInt32BE(20), colorType: b[25] };
}

const t0 = Date.now();
let app = await launch();
try {
  const page = await app.firstWindow();
  // Wait for the generated samples, so the first import replaces them (as on a real first launch).
  await page.waitForFunction(() => window.__moshpitState?.().project.media.length >= 3, null, { timeout: 30000 });
  await rendered(page);
  assert.equal(await page.locator('.th').count(), 3, 'three sample sources');
  assert.equal(await page.locator('.fx').count(), 6, 'default chain');
  // Drag the second effect's number above the first: the chain reorders (the second card is the visible, closed one).
  {
    const order = () => page.evaluate(() => [...document.querySelectorAll('.fx')].map((e) => e.getAttribute('data-fx')));
    const was = await order();
    await page.locator('.fx .idx.grip').nth(1).scrollIntoViewIfNeeded();
    const grip = await page.locator('.fx .idx.grip').nth(1).boundingBox(), first = await page.locator('.fx').first().boundingBox();
    await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
    await page.mouse.down();
    await page.mouse.move(first.x + 20, first.y + 4, { steps: 6 });
    await page.mouse.up();
    assert.deepEqual(await order(), [was[1], was[0], ...was.slice(2)], 'dragged to the top');
    await menu(app, 'undo');
    assert.deepEqual(await order(), was);
  }
  if (shots) await page.screenshot({ path: join(shots, 'boot.png') });

  // Tests get no first-run offer. Help → Walkthrough: every step's control is on screen, and a step ticks itself off.
  assert.equal(await page.locator('[aria-label="Walkthrough offer"]').count(), 0);
  await menu(app, 'tour');
  const tour = page.locator('[aria-label="Walkthrough"]');
  await tour.waitFor();
  for (let i = 0; ; i++) {
    const missing = await tour.locator('text=isn’t on screen').count();
    assert.equal(missing, 0, `walkthrough step ${i + 1} finds its control`);
    if (i === 3) {
      await page.mouse.move(10, 400);
      await page.keyboard.press('r');
      await tour.locator('text=✓ Done').waitFor({ timeout: 5000 });
    }
    if (i === 1 && shots) await page.screenshot({ path: join(shots, 'walkthrough.png') });
    const next = tour.locator('button', { hasText: /^(Next|Finish)$/ });
    const last = (await next.textContent()) === 'Finish';
    await next.click();
    if (last) break;
  }
  assert.equal(await tour.count(), 0);

  // Size: a preset sets width × height; typing one side with the shape locked scales the other; unlocked, it's exact.
  const size = () => page.evaluate(() => { const c = window.__moshpitState().project.comps[0]; return [c.longSide, c.aspect]; });
  await page.selectOption('#size', '1920x1080');
  assert.deepEqual(await size(), [1920, '1920:1080']);
  await page.fill('#sizeW', '960');
  await page.press('#sizeW', 'Enter');
  assert.deepEqual(await size(), [960, '1920:1080'], 'locked: the long side scales');
  assert.equal(await page.inputValue('#sizeH'), '540');
  await page.click('.sizebox .lock');
  await page.fill('#sizeH', '960');
  await page.press('#sizeH', 'Enter');
  assert.deepEqual(await size(), [960, '960:960'], 'unlocked: exact');
  await page.selectOption('#size', 'first');
  assert.equal((await size())[1], 'first image');
  // An app, not a page: sweeping the mouse across the toolbar selects no text.
  const bar = await page.locator('.tlbar').boundingBox();
  await page.mouse.move(bar.x + 5, bar.y + 10);
  await page.mouse.down();
  await page.mouse.move(bar.x + bar.width - 5, bar.y + 10, { steps: 5 });
  await page.mouse.up();
  assert.equal(await page.evaluate(() => String(getSelection())), '', 'no text selected by a drag');

  // The UI thread stays responsive during a heavy render: measure the worst gap between animation frames.
  await page.evaluate(() => window.__moshpitRun('comp.set', { comp: window.__moshpitState().project.mainComp, longSide: 2048 }));
  const gap = await page.evaluate(
    () =>
      new Promise((res) => {
        let last = performance.now(),
          worst = 0;
        const t = performance.now();
        const f = (now) => {
          worst = Math.max(worst, now - last);
          last = now;
          if (now - t < 1500) requestAnimationFrame(f);
          else res(worst);
        };
        requestAnimationFrame(f);
      }),
  );
  console.log(`worst frame gap during a 2048px render: ${gap.toFixed(1)} ms`);
  assert.ok(gap < 100, `UI blocked for ${gap} ms`);
  await rendered(page);

  // Recipe, then undo restores the previous chain.
  await page.selectOption('#recipe', 'Mosaic drip portrait');
  await rendered(page);
  assert.equal(await page.locator('.fx').count(), 6);
  assert.equal(await page.locator('.fx').first().getAttribute('data-fx'), 'cutout');
  if (shots) await page.screenshot({ path: join(shots, 'recipe.png') });
  await menu(app, 'undo');
  await page.waitForFunction(() => document.querySelector('.fx')?.getAttribute('data-fx') === 'face');
  await menu(app, 'redo');
  await page.waitForFunction(() => document.querySelector('.fx')?.getAttribute('data-fx') === 'cutout');
  await rendered(page);

  // Schema-driven controls: a slider edit is one undo step.
  const before = await page.locator('.fx').nth(1).locator('input[type=range]').first().inputValue();
  await page.locator('.fx').nth(1).locator('input[type=range]').first().fill('20');
  await menu(app, 'undo');
  assert.equal(await page.locator('.fx').nth(1).locator('input[type=range]').first().inputValue(), before);
  await menu(app, 'redo');

  // Export a transparent 8K PNG.
  await page.selectOption('#bg', 'transparent');
  await page.selectOption('[aria-label="Export size"]', '8192');
  await page.click('#export');
  await page.waitForFunction(
    () => /^Exported|failed/.test(document.querySelector('#status')?.textContent ?? ''),
    null,
    { timeout: 120000 },
  );
  const exported = await status(page);
  assert.match(exported, /^Exported/, exported);
  const png = (await readdir(dir)).find((f) => f.endsWith('.png'));
  const info = pngInfo(await readFile(join(dir, png)));
  console.log(`export: ${info.width}×${info.height}, colour type ${info.colorType}`);
  assert.equal(Math.max(info.width, info.height), 8192);
  assert.equal(info.colorType, 6, 'RGBA PNG');

  // Resample adds a source.
  await page.keyboard.press('s');
  await page.waitForFunction(() => document.querySelectorAll('.th').length === 4, null, { timeout: 30000 });

  // Save the project; samples and the resample are written next to it.
  await menu(app, 'save');
  await page.waitForFunction(() => /^Saved/.test(document.querySelector('#status')?.textContent ?? ''));
  const media = await readdir(join(dir, 'Untitled.media'));
  assert.equal(media.length, 4);
  const project = JSON.parse(await readFile(join(dir, 'Untitled.mosh'), 'utf8'));
  assert.equal(project.version, 6);
  assert.ok(project.media.every((m) => m.path.startsWith('Untitled.media/')));
  assert.match(
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].getTitle()),
    /^Untitled\.mosh — Moshpit/,
  );
} finally {
  await app.close();
}

// Reopen from the command line, as a file association would.
app = await launch([join(dir, 'Untitled.mosh')]);
try {
  const page = await app.firstWindow();
  await page.waitForFunction(() => document.querySelectorAll('.th').length === 4, null, { timeout: 30000 });
  await rendered(page);
  assert.equal(await page.locator('.fx').first().getAttribute('data-fx'), 'cutout');
  assert.equal(await page.evaluate(() => window.__moshpitState().project.comps[0].longSide), 2048);
  if (shots) await page.screenshot({ path: join(shots, 'reopened.png') });
} finally {
  await app.close();
}

assert.ok((await stat(join(dir, 'Untitled.mosh'))).size > 0);

// Autosave: an unsaved edit, a snapshot, the app closed without saving; the next launch offers the work back.
app = await launch([join(dir, 'Untitled.mosh')]);
try {
  const page = await app.firstWindow();
  await page.waitForFunction(() => document.querySelectorAll('.th').length === 4, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitRun('comp.set', { comp: window.__moshpitState().project.mainComp, seed: 777 }));
  assert.equal(await page.evaluate(() => window.__moshpitAutosave()), true, 'snapshot written');
} finally {
  await app.close();
}
app = await launch([], { MOSHPIT_E2E_RECOVER: '1' });
try {
  const page = await app.firstWindow();
  page.on('dialog', (d) => d.accept());
  await page.waitForFunction(() => /Recovered unsaved work/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
  assert.equal(await page.evaluate(() => window.__moshpitState().project.comps[0].seed), 777, 'the unsaved edit is back');
  assert.ok(await page.evaluate(() => window.__moshpitState().projectPath?.endsWith('Untitled.mosh')), 'and it knows its file');
  assert.equal(await page.evaluate(() => window.__moshpitAutosave()), true, 'it counts as unsaved');
} finally {
  await app.close();
}
await rm(dir, { recursive: true, force: true });
console.log(`smoke test passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
