// Soak test: drive the app for a long session (SOAK_MINUTES, default 30) on a video comp: play, scrub, edit params,
// add and remove effects, undo, open the node view, save. Every minute it records playback fps, dropped frames,
// render time per frame and memory (all processes, from Electron's app metrics), then reports the trend. It fails if
// fps falls by more than a third or memory keeps growing past the warm-up.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const ff = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`, 'ffmpeg' + (process.platform === 'win32' ? '.exe' : ''));
const MINUTES = Number(process.env.SOAK_MINUTES ?? 30);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-soak-'));
const clip = join(dir, 'clip.mp4');
execFileSync(ff, ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=s=1280x720:r=30:d=8', '-c:v', 'mpeg4', '-q:v', '4', clip]);
const packaged = process.env.MOSHPIT_EXE;
const app = await electron.launch({ ...(packaged ? { executablePath: packaged } : {}), args: packaged ? [] : [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: clip } });
const menu = (c) => app.evaluate(({ BrowserWindow }, cmd) => BrowserWindow.getAllWindows()[0].webContents.send('menu', cmd), c);
const rows = [];
try {
  const page = await app.firstWindow();
  page.on('console', (m) => m.type() === 'error' && !/XNNPACK/.test(m.text()) && console.log('renderer error:', m.text().slice(0, 200)));
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  await menu('addImages');
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].frames > 1, null, { timeout: 30000 });
  const st = (fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
  const run = (n, a) => page.evaluate(([x, y]) => window.__moshpitRun(x, y), [n, a]);
  const clipId = await st((s) => s.project.comps[0].tracks[0].clips[0].id);
  for (const t of ['rgb', 'wave', 'feedback', 'noise']) await run('effect.add', { target: clipId, type: t });
  // App metrics report working-set memory in KB.
  const memory = async () => await app.evaluate(({ app: a }) => a.getAppMetrics().reduce((t, m) => t + m.memory.workingSetSize, 0));
  const t0 = Date.now();
  for (let minute = 1; minute <= MINUTES; minute++) {
    // Edit for a while: params, effects in and out, undo, scrub, nodes on and off, save.
    for (let i = 0; i < 20; i++) {
      const rgb = await st((s) => s.project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'rgb')?.id);
      if (rgb) await run('param.set', { effect: rgb, key: 'rx', value: (i * 13) % 120 });
      if (i % 5 === 0) {
        const id = await run('effect.add', { target: clipId, type: 'slices' });
        await run('effect.remove', { effect: id });
      }
      if (i % 7 === 0) await menu('undo');
      await page.keyboard.press(i % 2 ? 'ArrowRight' : 'Shift+ArrowRight');
    }
    await page.evaluate(() => window.__moshpitSet({ stageView: 'nodes' }));
    await page.evaluate(() => window.__moshpitSet({ stageView: 'monitor' }));
    await menu('save');
    // Then play for 15 s and measure steady playback (after a 2 s warm-up).
    await page.keyboard.press('Home');
    await page.evaluate(() => document.querySelector('#play').click());
    await page.waitForTimeout(2000);
    const read = () => page.evaluate(() => { const p = window.__moshpitPlayer(); return { f: window.__moshpitState().frame, d: window.__moshpitState().dropped, t: performance.now(), ms: p.workMs, all: p.renderMs, n: p.rendered, q: p.queued }; });
    const a = await read();
    await page.waitForTimeout(13000);
    const b = await read();
    await page.evaluate(() => document.querySelector('#play').click());
    // Frames advance modulo the loop: count rendered frames instead of the playhead.
    const fps = (b.n - a.n) / ((b.t - a.t) / 1000), dropped = b.d - a.d, msPerFrame = (b.ms - a.ms) / Math.max(1, b.n - a.n);
    // Lag: time a frame spends waiting in the queue on top of rendering (high = playback falling behind).
    const lagMs = Math.round(((b.all - a.all) - (b.ms - a.ms)) / Math.max(1, b.n - a.n));
    const mem = Math.round((await memory()) / 1024);
    rows.push({ minute, fps: +fps.toFixed(1), dropped, msPerFrame: Math.round(msPerFrame), lagMs, queued: b.q, memoryMB: mem });
    console.log(`${String(minute).padStart(3)} min  ${fps.toFixed(1)} fps  ${dropped} dropped  ${Math.round(msPerFrame)} ms/frame  ${lagMs} ms lag  ${b.q} queued  ${mem} MB`);
    // Pace to one row a minute.
    const wait = minute * 60000 - (Date.now() - t0);
    if (wait > 0) await page.waitForTimeout(wait);
  }
} finally {
  await app.close();
  await writeFile(join(tmpdir(), 'moshpit-soak.json'), JSON.stringify(rows, null, 2));
}
await rm(dir, { recursive: true, force: true });
console.table(rows);
// Trend: compare the first and last thirds (after the first minute's warm-up).
const third = Math.max(1, Math.floor((rows.length - 1) / 3)), first = rows.slice(1, 1 + third), last = rows.slice(-third);
const avg = (xs, k) => xs.reduce((t, r) => t + r[k], 0) / xs.length;
const [fps0, fps1, mem0, mem1] = [avg(first, 'fps'), avg(last, 'fps'), avg(first, 'memoryMB'), avg(last, 'memoryMB')];
console.log(`fps ${fps0.toFixed(1)} → ${fps1.toFixed(1)}; memory ${Math.round(mem0)} → ${Math.round(mem1)} MB`);
if (rows.length >= 4) {
  assert.ok(fps1 >= fps0 * 0.67, `playback slowed: ${fps0.toFixed(1)} → ${fps1.toFixed(1)} fps`);
  assert.ok(mem1 <= mem0 * 1.5 + 200, `memory grew: ${Math.round(mem0)} → ${Math.round(mem1)} MB`);
}
console.log('soak test passed');
