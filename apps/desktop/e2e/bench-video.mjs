// Video bench against the ARCHITECTURE.md budgets (run `pnpm bench:video` after `pnpm build`).
// 1080p comp, preview at 1/2: playback fps with a light chain and with the default (CPU-heavy) chain,
// then a final 1080p30 H.264 render of the default chain against real time.
import { execFileSync } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const ff = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`, 'ffmpeg' + (process.platform === 'win32' ? '.exe' : ''));
const dir = await mkdtemp(join(tmpdir(), 'moshpit-bench-'));
const SECONDS = 5;
const clip = join(dir, 'clip.mp4');
execFileSync(ff, ['-v', 'error', '-y', '-f', 'lavfi', '-i', `testsrc2=s=1920x1080:r=30:d=${SECONDS}`, '-c:v', 'mpeg4', '-q:v', '4', clip]);

const app = await electron.launch({ args: [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: clip } });
const menu = (c) => app.evaluate(({ BrowserWindow }, cmd) => BrowserWindow.getAllWindows()[0].webContents.send('menu', cmd), c);
const results = [];
try {
  const page = await app.firstWindow();
  await page.waitForFunction(() => /^Rendered/.test(document.querySelector('#status')?.textContent ?? ''));
  await menu('addImages');
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].frames > 1, null, { timeout: 30000 });
  await page.selectOption('#size', '1600'); // nearest long side to 1920 in the prototype's list
  await page.waitForFunction(() => !document.querySelector('.transport .tag'), null, { timeout: 120000 });

  const playFor = async (label, budget) => {
    await page.keyboard.press('Home');
    await page.waitForTimeout(500);
    await page.click('#play');
    const t = Date.now();
    await page.waitForTimeout(3000);
    await page.keyboard.press(' ');
    const secs = (Date.now() - t) / 1000;
    const shown = Number((await page.textContent('#timecode')).match(/(\d+)\/\d+/)[1]);
    const dropped = Number((await page.textContent('#dropped').catch(() => '0')).match(/\d+/)?.[0] ?? 0);
    const fps = (shown - dropped) / secs;
    results.push({ case: label, value: `${fps.toFixed(1)} fps shown (${dropped} dropped)`, budget: `≥ ${budget} fps`, ok: fps >= budget });
  };

  // Light chain: only effects the ARCHITECTURE.md split puts on the GPU (RGB split, grain).
  for (let i = 0; i < 6; i++) await page.locator('.fx button[aria-label="Remove"]').first().click();
  await page.selectOption('[aria-label="Add effect"]', 'rgb');
  await page.selectOption('[aria-label="Add effect"]', 'noise');
  await playFor('1/2 preview, GPU-suitable chain (CPU for now)', 30);

  // The default chain (face, datamosh, JPEG, pixel sort, RGB, grain).
  await page.selectOption('#recipe', 'Classic mosh');
  await playFor('1/2 preview, default chain', 12);

  // Final render: H.264 of the whole 5 s clip.
  await page.selectOption('#format', 'h264');
  const t = Date.now();
  await page.click('#export');
  await page.waitForFunction(() => document.querySelector('.job')?.dataset.state === 'done', null, { timeout: 600000 });
  const secs = (Date.now() - t) / 1000;
  results.push({ case: `final 1600px H.264, default chain, ${SECONDS} s clip`, value: `${secs.toFixed(1)} s (${(secs / SECONDS).toFixed(2)}× real time)`, budget: '≤ 2× real time', ok: secs / SECONDS <= 2 });
} finally {
  await app.close();
  await rm(dir, { recursive: true, force: true });
}
console.table(results);
