// Tempo and the loop region in the native desktop app: a 128 BPM tempo in 3/4 sets the ruler's grid and the
// bar.beat readout, app.loop sets a loop region, and playback stays inside it (it starts at the loop's in when the
// playhead is outside it, and comes round again). Needs `cargo build --release -p app` in native/ (NATIVE_APP picks
// another exe). Writes the window to native/target/tempo-window.png.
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-tempo-'));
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

  const st = await rpc('state');
  const comp = st.comp;
  await rpc('run', { name: 'comp.set', args: { comp, frames: 240, longSide: 320 } });
  await rpc('run', { name: 'tempo.set', args: { bpm: 128, offset: 0.25, beatsPerBar: 3 } });
  assert.deepEqual((await rpc('state')).tempo, { bpm: 128, offset: 0.25, beatsPerBar: 3 });
  await rpc('run', { name: 'marker.add', args: { frame: 45 } });

  // A loop from frame 60 to 120; the playhead outside it, so playback starts at 60.
  await assert.rejects(rpc('app.loop', { in: 50, out: 20 }), /out after in/);
  await rpc('app.loop', { in: 60, out: 120 });
  await rpc('seek', { frame: 10 });
  await sleep(300);
  await rpc('play');
  const seen = [];
  const t0 = Date.now();
  while (Date.now() - t0 < 4500) {
    seen.push((await rpc('state')).frame);
    await sleep(50);
  }
  await rpc('pause');
  const played = seen.filter((f) => f !== 10);
  assert.ok(played.length > 20, `playback moved: ${seen.slice(0, 20)}`);
  assert.ok(played.every((f) => f >= 60 && f < 120), `every frame inside the loop: ${[...new Set(played)].filter((f) => f < 60 || f >= 120)} (seen ${seen.slice(0, 40)})`);
  // 60 frames at 30 fps is 2 s: in 4.5 s it came round at least once (the frame went back).
  assert.ok(played.some((f, i) => i > 0 && f < played[i - 1]), 'the loop came round');

  await rpc('seek', { frame: 90 });
  await sleep(300);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/tempo-window.png') });
  assert.ok(shot.width > 0);
  // Cleared, playback runs the whole comp again.
  await rpc('app.loop', {});
  console.log(`tempo e2e: loop held (${played.length} samples, frames ${Math.min(...played)}–${Math.max(...played)}), window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
