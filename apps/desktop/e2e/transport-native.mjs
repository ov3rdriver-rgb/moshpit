// Transport and sound-clip details in the native desktop app: Play on a one-frame comp makes it 4 seconds long;
// Alt-drag on a sound clip slips its sound (the in-point moves); dragging its gain line sets the gain (one undo
// step); the overview strip, the preview size and the auto-select toggles are drawn (screenshot). Real keys and
// mouse through app.input. Needs `cargo build --release -p app` in native/ and the CLI's export test output
// (native/target/cli-test/export/tone.wav). Writes native/target/transport-window.png.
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
const tone = join(repo, 'native/target/cli-test/export/tone.wav');
if (!existsSync(tone)) throw new Error(`${tone} is missing: run cargo test -p cli --test render in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-transport-'));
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
  const frames = async (n = 3) => { let g; for (let i = 0; i < n; i++) { g = await move(1, 1); await sleep(40); } return g; };
  const sound = async () => (await rpc('app.project')).comps[0].audio[0].clips[0];

  // Play on a one-frame comp: it becomes 4 s long (one undo step).
  let st = await rpc('state');
  assert.equal(st.comps[0].frames, 1, 'a new project is one frame');
  await rpc('app.input', { events: [{ key: 'Space' }] });
  await frames();
  st = await rpc('state');
  assert.equal(st.comps[0].frames, Math.round(4 * st.comps[0].fps), 'Play made it 4 seconds long');
  await rpc('app.input', { events: [{ key: 'Space' }] });
  await frames();

  // A sound clip: Alt-drag left slips its sound (the in-point moves later).
  await rpc('app.import', { paths: [tone] });
  await frames();
  const media = (await rpc('app.media')).find((m) => m.name === 'tone.wav');
  await rpc('seek', { frame: 10 });
  await rpc('app.select', { bin: media.id });
  await rpc('run', { name: 'audio.addTrack', args: { comp: st.comp } });
  st = await rpc('state');
  const track = (await rpc('app.project')).comps[0].audio[0].id;
  await rpc('run', { name: 'audio.addClip', args: { track, start: 10, media: media.id } });
  let g = await frames(4);
  let k = await sound();
  let [l, t, r, b] = g.timeline.clips[k.id];
  const y = t + (b - t) * 0.75;
  const x = l + (r - l) * 0.5;
  await move(x, y);
  await rpc('app.input', { events: [{ down: [x, y] }], alt: true });
  for (let i = 1; i <= 6; i++) await rpc('app.input', { events: [{ move: [x - 10 * i, y] }], alt: true });
  await rpc('app.input', { events: [{ up: [x - 60, y] }], alt: true });
  await frames();
  k = await sound();
  assert.ok(k.in > 0, `Alt-drag slipped the sound: in ${k.in}`);
  assert.equal(k.start, 10, 'the clip stayed where it was');

  // The gain line: dragged up, the gain rises; one undo puts it back.
  g = await frames();
  [l, t, r, b] = g.timeline.clips[k.id];
  const gx = (l + r) / 2, gy = b - 2 - (1 / 2) * (b - t - 4);
  await move(gx, gy);
  await rpc('app.input', { events: [{ down: [gx, gy] }] });
  for (let i = 1; i <= 5; i++) await move(gx, gy - ((b - t) / 2) * (i / 5));
  await rpc('app.input', { events: [{ up: [gx, t + 2] }] });
  await frames();
  k = await sound();
  assert.ok(k.gain > 1.5, `the gain line went up: ${k.gain}`);
  await rpc('undo');
  const after = await sound();
  assert.ok(!(after.gain > 1.01), `one undo step: gain ${after.gain}, in ${after.in}`);

  // Scrubbing over the sound (snippets play on the output device): the playhead follows the drag.
  g = await frames();
  const ry = (g.timeline.ruler[0] + g.timeline.ruler[1]) / 2 + 4;
  const rx = (f) => g.timeline.laneLeft + (f - g.timeline.scroll) * g.timeline.ppf;
  await move(rx(12), ry);
  await rpc('app.input', { events: [{ down: [rx(12), ry] }] });
  for (let f = 14; f <= 30; f += 2) { await move(rx(f), ry); await sleep(30); }
  await rpc('app.input', { events: [{ up: [rx(30), ry] }] });
  await frames();
  assert.ok(Math.abs((await rpc('state')).frame - 30) <= 1, 'scrubbed to 30');

  await frames(6);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/transport-window.png') });
  console.log(`transport e2e: still play, sound slip, gain line; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
