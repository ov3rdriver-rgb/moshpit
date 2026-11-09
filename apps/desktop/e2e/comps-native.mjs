// Comps in the native desktop app: a new comp opens, takes a generator, nests in the main comp at the playhead,
// and renders there; duplicate, make main and delete follow (app.comp, as the switcher, bin and rack do). Needs
// `cargo build --release -p app` in native/ (NATIVE_APP picks another exe). Writes native/target/comps-window.png.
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-comps-'));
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
  // Each app.comp step lands on the next frame: poke one before reading.
  const step = async (params) => { await rpc('app.comp', params); await sleep(150); await rpc('app.input', {}); await sleep(100); };

  const st0 = await rpc('state');
  const main = st0.comp;
  await rpc('run', { name: 'comp.set', args: { comp: main, frames: 300 } });
  await step({ new: true });
  let st = await rpc('state');
  assert.equal(st.comps.length, 2, 'a new comp');
  const inner = st.comp;
  assert.notEqual(inner, main, 'and it opened');
  await rpc('run', { name: 'comp.set', args: { comp: inner, name: 'Title card' } });
  await rpc('app.generator', { type: 'text' });
  await sleep(400);
  st = await rpc('state');
  assert.equal(st.comps.find((c) => c.id === inner).tracks[0].clips.length, 1, 'the generator went into the open comp');

  // Back to the main comp; nest the title card at frame 30.
  await step({ open: main });
  assert.equal((await rpc('state')).comp, main, 'switched back');
  await rpc('seek', { frame: 30 });
  await sleep(100);
  await step({ nest: inner });
  st = await rpc('state');
  const nest = st.comps.find((c) => c.id === main).tracks.flatMap((t) => t.clips).find((k) => k.sources?.some((x) => x.comp === inner));
  assert.ok(nest, 'the comp nested in main');
  assert.equal(nest.start, 30, 'at the playhead');
  const r = await rpc('render', { frame: 31, size: 128, out: join(dir, 'nested.png') });
  assert.ok(r.width > 0, 'main renders with the comp nested');

  // Duplicate opens the copy; it can't be deleted while... it can (nothing uses the copy). The nested one can't.
  await step({ duplicate: true });
  st = await rpc('state');
  assert.equal(st.comps.length, 3, 'duplicated');
  const copy = st.comp;
  await rpc('run', { name: 'comp.setMain', args: { comp: copy } });
  await assert.rejects(rpc('run', { name: 'comp.remove', args: { comp: inner } }), /uses/i);
  await rpc('run', { name: 'comp.setMain', args: { comp: main } });
  await rpc('run', { name: 'comp.remove', args: { comp: copy } });
  await sleep(200);
  st = await rpc('state');
  assert.equal(st.comps.length, 2, 'the copy deleted');
  assert.equal(st.comp, main, 'deleting the open comp goes back to main');

  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/comps-window.png') });
  console.log(`comps e2e: new, open, nest, duplicate, make main, delete; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
