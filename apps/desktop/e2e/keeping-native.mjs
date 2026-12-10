// Keeping a project in the native desktop app: numbered versions (song-v2.mosh), earlier autosaves to go back
// to, a project collected with its files into a folder, the export dialog's sections from markers (screenshot),
// the metronome during playback, and following MIDI clock (tempo, start, stop). Needs
// `cargo build --release -p app` in native/ (NATIVE_APP picks another exe). Writes native/target/keeping-window.png.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-keeping-'));
const controlFile = join(dir, 'control.json');
const autosaves = join(dir, 'autosave');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_AUTOSAVE_DIR: autosaves, MOSHPIT_AUTOSAVE_SECONDS: '1', MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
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
  const chain = async () => (await clips())[0].chain.map((f) => f.type);
  const until = async (what, f, ms = 8000) => { for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(150)) { const v = await f(); if (v) return v; } assert.fail(`timed out waiting for ${what}`); };

  // A project with a file in it (a render of its own gradient), saved.
  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 60 } });
  await rpc('app.generator', { type: 'gradient' });
  await frames();
  const src = join(dir, 'in', 'picture.png');
  await mkdir(join(dir, 'in'));
  await rpc('render', { size: 160, out: src });
  await rpc('app.import', { paths: [src] });
  await frames();
  const [a] = await clips();
  await rpc('run', { name: 'clip.trim', args: { clip: a.id, edge: 'end', frames: 60 - a.length } }).catch(() => {});
  const proj = join(dir, 'proj');
  await mkdir(proj);
  const file = join(proj, 'song.mosh');
  await rpc('save', { path: file });

  // Numbered versions: v2 then v3 beside it, each the open project; the earlier files stay.
  await rpc('run', { name: 'effect.add', args: { target: a.id, type: 'solarize' } });
  await rpc('app.file', { version: true });
  await until('v2', async () => (await rpc('state')).projectPath?.endsWith('song-v2.mosh'));
  await rpc('app.file', { version: true });
  await until('v3', async () => (await rpc('state')).projectPath?.endsWith('song-v3.mosh'));
  assert.deepEqual((await readdir(proj)).filter((n) => n.endsWith('.mosh')).sort(), ['song-v2.mosh', 'song-v3.mosh', 'song.mosh']);
  assert.equal(JSON.parse(await readFile(file, 'utf8')).comps[0].tracks[0].clips[0].chain.length, 0, 'the first file is as it was saved');
  assert.equal((await rpc('state')).dirty, false);

  // Earlier autosaves: two states a second apart are kept; going back to the older one brings its chain back,
  // and what was open goes into the list first.
  await rpc('run', { name: 'effect.add', args: { target: a.id, type: 'rgb' } });
  await until('one autosave', async () => (await rpc('app.file', {})).history.length === 1);
  await rpc('run', { name: 'effect.add', args: { target: a.id, type: 'halftone' } });
  const two = await until('two autosaves', async () => { const h = (await rpc('app.file', {})).history; return h.length === 2 && h; });
  assert.ok(two[0] > two[1], 'newest first');
  assert.deepEqual(await chain(), ['solarize', 'rgb', 'halftone']);
  await rpc('app.file', { restore: 1 });
  await until('the older state', async () => (await chain()).length === 2);
  assert.deepEqual(await chain(), ['solarize', 'rgb']);
  const after = await rpc('state');
  assert.ok(after.dirty && after.projectPath.endsWith('song-v3.mosh'), 'restored into the same project, unsaved');
  await assert.rejects(rpc('app.file', { restore: 99 }), /earlier autosaves/);
  // A save keeps the history (only the recovery snapshot goes).
  await rpc('save', {});
  assert.ok((await rpc('app.file', {})).history.length >= 2);

  // Collect: the project and its file in one folder, paths inside it; the open project is still the original.
  const out = join(dir, 'collected');
  await rpc('app.file', { collect: out });
  const collected = join(out, 'song-v3.mosh');
  await until('the collected project', async () => existsSync(collected) && existsSync(join(out, 'song-v3.media', 'picture.png')));
  await sleep(300);
  const cp = JSON.parse(await readFile(collected, 'utf8'));
  assert.deepEqual(cp.media.filter((m) => m.path).map((m) => m.path), ['song-v3.media/picture.png']);
  assert.deepEqual(cp.comps[0].tracks[0].clips[0].chain.map((f) => f.type), ['solarize', 'rgb']);
  assert.deepEqual((await readFile(join(out, 'song-v3.media', 'picture.png'))).equals(await readFile(src)), true);
  assert.ok((await rpc('state')).projectPath.endsWith(join('proj', 'song-v3.mosh')));

  // MIDI clock: ignored until it is followed; then its tempo is the project's, and start and stop play and stop.
  await rpc('app.control', { event: { kind: 'clock', bpm: 133.3 } });
  await frames();
  assert.equal((await rpc('state')).tempo.bpm, 120);
  await rpc('app.file', { clock: true, metronome: true });
  await frames();
  const geo = await rpc('app.input', { events: [{ move: [2, 2] }] });
  assert.deepEqual([geo.metronome, geo.midiClock], [true, true]);
  await rpc('app.control', { event: { kind: 'clock', bpm: 133.3 } });
  await rpc('app.control', { event: { kind: 'clock', bpm: 134 } });
  await frames();
  assert.equal((await rpc('state')).tempo.bpm, 134);
  await rpc('undo');
  assert.equal((await rpc('state')).tempo.bpm, 120, 'the clock\'s tempo changes are one undo step');
  // Start plays from the start (with the metronome's click mixed in: the comp has no sound of its own), stop stops.
  await rpc('seek', { frame: 30 });
  await rpc('app.control', { event: { kind: 'transport', state: 'start' } });
  await until('playback', async () => (await rpc('state')).playing);
  await sleep(700);
  const playing = await rpc('state');
  assert.ok(playing.playing && playing.frame < 30, `started from the start and still playing: frame ${playing.frame}`);
  await rpc('app.control', { event: { kind: 'transport', state: 'stop' } });
  await until('the stop', async () => !(await rpc('state')).playing);
  await rpc('app.file', { clock: false, metronome: false });

  // Sections: two markers cut the comp in three; the export dialog offers one file each.
  await rpc('run', { name: 'marker.add', args: { frame: 20, name: 'Verse' } });
  await rpc('run', { name: 'marker.add', args: { frame: 40, name: 'Drop' } });
  await rpc('app.file', { export: true });
  await frames(6);
  await sleep(300);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/keeping-window.png') });
  console.log(`keeping e2e: versions, earlier autosaves, collect, MIDI clock and metronome; export dialog ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
