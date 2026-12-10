// The monitor's view options and the preset library in the native desktop app: Before (every effect off) changes
// the picture and comes back, a crop guide draws over it, the monitor alone hides the other panels, and a look
// kept in the library by name loads into another clip. Needs `cargo build --release -p app` in native/
// (NATIVE_APP picks another exe). Writes native/target/monitor-window.png.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const { PNG } = createRequire(join(repo, 'node_modules/.pnpm/pngjs@7.0.0/node_modules/pngjs/package.json'))('pngjs');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-monitor-'));
const controlFile = join(dir, 'control.json');
const presets = join(dir, 'presets');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_PRESETS_DIR: presets, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
try {
  let info;
  for (let i = 0; i < 150 && !info; i++) info = await readFile(controlFile, 'utf8').then(JSON.parse).catch(() => sleep(100));
  assert.ok(info?.port && info.token, 'the app wrote its connection file');
  const ws = new WS(`ws://127.0.0.1:${info.port}/?token=${info.token}`);
  await new Promise((res, rej) => { ws.on('open', res); ws.on('error', rej); });
  let id = 1;
  const rpc = (method, params = {}) => new Promise((res, rej) => {
    const my = id++;
    const on = (data) => {
      const m = JSON.parse(String(data));
      if (m.id !== my) return;
      ws.off('message', on);
      if (m.error) rej(new Error(m.error.message));
      else res(m.result);
    };
    ws.on('message', on);
    ws.send(JSON.stringify({ jsonrpc: '2.0', id: my, method, params }));
  });
  const clips = async () => (await rpc('app.project')).comps[0].tracks.flatMap((t) => t.clips);
  const frames = async (n = 3) => { for (let i = 0; i < n; i++) { await rpc('app.input', {}); await sleep(60); } };
  const geo = () => rpc('app.input', { events: [{ move: [2, 2] }] });
  // The window as pixels, once the monitor has caught up.
  let shots = 0;
  const shot = async () => {
    await frames(8);
    await sleep(500);
    await frames(3);
    const out = join(dir, `shot-${shots++}.png`);
    await rpc('app.screenshot', { out });
    return PNG.sync.read(await readFile(out));
  };
  // The share of pixels that differ between two screenshots.
  const differ = (a, b) => {
    assert.equal(a.data.length, b.data.length, 'the window kept its size');
    let n = 0;
    for (let i = 0; i < a.data.length; i += 4) if (Math.abs(a.data[i] - b.data[i]) + Math.abs(a.data[i + 1] - b.data[i + 1]) + Math.abs(a.data[i + 2] - b.data[i + 2]) > 24) n++;
    return n / (a.data.length / 4);
  };

  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 60 } });
  await rpc('app.generator', { type: 'gradient' });
  await frames();
  const [a] = await clips();
  await rpc('run', { name: 'clip.trim', args: { clip: a.id, edge: 'end', frames: 30 - a.length } }).catch(() => {});
  await rpc('run', { name: 'effect.add', args: { target: a.id, type: 'solarize' } });
  const rgb = await rpc('run', { name: 'effect.add', args: { target: a.id, type: 'rgb' } });
  await rpc('setParam', { effect: rgb, key: 'rx', value: 60 });
  await rpc('run', { name: 'effect.add', args: { target: a.id, type: 'halftone' } });
  await rpc('app.select', { clip: a.id });
  await rpc('seek', { frame: 5 });

  // Before: the picture changes with every effect off, the project does not, and the look comes back.
  const look = await shot();
  await rpc('app.view', { before: true });
  const before = await shot();
  const geoB = await geo();
  assert.equal(geoB.monitor.before, true);
  assert.equal(geoB.monitor.trimming, false, 'before is not a trim preview');
  const changed = differ(look, before);
  assert.ok(changed > 0.1, `effects off changes the picture: ${(changed * 100).toFixed(2)}% of the window`);
  assert.ok((await clips())[0].chain.every((f) => f.on !== false), 'the project keeps its effects on');
  await rpc('app.view', { before: false });
  const again = await shot();
  // (The rack's render times change between screenshots, so a little always differs.)
  const back = differ(look, again);
  assert.ok(back < 0.03 && back < changed / 5, `the look is back: ${(back * 100).toFixed(3)}% against ${(changed * 100).toFixed(1)}%`);

  // A crop guide draws over the picture; an unknown one is no guide.
  await rpc('app.view', { guides: '9:16' });
  const guided = await shot();
  assert.equal((await geo()).monitor.guides, '9:16');
  assert.ok(differ(look, guided) > 0.05, 'the crop guide dims the picture outside it');
  await rpc('app.screenshot', { out: join(repo, 'native/target/monitor-window.png') });
  await rpc('app.view', { guides: 'nonsense' });
  assert.equal((await geo()).monitor.guides, '');

  // The monitor alone: the other panels go, so it gets wider and taller; and back.
  const wide0 = (await geo()).monitor.rect;
  await rpc('app.view', { alone: true });
  await frames(4);
  const geoA = await geo();
  assert.equal(geoA.alone, true);
  const wide1 = geoA.monitor.rect;
  assert.ok(wide1[2] - wide1[0] > wide0[2] - wide0[0] + 300 && wide1[3] - wide1[1] > wide0[3] - wide0[1] + 100, `the monitor fills the window: ${wide0} -> ${wide1}`);
  await rpc('app.view', { alone: false });
  await frames(4);
  const geoZ = await geo();
  assert.equal(geoZ.alone, false);
  assert.ok(Math.abs(geoZ.monitor.rect[2] - geoZ.monitor.rect[0] - (wide0[2] - wide0[0])) < 2, 'the panels are back');

  // The preset library: A's look kept by name (twice: one file), listed, and loaded into B.
  const st = await rpc('state');
  const track = st.comps[0].tracks[0].id;
  const b = await rpc('run', { name: 'clip.addMedia', args: { track, start: 30, length: 30, source: { media: st.media[0].id } } });
  assert.deepEqual(await rpc('app.preset', { library: true }), []);
  await rpc('app.select', { clip: a.id });
  await rpc('app.preset', { keep: 'Split / tone: one' });
  await rpc('app.preset', { keep: 'Split / tone: one' });
  await rpc('app.preset', { keep: 'another' });
  assert.deepEqual(await rpc('app.preset', { library: true }), ['another', 'Split tone one']);
  assert.deepEqual((await readdir(presets)).sort(), ['Split tone one.json', 'another.json']);
  await rpc('app.preset', { use: 'Split tone one', clip: b });
  await frames();
  const kb = (await clips()).find((k) => k.id === b);
  assert.deepEqual(kb.chain.map((f) => f.type), ['solarize', 'rgb', 'halftone'], 'B took the kept look');
  assert.equal(kb.chain[1].params.rx, 60);
  await assert.rejects(rpc('app.preset', { use: 'missing', clip: b }), /No preset named/);
  await assert.rejects(rpc('app.preset', { keep: ' / ' }), /name/);

  console.log(`monitor e2e: before ${(changed * 100).toFixed(1)}% changed, guide, monitor alone, preset library; window ${join(repo, 'native/target/monitor-window.png')}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
