// End-to-end `moshpit` command line: save a project in the app, then render a PNG and an H.264 range from it,
// make variations, batch a folder through a recipe, and check the errors.
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const ffprobe = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`, 'ffprobe' + (process.platform === 'win32' ? '.exe' : ''));
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-cli-'));
const packaged = process.env.MOSHPIT_EXE;
const t0 = Date.now();

// A project: the generated samples, 30 frames, saved into the e2e folder (dialogs answer there).
const app = await electron.launch({ ...(packaged ? { executablePath: packaged } : {}), args: packaged ? [] : [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir } });
try {
  const page = await app.firstWindow();
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitRun('comp.set', { comp: window.__moshpitState().project.mainComp, frames: 30, longSide: 512 }));
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].webContents.send('menu', 'save'));
  await page.waitForFunction(() => /^Saved/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });
} finally {
  await app.close();
}
const project = join(dir, 'Untitled.mosh');

const moshpit = (...args) => {
  const r = spawnSync(process.execPath, [join(repo, 'packages/cli/bin/moshpit.mjs'), ...args], { encoding: 'utf8', env: process.env, timeout: 300000 });
  return { code: r.status, out: r.stdout, err: r.stderr };
};
const exists = async (p) => (await stat(p).catch(() => null))?.size > 0;

// One frame as PNG.
let r = moshpit('render', project, '-o', join(dir, 'out/frame.png'), '--frame', '10');
assert.equal(r.code, 0, r.err + r.out);
assert.ok(await exists(join(dir, 'out/frame.png')), 'frame.png');
assert.match(r.out, /wrote .*frame\.png \(\d+×\d+\)/);

// An H.264 range, frames 0-12.
r = moshpit('render', project, '-o', join(dir, 'out/clip.mp4'), '--range', '0-12');
assert.equal(r.code, 0, r.err + r.out);
const frames = Number(execFileSync(ffprobe, ['-v', 'error', '-count_frames', '-select_streams', 'v', '-show_entries', 'stream=nb_read_frames', '-of', 'csv=p=0', join(dir, 'out/clip.mp4')], { encoding: 'utf8' }).trim());
assert.equal(frames, 12, 'twelve frames');
assert.match(r.out, /100% \(12\/12\)/);

// Variations: three PNGs with different seeds.
r = moshpit('variations', project, '-n', '3', '-o', join(dir, 'vars'));
assert.equal(r.code, 0, r.err + r.out);
assert.equal((await readdir(join(dir, 'vars'))).filter((f) => f.endsWith('.png')).length, 3);

// Batch: two images through a recipe, two seeds each.
await mkdir(join(dir, 'in'));
for (const f of ['src0.png', 'src1.png']) await copyFile(join(repo, 'packages/engine/test/goldens/sources', f), join(dir, 'in', f));
r = moshpit('batch', '--recipe', 'Classic mosh', '--in', join(dir, 'in'), '-o', join(dir, 'batch'), '--variations', '2', '--size', '256');
assert.equal(r.code, 0, r.err + r.out);
assert.deepEqual((await readdir(join(dir, 'batch'))).sort(), ['src0-1.png', 'src0-2.png', 'src1-1.png', 'src1-2.png']);

// Watch: renders, then renders again when the project changes.
{
  const w = spawn(process.execPath, [join(repo, 'packages/cli/bin/moshpit.mjs'), 'render', project, '-o', join(dir, 'watch.png'), '--watch']);
  let out = '';
  w.stdout.on('data', (b) => (out += b));
  const until = async (re, ms = 60000) => {
    for (const t = Date.now(); Date.now() - t < ms; await new Promise((res) => setTimeout(res, 200))) if (re.test(out)) return;
    throw new Error(`timed out waiting for ${re}: ${out}`);
  };
  try {
    await until(/watching for changes/);
    const f = JSON.parse(await readFile(project, 'utf8'));
    f.comps[0].seed += 1;
    await writeFile(project, JSON.stringify(f));
    await until(/changed[\s\S]*wrote .*watch\.png[\s\S]*wrote .*watch\.png|wrote .*watch\.png[\s\S]*changed[\s\S]*wrote .*watch\.png/);
  } finally {
    w.kill();
  }
}

// Errors: a usage error (2), a missing recipe and a bad range (1), with messages.
r = moshpit('render', project);
assert.equal(r.code, 2);
assert.match(r.err, /needs a project and -o/);
r = moshpit('batch', '--recipe', 'Nope', '--in', join(dir, 'in'), '-o', join(dir, 'x'));
assert.equal(r.code, 1);
assert.match(r.err, /No recipe "Nope"/);
r = moshpit('render', project, '-o', join(dir, 'x.mp4'), '--range', '0-999');
assert.equal(r.code, 1);
assert.match(r.err, /--range must be inside 0-30/);

await rm(dir, { recursive: true, force: true });
console.log(`cli e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
