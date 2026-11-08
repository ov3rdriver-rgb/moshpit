// The native desktop app end to end (native/apps/app, NATIVE-PLAN N4), driven through the control API it runs:
// a new project gets media, a clip, effects and a selection; the window is screenshotted (the rack and the timeline
// show the edits), rendered, saved, reopened, edited again and undone; the MCP server drives the same window.
// Needs `cargo build --release -p app` in native/.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm, stat } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-app-'));
const controlFile = join(dir, 'control.json');
const t0 = Date.now();
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile }, stdio: 'ignore' });
const sdk = createRequire(join(repo, 'packages/cli/package.json'));
const { Client } = await import(pathToFileURL(sdk.resolve('@modelcontextprotocol/sdk/client/index.js')).href);
const { StdioClientTransport } = await import(pathToFileURL(sdk.resolve('@modelcontextprotocol/sdk/client/stdio.js')).href);
let mcp;
try {
  let info;
  for (let i = 0; i < 150 && !info; i++) info = await readFile(controlFile, 'utf8').then(JSON.parse).catch(() => new Promise((r) => setTimeout(r, 100)));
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
  const png = async (p) => assert.equal((await readFile(p)).subarray(1, 4).toString(), 'PNG');

  // A new project: three pictures, one a 2-second clip on the timeline.
  const st = await rpc('state');
  assert.equal(st.dirty, false);
  const comp = st.comp;
  await rpc('run', { name: 'comp.set', args: { comp, frames: 60, longSide: 640 } });
  const srcs = ['src0.png', 'src1.png', 'src2.png'].map((f) => join(repo, 'packages/engine/test/goldens/sources', f));
  for (const [i, path] of srcs.entries()) {
    await rpc('run', { name: 'media.add', args: { item: { id: `img${i}`, name: `src${i}.png`, hash: `h${i}`, width: 900, height: 1125, origin: 'file', path } } });
  }
  const track = (await rpc('state')).comps[0].tracks[0].id;
  const clip = await rpc('run', { name: 'clip.addMedia', args: { track, start: 0, source: { media: 'img1' }, length: 60 } });
  const fx = await rpc('run', { name: 'effect.add', args: { target: clip, type: 'rgb', params: { rx: 40 } } });
  await rpc('run', { name: 'effect.add', args: { target: clip, type: 'noise' } });
  await rpc('app.select', { clip });
  await rpc('seek', { frame: 30 });
  const s2 = await rpc('state');
  assert.equal(s2.selectedClip, clip);
  assert.equal(s2.frame, 30);
  assert.equal(s2.dirty, true);
  // The window shows it (give the monitor a moment to render the frame).
  await new Promise((r) => setTimeout(r, 1500));
  const shot = join(dir, 'window.png');
  const w = await rpc('app.screenshot', { out: shot });
  await png(shot);
  assert.ok(w.width >= 900 && w.height >= 560, `window ${w.width}×${w.height}`);
  const img = await rpc('render', { size: 320 });
  assert.equal(Math.max(img.width, img.height), 320);
  // Nothing in the UI edits on its own: a second look leaves the project as it was.
  assert.deepEqual((await rpc('state')).comps, s2.comps, 'the window changed the project by itself');

  // Save, reopen, edit, undo.
  const file = join(dir, 'native.mosh');
  assert.equal((await rpc('save', { path: file })).path, file);
  assert.ok((await stat(file)).size > 1000);
  assert.equal((await rpc('state')).dirty, false);
  assert.deepEqual((await rpc('open', { path: file })).missing, []);
  const reopened = await rpc('state');
  assert.equal(reopened.comps[0].tracks[0].clips[0].chain.find((f) => f.id === fx).params.rx, 40);
  await rpc('setParam', { effect: fx, key: 'rx', value: -20 });
  assert.equal((await rpc('state')).dirty, true);
  assert.equal(await rpc('undo'), true);
  assert.equal((await rpc('state')).comps[0].tracks[0].clips[0].chain.find((f) => f.id === fx).params.rx, 40);
  // N5: a macro turning the RGB split, a trigger on the beat, a return track with a send, shown in the rack and mixer.
  const mac = await rpc('run', { name: 'macro.add', args: { comp } });
  await rpc('run', { name: 'macro.map', args: { macro: mac, target: { effect: fx, param: 'rx' }, lo: 0.2, hi: 0.8 } });
  await rpc('run', { name: 'macro.set', args: { macro: mac, value: 0.5 } });
  await rpc('run', { name: 'trigger.add', args: { comp, trigger: { effect: fx, action: 'gate', source: 'bar' } } });
  const ret = await rpc('run', { name: 'track.addReturn', args: { comp } });
  await rpc('run', { name: 'track.send', args: { track, to: ret, level: 0.4 } });
  await rpc('app.select', { clip: null });
  const before = (await rpc('state')).comps;
  await new Promise((r) => setTimeout(r, 800));
  await rpc('app.screenshot', { out: join(dir, 'macros.png') });
  await rpc('app.view', { mixer: true });
  await new Promise((r) => setTimeout(r, 800));
  await rpc('app.screenshot', { out: join(dir, 'mixer.png') });
  await rpc('app.view', { mixer: false });
  assert.deepEqual((await rpc('state')).comps, before, 'showing the macros, triggers and mixer changed the project');
  if (process.env.APP_E2E_KEEP) for (const f of ['macros.png', 'mixer.png']) await readFile(join(dir, f)).then((b) => import('node:fs/promises').then((fs) => fs.writeFile(join(process.env.APP_E2E_KEEP, f), b)));
  await rpc('play');
  await new Promise((r) => setTimeout(r, 1500));
  const playing = await rpc('state');
  assert.ok(playing.playing && playing.frame !== 30, `playback moves the playhead (frame ${playing.frame})`);
  await rpc('pause');
  await rpc('app.screenshot', { out: join(dir, 'playing.png') });
  ws.close();

  // The MCP server drives the same window.
  mcp = new Client({ name: 'e2e', version: '1' });
  await mcp.connect(new StdioClientTransport({ command: process.execPath, args: [join(repo, 'packages/cli/bin/moshpit-mcp.mjs')], env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile } }));
  const added = await mcp.callTool({ name: 'cmd_effect_add', arguments: { target: clip, type: 'mirror' } });
  assert.ok(!added.isError, JSON.stringify(added));
  const frame = await mcp.callTool({ name: 'render_frame', arguments: { size: 128 } });
  assert.equal(frame.content[0].type, 'image');
  console.log('app e2e: edits, window screenshots, render, save/open, undo, playback and MCP all reached the window');
} finally {
  await mcp?.close().catch(() => {});
  app.kill();
}
await rm(dir, { recursive: true, force: true });
console.log(`native app e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
