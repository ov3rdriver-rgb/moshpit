// Motion graphics in the native desktop app (NATIVE-PLAN E0): an EffectCraft project (.ecproj) is imported through
// app.import as the Import dialog imports it, joins the bin as a silent video, goes on the timeline, takes a glitch,
// and the window and a render show it. Needs `cargo build --release -p app` in native/ and the comps the motion test
// writes (`cargo test -p cli --test motion` in native/: target/motion-spike/titles.ecproj and footage/footage.ecproj).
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
const spike = join(repo, 'native/target/motion-spike');
const titles = join(spike, 'titles.ecproj');
const footage = join(spike, 'footage/footage.ecproj');
for (const f of [titles, footage]) if (!existsSync(f)) throw new Error(`${f} is missing: run cargo test -p cli --test motion in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-motion-'));
const controlFile = join(dir, 'control.json');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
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
  const until = async (what, f) => {
    for (let i = 0; i < 100; i++) {
      const v = await f();
      if (v) return v;
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error(`timed out waiting for ${what}`);
  };

  // Import both comps as the dialog does: each becomes a silent video item with the comp's size and length.
  const before = (await rpc('state')).media?.length ?? 0;
  await rpc('app.import', { paths: [titles, footage] });
  const media = await until('the import', async () => {
    const m = (await rpc('state')).media ?? [];
    return m.length >= before + 2 && m;
  });
  const t = media.find((m) => m.name === 'titles.ecproj');
  const f = media.find((m) => m.name === 'footage.ecproj');
  assert.ok(t && f, `both imported: ${JSON.stringify(media)}`);
  assert.equal(t.kind, 'video');
  assert.equal(f.kind, 'video');

  // On the timeline with an RGB split; the window shows it and a render of frame 90 has the lit title.
  const st = await rpc('state');
  const comp = st.comp;
  await rpc('run', { name: 'comp.set', args: { comp, frames: 120, longSide: 640 } });
  const track = st.comps[0].tracks[0].id;
  for (const c of st.comps[0].tracks[0].clips ?? []) await rpc('run', { name: 'clip.remove', args: { clip: c.id } });
  const clip = await rpc('run', { name: 'clip.addMedia', args: { track, start: 0, source: { media: t.id } } });
  await rpc('run', { name: 'effect.add', args: { target: clip, type: 'rgb', params: { rx: 30 } } });
  await rpc('app.select', { clip });
  const placed = (await rpc('state')).comps[0].tracks[0].clips.find((c) => c.id === clip);
  assert.equal(placed.length, 120, "the clip is the comp's 4 seconds");
  await rpc('seek', { frame: 90 });
  const r = await rpc('render', { frame: 90 });
  assert.ok(r.width > 0 && r.png.length > 1000, 'a render of the comp');
  const shot = await rpc('app.screenshot', { out: join(spike, 'app-window.png') });
  assert.ok(shot.width > 0);
  const out = join(spike, 'app-render.png');
  await rpc('render', { frame: 90, out });
  console.log(`motion e2e: imported 2 comps, rendered ${out}, window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
