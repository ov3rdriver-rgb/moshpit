// Picking from the monitor in the native desktop app: a solid generator under a Track effect (set to change
// nothing), then app.pick (the rack's Pick and a click) takes the effect's colour from the picture and its anchor
// (x and y, one undo step) from a point. Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another
// exe).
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-pick-'));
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
  const clipsOf = (st) => st.comps.find((c) => c.id === st.comp).tracks.flatMap((t) => t.clips);

  await rpc('app.generator', { type: 'solid' });
  await sleep(400);
  let st = await rpc('state');
  const solid = st.media.find((m) => m.name === 'Solid colour');
  await rpc('run', { name: 'media.set', args: { media: solid.id, generator: { params: { color: '#3366cc' } } } });
  const clip = clipsOf(st).find((k) => k.sources.some((s) => s.media === solid.id));
  const fx = await rpc('run', { name: 'effect.add', args: { target: clip.id, type: 'track' } });
  await rpc('run', { name: 'param.set', args: { effect: fx, key: 'action', value: 'nothing' } });
  await rpc('seek', { frame: clip.start + 1 });
  await sleep(1200);

  const params = async () => clipsOf(await rpc('state')).find((k) => k.id === clip.id).chain.find((e) => e.id === fx).params;
  await assert.rejects(rpc('app.pick', { effect: fx, key: 'target' }), /u and v/);
  await rpc('app.pick', { effect: fx, key: 'target', color: true, u: 0.5, v: 0.5 });
  await sleep(300);
  assert.equal((await params()).target, '#3366cc', 'the colour came from the picture');

  await rpc('app.pick', { effect: fx, key: 'x', u: 0.25, v: 0.75 });
  await sleep(300);
  let p = await params();
  assert.deepEqual([p.x, p.y], [0.25, 0.75], 'the anchor came from the point');
  // x and y are one undo step.
  await rpc('undo');
  p = await params();
  assert.deepEqual([p.x ?? 0.5, p.y ?? 0.5], [0.5, 0.5], 'one undo put both back');
  console.log('pick e2e: colour and point picked from the monitor');
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
