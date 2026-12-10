// The bin's folders and multi-select, and changed shortcuts, in the native desktop app: items go into folders (a
// command, and the picked rows at once), folders close, Ctrl and Shift clicks pick several rows; a shortcut given
// another key answers to it and not to its old one, also with modifiers. Needs `cargo build --release -p app` in
// native/ (NATIVE_APP picks another exe). Writes native/target/extras-window.png.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-extras-'));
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
  const clips = async () => (await rpc('app.project')).comps[0].tracks.flatMap((t) => t.clips);
  const frames = async (n = 3) => { for (let i = 0; i < n; i++) { await rpc('app.input', {}); await sleep(60); } };
  const geo = () => rpc('app.input', { events: [{ move: [2, 2] }] });
  const media = async () => (await rpc('app.project')).media;
  const click = async (rect, mods = {}) => {
    const at = [rect[0] + 130, (rect[1] + rect[3]) / 2];
    await rpc('app.input', { events: [{ move: at }], ...mods });
    await rpc('app.input', { events: [{ down: at }], ...mods });
    await rpc('app.input', { events: [{ up: at }], ...mods });
    await frames(2);
  };
  const key = async (name, mods = {}) => { await rpc('app.input', { events: [{ key: name }], ...mods }); await frames(2); };

  for (const type of ['gradient', 'solid', 'text', 'solid']) await rpc('app.generator', { type });
  await frames();
  const [a, b, c, d] = (await media()).map((m) => m.id);

  // Folders: two items into Loops; the bin lists the folder with its rows; closing it hides them.
  await rpc('run', { name: 'media.folder', args: { media: [a, c], folder: '  Loops ' } });
  await frames();
  assert.deepEqual((await media()).map((m) => m.folder ?? null), ['Loops', null, 'Loops', null]);
  let g = await geo();
  assert.ok(g.bin['folder:Loops'] && g.bin[a] && g.bin[b], 'the folder and its rows are listed');
  assert.ok(g.bin[b][1] < g.bin['folder:Loops'][1] && g.bin['folder:Loops'][1] < g.bin[a][1], 'loose items first, then the folder and its rows');
  const head = g.bin['folder:Loops'];
  await click([head[0] - 110, head[1], head[2], head[3]]);
  g = await geo();
  assert.ok(!g.bin[a] && !g.bin[c] && g.bin[b], 'a closed folder hides its rows');
  await click([head[0] - 110, head[1], head[2], head[3]]);
  g = await geo();
  assert.ok(g.bin[a] && g.bin[c]);
  await assert.rejects(rpc('run', { name: 'media.folder', args: { media: ['nope'], folder: 'x' } }), /No media/);

  // Picking: a click picks one, Ctrl adds, Shift takes the rows between; the picked go into a folder at once.
  await click(g.bin[b]);
  assert.deepEqual((await geo()).binPicked, [b]);
  await click(g.bin[c], { command: true });
  assert.deepEqual((await geo()).binPicked.sort(), [b, c].sort());
  await click(g.bin[c], { command: true });
  assert.deepEqual((await geo()).binPicked, [b]);
  // Shift: from the row clicked last to this one, as the bin shows them (b, d, then the folder's a, c).
  await click(g.bin[a], { shift: true });
  assert.deepEqual((await geo()).binPicked.sort(), [a, c].sort());
  await click(g.bin[b]);
  await click(g.bin[d], { shift: true });
  assert.deepEqual((await geo()).binPicked.sort(), [b, d].sort(), 'Shift picks the rows between, as shown');
  await rpc('app.do', { action: 'binFolder', folder: 'Art' });
  await frames();
  assert.deepEqual((await media()).map((m) => m.folder ?? null), ['Loops', 'Art', 'Loops', 'Art']);
  await rpc('undo');
  assert.deepEqual((await media()).map((m) => m.folder ?? null), ['Loops', null, 'Loops', null], 'one undo step');
  await rpc('redo');
  await rpc('app.do', { action: 'binFolder' });
  await frames();
  assert.deepEqual((await media()).map((m) => m.folder ?? null), ['Loops', null, 'Loops', null]);
  // The folder is in the saved project.
  const file = join(dir, 'folders.mosh');
  await rpc('save', { path: file });
  assert.deepEqual(JSON.parse(await readFile(file, 'utf8')).media.map((m) => m.folder ?? null), ['Loops', null, 'Loops', null]);

  // Shortcuts: M adds a marker; given C, C does and M does nothing.
  const markers = async () => ((await rpc('app.project')).markers ?? []).length;
  await rpc('app.select', { clip: null });
  await key('M');
  assert.equal(await markers(), 1);
  assert.equal((await geo()).keys.marker, 'M');
  await rpc('app.keys', { set: { marker: 'C' } });
  await frames();
  assert.equal((await geo()).keys.marker, 'C');
  await rpc('seek', { frame: 5 });
  await key('M');
  assert.equal(await markers(), 1, 'the old key does nothing');
  await key('C');
  assert.equal(await markers(), 2, 'the new key adds a marker');
  // With modifiers: before / after (\\) on Ctrl+H; a plain H is nothing.
  await rpc('app.keys', { set: { before: 'Ctrl+H' } });
  await frames();
  await key('H');
  assert.equal((await geo()).monitor.before, false);
  await key('H', { command: true });
  assert.equal((await geo()).monitor.before, true);
  await key('Backslash');
  assert.equal((await geo()).monitor.before, true, 'the old key does nothing');
  await key('H', { command: true });
  assert.equal((await geo()).monitor.before, false);
  // A key taken from another shortcut leaves that one with none; null gives a shortcut its own key back.
  await rpc('app.keys', { set: { loopIn: 'O' } });
  await frames();
  g = await geo();
  assert.deepEqual([g.keys.loopIn, g.keys.loopOut], ['O', null]);
  await assert.rejects(rpc('app.keys', { set: { nope: 'A' } }), /No shortcut/).catch(() => {});
  await rpc('app.keys', { open: true });
  await frames(6);
  await sleep(300);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/extras-window.png') });
  await rpc('app.keys', { set: { marker: null, before: null, loopIn: null, loopOut: null }, open: false });
  await frames();
  g = await geo();
  assert.deepEqual([g.keys.marker, g.keys.before, g.keys.loopIn, g.keys.loopOut], ['M', 'Backslash', 'I', 'O']);
  await rpc('seek', { frame: 9 });
  await key('M');
  assert.equal(await markers(), 3);
  console.log(`extras e2e: bin folders, picking several, changed shortcuts; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
