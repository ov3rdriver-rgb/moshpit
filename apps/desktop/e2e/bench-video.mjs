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
  await page.selectOption('#size', '1920x1080');
  await page.selectOption('#preview', '960'); // half of 1080p
  await page.waitForFunction(() => !document.querySelector('.transport .tag'), null, { timeout: 120000 });

  const gpu = await page.evaluate(() => {
    const gl = new OffscreenCanvas(1, 1).getContext('webgl2'), ext = gl?.getExtension('WEBGL_debug_renderer_info');
    return gl && ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : 'none';
  });
  console.log(`GPU: ${gpu}`);
  const playFor = async (label, budget) => {
    await page.keyboard.press('Home');
    await page.waitForTimeout(500);
    await page.click('#play');
    // Steady playback: skip the first second (start-up: first decodes, worker warm-up), then measure 3 s.
    await page.waitForTimeout(1000);
    const read = () => page.evaluate(() => {
      const st = window.__moshpitPlayer();
      return { f: window.__moshpitState().frame, d: window.__moshpitState().dropped, t: performance.now(), ms: st.workMs, n: st.rendered, h: st.cacheHits, m: st.cacheMisses };
    });
    const a = await read();
    await page.waitForTimeout(3000);
    const b = await read();
    await page.keyboard.press(' ');
    const dropped = b.d - a.d, fps = (b.f - a.f - dropped) / ((b.t - a.t) / 1000), per = (b.ms - a.ms) / Math.max(1, b.n - a.n), hit = (b.h - a.h) / Math.max(1, b.h - a.h + b.m - a.m);
    // The comp plays at 30 fps: no drops at ~30 fps is full speed (the rest is timer jitter).
    results.push({ case: label, value: `${fps.toFixed(1)} fps shown (${dropped} dropped), ${per.toFixed(0)} ms/frame in a worker, cache ${(hit * 100).toFixed(0)}% hits`, budget: budget ? `≥ ${budget} fps` : '(no budget)', ok: fps >= budget || (dropped === 0 && fps >= budget - 0.5) });
  };

  // Light chain: only effects the ARCHITECTURE.md split puts on the GPU (RGB split, grain).
  for (let i = 0; i < 6; i++) await page.locator('.fx button[aria-label="Remove"]').first().click();
  await page.waitForTimeout(300);
  await page.selectOption('[aria-label="Add effect"]', 'rgb');
  await page.selectOption('[aria-label="Add effect"]', 'noise');
  await playFor('960px preview, GPU-suitable chain', 30);
  await page.selectOption('#preview', '0');
  await playFor('full 1080p preview, GPU-suitable chain', 0);
  await page.selectOption('#preview', '960');

  // Temporal effects on the video: Transform then Feedback, then Datamosh bleed (memory 8).
  const clearChain = async () => {
    while (await page.locator('.fx button[aria-label="Remove"]').count()) await page.locator('.fx button[aria-label="Remove"]').first().click();
  };
  for (const [type, label] of [['feedback', 'Feedback'], ['bleed', 'Datamosh bleed']]) {
    await clearChain();
    await page.selectOption('[aria-label="Add effect"]', 'transform');
    await page.selectOption('[aria-label="Add effect"]', type);
    await playFor(`1/2 preview, ${label} (memory 8)`, 0);
  }
  await clearChain();

  // Three video tracks at once: the clip on two more tracks, screen-blended (each with RGB split).
  {
    const st = (fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
    const runCmd = (n, a) => page.evaluate(([x, y]) => window.__moshpitRun(x, y), [n, a]);
    const comp = await st((s) => s.project.mainComp), media = await st((s) => s.project.media.find((m) => m.video).id);
    const frames = await st((s) => s.project.comps[0].frames);
    const added = [];
    for (let i = 0; i < 2; i++) {
      const track = await runCmd('track.add', { comp, index: 0 });
      await runCmd('track.set', { track, blend: 'screen' });
      const clip = await runCmd('clip.addMedia', { track, start: 0, source: { media }, length: frames });
      await runCmd('effect.add', { target: clip, type: 'rgb' });
      added.push(track);
    }
    await playFor('960px preview, 3 video tracks (screen blend)', 30);
    for (const track of added) await runCmd('track.remove', { track });
  }

  // The default chain (face, datamosh, JPEG, pixel sort, RGB, grain).
  await page.selectOption('#recipe', 'Classic mosh');
  await playFor('960px preview, default chain', 12);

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
