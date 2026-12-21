// Masks in the native desktop app: an effect's mask is settings beside its own (param.set), placed on the monitor
// with real input (app.view {mask} shows its handles): a rectangle is dragged and sized by a corner, a path gets
// its points by clicks, one is dragged and one removed by a right-click; mask settings automate (an LFO) and a
// saved project keeps them; one point of a path is a setting of its own; Show mask never reaches a still; and the
// Mask effect cuts the clip itself (transparent outside). Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
// Writes native/target/mask-window.png.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { inflateSync } from 'node:zlib';
import WS from 'ws';

// An 8-bit RGBA PNG's pixels (the stills the app writes).
function pixels(buf) {
  const w = buf.readUInt32BE(16), h = buf.readUInt32BE(20);
  assert.equal(buf[24], 8); assert.equal(buf[25], 6);
  const parts = [];
  for (let o = 8; o < buf.length; ) {
    const n = buf.readUInt32BE(o), type = buf.toString('latin1', o + 4, o + 8);
    if (type === 'IDAT') parts.push(buf.subarray(o + 8, o + 8 + n));
    o += 12 + n;
  }
  const raw = inflateSync(Buffer.concat(parts)), row = w * 4, out = Buffer.alloc(row * h);
  for (let y = 0; y < h; y++) {
    const f = raw[y * (row + 1)], src = y * (row + 1) + 1, dst = y * row;
    for (let i = 0; i < row; i++) {
      const a = i >= 4 ? out[dst + i - 4] : 0, b = y ? out[dst - row + i] : 0, c = y && i >= 4 ? out[dst - row + i - 4] : 0;
      const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
      const pred = f === 0 ? 0 : f === 1 ? a : f === 2 ? b : f === 3 ? (a + b) >> 1 : pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      out[dst + i] = (raw[src + i] + pred) & 255;
    }
  }
  return { w, h, at: (u, v) => { const i = (Math.min(h - 1, Math.floor(v * h)) * w + Math.min(w - 1, Math.floor(u * w))) * 4; return [...out.subarray(i, i + 4)]; }, data: out };
}

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-mask-'));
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
  const clipsOf = (st) => st.comps.find((c) => c.id === st.comp).tracks.flatMap((t) => t.clips);
  const input = async (events) => { const r = await rpc('app.input', { events }); await sleep(60); return r; };
  const set = (fx, key, value) => rpc('run', { name: 'param.set', args: { effect: fx, key, value } });

  await rpc('app.generator', { type: 'solid' });
  await sleep(400);
  const st = await rpc('state');
  const clip = clipsOf(st)[0];
  const fx = await rpc('run', { name: 'effect.add', args: { target: clip.id, type: 'color' } });
  await set(fx, 'invert', true);
  await rpc('app.select', { clip: clip.id });
  await rpc('seek', { frame: clip.start + 1 });
  const params = async () => clipsOf(await rpc('state')).find((k) => k.id === clip.id).chain.find((e) => e.id === fx).params;

  // The mask's settings are the effect's: clamped, and unknown ones refused.
  await set(fx, 'maskOn', true);
  await set(fx, 'maskFeather', 900);
  let p = await params();
  assert.equal(p.maskOn, true);
  assert.equal(p.maskFeather, 200, 'clamped to its range');
  assert.equal(p.invert, true, "the effect's own settings stay");
  await assert.rejects(set(fx, 'maskNope', 1), /no param/);
  await assert.rejects(set(fx, 'maskPath', [[1]]), /points/);
  await set(fx, 'maskFeather', 0);

  // Its handles on the monitor: dragging the box moves it, a corner sizes it.
  await rpc('app.view', { mask: fx });
  await sleep(500);
  let mon = (await input([{ move: [2, 2] }])).monitor;
  const [x0, y0, x1, y1] = mon.picture;
  const at = (u, v) => [x0 + (x1 - x0) * u, y0 + (y1 - y0) * v];
  const drag = async (from, to) => {
    await input([{ move: from }]);
    await input([{ down: from }]);
    for (let i = 1; i <= 6; i++) await input([{ move: [from[0] + ((to[0] - from[0]) * i) / 6, from[1] + ((to[1] - from[1]) * i) / 6] }]);
    await input([{ up: to }]);
    await sleep(150);
  };
  for (let i = 0; i < 4; i++) { await rpc('app.input', {}); await sleep(80); }
  await drag(at(0.5, 0.5), at(0.6, 0.4));
  p = await params();
  assert.ok(Math.abs(p.maskX - 0.6) < 0.01 && Math.abs(p.maskY - 0.4) < 0.01, `the box moved: ${p.maskX}, ${p.maskY}`);
  // Its bottom-right corner (0.85, 0.65) out to (0.9, 0.8): 0.6 wide, 0.8 high.
  await drag(at(0.85, 0.65), at(0.9, 0.8));
  p = await params();
  assert.ok(Math.abs(p.maskW - 0.6) < 0.02 && Math.abs(p.maskH - 0.8) < 0.02, `the corner sized it: ${p.maskW}, ${p.maskH}`);
  await rpc('undo');
  p = await params();
  assert.equal(p.maskW ?? 0.5, 0.5, 'a drag is one undo step');

  // A path: clicks add points, a drag moves one, a right-click removes one.
  await set(fx, 'maskFrom', 'path');
  await set(fx, 'maskX', 0.5);
  await set(fx, 'maskY', 0.5);
  await sleep(200);
  const click = async (q, right) => { await input([{ move: q }]); await input(right ? [{ down: q, button: 'secondary' }, { up: q, button: 'secondary' }] : [{ down: q }, { up: q }]); await sleep(150); };
  for (const q of [at(0.2, 0.2), at(0.8, 0.2), at(0.5, 0.8)]) await click(q);
  p = await params();
  assert.equal(p.maskPath?.length, 3, `three clicks, three points: ${JSON.stringify(p.maskPath)}`);
  assert.ok(Math.abs(p.maskPath[1][0] - 0.8) < 0.01 && Math.abs(p.maskPath[2][1] - 0.8) < 0.01);
  // A click on the top edge puts a point between its ends.
  await click(at(0.5, 0.2));
  p = await params();
  assert.equal(p.maskPath.length, 4);
  assert.ok(Math.abs(p.maskPath[1][0] - 0.5) < 0.01, `on the edge it was nearest: ${JSON.stringify(p.maskPath)}`);
  await drag(at(0.5, 0.2), at(0.5, 0.35));
  p = await params();
  assert.ok(Math.abs(p.maskPath[1][1] - 0.35) < 0.01, `the point moved: ${JSON.stringify(p.maskPath)}`);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/mask-window.png') });
  await click(at(0.5, 0.35), true);
  p = await params();
  assert.equal(p.maskPath.length, 3, 'a right-click removed it');

  // Mask settings take LFOs and automation as any setting does.
  await rpc('run', { name: 'param.animate', args: { effect: fx, param: 'maskFeather', lfo: { shape: 'sine', min: 0, max: 0.5 } } });
  const anim = (await rpc('app.project')).comps[0].tracks.flatMap((t) => t.clips).find((k) => k.id === clip.id).chain.find((e) => e.id === fx).anim;
  assert.ok(anim?.maskFeather, 'an LFO on the feather');

  // Saved and opened again, the mask is still there.
  const file = join(dir, 'mask.mosh');
  await rpc('save', { path: file });
  const saved = JSON.parse(await readFile(file, 'utf8'));
  const kept = saved.comps[0].tracks.flatMap((t) => t.clips).find((k) => k.id === clip.id).chain[0].params;
  assert.ok(kept.maskOn === true && kept.maskFrom === 'path' && kept.maskPath.length === 3, 'the file keeps the mask');
  await rpc('open', { path: file });
  await sleep(500);
  p = await params();
  assert.ok(p.maskOn === true && p.maskPath.length === 3, 'and it opens with it');

  // One point of the path is a setting: set alone, and swept by an LFO.
  await set(fx, 'maskPath.0.x', 0.3);
  p = await params();
  assert.ok(Math.abs(p.maskPath[0][0] - 0.3) < 1e-9 && p.maskPath.length === 3, `the first point moved alone: ${JSON.stringify(p.maskPath)}`);
  await assert.rejects(set(fx, 'maskPath.9.x', 0.3), /points/);
  await rpc('run', { name: 'param.animate', args: { effect: fx, param: 'maskPath.0.y', lfo: { shape: 'sine', min: 0.2, max: 0.6 } } });
  const anim2 = (await rpc('app.project')).comps[0].tracks.flatMap((t) => t.clips).find((k) => k.id === clip.id).chain.find((e) => e.id === fx).anim;
  assert.ok(anim2?.['maskPath.0.y'], 'an LFO on one point');
  await rpc('run', { name: 'param.animate', args: { effect: fx, param: 'maskPath.0.y', lfo: null } });

  // Show mask is for the monitor: a still of the frame is the same with it ticked.
  const still = async (name) => {
    const out = join(dir, name);
    await rpc('app.still', { out, size: 256 });
    for (let i = 0; i < 100 && !existsSync(out); i++) await sleep(100);
    await sleep(300);
    return pixels(await readFile(out));
  };
  await rpc('app.view', { mask: null });
  const plain = await still('plain.png');
  await set(fx, 'maskShow', true);
  await sleep(400);
  const shown = await still('shown.png');
  assert.ok(plain.data.equals(shown.data), 'Show mask is not in the still');
  await set(fx, 'maskShow', false);

  // The Mask effect cuts the clip itself: an ellipse in the middle, transparent outside it.
  const cut = await rpc('run', { name: 'effect.add', args: { target: clip.id, type: 'mask' } });
  await set(cut, 'maskFrom', 'ellipse');
  await sleep(300);
  const holed = await still('cut.png');
  assert.equal(holed.at(0.5, 0.5)[3], 255, 'opaque inside the mask');
  assert.equal(holed.at(0.03, 0.03)[3], 0, 'transparent outside it');
  await set(cut, 'maskOn', false);
  assert.equal((await still('uncut.png')).at(0.03, 0.03)[3], 255, 'switched off, the clip is whole');
  console.log(`mask e2e: placed, sized, a path drawn, animated, saved and reopened; a point set alone; Show mask kept out of a still; the Mask effect cut the clip; ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
