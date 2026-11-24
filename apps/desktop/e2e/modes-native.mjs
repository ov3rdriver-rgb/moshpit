// The native image modes and the Blob tracker in the real window: each is listed by the control API, added to a clip
// through effect.add (as the rack's Add effect does), and renders a picture that differs from the plain one and
// from the others; Dry/wet on the comp look grows Twist from nothing; an LFO on 3D wrap's Spin turns it over
// time. Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const { PNG } = createRequire(join(repo, 'node_modules/.pnpm/pngjs@7.0.0/node_modules/pngjs/package.json'))('pngjs');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-modes-'));
const controlFile = join(dir, 'control.json');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_MULTI: '1', MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const MODES = ['droste', 'shatter', 'halftone', 'threshold', 'vhs', 'coral', 'tiles', 'twist', 'flyeye', 'wrap3d', 'blobs', 'glitchmap', 'crt'];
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
  const run = (name, args) => rpc('run', { name, args });
  const frames = async (n = 3) => { for (let i = 0; i < n; i++) { await rpc('app.input', { events: [{ move: [2, 2] }] }); await sleep(30); } };
  const pixels = async (name, frame = 10) => { const out = join(dir, name); await rpc('render', { frame, size: 256, out }); return PNG.sync.read(await readFile(out)).data; };
  const diff = (a, b) => { let s = 0; for (let i = 0; i < a.length; i++) s += Math.abs(a[i] - b[i]); return s / a.length; };

  const listed = (await rpc('effects')).map((e) => e.type);
  for (const m of MODES) assert.ok(listed.includes(m), `${m} is listed`);

  const comp = (await rpc('state')).comp;
  await run('comp.set', { comp, frames: 60, longSide: 512 });
  const src = join(repo, 'packages/engine/test/goldens/sources');
  await run('media.add', { item: { id: 'img1', name: 'src1.png', hash: 'h1', width: 900, height: 1125, origin: 'file', path: join(src, 'src1.png') } });
  const track = (await rpc('state')).comps[0].tracks[0].id;
  const clip = await run('clip.addMedia', { track, start: 0, source: { media: 'img1' }, length: 60 });
  await rpc('app.select', { clip });
  await frames();
  const plain = await pixels('plain.png');

  // Each mode alone: a different picture from the plain one and from every other mode.
  const seen = [];
  for (const m of MODES) {
    const fx = await run('effect.add', { target: clip, type: m });
    await frames(2);
    const got = await pixels(`${m}.png`);
    // The Blob tracker draws thin lines over the picture: a smaller change than the image modes.
    // A glitch map only damages where its map is bright: a smaller change too.
    const least = m === 'blobs' ? 0.2 : m === 'glitchmap' ? 0.5 : 2;
    assert.ok(diff(got, plain) > least, `${m} changes the picture (${diff(got, plain).toFixed(2)})`);
    for (const [other, px] of seen) assert.ok(diff(got, px) > Math.min(1, least), `${m} differs from ${other}`);
    seen.push([m, got]);
    await run('effect.remove', { effect: fx });
  }

  // The Blob tracker's saliency source with its heatmap, drawn on black, and as a matte (alpha only).
  for (const params of [{ from: 'saliency', heat: 0.6, label: 'name + confidence', palette: 'neon' }, { output: 'black', palette: 'poppy', radius: 20 }]) {
    const fx = await run('effect.add', { target: clip, type: 'blobs', params });
    const got = await pixels('blobs-extra.png');
    assert.ok(diff(got, plain) > 2, `blobs ${JSON.stringify(params)} changes the picture (${diff(got, plain).toFixed(2)})`);
    await run('effect.remove', { effect: fx });
  }

  // Dry/wet grows Twist out of the plain picture.
  await run('effect.add', { target: clip, type: 'twist', params: { angle: 360 } });
  await run('look.set', { comp, set: { wet: 0 } });
  assert.ok(diff(await pixels('dry.png'), plain) < 0.5, 'all the way dry is the plain picture');
  await run('look.set', { comp, set: { wet: 0.5 } });
  const half = await pixels('half.png');
  await run('look.set', { comp, set: { wet: null } });
  const full = await pixels('full.png');
  assert.ok(diff(half, plain) > 1 && diff(half, full) > 1, 'half wet is a smaller twist, not a fade');

  // An LFO on 3D wrap's Spin turns the sphere from frame to frame.
  const chain = (await rpc('app.project')).comps[0].tracks[0].clips[0].chain;
  await run('effect.remove', { effect: chain[0].id });
  const wrap = await run('effect.add', { target: clip, type: 'wrap3d' });
  await run('param.animate', { effect: wrap, param: 'spin', lfo: { shape: 'saw', rate: 1, sync: 'clip', min: 0, max: 360 } });
  const a = await pixels('spin-a.png', 5);
  const b = await pixels('spin-b.png', 40);
  assert.ok(diff(a, b) > 1, `the sphere turns over time (${diff(a, b).toFixed(2)})`);

  await rpc('app.select', { clip });
  await frames(4);
  await rpc('app.screenshot', { out: join(repo, 'native/target/modes-window.png') });
  console.log(`modes e2e: ${MODES.length} image modes listed and rendered, blob saliency and on black, dry/wet on twist, a moving 3D wrap`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
