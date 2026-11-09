// One window, and live hits as markers, in the native desktop app: a second launch with a project hands it to the
// running app (which opens it) and exits at once; with Live > Record hits as markers on, live hits while playing
// drop markers at the playhead. Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-instance-'));
const controlFile = join(dir, 'control.json');
const env = { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) };
const app = spawn(exe, [], { env, stdio: 'ignore' });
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
  const frames = async (n = 3) => { for (let i = 0; i < n; i++) { await rpc('app.input', { events: [{ move: [2, 2] }] }); await sleep(50); } };

  // Two projects on disk; the app has the second open.
  const first = (await rpc('save', { path: join(dir, 'first') })).path;
  await rpc('run', { name: 'marker.add', args: { frame: 0, name: 'second' } });
  const second = (await rpc('save', { path: join(dir, 'second') })).path;
  assert.equal((await rpc('state')).projectPath, second);

  // A second launch with the first project: it hands it over and exits.
  const t0 = Date.now();
  const other = spawn(exe, [first], { env, stdio: 'ignore' });
  const code = await new Promise((res) => other.on('exit', res));
  assert.equal(code, 0, 'the second launch exited cleanly');
  assert.ok(Date.now() - t0 < 15000, `and quickly (${Date.now() - t0} ms)`);
  // (The app keeps the long form of the path; the temp folder may come in its short 8.3 form.)
  const isFirst = (p) => /[\\/]first\.mosh$/.test(p ?? '');
  for (let i = 0; i < 40 && !isFirst((await rpc('state')).projectPath); i++) await frames(1);
  assert.ok(isFirst((await rpc('state')).projectPath), 'the running app opened the project');

  // Record hits as markers: two onsets while playing make two markers.
  await rpc('run', { name: 'comp.set', args: { comp: (await rpc('state')).comp, frames: 300 } });
  const markers = async () => (await rpc('app.project')).markers.length;
  const before = await markers();
  await rpc('app.live', { record: true });
  await rpc('app.input', { events: [{ key: 'Space' }] });
  await frames(4);
  await rpc('app.control', { event: { kind: 'live onset' } });
  await sleep(250);
  await rpc('app.control', { event: { kind: 'live onset' } });
  await frames(3);
  await rpc('app.input', { events: [{ key: 'Space' }] });
  await frames();
  const p = await rpc('app.project');
  assert.equal(p.markers.length, before + 2, `two hits, two markers: ${JSON.stringify(p.markers)}`);
  assert.ok(p.markers.some((m) => m.name === 'onset'), 'named for the hit');
  // Not recording (or not playing): no markers.
  await rpc('app.live', { record: false });
  await rpc('app.control', { event: { kind: 'live onset' } });
  await frames();
  assert.equal(await markers(), before + 2, 'off: no more markers');
  console.log('instance e2e: a second launch hands over its project; live hits recorded as markers');
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
