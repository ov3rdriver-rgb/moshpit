// Clips on a fresh project's timeline (a new project's comp is one frame long): a still placed there gets four
// seconds and the comp grows to fit; dragging a clip past the end or trimming it longer grows the comp in the same
// undo step; the view fits the grown comp. Real mouse input through app.input. Needs `cargo build --release -p app`
// in native/ (NATIVE_APP picks another exe).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-grow-'));
const controlFile = join(dir, 'control.json');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_MULTI: '1', MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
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
  const move = (x, y) => rpc('app.input', { events: [{ move: [x, y] }] });
  const frames = async (n = 3) => { let g; for (let i = 0; i < n; i++) { g = await move(2, 2); await sleep(40); } return g; };
  const comp = async () => (await rpc('state')).comps[0];
  const drag = async (from, to) => {
    await move(...from);
    await rpc('app.input', { events: [{ down: from }] });
    for (let i = 1; i <= 8; i++) await move(from[0] + ((to[0] - from[0]) * i) / 8, from[1] + ((to[1] - from[1]) * i) / 8);
    await rpc('app.input', { events: [{ up: to }] });
    await frames();
  };

  assert.equal((await comp()).frames, 1, 'a new project is one frame long');
  // Import two stills and place one (double-click in the bin, as the bin's + does).
  const src = join(repo, 'packages/engine/test/goldens/sources');
  await rpc('app.import', { paths: [join(src, 'src0.png'), join(src, 'src1.png')] });
  await frames();
  const media = (await rpc('app.media')).find((m) => m.name === 'src0.png');
  await rpc('app.select', { clip: (await comp()).tracks[0].id });
  await rpc('app.do', { action: 'edit', edit: 'overwrite' }).catch(() => {});
  await rpc('app.select', { bin: media.id });
  await rpc('app.do', { action: 'edit', edit: 'overwrite' });
  await frames(4);
  let c = await comp();
  const placed = c.tracks.flatMap((t) => t.clips).find((k) => k.sources[0]?.media === media.id);
  assert.equal(placed.length, 120, `a still in a one-frame comp gets 4 s: ${placed.length}`);
  assert.equal(c.frames, 120, `and the comp grew to fit: ${c.frames}`);

  // The view fits the grown comp: drag the clip right by 30 frames' worth.
  let g = await frames(4);
  const [l, t, r, b] = g.timeline.clips[placed.id];
  const ppf = g.timeline.ppf;
  assert.ok(r - l > 300, `the clip is wide on screen now (${(r - l).toFixed(0)} px)`);
  const y = (t + b) / 2;
  await drag([l + (r - l) * 0.5, y], [l + (r - l) * 0.5 + 30 * ppf, y]);
  c = await comp();
  const moved = c.tracks.flatMap((tr) => tr.clips).find((k) => k.id === placed.id);
  assert.ok(moved.start >= 25, `the drag moved it: start ${moved.start}`);
  assert.ok(c.frames >= moved.start + moved.length, `the comp grew to the clip's end: ${c.frames}`);
  await rpc('undo');
  c = await comp();
  assert.equal(c.tracks.flatMap((tr) => tr.clips).find((k) => k.id === placed.id).start, 0, 'one undo moved it back');
  assert.equal(c.frames, 120, 'and the comp with it');

  // Trim the end out by 20 frames' worth: longer, and the comp follows.
  g = await frames(4);
  const [l2, t2, r2, b2] = g.timeline.clips[placed.id];
  await drag([r2 - 2, (t2 + b2) / 2], [r2 - 2 + 20 * g.timeline.ppf, (t2 + b2) / 2]);
  c = await comp();
  const trimmed = c.tracks.flatMap((tr) => tr.clips).find((k) => k.id === placed.id);
  assert.ok(trimmed.length > 120, `trimmed longer: ${trimmed.length}`);
  assert.ok(c.frames >= trimmed.length, `comp ${c.frames}`);
  console.log(`grow e2e: still to 4 s, comp ${c.frames} frames after move, undo and trim`);
  await rpc('app.screenshot', { out: join(repo, 'native/target/grow-window.png') });
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
