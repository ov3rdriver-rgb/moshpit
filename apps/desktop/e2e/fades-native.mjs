// Fade curves and zoom in the native desktop app: holding Alt over a sound clip's fade and dragging up or down
// bends it (so does pressing Alt while its handle is held), Alt+double-click straightens it, one undo step a
// drag; Ctrl+wheel and the zoom buttons keep the playhead where it is on screen.
// Needs a release build of `app` and `cargo test -p cli --test render`'s output (NATIVE_APP picks the exe).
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-fades-'));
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

  let st = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st.comp, frames: 240 } });
  await rpc('app.import', { paths: [tone] });
  await frames();
  const media = (await rpc('app.media')).find((m) => m.name === 'tone.wav');
  await rpc('run', { name: 'audio.addTrack', args: { comp: st.comp } });
  const track = (await rpc('app.project')).comps[0].audio[0].id;
  await rpc('run', { name: 'audio.addClip', args: { track, start: 10, media: media.id } });
  let k = await sound();
  await rpc('run', { name: 'audio.setClip', args: { clip: k.id, fadeIn: Math.round(k.length / 3), fadeOut: Math.round(k.length / 3) } });
  let g = await frames(4);
  k = await sound();
  let [l, t, r, b] = g.timeline.clips[k.id];
  const ppf = g.timeline.ppf;

  // Alt over the fade-in, dragged up: the curve goes above 0 (louder sooner); one undo step.
  let x = l + (k.fadeIn * ppf) / 2, y = t + (b - t) * 0.6;
  await rpc('app.input', { events: [{ move: [x, y] }], alt: true });
  await rpc('app.input', { events: [{ move: [x, y] }], alt: true });
  await rpc('app.input', { events: [{ down: [x, y] }], alt: true });
  for (let i = 1; i <= 6; i++) await rpc('app.input', { events: [{ move: [x, y - 5 * i] }], alt: true });
  await rpc('app.input', { events: [{ up: [x, y - 30] }], alt: true });
  await frames();
  k = await sound();
  assert.ok(k.fadeInCurve > 0.2 && k.fadeInCurve <= 1, `Alt-drag up bent the fade-in: ${k.fadeInCurve}`);
  assert.ok(!(k.in > 0), `the sound did not slip: in ${k.in}`);
  await rpc('undo');
  assert.equal((await sound()).fadeInCurve, undefined, 'one undo step');
  await rpc('redo');

  // The fade-out's handle held, then Alt pressed: dragging down bends it below 0, and its length stays.
  const before = (await sound()).fadeOut;
  x = r - before * ppf; y = t + 5;
  await move(x, y);
  await rpc('app.input', { events: [{ down: [x, y] }] });
  for (let i = 1; i <= 6; i++) await rpc('app.input', { events: [{ move: [x, y + 5 * i] }], alt: true });
  await rpc('app.input', { events: [{ up: [x, y + 30] }], alt: true });
  await frames();
  k = await sound();
  assert.ok(k.fadeOutCurve < -0.2, `Alt on the held handle bent the fade-out: ${k.fadeOutCurve}`);
  assert.equal(k.fadeOut, before, 'its length stayed');
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/fades-window.png') });

  // Alt+double-click: straight again.
  x = l + (k.fadeIn * ppf) / 2; y = t + (b - t) * 0.6;
  for (let i = 0; i < 2; i++) {
    await rpc('app.input', { events: [{ move: [x, y] }], alt: true });
    await rpc('app.input', { events: [{ down: [x, y] }], alt: true });
    await rpc('app.input', { events: [{ up: [x, y] }], alt: true });
  }
  await frames();
  assert.equal((await sound()).fadeInCurve, undefined, 'Alt+double-click straightened the fade-in');

  // Zoom: the playhead stays where it is on screen (Ctrl+wheel with the pointer elsewhere, and the buttons).
  await rpc('seek', { frame: 60 });
  g = await frames();
  const px = (tl) => tl.laneLeft + (60 - tl.scroll) * tl.ppf;
  const at = px(g.timeline);
  const far = g.timeline.laneLeft + 40;
  await rpc('app.input', { events: [{ move: [far, y] }] });
  for (let i = 0; i < 3; i++) await rpc('app.input', { events: [{ wheel: [0, 60], command: true }], command: true });
  await rpc('app.input', { events: [{ move: [far, y] }] });
  g = await frames();
  assert.ok(g.timeline.ppf > ppf * 1.2, `zoomed in: ${ppf} -> ${g.timeline.ppf}`);
  assert.ok(Math.abs(px(g.timeline) - at) < 2, `the playhead stayed at ${at}: ${px(g.timeline)}`);
  console.log(`fades e2e: Alt-drag bends fades (area and held handle), double-click straightens, zoom holds the playhead; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
