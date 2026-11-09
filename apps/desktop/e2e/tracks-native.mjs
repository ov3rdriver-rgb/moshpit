// Track headers, recent projects and the monitor view in the native desktop app, with real input (app.input):
// double-click a track's header and type renames it; saving puts the project at the top of the recent list
// (MOSHPIT_RECENT_FILE, so the real list is untouched); the wheel zooms the monitor at the pointer and a double-click
// fits it again. Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-tracks-'));
const controlFile = join(dir, 'control.json'), recentFile = join(dir, 'recent.json');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_RECENT_FILE: recentFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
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
  const input = async (events, mods = {}) => { const r = await rpc('app.input', { events, ...mods }); await sleep(60); return r; };
  const view = async () => { await input([{ move: [1, 1] }]); return input([{ move: [1, 1] }]); };

  await input([{ key: 'A' }]);
  const comp = (await rpc('state')).comp;
  await rpc('run', { name: 'comp.set', args: { comp, frames: 120, longSide: 320 } });
  await rpc('app.generator', { type: 'gradient' });
  await sleep(400);

  // Double-click the track's header (left of its first clip), select the name, type a new one, Enter.
  let g = (await view()).timeline;
  const clip = Object.values(g.clips)[0];
  const head = [g.laneLeft - 120, (clip[1] + clip[3]) / 2];
  await input([{ move: head }]);
  await input([{ down: head }, { up: head }, { down: head }, { up: head }]);
  await sleep(100);
  await input([{ key: 'A', command: true }], { command: true });
  await input([{ text: 'Drums' }]);
  await input([{ key: 'Enter' }]);
  await sleep(150);
  const st = await rpc('state');
  assert.equal(st.comps.find((c) => c.id === comp).tracks[0].name, 'Drums', 'renamed from its header');

  // Saving puts the project at the top of the recent list.
  const proj = join(dir, 'recent test.mosh');
  await rpc('save', { path: proj });
  await view();
  await sleep(200);
  const recent = JSON.parse(await readFile(recentFile, 'utf8'));
  assert.equal(recent[0], proj, `the saved project is the newest recent one: ${JSON.stringify(recent)}`);

  // The wheel zooms the monitor at the pointer; a double-click fits it again.
  const m = (await view()).monitor;
  assert.equal(m.zoom, 1);
  const c = [(m.rect[0] + m.rect[2]) / 2 + 40, (m.rect[1] + m.rect[3]) / 2];
  await input([{ move: c }]);
  for (let i = 0; i < 4; i++) await input([{ wheel: [0, 120] }]);
  const zoomed = (await view()).monitor;
  assert.ok(zoomed.zoom > 1.5, `the wheel zoomed in: ${zoomed.zoom}`);
  assert.ok(zoomed.pan[0] < 0, 'about the pointer (the picture moved away from it)');
  await input([{ move: c }]);
  await input([{ down: c }, { up: c }, { down: c }, { up: c }]);
  assert.equal((await view()).monitor.zoom, 1, 'double-click fits again');

  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/tracks-window.png') });
  console.log(`tracks e2e: header rename, recent projects, monitor zoom; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
