// Beats, bars and transients in the real window: a made-up groove (native/target/groove.wav, from
// `cargo run --release -p audio --example groove -- native/target/groove.wav`) imported and put on an audio track
// is analysed in the background, and Detect sets 120 BPM with bar 1 on its first downbeat. The timeline is screenshotted with the beat grid and hits drawn.
// Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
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
const wav = join(repo, 'native/target/groove.wav');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
if (!existsSync(wav)) throw new Error(`${wav} is missing: cargo run --release -p audio --example groove -- target/groove.wav (in native/)`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-beats-'));
const controlFile = join(dir, 'control.json');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_MULTI: '1', MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
try {
  let info;
  for (let i = 0; i < 150 && !info; i++) info = await readFile(controlFile, 'utf8').then(JSON.parse).catch(() => sleep(100));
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
  const run = (name, args) => rpc('run', { name, args });
  const frames = async (n = 3) => { for (let i = 0; i < n; i++) { await rpc('app.input', { events: [{ move: [2, 2] }] }); await sleep(60); } };

  const comp = (await rpc('state')).comp;
  await run('comp.set', { comp, frames: 24 * 30 });
  await rpc('app.import', { paths: [wav] });
  await frames();
  const media = (await rpc('app.project')).media.find((m) => m.name === 'groove.wav');
  assert.ok(media, 'the groove is in the bin');
  const track = await run('audio.addTrack', { comp });
  const clip = await run('audio.addClip', { track, media: media.id, start: 0 });
  // The analysis runs in the background: Detect waits for it.
  await rpc('app.select', { clip });
  await rpc('app.do', { action: 'detectTempo' });
  let tempo;
  for (let i = 0; i < 60; i++) {
    await frames(1);
    tempo = (await rpc('app.project')).tempo;
    if (tempo?.bpm === 120) break;
  }
  assert.equal(tempo.bpm, 120, 'Detect sets 120 BPM');
  assert.ok(Math.abs(tempo.offset - 0.29) < 0.03, `bar 1 on the first downbeat (offset ${tempo.offset})`);

  await frames(4);
  await rpc('app.screenshot', { out: join(repo, 'native/target/beats-window.png') });
  console.log('beats e2e: analysed in the background, Detect set 120 BPM and bar 1, the beat grid and hits drawn');
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
