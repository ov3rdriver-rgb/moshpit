// Codec mosh in the native desktop app: two short H.264 clips (made by the native CLI from generator projects
// the app saves) go back to back on a track; app.mosh splices the second into the first (as the clip's right-click
// menu does), and once its render lands the first clip plays the moshed video across both and the second is gone,
// one undo step. Then a keyframe drop on one clip. Needs release builds of `app` and `cli` in native/ (NATIVE_APP
// and NATIVE_CLI pick other exes).
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const ext = process.platform === 'win32' ? '.exe' : '';
const exe = process.env.NATIVE_APP ?? join(repo, `native/target/release/app${ext}`);
const cli = process.env.NATIVE_CLI ?? join(repo, `native/target/release/cli${ext}`);
for (const f of [exe, cli]) if (!existsSync(f)) throw new Error(`${f} is missing: run cargo build --release -p app -p cli in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-mosh-'));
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
  const poke = async () => { await rpc('app.input', {}); await sleep(80); };
  const clips = async () => { const st = await rpc('state'); return st.comps.find((c) => c.id === st.comp).tracks[0].clips; };

  // Two 1 s clips: a red gradient and a blue one, rendered by the CLI from projects the app saves.
  const comp = (await rpc('state')).comp;
  await rpc('run', { name: 'comp.set', args: { comp, frames: 30, longSide: 160 } });
  const videos = [];
  for (const [name, to] of [['red', '#ff2020'], ['blue', '#2040ff']]) {
    await rpc('seek', { frame: 0 });
    await rpc('app.generator', { type: 'gradient' });
    await sleep(300);
    const g = (await rpc('state')).media.filter((m) => m.name.startsWith('Gradient')).pop();
    await rpc('run', { name: 'media.set', args: { media: g.id, generator: { params: { from: '#000000', to } } } });
    const proj = join(dir, `${name}.mosh`), out = join(dir, `${name}.mp4`);
    await rpc('save', { path: proj });
    execFileSync(cli, ['render', proj, '-o', out, '--encoder', 'software'], { stdio: 'ignore' });
    videos.push(out);
  }
  // A clean track: the two videos back to back.
  await rpc('run', { name: 'comp.set', args: { comp, frames: 90 } });
  for (const k of await clips()) await rpc('run', { name: 'clip.remove', args: { clip: k.id } });
  await rpc('app.import', { paths: videos });
  await sleep(600);
  await poke();
  const media = (await rpc('state')).media.filter((m) => m.kind === 'video');
  assert.equal(media.length, 2, 'both videos imported');
  const track = (await rpc('state')).comps.find((c) => c.id === comp).tracks[0].id;
  const a = await rpc('run', { name: 'clip.addMedia', args: { track, start: 0, source: { media: media[0].id } } });
  const b = await rpc('run', { name: 'clip.addMedia', args: { track, start: 30, source: { media: media[1].id } } });
  assert.deepEqual((await clips()).map((k) => [k.start, k.length]), [[0, 30], [30, 30]], 'back to back');

  // Into the next clip.
  await assert.rejects(rpc('app.mosh', {}), /takes clip/);
  await rpc('app.mosh', { clip: a, next: true });
  let ks;
  for (let i = 0; i < 100; i++) {
    await poke();
    ks = await clips();
    if (ks.length === 1) break;
    await sleep(100);
  }
  assert.equal(ks.length, 1, `the splice landed: ${JSON.stringify(ks)}`);
  assert.deepEqual([ks[0].id, ks[0].start, ks[0].length], [a, 0, 60], 'one clip across both');
  const moshed = (await rpc('state')).media.find((m) => m.name.endsWith('(mosh)'));
  assert.ok(moshed, 'the moshed video is in the bin');
  assert.equal(ks[0].sources[0].media, moshed.id, 'and plays in the clip');
  const r = await rpc('render', { frame: 45, size: 160, out: join(dir, 'moshed.png') });
  assert.ok(r.width > 0);
  // One undo puts both clips back.
  await rpc('undo');
  assert.deepEqual((await clips()).map((k) => k.id), [a, b], 'one undo step');

  // Drop keyframes on the second clip alone.
  await rpc('app.mosh', { clip: b });
  for (let i = 0; i < 100; i++) {
    await poke();
    if ((await rpc('state')).media.filter((m) => m.name.endsWith('(mosh)')).length === 2) break;
    await sleep(100);
  }
  const kb = (await clips()).find((k) => k.id === b);
  assert.ok((await rpc('state')).media.find((m) => m.id === kb.sources[0].media).name.endsWith('(mosh)'), 'dropped keyframes on the clip');
  await rpc('seek', { frame: 40 });
  await poke();
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/mosh-window.png') });
  console.log(`mosh e2e: spliced into the next clip and dropped keyframes; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
