// Clip edges in the native desktop app, dragged with real input (app.input): a video clip's end stops at the end
// of its video (dragged further, it only froze the last frame before), its start at the video's start, and a
// Shift-drag on an edge stretches the clip in time instead: the clip gets longer and its speed drops, playing the
// same part of the video. Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe) and the
// CLI's export test output (native/target/cli-test/export/moving.mp4: cargo test -p cli --test render).
// Writes native/target/stretch-window.png.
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
const video = join(repo, 'native/target/cli-test/export/moving.mp4');
if (!existsSync(video)) throw new Error(`${video} is missing: run cargo test -p cli --test render in native/`);
const tone = join(repo, 'native/target/cli-test/export/tone.wav');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-stretch-'));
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
  const input = async (events, mods = {}) => { const r = await rpc('app.input', { events, ...mods }); await sleep(60); return r; };
  const layout = async () => { await input([]); return (await input([])).timeline; };
  const drag = async ([x0, y0], [x1, y1], mods = {}) => {
    await input([{ move: [x0, y0] }], mods);
    await input([{ down: [x0, y0], ...mods }], mods);
    for (let i = 1; i <= 8; i++) await input([{ move: [x0 + ((x1 - x0) * i) / 8, y0 + ((y1 - y0) * i) / 8] }], mods);
    await input([{ up: [x1, y1], ...mods }], mods);
    await sleep(200);
  };
  const theClip = async () => (await rpc('app.project')).comps[0].tracks.flatMap((t) => t.clips).find((k) => k.sources.some((s) => s.media === media.id));

  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 600 } });
  await rpc('app.import', { paths: [video] });
  await sleep(600);
  const media = (await rpc('app.media')).find((m) => m.name === 'moving.mp4');
  assert.ok(media?.video?.duration > 0, `the video is in the bin: ${JSON.stringify(media)}`);
  const fps = (await rpc('app.project')).comps[0].fps;
  const total = Math.max(1, Math.floor(media.video.duration * fps));
  assert.ok(total >= 8, `a video long enough to trim (${total} frames)`);
  const track = (await rpc('app.project')).comps[0].tracks[0].id;
  const half = Math.floor(total / 2);
  const cid = await rpc('run', { name: 'clip.add', args: { track, start: 100, length: half, sources: [{ media: media.id, in: 0 }] } });
  let k = await theClip();
  assert.ok(k && k.start === 100 && k.length === half, `a clip of the video's first half: ${JSON.stringify(k)}`);
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 600 } });
  await input([{ key: 'A' }]);
  await input([{ key: 'A' }]);

  let g = await layout();
  const xOf = (f) => g.laneLeft + (f - g.scroll) * g.ppf;
  const y = (g.clips[k.id][1] + g.clips[k.id][3]) / 2;

  // The end dragged far to the right stops at the video's last frame.
  await drag([xOf(100 + half) - 2, y], [xOf(100 + total + 150), y]);
  k = await theClip();
  assert.equal(k.length, total, `the end stopped at the end of the video (${total}): ${k.length}`);
  assert.equal(k.speed ?? 1, 1);
  // Back to half, then Shift-dragged out to the whole length again: half speed, the same half of the video.
  await rpc('run', { name: 'clip.trim', args: { clip: k.id, edge: 'end', frame: 100 + half } });
  g = await layout();
  await drag([xOf(100 + half) - 2, y], [xOf(100 + 2 * half), y], { shift: true });
  k = await theClip();
  assert.equal(k.length, 2 * half, `Shift stretched it: ${k.length}`);
  assert.ok(Math.abs(k.speed - 0.5) < 0.01, `at half speed: ${k.speed}`);
  assert.equal(k.sources[0].in ?? 0, 0, 'the same content');
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/stretch-window.png') });
  // Shift on the start edge squeezes from the other side: the end stays.
  g = await layout();
  await drag([xOf(100) + 2, y], [xOf(100 + half), y], { shift: true });
  k = await theClip();
  // (Where it lands follows the snapping; the end stays, and the speed is what the new length makes it.)
  assert.equal(k.start + k.length, 100 + 2 * half, `the end stayed: ${k.start} + ${k.length}`);
  assert.ok(k.start > 100 && k.length < 2 * half, `squeezed from the start: ${k.start}, ${k.length}`);
  assert.ok(Math.abs((k.speed ?? 1) - half / k.length) < 0.01, `its speed follows its length: ${k.speed} at ${k.length}`);
  const squeezed = [k.start, k.length];
  // The start dragged far left stops where the video starts (its in-point is already 0).
  g = await layout();
  await drag([xOf(squeezed[0]) + 2, y], [xOf(20), y]);
  k = await theClip();
  assert.deepEqual([k.start, k.length], squeezed, `the start had nowhere to go: ${k.start}, ${k.length}`);

  // Raising the speed in the rack (clip.set) never leaves the clip longer than its video.
  await rpc('run', { name: 'clip.set', args: { clip: k.id, speed: 1 } });
  await rpc('run', { name: 'clip.trim', args: { clip: k.id, edge: 'end', frame: k.start + total } });
  k = await theClip();
  assert.equal(k.length, total, `the whole video at 1x: ${k.length}`);
  await rpc('run', { name: 'clip.set', args: { clip: k.id, speed: 2 } });
  k = await theClip();
  assert.ok(k.length <= Math.ceil(total / 2) && k.length >= Math.floor(total / 2), `twice as fast, half as long: ${k.length} of ${total}`);

  // A sound clip's edges do the same: the end stops at the end of the audio, Shift stretches (tape-style).
  if (existsSync(tone)) {
    await rpc('app.import', { paths: [tone] });
    await sleep(600);
    const snd = (await rpc('app.media')).find((m) => m.name === 'tone.wav');
    await rpc('run', { name: 'audio.addTrack', args: { comp: st0.comp } });
    const at = (await rpc('app.project')).comps[0].audio[0].id;
    await rpc('run', { name: 'audio.addClip', args: { track: at, start: 300, media: snd.id } });
    const sound = async () => (await rpc('app.project')).comps[0].audio[0].clips[0];
    let a = await sound();
    const whole = a.length, part = Math.floor(whole / 2);
    await rpc('run', { name: 'audio.trimClip', args: { clip: a.id, edge: 'end', frame: 300 + part } });
    g = await layout();
    const ya = (g.clips[a.id][1] + g.clips[a.id][3]) / 2;
    await drag([xOf(300 + part) - 2, ya], [xOf(300 + whole + 120), ya]);
    a = await sound();
    assert.equal(a.length, whole, `the sound's end stopped at the end of its audio (${whole}): ${a.length}`);
    await rpc('run', { name: 'audio.trimClip', args: { clip: a.id, edge: 'end', frame: 300 + part } });
    g = await layout();
    await drag([xOf(300 + part) - 2, ya], [xOf(300 + 2 * part), ya], { shift: true });
    a = await sound();
    assert.equal(a.length, 2 * part, `Shift stretched the sound: ${a.length}`);
    assert.ok(Math.abs(a.speed - 0.5) < 0.01, `at half speed: ${a.speed}`);
  }
  console.log(`stretch e2e: edges stop at the video's ${total} frames; Shift-drag stretched and squeezed; a faster clip was cut back; a sound clip stops and stretches too; ${shot.path}`);
  void cid;
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
