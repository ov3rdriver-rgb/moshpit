// The Motion window (MG1): a new motion comp from the bin lands on the timeline as a clip and opens EffectCraft's
// editor; an edit made there (a text layer, through the editor's own command) comes back as one undo step, the
// clip's picture changes, undo puts it back, and the comp's document is saved inside the project and reopens.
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-motioned-'));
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
  const pixels = async (name) => { const out = join(dir, name); await rpc('render', { frame: 5, size: 256, out }); return PNG.sync.read(await readFile(out)).data; };
  const comp = (await rpc('state')).comp;
  await rpc('run', { name: 'comp.set', args: { comp, frames: 60, longSide: 512 } });
  const empty = await pixels('empty.png');

  // A new motion comp: in the bin with its document, on the timeline, open in the Motion window.
  const made = await rpc('app.motion', { new: true });
  await frames(rpc, 4);
  const media = (await rpc('app.project')).media.find((m) => m.origin === 'motion');
  assert.ok(media?.motion?.project, 'the motion comp keeps its document in the project');
  assert.equal(made.editing, media.id, 'the Motion window edits it');
  const clips = (await rpc('app.project')).comps[0].tracks.flatMap((t) => t.clips);
  assert.ok(clips.some((k) => k.sources?.some((x) => x.media === media.id)), 'it is on the timeline');
  const fresh = await pixels('fresh.png');

  // An edit in the editor (a big white text layer): written back as one undo step, the picture changes.
  await rpc('app.motion', { exec: { command: 'layer.newText', args: { text: 'MOSH', size: 300, fill: '#ffffff' } } });
  await frames(rpc, 6);
  const edited = (await rpc('app.project')).media.find((m) => m.id === media.id);
  assert.notEqual(edited.hash, media.hash, 'the edit came back (its hash follows the document)');
  const withText = await pixels('text.png');
  assert.ok(diff(withText, fresh) > 0.5, `the text shows on the timeline (${diff(withText, fresh).toFixed(2)})`);

  // Undo here: the document and the picture go back, and the editor follows.
  await rpc('undo');
  await frames(rpc, 4);
  assert.equal((await rpc('app.project')).media.find((m) => m.id === media.id).hash, media.hash, 'undo restores the document');
  const undone = await pixels('undone.png');
  assert.ok(diff(undone, fresh) < 0.3, `and the picture (${diff(undone, fresh).toFixed(2)})`);
  await rpc('redo');
  await frames(rpc, 4);

  // Saved inside the project, reopened in a new session: the same picture.
  const file = join(dir, 'motion.mosh');
  await rpc('save', { path: file });
  await rpc('app.screenshot', { out: join(repo, 'native/target/motion-editor-window.png') });
  session.ws.close();
  session.app.kill();
  await sleep(500);
  await rm(controlFile, { force: true });
  session = await launch([file]);
  await frames(session.rpc, 4);
  const out = join(dir, 'reopened.png');
  await session.rpc('render', { frame: 5, size: 256, out });
  assert.ok(diff(PNG.sync.read(await readFile(out)).data, withText) < 0.5, 'the reopened project draws the same text');
  console.log('motion editor e2e: new motion comp, an edit in the Motion window, undo/redo, saved and reopened');
  session.ws.close();
} finally {
  session.app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
