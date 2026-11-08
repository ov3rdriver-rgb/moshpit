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
const oscPort = 20000 + Math.floor(Math.random() * 20000);
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(oscPort), MOSHPIT_FAKE_MEDIA: '1' }, stdio: 'ignore' });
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
  // Live control: learn a CC onto the macro, turn it; learn OSC (a real UDP packet) onto the track's opacity; a MIDI
  // note fires a live trigger.
  // The whole project (state is a compact view without macros or controls), through a save to the temp folder.
  const live = join(dir, 'live.mosh');
  const project = async () => { await rpc('save', { path: live }); return JSON.parse(await readFile(live, 'utf8')); };
  const comp0 = async () => (await project()).comps[0];
  const until = async (what, ok) => {
    for (let i = 0; i < 50; i++) {
      const v = await comp0();
      if (ok(v)) return v;
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error(`timed out waiting for ${what}`);
  };
  await rpc('app.learn', { target: { macro: mac } });
  await rpc('app.control', { event: { kind: 'cc', channel: 1, number: 74, value: 1 } });
  await rpc('app.control', { event: { kind: 'cc', channel: 1, number: 74, value: 0.25 } });
  await until('the CC to turn the macro', (c) => c.macros?.[0]?.value === 0.25);
  assert.deepEqual((await project()).controls.map((m) => m.source), [{ kind: 'cc', channel: 1, number: 74 }]);
  const osc = (address, f) => {
    const pad = (b) => Buffer.concat([b, Buffer.alloc(4 - (b.length % 4))]);
    const v = Buffer.alloc(4);
    v.writeFloatBE(f);
    return Buffer.concat([pad(Buffer.from(address)), pad(Buffer.from(',f')), v]);
  };
  const udp = (await import('node:dgram')).createSocket('udp4');
  const send = (msg) => new Promise((r) => udp.send(msg, oscPort, '127.0.0.1', r));
  await rpc('app.learn', { target: { track, prop: 'opacity' } });
  await send(osc('/e2e/fade', 1));
  await new Promise((r) => setTimeout(r, 400));
  await send(osc('/e2e/fade', 0.3));
  await until('OSC to set the opacity', (c) => c.tracks.find((t) => t.id === track)?.opacity === 0.3);
  udp.close();
  await rpc('run', { name: 'trigger.add', args: { comp, trigger: { effect: fx, action: 'toggle', source: 'midi note', note: 36 } } });
  await rpc('app.control', { event: { kind: 'note', channel: 10, number: 36, value: 1 } });
  await until('the note to toggle the effect', (c) => c.tracks.find((t) => t.id === track)?.clips[0].chain.find((f) => f.id === fx).on === false);
  // Perform: the fake camera (MOSHPIT_FAKE_MEDIA) on a track of its own shows something new each render; an
  // onset on the live input fires a trigger; the output window opens and closes.
  await rpc('app.live', { camera: 'Fake camera' });
  const cam = await (async () => {
    for (let i = 0; i < 50; i++) {
      const m = (await project()).media.find((x) => x.origin === 'live');
      if (m) return m;
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error('the camera never reached the bin');
  })();
  assert.equal(cam.hash, 'live:Fake camera');
  const camTrack = await rpc('run', { name: 'track.add', args: { comp } });
  await rpc('run', { name: 'clip.addMedia', args: { track: camTrack, start: 0, source: { media: cam.id }, length: 60 } });
  const shot1 = await rpc('render', { size: 160 });
  await new Promise((r) => setTimeout(r, 300));
  const shot2 = await rpc('render', { size: 160 });
  assert.notEqual(JSON.stringify(shot1), JSON.stringify(shot2), 'the camera moves between renders');
  await rpc('run', { name: 'trigger.add', args: { comp, trigger: { effect: fx, action: 'toggle', source: 'onset', track: 'live' } } });
  await rpc('app.control', { event: { kind: 'live onset' } });
  await until('the live onset to toggle the effect back on', (c) => c.tracks.find((t) => t.id === track)?.clips[0].chain.find((f) => f.id === fx).on === true);
  // Nodes: the clip opens as a graph; a source (another picture) blended over its chain goes to the output.
  await rpc('run', { name: 'clip.toGraph', args: { clip } });
  const graph = async () => (await project()).comps[0].tracks.flatMap((t) => t.clips).find((k) => k.id === clip).graph;
  const g0 = await graph();
  const stack = g0.nodes.find((n) => n.kind === 'stack').id, out = g0.nodes.find((n) => n.kind === 'output').id;
  const src = await rpc('run', { name: 'node.add', args: { graph: clip, kind: 'source', x: 240, y: 200, set: { source: { media: 'img2' } } } });
  const blend = await rpc('run', { name: 'node.add', args: { graph: clip, kind: 'blend', x: 480, y: 120, set: { blend: 'difference' } } });
  await rpc('run', { name: 'node.connect', args: { from: stack, to: blend, port: 0 } });
  await rpc('run', { name: 'node.connect', args: { from: src, to: blend, port: 1 } });
  await rpc('run', { name: 'node.connect', args: { from: blend, to: out, port: 0 } });
  assert.equal((await graph()).edges.length, 4);
  assert.ok((await rpc('render', { size: 160 })).width > 0);
  await rpc('app.select', { clip });
  await rpc('app.view', { nodes: true });
  await new Promise((r) => setTimeout(r, 800));
  await rpc('app.screenshot', { out: join(dir, 'nodes.png') });
  await rpc('app.view', { nodes: false });
  // Variations: the grid of six seeds renders (shown in a screenshot).
  await rpc('app.select', { clip });
  await rpc('app.variations');
  await new Promise((r) => setTimeout(r, 2500));
  await rpc('app.screenshot', { out: join(dir, 'variations.png') });
  await rpc('app.select', { clip: null });
  await rpc('app.live', { output: true });
  await new Promise((r) => setTimeout(r, 1000));
  await rpc('app.screenshot', { out: join(dir, 'perform.png') });
  await rpc('app.live', { output: false });
  await new Promise((r) => setTimeout(r, 300));
  // Spout: the sender is listed, gets the monitor's pictures, and leaves the list when stopped (Windows only).
  if (process.platform === 'win32') {
    await rpc('app.live', { spout: true });
    await rpc('seek', { frame: 12 });
    let live;
    for (let i = 0; i < 50; i++) {
      await new Promise((r) => setTimeout(r, 100));
      live = await rpc('app.live', {});
      if (live.spout?.frames > 0) break;
    }
    assert.ok(live.spout?.frames > 0 && live.spout.width > 0, `Spout sends frames (${JSON.stringify(live.spout)})`);
    assert.ok(live.senders.includes(live.spout.name), `the sender is in Spout's list (${live.senders})`);
    await rpc('app.live', { spout: false });
    await new Promise((r) => setTimeout(r, 300));
    const after = await rpc('app.live', {});
    assert.ok(!after.spout && !after.senders.includes(live.spout.name), 'stopping takes the sender out of the list');
  }
  assert.ok((await rpc('state')).comp, 'the app still answers after the output window');
  // Track insert and freeze: selecting the track shows its insert in the rack; an effect goes on it; F renders the
  // track (export queue) and its video plays instead, the same picture; edits on it are refused; F again thaws;
  // flatten makes the video its one clip; undo brings everything back.
  {
    const { PNG } = createRequire(join(repo, 'node_modules/.pnpm/pngjs@7.0.0/node_modules/pngjs/package.json'))('pngjs');
    const pixels = async (name) => { const out = join(dir, name); await rpc('render', { frame: 30, out }); return PNG.sync.read(await readFile(out)); };
    // Solo it: the fake camera on a track above changes with every render.
    await rpc('run', { name: 'track.set', args: { track, solo: true } });
    await rpc('app.select', { clip: track });
    await rpc('run', { name: 'effect.add', args: { target: `track:${track}`, type: 'solarize' } });
    await new Promise((r) => setTimeout(r, 800));
    await rpc('app.screenshot', { out: join(dir, 'track.png') });
    const live0 = await pixels('live0.png');
    const frozenWait = async (ok, what) => {
      for (let i = 0; i < 300; i++) {
        const c = await comp0();
        if (ok(c.tracks.find((t) => t.id === track))) return c;
        await new Promise((r) => setTimeout(r, 100));
      }
      throw new Error(`timed out waiting for ${what}`);
    };
    await rpc('app.freeze', { track });
    const c1 = await frozenWait((t) => t.frozen?.media, 'the freeze');
    const fz = c1.tracks.find((t) => t.id === track).frozen;
    assert.deepEqual([fz.from, fz.to], [0, 60], 'the freeze covers the clip');
    const fm = (await project()).media.find((m) => m.id === fz.media);
    assert.ok(fm?.origin === 'freeze' && fm.video?.frames >= 60, `the frozen video is in the bin (${JSON.stringify(fm)})`);
    const froze = await pixels('frozen.png');
    assert.equal(`${froze.width}x${froze.height}`, `${live0.width}x${live0.height}`);
    let diff = 0;
    for (let i = 0; i < froze.data.length; i++) diff += Math.abs(froze.data[i] - live0.data[i]);
    diff /= froze.data.length;
    assert.ok(diff < 2, `the frozen picture matches the live one (mean difference ${diff.toFixed(2)})`);
    await assert.rejects(rpc('run', { name: 'effect.set', args: { effect: fx, on: false } }), /frozen/, 'a frozen track refuses edits');
    await rpc('app.freeze', { track });
    await frozenWait((t) => !t.frozen, 'the thaw');
    await rpc('app.freeze', { track });
    await frozenWait((t) => t.frozen?.media, 'the second freeze');
    await rpc('app.freeze', { track, flatten: true });
    const c2 = await frozenWait((t) => !t.frozen, 'the flatten');
    const flat = c2.tracks.find((t) => t.id === track);
    assert.ok(flat.clips.length === 1 && flat.clips[0].sources[0].media && !flat.chain?.length, 'flatten leaves the video as the one clip');
    for (let i = 0; i < 6; i++) await rpc('undo');
    const back = (await comp0()).tracks.find((t) => t.id === track);
    assert.ok(!back.frozen && !back.chain?.length && !back.solo && back.clips.some((k) => k.id === clip), 'undo brings the clips back');
  }
  if (process.env.APP_E2E_KEEP) for (const f of ['macros.png', 'mixer.png', 'perform.png', 'variations.png', 'nodes.png', 'track.png']) await readFile(join(dir, f)).then((b) => import('node:fs/promises').then((fs) => fs.writeFile(join(process.env.APP_E2E_KEEP, f), b)));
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
