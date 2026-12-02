// The clipboard, the Edit commands and the undo history in the native desktop app, driven with real input
// (app.input): Ctrl+A selects every clip, Ctrl+X cuts (the clips go, and paste brings them back), sound clips and
// automation clips copy and paste with what they carry, copied effects paste onto the selected clip with Ctrl+V,
// and the history names its steps and steps back through them. Needs `cargo build --release -p app` in native/
// (NATIVE_APP picks another exe).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-clipboard-'));
const controlFile = join(dir, 'control.json');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// A second of quiet 48 kHz mono WAV, for a sound clip.
const wav = () => {
  const n = 48000;
  const b = Buffer.alloc(44 + n * 2);
  b.write('RIFF', 0); b.writeUInt32LE(36 + n * 2, 4); b.write('WAVEfmt ', 8); b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22);
  b.writeUInt32LE(48000, 24); b.writeUInt32LE(96000, 28); b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write('data', 36); b.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) b.writeInt16LE(Math.round(Math.sin(i / 20) * 3000), 44 + i * 2);
  return b;
};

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
  const project = () => rpc('app.project');
  const comp = async () => { const p = await project(); return p.comps.find((c) => c.id === p.mainComp) ?? p.comps[0]; };
  const layout = async () => { await rpc('app.input', {}); await sleep(50); return (await rpc('app.input', {})).timeline; };
  const input = async (events, mods = {}) => { await rpc('app.input', { events, ...mods }); await sleep(80); };
  const key = (k, mods = {}) => input([{ key: k, ...mods }], mods);
  const run = (name, args) => rpc('run', { name, args });
  // What a copy or cut put on the clipboard: the app answers its own clipboard text through the paste it is given,
  // so the test hands the text over itself (as Windows would) without touching the real clipboard.
  const copied = async (cut = false) => {
    const before = await layout();
    await input([cut ? { cut: true } : { copy: true }], { command: true });
    await sleep(150);
    return before;
  };

  await input([{ key: 'A' }]);
  await input([{ key: 'A' }]);
  const st0 = await rpc('state');
  await run('comp.set', { comp: st0.comp, frames: 400, longSide: 320 });
  for (const [f, type] of [[0, 'solid'], [100, 'gradient']]) {
    await rpc('seek', { frame: f });
    await sleep(150);
    await rpc('app.generator', { type });
    await sleep(300);
  }
  let c = await comp();
  const pics = c.tracks.flatMap((t) => t.clips).sort((x, y) => x.start - y.start);
  assert.equal(pics.length, 2, `two picture clips: ${JSON.stringify(pics.map((k) => k.start))}`);
  const [a, b] = pics;
  const gen = a.sources[0].media;

  // A sound clip and a curve clip beside them.
  const song = join(dir, 'tone.wav');
  await writeFile(song, wav());
  await rpc('app.import', { paths: [song] });
  let sound;
  for (let i = 0; i < 50 && !sound; i++) {
    await sleep(200);
    sound = (await project()).media.find((m) => m.audio);
  }
  assert.ok(sound, 'the sound was imported');
  const atrack = await run('audio.addTrack', { comp: st0.comp });
  const aclip = await run('audio.addClip', { track: atrack, start: 30, media: sound.id, length: 20, gain: 0.5 });
  const lane = await run('auto.addTrack', { comp: st0.comp });
  const curve = await run('auto.addClip', { track: lane, start: 60, length: 30, target: { media: gen, param: 'alpha' }, kind: 'curve', preset: 'sine' });
  await sleep(300);

  // Ctrl+A: every clip of the comp.
  await key('A', { command: true });
  let g = await layout();
  c = await comp();
  const every = [...c.tracks, ...c.audio, ...c.automation].flatMap((t) => t.clips).map((k) => k.id);
  assert.deepEqual([...g.selection].sort(), [...every].sort(), 'Ctrl+A selected every clip');
  assert.ok(every.includes(aclip) && every.includes(curve));
  // The A key alone is still the Select tool, and Esc deselects.
  await key('Escape');
  g = await layout();
  assert.deepEqual(g.selection, [], 'Esc deselected');

  // Copy the sound clip and paste it at 200: its in-point, length and gain come with it.
  await rpc('app.select', { clip: aclip });
  await sleep(150);
  await input([{ copy: true }], { command: true });
  await sleep(150);
  await rpc('seek', { frame: 200 });
  await sleep(150);
  const clipText = (k, lane, pattern = null) => JSON.stringify({ moshpit: 'clips', clips: [[0, 0, k, lane, pattern]] });
  const theSound = (await comp()).audio[0].clips.find((k) => k.id === aclip);
  await input([{ paste: clipText(theSound, 'audio') }], { command: true });
  await sleep(250);
  let sounds = (await comp()).audio[0].clips;
  assert.equal(sounds.length, 2, `the sound clip was pasted: ${JSON.stringify(sounds)}`);
  const twin = sounds.find((k) => k.id !== aclip);
  assert.deepEqual([twin.start, twin.length, twin.gain, twin.media], [200, 20, 0.5, sound.id]);

  // Cut the curve clip: it goes (and its curve), and the paste brings it back at the playhead with its own curve.
  await rpc('app.select', { clip: curve });
  await sleep(150);
  const before = await project();
  const theCurve = before.comps[0].automation[0].clips.find((k) => k.id === curve);
  const pattern = before.patterns[theCurve.pattern];
  await copied(true);
  c = await comp();
  assert.equal(c.automation[0].clips.length, 0, 'Ctrl+X removed the curve clip');
  await rpc('seek', { frame: 120 });
  await sleep(150);
  await input([{ paste: clipText(theCurve, 'automation', pattern) }], { command: true });
  await sleep(250);
  const after = await project();
  const back = after.comps[0].automation[0].clips;
  assert.equal(back.length, 1, `the cut curve clip was pasted: ${JSON.stringify(back)}`);
  assert.deepEqual([back[0].start, back[0].length], [120, 30]);
  assert.deepEqual(after.patterns[back[0].pattern].points, pattern.points, 'with its curve');
  // One undo takes the paste back, one more the cut.
  await rpc('undo');
  await rpc('undo');
  assert.equal((await comp()).automation[0].clips[0].id, curve, 'undo brought the cut clip back');

  // Effects: two on the first clip, pasted onto the second with Ctrl+V (as the rack's Copy all puts them).
  const fx1 = await run('effect.add', { target: a.id, type: 'rgb' });
  await run('effect.add', { target: a.id, type: 'noise' });
  await run('effect.set', { effect: fx1, on: false });
  const chain = (await comp()).tracks.flatMap((t) => t.clips).find((k) => k.id === a.id).chain;
  await rpc('app.select', { clip: b.id });
  await sleep(150);
  await input([{ paste: JSON.stringify({ moshpit: 'effects', effects: chain }) }], { command: true });
  await sleep(250);
  const got = (await comp()).tracks.flatMap((t) => t.clips).find((k) => k.id === b.id).chain;
  assert.deepEqual(got.map((f) => [f.type, f.on ?? true]), [['rgb', false], ['noise', true]], `the effects were pasted onto the selected clip: ${JSON.stringify(got)}`);
  assert.ok(got.every((f) => !chain.some((o) => o.id === f.id)), 'with ids of their own');
  // With nothing selected they go on the comp's final chain.
  await key('Escape');
  await input([{ paste: JSON.stringify({ moshpit: 'effects', effects: [chain[1]] }) }], { command: true });
  await sleep(250);
  assert.deepEqual((await comp()).finalChain.map((f) => f.type), ['noise'], 'nothing selected: the final chain');

  // The history names the steps, newest first, and steps back through them.
  let h = await rpc('app.history');
  assert.deepEqual(h.undo.slice(0, 3), ['Paste effect', 'Paste effect', 'Change effect'], `the history: ${JSON.stringify(h.undo.slice(0, 6))}`);
  assert.ok(h.undo.includes('Add effect: rgb') && h.undo.includes('Add effect: noise'));
  assert.deepEqual(h.redo, []);
  await rpc('app.history', { step: -2 });
  await sleep(200);
  c = await comp();
  assert.deepEqual(c.finalChain, [], 'two steps back: the final chain is empty again');
  assert.deepEqual(c.tracks.flatMap((t) => t.clips).find((k) => k.id === b.id).chain, [], 'and the second clip has no effects');
  h = await rpc('app.history');
  assert.deepEqual([h.undo[0], h.redo], ['Change effect', ['Paste effect', 'Paste effect']], `after stepping back: ${JSON.stringify([h.undo[0], h.redo])}`);
  await rpc('app.history', { step: 2 });
  await sleep(200);
  assert.deepEqual((await comp()).finalChain.map((f) => f.type), ['noise'], 'and forward again');

  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/clipboard-window.png') });
  console.log(`clipboard e2e: select all, cut, sound and curve clips, effects, history; window ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}