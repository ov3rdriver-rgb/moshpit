// The rack and monitor in the native desktop app: presets saved from a clip and loaded into another (the
// prototype's v1 JSON), the Fit handles dragged on the monitor (move, through real mouse input), the transition
// panel, per-effect render times and settings hidden by their mode (screenshot). Needs
// `cargo build --release -p app` in native/ (NATIVE_APP picks another exe). Writes native/target/rack-window.png.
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-rack-'));
const controlFile = join(dir, 'control.json');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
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

  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 60 } });
  await rpc('app.generator', { type: 'gradient' });
  await frames();
  const [a] = await clips();
  // Clip A: a mirror (kaleido settings hidden in its default mode), an rgb split, a dissolve into clip B.
  await rpc('run', { name: 'clip.trim', args: { clip: a.id, edge: 'end', frames: 30 - a.length } }).catch(() => {});
  await rpc('run', { name: 'effect.add', args: { target: a.id, type: 'mirror' } });
  const rgb = await rpc('run', { name: 'effect.add', args: { target: a.id, type: 'rgb' } });
  await rpc('setParam', { effect: rgb, key: 'rx', value: 33 });
  const st = await rpc('state');
  const track = st.comps[0].tracks[0].id;
  const b = await rpc('run', { name: 'clip.addMedia', args: { track, start: 30, length: 30, source: { media: st.media[0].id } } });
  await rpc('run', { name: 'clip.transition', args: { clip: a.id, type: 'wipe', length: 12, dir: 'up' } });

  // A preset from A, loaded into B: the same chain and params.
  const presetFile = join(dir, 'look.json');
  await rpc('app.select', { clip: a.id });
  await rpc('app.preset', { save: presetFile });
  const preset = JSON.parse(await readFile(presetFile, 'utf8'));
  assert.equal(preset.app, 'moshpit');
  assert.equal(preset.v, 1);
  assert.deepEqual(preset.stack.map((f) => f.type), ['mirror', 'rgb']);
  assert.equal(preset.stack[1].p.rx, 33);
  await rpc('app.preset', { load: presetFile, clip: b });
  await frames();
  const kb = (await clips()).find((k) => k.id === b);
  assert.deepEqual(kb.chain.map((f) => f.type), ['mirror', 'rgb'], 'B took the preset\'s chain');
  assert.equal(kb.chain[1].params.rx, 33);
  await assert.rejects(rpc('app.preset', {}), /save or load/);

  // The Fit handles: drag the box right on the monitor; px follows (one undo step).
  await rpc('app.select', { clip: a.id });
  await rpc('seek', { frame: 5 });
  await rpc('app.view', { handles: true });
  await frames(6);
  const geo = await rpc('app.input', { events: [{ move: [2, 2] }] });
  const [l, t, r, bt] = geo.monitor.picture;
  assert.ok(r > l, `the monitor shows the picture: ${JSON.stringify(geo.monitor)}`);
  const cx = (l + r) / 2, cy = (t + bt) / 2, dx = (r - l) * 0.2;
  await rpc('app.input', { events: [{ move: [cx, cy] }] });
  await rpc('app.input', { events: [{ down: [cx, cy] }] });
  for (let i = 1; i <= 5; i++) await rpc('app.input', { events: [{ move: [cx + (dx * i) / 5, cy] }] });
  await rpc('app.input', { events: [{ up: [cx + dx, cy] }] });
  await frames();
  const moved = (await clips()).find((k) => k.id === a.id);
  assert.ok(Math.abs(moved.base.px - 0.2) < 0.03, `dragged right a fifth of the picture: px ${moved.base.px}`);
  await rpc('undo');
  const back = (await clips()).find((k) => k.id === a.id);
  assert.ok(!back.base.px, `one undo puts it back: ${back.base.px}`);

  await frames(8);
  await sleep(400);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/rack-window.png') });
  console.log(`rack e2e: preset round trip, Fit handles drag; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
