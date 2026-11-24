// Motion graphics in the rack (MG1): + Motion makes a motion comp on the timeline with its clip selected; the
// rack's operations (through app.motion) add a text layer that shows on the timeline, key its position so it
// moves, put an EffectCraft effect on it; each is one undo step (undo puts the picture back), and the comp's
// document is saved inside the project and reopens. The rack itself is screenshotted.
// Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-motionrack-'));
const controlFile = join(dir, 'control.json');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function launch(args = []) {
  const app = spawn(exe, args, { env: { ...process.env, MOSHPIT_MULTI: '1', MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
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
  return { app, ws, rpc };
}

const frames = async (rpc, n = 3) => { for (let i = 0; i < n; i++) { await rpc('app.input', { events: [{ move: [2, 2] }] }); await sleep(40); } };
const diff = (a, b) => { let s = 0; for (let i = 0; i < a.length; i++) s += Math.abs(a[i] - b[i]); return s / a.length; };

let session = await launch();
try {
  const { rpc } = session;
  const pixels = async (name, frame = 0) => { const out = join(dir, name); await rpc('render', { frame, size: 256, out }); return PNG.sync.read(await readFile(out)).data; };
  const comp = (await rpc('state')).comp;
  await rpc('run', { name: 'comp.set', args: { comp, frames: 90, longSide: 512 } });

  // + Motion: a motion comp in the bin (its document kept in the project), on the timeline, its clip selected.
  const made = await rpc('app.motion', { new: true });
  await frames(rpc);
  const media = (await rpc('app.project')).media.find((m) => m.origin === 'motion');
  assert.ok(media?.motion?.project && made.media === media.id, 'the motion comp keeps its document in the project');
  assert.deepEqual(made.layers, [], 'it starts empty');
  const fresh = await pixels('fresh.png');

  // A text layer from the rack's operations: one undo step, drawn on the timeline.
  const text = (await rpc('app.motion', { edit: { op: 'add', kind: 'text' } })).made;
  await frames(rpc);
  const withText = await pixels('text.png');
  assert.ok(diff(withText, fresh) > 0.5, `the text shows (${diff(withText, fresh).toFixed(2)})`);
  await rpc('undo');
  await frames(rpc);
  assert.ok(diff(await pixels('undone.png'), fresh) < 0.3, 'undo takes it away');
  await rpc('redo');
  await frames(rpc);

  // Key its position (the rack's key toggle) at 0 s and move it at 2 s: frames 0 and 60 differ.
  const project = await rpc('app.project');
  const doc = project.media.find((m) => m.id === media.id).motion.project;
  const findProp = (node, name) => {
    if (node?.node === 'Prop' && node.name === name) return node;
    for (const c of node?.children ?? []) { const f = findProp(c, name); if (f) return f; }
    return null;
  };
  // Find the text layer's Position uid in the document (comps' layers carry their props trees).
  let pos = null;
  const walk = (v) => { if (pos || !v || typeof v !== 'object') return; if (v.id === text && v.props) { pos = findProp(v.props, 'Position'); return; } for (const x of Array.isArray(v) ? v : Object.values(v)) walk(x); };
  walk(doc);
  assert.ok(pos?.uid, 'the text layer has a Position');
  await rpc('app.motion', { edit: { op: 'animate', layer: text, prop: pos.uid, on: true, t: 0 } });
  await rpc('app.motion', { edit: { op: 'set', layer: text, prop: pos.uid, value: { t: 'Vec3', v: [200, 150, 0] }, t: 2 } });
  await frames(rpc);
  const a = await pixels('key-a.png', 0);
  const b = await pixels('key-b.png', 60);
  assert.ok(diff(a, b) > 0.5, `the text moves between its keys (${diff(a, b).toFixed(2)})`);
  const listed = (await rpc('app.motion', {})).layers;
  assert.ok(listed[0].animated && listed[0].kind === 'text', 'the rack lists it, animated');

  // An EffectCraft effect on it.
  const fxPick = await rpc('app.motion', { edit: { op: 'effect', layer: text, effect: 'ec.blur.gaussian' } }).catch((e) => e);
  assert.ok(!(fxPick instanceof Error), `an EffectCraft effect goes on (${fxPick.message ?? 'ok'})`);

  // Automation like everything else: a curve clip (ramp up) on the text's Position X (as the rack's right-click
  // menu adds it) moves it across the comp over the clip; the lane is named after the layer and property.
  await rpc('app.motion', { edit: { op: 'animate', layer: text, prop: pos.uid, on: false, t: 0 } });
  const atrack = await rpc('run', { name: 'auto.addTrack', args: { comp } });
  const key = `mo:${text}:${pos.uid}:0`;
  await rpc('run', { name: 'auto.addClip', args: { track: atrack, start: 0, length: 90, target: { media: media.id, param: key }, kind: 'curve', preset: 'ramp up' } });
  await frames(rpc);
  const r0 = await pixels('auto-a.png', 5);
  const r1 = await pixels('auto-b.png', 80);
  assert.ok(diff(r0, r1) > 0.5, `the automation moves the text (${diff(r0, r1).toFixed(2)})`);
  await rpc('undo');
  await frames(rpc);
  assert.ok(diff(await pixels('auto-undone.png', 80), await pixels('auto-undone0.png', 5)) < 0.3, 'without the clip it stays put');
  await rpc('redo');
  await frames(rpc);

  // The rack shows the layers (a screenshot for a look), then save inside the project and reopen.
  await frames(rpc, 4);
  await rpc('app.screenshot', { out: join(repo, 'native/target/motion-rack-window.png') });
  const file = join(dir, 'motion.mosh');
  await rpc('save', { path: file });
  const saved = await pixels('saved.png', 60);
  session.ws.close();
  session.app.kill();
  await sleep(500);
  await rm(controlFile, { force: true });
  session = await launch([file]);
  await frames(session.rpc, 4);
  const out = join(dir, 'reopened.png');
  await session.rpc('render', { frame: 60, size: 256, out });
  assert.ok(diff(PNG.sync.read(await readFile(out)).data, saved) < 0.5, 'the reopened project draws the same');
  console.log('motion rack e2e: + Motion, a text layer, keys, an effect, undo/redo, saved and reopened');
  session.ws.close();
} finally {
  session.app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
