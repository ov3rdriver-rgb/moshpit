// Autosave and recovery in the native desktop app: unsaved edits are written as a snapshot (every second here), the
// app is killed as a crash would, and the next launch offers the work back; recovering restores the project (still
// unsaved, at the comp and frame it was on) and drops the snapshot. A saved project leaves no snapshot, and a clean
// quit removes this session's. Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-recover-'));
const snaps = join(dir, 'autosave');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const files = async () => (existsSync(snaps) ? (await readdir(snaps)).filter((f) => f.endsWith('.json')) : []);

async function launch(tag) {
  const controlFile = join(dir, `control-${tag}.json`);
  const app = spawn(exe, [], {
    env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_AUTOSAVE_DIR: snaps, MOSHPIT_AUTOSAVE_SECONDS: '1', MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) },
    stdio: 'ignore',
  });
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
  return { app, ws, rpc };
}
const until = async (what, f) => {
  for (let i = 0; i < 60; i++) {
    const v = await f();
    if (v) return v;
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${what}`);
};

try {
  // 1. Edits, a snapshot, then a crash.
  let a = await launch('a');
  assert.deepEqual(await a.rpc('app.recover'), [], 'nothing to recover at first');
  const comp = (await a.rpc('state')).comp;
  await a.rpc('run', { name: 'comp.set', args: { comp, frames: 77, seed: 4242 } });
  await a.rpc('run', { name: 'tempo.set', args: { bpm: 133 } });
  await a.rpc('seek', { frame: 21 });
  await until('a snapshot', async () => (await files()).length === 1);
  a.app.kill('SIGKILL');
  await sleep(500);
  assert.equal((await files()).length, 1, 'the snapshot outlives the crash');

  // 2. The next launch offers it; recovering brings the work back unsaved.
  let b = await launch('b');
  const offer = await until('the offer', async () => { const r = await b.rpc('app.recover'); return r.length && r; });
  assert.equal(offer[0].name, 'an untitled project');
  await b.rpc('app.recover', { recover: true });
  const st = await until('the recovery', async () => { const s = await b.rpc('state'); return s.comps[0].frames === 77 && s; });
  assert.equal(st.comps[0].seed, 4242);
  assert.equal(st.tempo.bpm, 133);
  assert.equal(st.frame, 21);
  assert.equal(st.dirty, true, 'recovered work is unsaved');
  assert.deepEqual(await b.rpc('app.recover'), []);
  assert.equal((await files()).length, 0, 'the snapshot is gone once answered');

  // 3. Saving removes the project's snapshot; a clean quit leaves none.
  await until('a new snapshot', async () => (await files()).length === 1);
  const out = join(dir, 'saved.mosh');
  await b.rpc('save', { path: out });
  await b.rpc('run', { name: 'comp.set', args: { comp: st.comp, seed: 7 } });
  await until('a snapshot of the saved project', async () => (await files()).some((f) => f.endsWith('saved.mosh.json')));
  b.ws.close();
  b.app.kill('SIGKILL');
  await sleep(500);
  const left = await files();
  assert.deepEqual(left.filter((f) => f.startsWith('untitled')), [], 'the untitled snapshot went when it was saved');
  assert.equal(left.length, 1);

  // Discarding drops it without touching the document.
  const c = await launch('c');
  await until('the offer', async () => (await c.rpc('app.recover')).length === 1);
  await c.rpc('app.recover', { recover: false });
  await until('the discard', async () => (await files()).length === 0);
  assert.equal((await c.rpc('state')).dirty, false);
  c.ws.close();
  c.app.kill();
  console.log('recover e2e: snapshot written, survived a crash, recovered unsaved at frame 21; saving and discarding remove snapshots');
} finally {
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
