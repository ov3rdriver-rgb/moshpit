// Automation editing in the native desktop app: a lane sits under the track it drives; clicking the open curve adds
// points on quarter beats (Shift: anywhere); Alt-drag on a segment bends it (curve shape, tension); the Pencil (P)
// draws hold steps; the rack's badge, the Modulation list and the LFO band are drawn (screenshot). Real mouse and
// keys through app.input. Needs `cargo build --release -p app` in native/. Writes native/target/automation-window.png.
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-automation-'));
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
  const move = (x, y, mods = {}) => rpc('app.input', { events: [{ move: [x, y] }], ...mods });
  const frames = async (n = 3) => { let g; for (let i = 0; i < n; i++) { g = await move(1, 1); await sleep(40); } return g; };
  const click = async (x, y, mods = {}) => { await move(x, y, mods); await rpc('app.input', { events: [{ down: [x, y] }, { up: [x, y] }], ...mods }); await frames(); };
  const drag = async (from, to, mods = {}, steps = 8) => {
    await move(from[0], from[1], mods);
    await rpc('app.input', { events: [{ down: from }], ...mods });
    for (let i = 1; i <= steps; i++) await move(from[0] + ((to[0] - from[0]) * i) / steps, from[1] + ((to[1] - from[1]) * i) / steps, mods);
    await rpc('app.input', { events: [{ up: to }], ...mods });
    await frames();
  };
  const project = () => rpc('app.project');
  const pointsOf = async (clip) => { const p = await project(); const k = p.comps[0].automation.flatMap((t) => t.clips).find((c) => c.id === clip); return p.patterns[k.pattern].points; };

  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 120 } });
  await rpc('app.generator', { type: 'gradient' });
  await frames();
  let p = await project();
  const pic = p.comps[0].tracks[0].clips.find((k) => k.sources[0]?.media);
  const fx = await rpc('run', { name: 'effect.add', args: { target: pic.id, type: 'rgb' } });
  const lane = await rpc('run', { name: 'auto.addTrack', args: { comp: st0.comp, name: 'Red shift' } });
  const ac = await rpc('run', { name: 'auto.addClip', args: { track: lane, start: 0, length: 60, kind: 'curve', target: { effect: fx, param: 'rx' } } });
  await rpc('param.animate', { effect: fx, param: 'bx', lfo: {} }).catch(() => rpc('run', { name: 'param.animate', args: { effect: fx, param: 'bx', lfo: {} } }));

  // The lane sits right under the picture track that holds its effect.
  let g = await frames(4);
  const rows = g.timeline.rows;
  const picRow = rows.findIndex((r) => r.lane === 'tracks' && r.track === p.comps[0].tracks.find((t) => t.clips.some((k) => k.id === pic.id)).id);
  assert.equal(rows[picRow + 1]?.track, lane, `the lane is under its track: ${JSON.stringify(rows.map((r) => r.lane))}`);

  // Open the curve (select it) and click in it: a point on a quarter beat.
  await rpc('app.select', { clip: ac });
  g = await frames(4);
  let [l, t, r, b] = g.timeline.clips[ac];
  const top = t + 14, bottom = b - 3;
  const xOf = (f) => g.timeline.laneLeft + (f - g.timeline.scroll) * g.timeline.ppf;
  const before = (await pointsOf(ac)).length;
  await click(xOf(10.4), top + (bottom - top) * 0.3);
  let pts = await pointsOf(ac);
  assert.equal(pts.length, before + 1, 'a click added a point');
  const added = pts.find((q) => q.t > 5 && q.t < 15);
  // 120 BPM at 30 fps: a quarter beat is 3.75 frames, so frame 10.4 snaps to 11.25 (kept as frame 11).
  assert.equal(added?.t, 11, `on a quarter beat: t ${added?.t}`);
  // Shift: anywhere.
  await click(xOf(30.4), top + (bottom - top) * 0.6, { shift: true });
  pts = await pointsOf(ac);
  assert.ok(pts.some((q) => q.t === 30), `Shift placed it on frame 30: ${JSON.stringify(pts.map((q) => q.t))}`);

  // Alt-drag between two points: that segment bends.
  await drag([xOf(20), top + (bottom - top) * 0.5], [xOf(20), top + (bottom - top) * 0.1], { alt: true });
  pts = await pointsOf(ac);
  const bent = pts.find((q) => q.shape === 'curve');
  assert.ok(bent && bent.tension !== 0, `a curve segment with tension: ${JSON.stringify(pts)}`);

  // The Pencil (P) draws hold steps.
  await rpc('app.input', { events: [{ key: 'P' }] });
  await frames();
  await drag([xOf(36), top + (bottom - top) * 0.8], [xOf(56), top + (bottom - top) * 0.2], {}, 12);
  pts = await pointsOf(ac);
  assert.ok(pts.filter((q) => q.shape === 'hold').length >= 2, `the Pencil drew steps: ${JSON.stringify(pts.map((q) => [q.t, q.shape]))}`);
  await rpc('app.input', { events: [{ key: 'A' }] });

  // The rack's badge and the LFO band: select the picture clip with the playhead in the lane.
  await rpc('app.select', { clip: pic.id });
  await rpc('seek', { frame: 12 });
  await frames(6);
  await sleep(300);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/automation-window.png') });
  console.log(`automation e2e: lane under its track, quarter-beat points, tension, pencil; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
