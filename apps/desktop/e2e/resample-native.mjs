// Resample in the native desktop app (as the Electron app's S, Resample range and Ctrl+J): this frame into a clip's
// sources (the rack's mode: add, replace all, replace source 1), a range rendered to ProRes in the export queue,
// and Consolidate, each one undo step; then a save copies the resamples beside the project. Through app.resample
// and real keys (app.input). Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
// Writes the window to native/target/resample-window.png.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync, readdirSync } from 'node:fs';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-resample-'));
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
  const clipOf = (st, id) => st.comps.find((c) => c.id === st.comp).tracks.flatMap((t) => t.clips).find((k) => k.id === id);
  // Wait (drawing frames) until the project passes a test.
  const until = async (what, test) => {
    for (let i = 0; i < 300; i++) {
      await rpc('app.input', {});
      const st = await rpc('state');
      bin = await rpc('app.media');
      if (test(st)) return st;
      await sleep(100);
    }
    const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/resample-failed.png') });
    throw new Error(`timed out waiting for ${what} (window: ${shot.path})`);
  };
  // The bin in full (state lists only id, name and kind).
  let bin = [];
  const resamples = () => bin.filter((m) => m.origin === 'resample');

  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 30 } });
  await rpc('app.generator', { type: 'gradient' });
  await sleep(300);
  const clip = (await rpc('state')).comps[0].tracks[0].clips[0];
  await rpc('run', { name: 'clip.trim', args: { clip: clip.id, edge: 'end', frames: 30 - clip.length } }).catch(() => {});
  await rpc('app.select', { clip: clip.id });
  await assert.rejects(rpc('app.resample', { mode: 'sideways' }), /add, replace or first/);

  // S: this frame added as a source (the media clip becomes a mosh clip with two sources).
  await rpc('seek', { frame: 4 });
  await rpc('app.input', { events: [{ key: 'S' }] });
  let st = await until('the first resample', (s) => resamples().length === 1 && clipOf(s, clip.id).sources.length === 2);
  assert.equal(clipOf(st, clip.id).kind, 'mosh');
  const still = resamples()[0];
  assert.match(still.path, /resample-.*\.png$/);
  assert.ok(existsSync(still.path), 'the PNG is on disk');
  // One undo takes the source and the bin item away together.
  await rpc('undo');
  st = await rpc('state');
  bin = await rpc('app.media');
  assert.equal(resamples().length, 0, 'undo removed the resample from the bin');
  assert.equal(clipOf(st, clip.id).sources.length, 1, 'and from the clip');
  await rpc('redo');

  // A range (frames 0-10) replacing source 1: ProRes in the export queue, with its record.
  await rpc('app.resample', { clip: clip.id, range: [0, 10], mode: 'first' });
  st = await until('the range resample', (s) => resamples().some((m) => m.resample));
  const range = resamples().find((m) => m.resample);
  assert.deepEqual([range.resample.from, range.resample.to], [0, 10]);
  assert.match(range.path, /\.mov$/);
  assert.equal(range.video?.frames ?? Math.round(range.video.duration * range.video.fps), 10, 'ten frames rendered');
  assert.equal(clipOf(st, clip.id).sources[0].media, range.id, 'it replaced source 1');
  assert.equal(clipOf(st, clip.id).sources.length, 2);

  // Ctrl+J: the clip's span rendered into its only source.
  const k = clipOf(st, clip.id);
  await rpc('app.input', { events: [{ key: 'J', command: true }], command: true });
  st = await until('consolidate', (s) => clipOf(s, clip.id).sources.length === 1 && resamples().length === 3);
  const baked = resamples().find((m) => m.id === clipOf(st, clip.id).sources[0].media);
  assert.deepEqual([baked.resample.from, baked.resample.to], [k.start, k.start + k.length], 'the clip\'s span');
  await rpc('undo');
  assert.equal(clipOf(await rpc('state'), clip.id).sources.length, 2, 'consolidate undoes in one step');
  await rpc('redo');

  // A save copies the resamples beside the project.
  const saved = (await rpc('save', { path: join(dir, 'res') })).path;
  const media = readdirSync(join(dir, 'res.media'));
  assert.ok(media.some((f) => f.endsWith('.mov')), `the consolidated video was copied: ${media}`);
  assert.ok(existsSync(saved));

  await sleep(300);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/resample-window.png') });
  console.log(`resample e2e: frame, range (${range.name}) and consolidate (${baked.name}), saved with ${media.length} copies; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
