// Editing in the native desktop app, driven with real input (app.input: keys and the mouse, through egui):
// ↑/↓ jump between edit points, Shift-click selects more, . nudges the selection (one undo step), Ctrl+C / Ctrl+V
// copy and paste clips, the Trim tool's edge drags ripple and (Alt) roll, the Blade cuts, Alt-drag slips, and
// J/K/L shuttle. Needs `cargo build --release -p app` in native/ (NATIVE_APP picks another exe). Writes the window
// to native/target/editing-window.png.
import assert from 'node:assert/strict';
import { execSync, spawn } from 'node:child_process';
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-edit-'));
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
  const comp = async () => { const st = await rpc('state'); return st.comps.find((c) => c.id === st.comp); };
  const clipsOn = async (t = 0) => (await comp()).tracks[t].clips.map((k) => ({ id: k.id, start: k.start, length: k.length }));
  // The layout answered is the last frame's: ask twice for one drawn after everything sent.
  const layout = async () => { await rpc('app.input', {}); await sleep(50); return (await rpc('app.input', {})).timeline; };
  const input = async (events, mods = {}) => { await rpc('app.input', { events, ...mods }); await sleep(60); };
  const key = (k, mods = {}) => input([{ key: k, ...mods }], mods);
  const frame = async () => (await rpc('state')).frame;
  // A click, and a drag in small steps (egui needs movement past its threshold, frame by frame).
  const click = async ([x, y], mods = {}) => { await input([{ move: [x, y] }], mods); await input([{ down: [x, y], ...mods }, { up: [x, y], ...mods }], mods); };
  const drag = async ([x0, y0], [x1, y1], mods = {}) => {
    await input([{ down: [x0, y0], ...mods }], mods);
    for (let i = 1; i <= 8; i++) await input([{ move: [x0 + ((x1 - x0) * i) / 8, y0 + ((y1 - y0) * i) / 8] }], mods);
    await input([{ up: [x1, y1], ...mods }], mods);
    await sleep(150);
  };
  const centre = (r) => [(r[0] + r[2]) / 2, (r[1] + r[3]) / 2];
  const xOf = (g, f) => g.laneLeft + (f - g.scroll) * g.ppf;

  // The first injected input after start-up can wait a frame: warm up with a harmless one.
  await input([{ key: 'A' }]);
  await input([{ key: 'A' }]);
  // Three generators back to back on track 1: 0–100, 100–200, 200–.
  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 400, longSide: 320 } });
  for (const [f, type] of [[0, 'solid'], [100, 'gradient'], [200, 'text']]) {
    await rpc('seek', { frame: f });
    await sleep(150);
    await rpc('app.generator', { type });
    await sleep(300);
  }
  let clips = await clipsOn();
  const [a, b, c] = clips.filter((k) => k.start >= 0).sort((x, y) => x.start - y.start).slice(-3);
  assert.deepEqual([a.start, b.start, c.start], [0, 100, 200], `clips at 0, 100, 200: ${JSON.stringify(clips)}`);
  await sleep(300);

  // ↓ / ↑: the edit points.
  await rpc('seek', { frame: 10 });
  await sleep(100);
  await key('ArrowDown');
  assert.equal(await frame(), 100, '↓ goes to the next edit point');
  await key('ArrowDown');
  assert.equal(await frame(), 200);
  await key('ArrowUp');
  assert.equal(await frame(), 100, '↑ goes back');

  // Click one, Shift-click another: both selected.
  let g = await layout();
  await click(centre(g.clips[a.id]));
  await click(centre(g.clips[b.id]), { shift: true });
  g = await layout();
  assert.deepEqual(g.selection, [a.id, b.id], 'Shift-click selected the second clip too');

  // . nudges both a frame later, in one undo step.
  await key('Period');
  clips = await clipsOn();
  assert.deepEqual([a.id, b.id].map((i) => clips.find((k) => k.id === i).start), [1, 101], '. nudged both');
  await rpc('undo');
  clips = await clipsOn();
  assert.deepEqual([a.id, b.id].map((i) => clips.find((k) => k.id === i).start), [0, 100], 'one undo put both back');

  // Ctrl+C, then Ctrl+V onto a new top track at frame 0: two clips, the same spacing. The copy goes on the system
  // clipboard as text (Ctrl+V only reaches the app as a paste when the clipboard holds text: pasting clips used to
  // work only when other text happened to be there), and the paste is that text, as Windows hands it over.
  await input([{ copy: true }], { command: true });
  await sleep(150);
  const board = execSync('powershell -NoProfile -Command Get-Clipboard -Raw', { encoding: 'utf8' }).trim();
  const onBoard = JSON.parse(board);
  assert.equal(onBoard.moshpit, 'clips', `the clips are on the system clipboard: ${board.slice(0, 80)}`);
  assert.equal(onBoard.clips.length, 2, 'both of them');
  const t = await rpc('run', { name: 'track.add', args: { comp: st0.comp, index: 0 } });
  await rpc('app.select', { clip: t });
  await rpc('seek', { frame: 0 });
  await sleep(150);
  await input([{ paste: board }], { command: true });
  await sleep(200);
  const pasted = await clipsOn(0);
  assert.deepEqual(pasted.map((k) => [k.start, k.length]), [[0, 100], [100, 100]], `pasted with the same spacing: ${JSON.stringify(pasted)}`);
  await rpc('undo');
  await rpc('run', { name: 'track.remove', args: { track: t } });
  await sleep(300);

  // Where two clips touch (0–100 and 100–200), the edge belongs to the selected clip: with the second selected,
  // dragging the shared edge to 120 trims its start and leaves the first alone (the first's end always won).
  g = await layout();
  await click(centre(g.clips[b.id]));
  g = await layout();
  const yb = centre(g.clips[b.id])[1];
  await drag([xOf(g, 100), yb], [xOf(g, 120), yb]);
  clips = await clipsOn();
  const touch = (i) => clips.find((k) => k.id === i);
  assert.deepEqual([touch(a.id).length, touch(b.id).start, touch(b.id).length], [100, 120, 80], `the selected clip's start was trimmed, not its neighbour's end: ${JSON.stringify(clips)}`);
  await rpc('undo');
  await sleep(200);
  // The first clip selected again: the edge it shares with the second is its own.
  g = await layout();
  await click(centre(g.clips[a.id]));

  // Trim tool: drag the first clip's end 10 frames earlier: a ripple (the clips after it follow).
  await key('T');
  g = await layout();
  assert.equal(g.tool, 'Trim');
  const y = centre(g.clips[a.id])[1];
  // While the edge is dragged the monitor shows the clip's new last frame (89), not the playhead's (250), and
  // goes back to the playhead when it's let go.
  await rpc('seek', { frame: 250 });
  await sleep(150);
  const [x0, x1] = [xOf(g, 100) - 2, xOf(g, 90) - 2];
  await input([{ down: [x0, y] }]);
  for (let i = 1; i <= 8; i++) await input([{ move: [x0 + ((x1 - x0) * i) / 8, y] }]);
  let mon;
  for (let i = 0; i < 40 && !(mon?.trimming && mon.shown === 89); i++) {
    mon = (await rpc('app.input', { events: [{ move: [x1, y] }] })).monitor;
    await sleep(100);
  }
  assert.ok(mon.trimming && mon.shown === 89, `the monitor shows the trimmed edge while dragging: ${JSON.stringify(mon)}`);
  await input([{ up: [x1, y] }]);
  await sleep(150);
  for (let i = 0; i < 40 && !(mon && !mon.trimming && mon.shown === 250); i++) {
    mon = (await rpc('app.input', { events: [{ move: [x1, y + 200] }] })).monitor;
    await sleep(100);
  }
  assert.ok(!mon.trimming && mon.shown === 250, `and the playhead's frame after: ${JSON.stringify(mon)}`);
  clips = await clipsOn();
  const at = (i) => clips.find((k) => k.id === i);
  assert.equal(at(a.id).length, 90, `ripple shortened the clip: ${JSON.stringify(clips)}`);
  assert.equal(at(b.id).start, 90, 'and the next clip followed');
  assert.equal(at(c.id).start, 190, 'and the one after');
  // (Edits snap to the beat grid: 15 frames a beat at 120 BPM and 30 fps.)
  // Alt on the same edge: a roll (the next clip's head moves with it, nothing else does).
  g = await layout();
  await drag([xOf(g, 90) - 2, y], [xOf(g, 120) - 2, y], { alt: true });
  clips = await clipsOn();
  assert.deepEqual([at(a.id).length, at(b.id).start, at(b.id).length, at(c.id).start], [120, 120, 70, 190], `roll moved only the edit point: ${JSON.stringify(clips)}`);

  // Blade: click the last clip at frame 270 (a beat) to cut it there.
  await key('B');
  g = await layout();
  const before = (await clipsOn()).length;
  await click([xOf(g, 270), y]);
  clips = await clipsOn();
  assert.equal(clips.length, before + 1, 'the blade cut a clip');
  assert.ok(clips.some((k) => k.start === 270), `at frame 270: ${JSON.stringify(clips)}`);
  await key('A');

  // J/K/L: L plays, L again shuttles at 2× (no player), K stops, J runs backwards.
  await rpc('seek', { frame: 20 });
  await sleep(100);
  await key('L');
  assert.equal((await rpc('state')).playing, true, 'L plays');
  await key('L');
  await sleep(600);
  await layout();
  const s1 = await rpc('state');
  assert.equal(s1.playing, false, 'L again shuttles (the player stops)');
  assert.ok(s1.frame > 40, `and the playhead runs at 2×: ${s1.frame}`);
  await key('K');
  const k1 = await frame();
  await sleep(300);
  assert.equal(await frame(), k1, 'K stops');
  await key('J');
  await sleep(400);
  // A background window may draw nothing until asked: one frame moves the playhead by the time gone.
  await layout();
  assert.ok((await frame()) < k1, 'J runs backwards');
  await key('K');

  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/editing-window.png') });
  console.log(`editing e2e: jumps, multi-select, nudge, copy/paste, ripple, roll, blade and J/K/L; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
