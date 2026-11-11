// The comp's look and the performance keys in the real window: Dry/wet takes the picture back to plain and
// returns exactly; Trails and Heat change the render; Roll effects is one undo step; A/B swaps back and forth; a
// morph glides (in between, then settled, one undo step); colours taken from a picture land on Duotone; a MIDI CC
// learnt onto a look knob turns it; look knobs take automation clips. Needs `cargo build --release -p app` in
// native/ (NATIVE_APP picks another exe).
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-look-'));
const controlFile = join(dir, 'control.json');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_MULTI: '1', MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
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
  const run = (name, args) => rpc('run', { name, args });
  const frames = async (n = 3) => { for (let i = 0; i < n; i++) { await rpc('app.input', { events: [{ move: [2, 2] }] }); await sleep(30); } };
  const project = () => rpc('app.project');
  const compOf = async () => (await project()).comps[0];
  const chain = async () => (await compOf()).tracks[0].clips[0].chain;
  const pixels = async (name) => { const out = join(dir, name); await rpc('render', { frame: 10, size: 256, out }); return PNG.sync.read(await readFile(out)).data; };
  const diff = (a, b) => { let s = 0; for (let i = 0; i < a.length; i++) s += Math.abs(a[i] - b[i]); return s / a.length; };

  const comp = (await rpc('state')).comp;
  await run('comp.set', { comp, frames: 60, longSide: 512 });
  const src = join(repo, 'packages/engine/test/goldens/sources');
  for (const i of [0, 1]) await run('media.add', { item: { id: `img${i}`, name: `src${i}.png`, hash: `h${i}`, width: 900, height: 1125, origin: 'file', path: join(src, `src${i}.png`) } });
  const track = (await rpc('state')).comps[0].tracks[0].id;
  const clip = await run('clip.addMedia', { track, start: 0, source: { media: 'img1' }, length: 60 });
  const rgb = await run('effect.add', { target: clip, type: 'rgb', params: { rx: 40 } });
  await run('effect.add', { target: clip, type: 'duotone' });
  await rpc('app.select', { clip });
  await frames();

  // Dry/wet: all the way dry is a different picture; back to wet is the same picture as before, exactly.
  const wet = await pixels('wet.png');
  await run('look.set', { comp, set: { wet: 0 } });
  const dry = await pixels('dry.png');
  assert.ok(diff(wet, dry) > 4, `dry differs from wet (${diff(wet, dry).toFixed(2)})`);
  await run('look.set', { comp, set: { wet: null } });
  assert.equal((await compOf()).look, undefined, 'a look at its defaults is no look');
  assert.equal(diff(wet, await pixels('wet2.png')), 0, 'back to wet renders as before');
  // Trails and Heat add stages: the render changes.
  await run('look.set', { comp, set: { heat: 0.8, bright: 0.7 } });
  assert.ok(diff(wet, await pixels('heat.png')) > 1, 'heat and bright change the picture');
  await run('look.set', { comp, set: { heat: null, bright: null } });

  // Roll effects: new settings in one undo step; Q (A/B) swaps back, and again forward.
  const before = await chain();
  await rpc('app.look', { roll: 'effects' });
  await frames();
  const rolled = await chain();
  assert.notDeepEqual(rolled.map((f) => f.params), before.map((f) => f.params), 'the roll changed the settings');
  await rpc('app.look', { ab: true });
  await frames();
  assert.deepEqual((await chain()).map((f) => f.params), before.map((f) => f.params), 'A/B is back to the look before');
  await rpc('app.look', { ab: true });
  await frames();
  assert.deepEqual((await chain()).map((f) => f.params), rolled.map((f) => f.params), 'and A/B again is the rolled look');
  await rpc('undo');
  assert.deepEqual((await chain()).map((f) => f.params), before.map((f) => f.params), 'undo takes the last A/B back');
  await rpc('undo');
  assert.deepEqual((await chain()).map((f) => f.params), rolled.map((f) => f.params), 'undo again: the A/B before it');
  await rpc('undo');
  assert.deepEqual((await chain()).map((f) => f.params), before.map((f) => f.params), 'and again: the roll, in one step');

  // A morph glides: partway after a moment, settled after its time, and still one undo step.
  await rpc('app.look', { morph: 2000, roll: 'look' });
  await sleep(300);
  const mid = (await compOf()).look;
  await sleep(2200);
  await frames(3);
  const end = (await compOf()).look;
  assert.ok(end && Object.keys(end).length > 0, 'the rolled look landed');
  assert.notDeepEqual(mid, end, `partway it isn't there yet (${JSON.stringify(mid)} vs ${JSON.stringify(end)})`);
  await rpc('undo');
  assert.equal((await compOf()).look, undefined, 'one undo takes the whole glide back');
  await rpc('app.look', { morph: 0 });

  // Colours from a picture onto Duotone, one undo step.
  const duo = (await chain()).find((f) => f.type === 'duotone');
  await rpc('app.look', { palette: 'img0' });
  await frames();
  const took = (await chain()).find((f) => f.type === 'duotone');
  assert.match(took.params.dark ?? '', /^#[0-9a-f]{6}$/, 'shadows took a colour');
  assert.notEqual(took.params.dark, took.params.light, 'shadows and highlights differ');
  await rpc('undo');
  assert.deepEqual((await chain()).find((f) => f.type === 'duotone').params, duo.params, 'one undo takes the colours back');

  // A MIDI CC learnt onto Heat turns it; a look knob takes an automation clip.
  await run('control.add', { source: { kind: 'cc', channel: 1, number: 21 }, target: { look: 'heat', comp } });
  await rpc('app.control', { event: { kind: 'cc', channel: 1, number: 21, value: 0.7 } });
  await frames();
  assert.ok(Math.abs(((await compOf()).look?.heat ?? 0) - 0.7) < 0.02, `the CC set Heat: ${JSON.stringify((await compOf()).look)}`);
  const at = await run('auto.addTrack', { comp });
  await run('auto.addClip', { track: at, start: 0, length: 60, target: { look: 'trails', comp }, kind: 'curve', preset: 'ramp up' });
  assert.ok((await compOf()).automation[0].clips[0].target.look === 'trails', 'the trails lane is there');
  assert.ok(diff(await pixels('lane-a.png'), wet) > 0.5, 'the lane and heat change the render');

  await rpc('app.select', { clip: null });
  await frames(4);
  await rpc('app.screenshot', { out: join(repo, 'native/target/look-window.png') });
  console.log('look e2e: dry/wet, heat, roll + undo, A/B, morph, palette, MIDI and automation on look knobs');
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
