// Generators in the native desktop app: app.generator adds a solid, a gradient and a text generator (as the bin's
// buttons do) at the comp's size, each onto the timeline at the playhead in one undo step; media.set edits one's
// settings and the render follows. Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe).
// Writes the window to native/target/generators-window.png.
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-gen-'));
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

  const before = await rpc('state');
  await assert.rejects(rpc('app.generator', { type: 'plasma' }), /solid, gradient, text, glyph or panel/);
  // At three playhead positions (each lands on the timeline at the playhead, on the selected track).
  await rpc('run', { name: 'comp.set', args: { comp: before.comp, frames: 600 } });
  for (const [i, type] of ['solid', 'gradient', 'text'].entries()) {
    await rpc('seek', { frame: 150 * (i + 1) });
    await sleep(200);
    await rpc('app.generator', { type });
    await sleep(300);
  }
  await sleep(500);
  const st = await rpc('state');
  const made = st.media.filter((m) => !before.media.some((b) => b.id === m.id));
  assert.deepEqual(made.map((m) => m.name), ['Solid colour', 'Gradient', 'Text']);
  const clips = clipsOf(st);
  for (const m of made) assert.ok(clips.some((k) => k.sources.some((s) => s.media === m.id)), `${m.name} is on the timeline`);

  // One undo takes the text generator off the timeline and out of the bin together.
  await rpc('undo');
  const undone = await rpc('state');
  assert.ok(!undone.media.some((m) => m.name === 'Text'), 'undo removed the text generator from the bin');
  assert.ok(!clipsOf(undone).some((k) => k.sources.some((s) => s.media === made[2].id)), 'and its clip');
  await rpc('redo');

  // Edit the text's settings; the media's hash follows (so caches re-render it).
  const text = made[2].id;
  await rpc('run', { name: 'media.set', args: { media: text, generator: { params: { text: 'NATIVE', color: '#00ff88', size: 220 } } } });
  const clip = clipsOf(await rpc('state')).find((k) => k.sources.some((s) => s.media === text));
  await rpc('app.select', { clip: clip.id });
  await rpc('seek', { frame: clip.start });
  await sleep(800);
  const r = await rpc('render', { size: 256, out: join(dir, 'frame.png') });
  assert.ok(r.width === 256 || r.height === 256, `rendered ${r.width}x${r.height}`);
  // The native-only generators: a glyph and a panel, each with a kind's own settings; the rack shows them.
  for (const [type, params] of [['panel', { layout: 'card', shoulders: 2, notches: 2, tabs: 1 }], ['glyph', { kind: 'chevrons', chCount: 6, chDir: 'left' }]]) {
    await rpc('seek', { frame: type === 'panel' ? 20 : 80 });
    await sleep(200);
    await rpc('app.generator', { type });
    await sleep(300);
    const now = await rpc('state');
    const m = now.media.find((x) => x.name === (type === 'panel' ? 'Panel' : 'Glyph'));
    assert.ok(m, `${type} is in the bin`);
    const full = async () => { const r = await rpc('app.media', { id: m.id }); return Array.isArray(r) ? r[0] : (r.media?.[0] ?? r.media ?? r); };
    const was = await full();
    assert.equal(was.generator.type, type);
    await rpc('run', { name: 'media.set', args: { media: m.id, generator: { params } } });
    const after = await full();
    assert.notEqual(after.hash, was.hash, `${type}'s settings changed its hash`);
    const k = clipsOf(await rpc('state')).find((c) => c.sources.some((s) => s.media === m.id));
    await rpc('app.select', { clip: k.id });
    await rpc('seek', { frame: k.start });
    await sleep(600);
    await rpc('app.screenshot', { out: join(repo, `native/target/generators-${type}.png`) });
  }
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/generators-window.png') });
  console.log(`generators e2e: ${made.map((m) => m.name).join(', ')} added and edited; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
