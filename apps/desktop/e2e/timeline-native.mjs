// Timeline edits in the native desktop app (the Electron app's edits.ts and Timeline.tsx): F9 insert, F10
// overwrite, F11 replace, F12 place on top and Shift+F12 append from the picked bin item; Ctrl+K splitting the
// selection and the auto-selected tracks; Ctrl+T toggling a dissolve; close gap; + Mosh; grouping tracks; clip
// colours, sections and take chips drawn. Keys through app.input, the toolbar through app.do. Needs
// `cargo build --release -p app` in native/ (NATIVE_APP picks another exe). Writes native/target/timeline-window.png.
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
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-timeline-'));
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
  const comp = (st) => st.comps.find((c) => c.id === st.comp);
  const frame = async () => { await rpc('app.input', {}); await rpc('app.input', {}); };
  const key = async (k, mods = {}) => { await rpc('app.input', { events: [{ key: k, ...mods }], ...mods }); await frame(); };
  const act = async (action, more = {}) => { await rpc('app.do', { action, ...more }); await frame(); };
  const spans = (t) => t.clips.map((k) => [k.start, k.start + k.length]);

  const st0 = await rpc('state');
  await rpc('run', { name: 'comp.set', args: { comp: st0.comp, frames: 300 } });
  // Two generators in the bin (each lands on the timeline too): a solid at 0 (length 300) — trim it to 0-60.
  await rpc('app.generator', { type: 'solid' });
  await frame();
  await rpc('app.generator', { type: 'gradient' });
  await frame();
  let st = await rpc('state');
  const [solid, gradient] = st.media;
  const t1 = comp(st).tracks[0];
  // Start clean: one track, one solid clip 0-60, one gradient clip 60-120.
  for (const k of t1.clips) await rpc('run', { name: 'clip.remove', args: { clip: k.id } });
  await rpc('run', { name: 'clip.addMedia', args: { track: t1.id, start: 0, length: 60, source: { media: solid.id } } });
  await rpc('run', { name: 'clip.addMedia', args: { track: t1.id, start: 60, length: 60, source: { media: gradient.id } } });

  // F9 insert at 30: the gradient goes in, everything after pushes right.
  await assert.rejects(rpc('app.do', { action: 'nope' }), /app.do action/);
  await rpc('app.select', { bin: gradient.id });
  await rpc('app.select', { clip: t1.id });
  await rpc('seek', { frame: 30 });
  await key('F9');
  st = await rpc('state');
  let track = comp(st).tracks[0];
  assert.equal(track.clips.length, 4, `F9 inserted: ${JSON.stringify(spans(track))}`);
  assert.ok(track.clips.some((k) => k.start === 30 && k.sources[0].media === gradient.id), 'the insert sits at 30');
  const pushed = track.clips.find((k) => k.sources[0].media === gradient.id && k.start > 60);
  assert.ok(pushed && pushed.start > 60, 'later clips pushed right');
  await rpc('undo');

  // F10 overwrite at 30: nothing moves.
  await key('F10');
  st = await rpc('state');
  track = comp(st).tracks[0];
  assert.ok(track.clips.some((k) => k.start === 30 && k.sources[0].media === gradient.id), 'F10 overwrote at 30');
  assert.ok(!track.clips.some((k) => k.start > 300), 'nothing pushed');
  await rpc('undo');

  // F11 replace: the clip under the playhead takes the picked media, keeping its place.
  await rpc('app.select', { bin: solid.id });
  await rpc('seek', { frame: 90 });
  await key('F11');
  track = comp(await rpc('state')).tracks[0];
  assert.equal(track.clips.find((k) => k.start === 60).sources[0].media, solid.id, 'F11 replaced the source');
  await rpc('undo');

  // F12 place on top: a new track above, one undo step.
  await key('F12');
  st = await rpc('state');
  assert.equal(comp(st).tracks.length, 2, 'F12 added a track');
  assert.equal(comp(st).tracks[0].clips[0].start, 90);
  await rpc('undo');
  assert.equal(comp(await rpc('state')).tracks.length, 1, 'one undo removes the track and its clip');

  // Shift+F12 append: after the last clip on the track; the playhead follows.
  await rpc('app.select', { clip: t1.id });
  await key('F12', { shift: true });
  st = await rpc('state');
  assert.ok(comp(st).tracks[0].clips.some((k) => k.start === 120), 'appended at 120');
  assert.equal(st.frame, 120);
  await rpc('undo');

  // Ctrl+K: the selected clip and every clip on auto-selected tracks under the playhead, one undo step.
  await rpc('run', { name: 'track.add', args: { comp: st.comp, index: 1 } });
  st = await rpc('state');
  const t2 = comp(st).tracks[1];
  await rpc('run', { name: 'clip.addMedia', args: { track: t2.id, start: 0, length: 120, source: { media: gradient.id } } });
  await rpc('run', { name: 'track.set', args: { track: t2.id, autoSelect: true } });
  const first = comp(await rpc('state')).tracks[0].clips[0];
  await rpc('app.select', { clip: first.id });
  await rpc('seek', { frame: 20 });
  await key('K', { command: true });
  st = await rpc('state');
  assert.equal(comp(st).tracks[0].clips.length, 3, 'the selected clip split');
  assert.equal(comp(st).tracks[1].clips.length, 2, 'the auto-selected track split too');
  await rpc('undo');
  st = await rpc('state');
  assert.equal(comp(st).tracks[0].clips.length + comp(st).tracks[1].clips.length, 3, 'one undo step');

  // Ctrl+T: a dissolve into the next clip; again removes it.
  await rpc('app.select', { clip: first.id });
  await key('T', { command: true });
  const full = async () => { const p = await rpc('app.project'); return p.comps[0].tracks.flatMap((t) => t.clips).find((k) => k.id === first.id); };
  assert.equal((await full()).transition?.type, 'dissolve');
  await key('T', { command: true });
  assert.ok(!(await full()).transition, 'Ctrl+T again removed it');

  // Close gap: remove the second clip (60-120) leaves nothing to close at 70 — make a gap first.
  await rpc('run', { name: 'clip.move', args: { clip: comp(await rpc('state')).tracks[0].clips[1].id, start: 90 } });
  await rpc('app.select', { clip: t1.id });
  await rpc('seek', { frame: 70 });
  await act('closeGap');
  track = comp(await rpc('state')).tracks[0];
  assert.deepEqual(spans(track), [[0, 60], [60, 120]], `gap closed: ${JSON.stringify(spans(track))}`);

  // + Mosh over the tracks below: a new track with a below-source clip.
  await rpc('seek', { frame: 0 });
  await act('addMosh');
  st = await rpc('state');
  const mosh = comp(st).tracks[0];
  assert.equal(mosh.name, 'Mosh');
  assert.ok(mosh.clips[0].sources.some((x) => x.below), 'a mosh clip over the tracks below');
  await rpc('undo');

  // Group the two tracks behind one clip; ungroup brings them back.
  st = await rpc('state');
  await act('group', { tracks: comp(st).tracks.map((t) => t.id) });
  st = await rpc('state');
  assert.equal(comp(st).tracks.length, 1, 'grouped into one track');
  assert.ok(comp(st).tracks[0].clips[0].sources[0].comp, 'its clip is a comp');
  // + on the group clip unfolds it: its track grows to show the group's two tracks.
  {
    const gid = comp(st).tracks[0].clips[0].id;
    let geo = await rpc('app.input', { events: [{ move: [2, 2] }] });
    const rowH = (g) => { const r = g.timeline.rows.find((x) => x.lane === 'tracks'); return r.bottom - r.top; };
    const h0 = rowH(geo);
    const [, gt, gr] = geo.timeline.clips[gid];
    const [fx, fy] = [gr - 11, gt + 10];
    await rpc('app.input', { events: [{ move: [fx, fy] }] });
    await rpc('app.input', { events: [{ down: [fx, fy] }, { up: [fx, fy] }] });
    await frame();
    geo = await rpc('app.input', { events: [{ move: [2, 2] }] });
    await rpc('app.screenshot', { out: join(repo, 'native/target/group-window.png') });
    assert.ok(rowH(geo) > h0 + 15, `unfolded: the track grew (${h0} → ${rowH(geo)})`);
    await rpc('app.screenshot', { out: join(repo, 'native/target/group-window.png') });
  }
  await rpc('run', { name: 'track.ungroup', args: { clip: comp(st).tracks[0].clips[0].id } });
  assert.equal(comp(await rpc('state')).tracks.length, 2, 'ungrouped');

  // Drawn: a clip colour, a section with a name, and take chips on the selected clip.
  st = await rpc('state');
  const k0 = comp(st).tracks[0].clips[0];
  await rpc('run', { name: 'clip.set', args: { clip: k0.id, color: 'orange' } });
  await rpc('run', { name: 'marker.add', args: { frame: 0, length: 60, name: 'Intro', color: 'teal' } });
  await rpc('run', { name: 'clip.take', args: { clip: k0.id, seed: 11 } });
  await rpc('run', { name: 'clip.take', args: { clip: k0.id, seed: 22 } });
  await rpc('app.select', { clip: k0.id });
  await rpc('app.input', {});
  await sleep(300);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/timeline-window.png') });
  console.log(`timeline e2e: F9-F12, Ctrl+K with auto-select, Ctrl+T, close gap, + Mosh, groups; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
