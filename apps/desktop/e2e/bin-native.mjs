// The bin in the native desktop app: WebP and BMP import, a file dropped on a track at the pointer (as the OS drops
// it, through app.input {drop}), a bin item dragged onto a track with the mouse, the missing-media relink after a
// file moves, and thumbnails, filmstrips, waveforms and use counts (screenshot). Needs `cargo build --release -p app`
// in native/ (NATIVE_APP picks another exe), the bundled ffmpeg (`pnpm ffmpeg`, to make the WebP and BMP) and the
// CLI's export test output (native/target/cli-test/export: a video with sound and a tone).
// Writes native/target/bin-window.png.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, rename, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const ffmpeg = join(repo, 'apps/desktop/resources/ffmpeg', `${process.platform}-${process.arch}`, process.platform === 'win32' ? 'ffmpeg.exe' : 'ffmpeg');
const exported = join(repo, 'native/target/cli-test/export');
const [video, tone] = [join(exported, 'moving.mp4'), join(exported, 'tone.wav')];
for (const f of [ffmpeg, video, tone]) if (!existsSync(f)) throw new Error(`${f} is missing (see the header)`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-bin-'));
const src = join(repo, 'packages/engine/test/goldens/sources/src0.png');
const [webp, bmp] = [join(dir, 'pic.webp'), join(dir, 'pic.bmp')];
for (const out of [webp, bmp]) assert.equal(spawnSync(ffmpeg, ['-v', 'error', '-y', '-i', src, out]).status, 0, `ffmpeg made ${out}`);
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
  const move = (x, y) => rpc('app.input', { events: [{ move: [x, y] }] });
  const frames = async (n = 3) => { let g; for (let i = 0; i < n; i++) { g = await move(1, 1); await sleep(50); } return g; };
  const clips = async () => (await rpc('app.project')).comps[0].tracks.flatMap((t) => t.clips);
  const named = async (n) => (await rpc('app.media')).find((m) => m.name === n);

  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 120 } });
  await rpc('run', { name: 'track.add', args: { comp: st0.comp } });
  await rpc('app.import', { paths: [video, tone, bmp] });
  await frames();
  const pic = await named('pic.bmp');
  assert.ok(pic && pic.width === 900 && pic.height === 1125, `BMP imported at its size: ${JSON.stringify(pic)}`);

  // A file dropped on the track at frame 40: imported and placed there.
  let g = await frames();
  const row = g.timeline.rows.find((r) => r.lane === 'tracks');
  const xOf = (f) => g.timeline.laneLeft + (f - g.timeline.scroll) * g.timeline.ppf;
  const y = (row.top + row.bottom) / 2;
  await move(xOf(40.5), y);
  await rpc('app.input', { drop: [webp] });
  await frames(4);
  if (!(await named('pic.webp'))) await rpc('app.screenshot', { out: join(repo, 'native/target/bin-failed.png') });
  const w = await named('pic.webp');
  assert.ok(w && w.width === 900, 'the WebP imported');
  assert.ok((await clips()).some((k) => k.start === 40 && k.sources[0]?.media === w.id), 'and landed at 40 on the track under the pointer');

  // A bin item dragged onto the track at frame 80 with the mouse.
  g = await frames();
  const [bl, bt, br, bb] = g.bin[pic.id];
  const [sx, sy] = [(bl + br) / 2, (bt + bb) / 2];
  const tx = xOf(80.5);
  await move(sx, sy);
  await rpc('app.input', { events: [{ down: [sx, sy] }] });
  for (let i = 1; i <= 8; i++) await move(sx + ((tx - sx) * i) / 8, sy + ((y - sy) * i) / 8);
  await rpc('app.input', { events: [{ up: [tx, y] }] });
  await frames(4);
  assert.ok((await clips()).some((k) => k.start === 80 && k.sources[0]?.media === pic.id), `dragged from the bin to 80: ${JSON.stringify((await clips()).map((k) => [k.start, k.sources[0]?.media]))}`);

  // Relink: save, move the BMP, reopen: it's missing; searching the folder finds it.
  const saved = (await rpc('save', { path: join(dir, 'p') })).path;
  await mkdir(join(dir, 'moved'));
  await rename(bmp, join(dir, 'moved', 'pic.bmp'));
  assert.deepEqual((await rpc('open', { path: saved })).missing, ['pic.bmp']);
  await frames();
  await rpc('app.relink', { folder: dir });
  await frames();
  const relinked = (await named('pic.bmp')).path;
  assert.ok(existsSync(relinked) && /[\\/]moved[\\/]pic\.bmp$/.test(relinked), `relinked to the moved file: ${relinked}`);

  // Thumbnails, filmstrips and waveforms come from a background thread: give them a moment.
  await rpc('app.select', { clip: (await clips())[0].id });
  for (let i = 0; i < 20; i++) { await frames(1); await sleep(100); }
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/bin-window.png') });
  console.log(`bin e2e: WebP / BMP, a file dropped on a track, a bin drag, relink; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
