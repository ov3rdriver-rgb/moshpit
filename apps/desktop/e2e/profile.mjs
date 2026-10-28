// Profile the default chain at 1080p: milliseconds per effect in one worker (`pnpm profile` after `pnpm build`).
// The same numbers show in the rack while the app runs; this prints them for a fixed clip and size.
﻿import { execFileSync } from 'node:child_process';
import { mkdtemp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { _electron as electron } from 'playwright';
const root = process.cwd();
const ff = join(root, 'resources/ffmpeg/win32-x64/ffmpeg.exe');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-prof-'));
const clip = join(dir, 'clip.mp4');
execFileSync(ff, ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=s=1920x1080:r=30:d=5', '-c:v', 'mpeg4', '-q:v', '4', clip]);
const app = await electron.launch({ args: [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: clip } });
const menu = (c) => app.evaluate(({ BrowserWindow }, cmd) => BrowserWindow.getAllWindows()[0].webContents.send('menu', cmd), c);
const page = await app.firstWindow();
await page.waitForFunction(() => /^Rendered/.test(document.querySelector('#status')?.textContent ?? ''));
await menu('addImages');
await page.waitForFunction(() => window.__moshpitState().project.comps[0].frames > 1, null, { timeout: 30000 });
await page.selectOption('#size', '1920x1080');
await page.selectOption('#preview', '0');
await page.waitForFunction(() => !document.querySelector('.transport .tag'), null, { timeout: 120000 });
const chain = await page.evaluate(() => window.__moshpitState().project.comps[0].tracks[0].clips[0].chain.map((f) => [f.id, f.type, f.on]));
// Render frames 5..9 one by one via the preview path and average the per-effect times.
const sums = {};
for (let f = 5; f < 10; f++) {
  await page.evaluate((fr) => { window.__moshpitSet?.({ frame: fr }); }, f);
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 60000 });
  const t = await page.evaluate(() => window.__moshpitState().times);
  for (const [k, v] of Object.entries(t)) sums[k] = (sums[k] ?? 0) + v / 5;
}
console.log('default chain at 1920x1080, ms per effect (preview path, one worker):');
for (const [id, type, on] of chain) console.log(`  ${type.padEnd(10)} ${on ? '' : '(off) '}${(sums[id] ?? 0).toFixed(1)} ms`);
for (const k of Object.keys(sums).filter((k) => k.startsWith('_'))) console.log(`  ${k.padEnd(10)} ${sums[k].toFixed(1)} ms`);
await app.close();
