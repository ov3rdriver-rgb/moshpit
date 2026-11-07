// .mosh fixtures for the native model crate: real files written by packages/project (toFile), the same projects
// downgraded the way the TypeScript format tests do it, and the v1/v2 files those tests open.
import { expect, test } from 'vitest';
import { commands } from 'vitest/browser';
import { newProject, runCommand, toFile, fromFile, type Project } from '../../project/src';
import { offscreenRaster } from '../host/offscreen';
import { renderComp, type MediaItem } from '../src';
import { loadPng } from '../test/image';

const OUT = '../../native/crates/model/tests/fixtures';
const IMG = { id: 'img', name: 'a.png', hash: 'h1', width: 400, height: 300, origin: 'file' as const, path: '/art/a.png' };
const VID = {
  id: 'vid', name: 'clip.mp4', hash: 'qh', width: 640, height: 360, origin: 'file' as const, path: '/art/clip.mp4',
  video: { fps: 25, duration: 4, frames: 100, hasAudio: true },
};

const write = (name: string, v: unknown) => commands.writeFile(`${OUT}/${name}`, JSON.stringify(v, null, 1));
const rel = (a: string) => a.replace('/art/', '../art/');

test('project fixtures', async () => {
  // A new project, as the app makes it.
  const plain = newProject([IMG]);
  await write('v6-new.mosh', toFile(plain, rel));

  // A busier one: more tracks, a video, effects with seed modes, automation, a macro, a return, markers, a graph.
  let p: Project = newProject([IMG]);
  const step = (name: string, args: Record<string, unknown>) => {
    const r = runCommand(p, name, args);
    p = r.project;
    return r.result as string;
  };
  const main = p.mainComp;
  step('media.add', { item: VID });
  step('comp.set', { comp: main, frames: 100, fps: 25 });
  const top = step('track.add', { comp: main, name: 'Top' });
  const vclip = step('clip.add', { track: top, start: 10, length: 40, sources: [{ media: 'vid', in: 1.5 }], recipe: 'Kaleido tunnel' });
  const fx = step('effect.add', { target: vclip, type: 'glitch', params: { count: 20 } });
  step('effect.add', { target: `final:${main}`, type: 'noise' });
  step('param.animate', { effect: fx, param: 'shift', lfo: { shape: 'sine', rate: 2 } });
  const ret = step('track.addReturn', { comp: main, name: 'Verb' });
  step('track.send', { track: top, to: ret, level: 0.4 });
  const at = step('auto.addTrack', { comp: main, name: 'Auto' });
  step('auto.addClip', { track: at, start: 0, length: 50, target: { effect: fx, param: 'shift' }, kind: 'curve' });
  const mac = step('macro.add', { comp: main, name: 'Drive', value: 0.3 });
  step('macro.map', { macro: mac, target: { effect: fx, param: 'size' }, lo: 0.1, hi: 0.9 });
  step('marker.add', { frame: 24 });
  step('audio.addTrack', { comp: main, name: 'Stems' });
  step('clip.take', { clip: vclip, seed: 99 });
  step('clip.toGraph', { clip: vclip });
  await write('v6-busy.mosh', toFile(p, rel));

  // What fromFile makes of each (paths made absolute again), for the Rust loader to match.
  const abs = (r: string) => r.replace('../art/', '/art/');
  await write('v6-new.expected.json', fromFile(JSON.stringify(toFile(plain, rel)), abs));
  await write('v6-busy.expected.json', fromFile(JSON.stringify(toFile(p, rel)), abs));

  // Older versions, made the way packages/project/test does.
  const v5 = JSON.parse(JSON.stringify(toFile(plain, (x) => x)));
  v5.version = 5; delete v5.patterns; delete v5.comps[0].automation;
  await write('v5.mosh', v5);
  const v4 = JSON.parse(JSON.stringify(toFile(plain, (x) => x)));
  v4.version = 4; delete v4.comps[0].audio;
  await write('v4.mosh', v4);
  const v3 = JSON.parse(JSON.stringify(toFile(plain, (a) => a)));
  v3.version = 3;
  for (const c of v3.comps) for (const t of c.tracks) for (const k of t.clips) delete k.kind;
  await write('v3.mosh', v3);
  await write('v1.mosh', {
    app: 'moshpit', version: 1, presets: [], tempo: null, modulators: [], routings: [],
    media: [{ ...IMG, path: 'a.png' }],
    comps: [{ id: 'main', name: 'Main', seed: 5, longSide: 768, aspect: '1:1', background: 'black',
      tracks: [{ id: 't1', clips: [{ id: 'c1', sources: ['img'], base: { mode: 'single' }, chain: [{ id: 'fx_1', type: 'rgb', on: true, params: {}, seedMode: { kind: 'fixed' } }] }] }] }],
  });
  await write('v2.mosh', {
    app: 'moshpit', version: 2, presets: [], tempo: null, modulators: [], routings: [],
    media: [{ ...VID, path: 'clip.mp4', video: { ...VID.video, proxy: 'x.mov' } }],
    comps: [{ id: 'main', name: 'Main', seed: 1, longSide: 1024, aspect: 'first image', background: 'transparent', fps: 25, frames: 100,
      tracks: [{ id: 't1', clips: [{ id: 'c1', sources: [{ media: 'vid', in: 1.5 }], base: {}, chain: [] }] }] }],
  });
  expect(p.comps[0].tracks.length).toBeGreaterThan(2);
});

// A comp rendered whole by the TypeScript timeline (renderComp, CPU), for the native CLI to match: three image
// tracks (a media clip placed by its fit, a mosh clip over the tracks below, a blended layer), a track insert, a
// final chain. Media paths point at the golden sources from native/apps/cli/tests/fixtures.
const srcUrls = import.meta.glob('../test/goldens/sources/*.png', { query: '?url', import: 'default', eager: true }) as Record<string, string>;
test('comp fixture', async () => {
  const media: MediaItem[] = [0, 1, 2].map((i) => ({
    id: `src${i}`, name: `src${i}.png`, hash: `h${i}`, width: [900, 1200, 1000][i], height: [1125, 900, 1000][i], origin: 'file' as const,
    path: `/goldens/sources/src${i}.png`,
  }));
  let p: Project = newProject([media[0]]);
  const step = (name: string, args: Record<string, unknown>) => {
    const r = runCommand(p, name, args);
    p = r.project;
    return r.result as string;
  };
  const main = p.mainComp;
  for (const m of media.slice(1)) step('media.add', { item: m });
  step('comp.set', { comp: main, longSide: 384, background: 'black', seed: 77 });
  const bottom = p.comps[0].tracks[0].id, firstClip = p.comps[0].tracks[0].clips[0].id;
  step('base.set', { clip: firstClip, key: 'mode', value: 'single' });
  const mid = step('track.add', { comp: main, name: 'Mid' });
  const midClip = step('clip.add', { track: mid, start: 0, length: 1, sources: [{ media: 'src1' }, { below: true }] });
  step('base.set', { clip: midClip, key: 'mode', value: 'blocks' });
  step('effect.add', { target: midClip, type: 'mirror', params: { mode: 'quad' } });
  step('track.set', { track: mid, blend: 'screen', opacity: 0.8 });
  step('effect.add', { target: `track:${mid}`, type: 'rgb', params: { rx: 20 } });
  const top = step('track.add', { comp: main, name: 'Top' });
  const topClip = step('clip.add', { track: top, start: 0, length: 1, sources: [{ media: 'src2' }] });
  step('base.set', { clip: topClip, key: 'scale', value: 0.5 });
  step('base.set', { clip: topClip, key: 'turn', value: 15 });
  step('effect.add', { target: topClip, type: 'cutout', params: {} });
  step('track.set', { track: top, blend: 'difference', opacity: 0.9 });
  step('effect.add', { target: `final:${main}`, type: 'noise', params: { grain: 0.2 } });
  void bottom;
  const frames = Object.fromEntries(await Promise.all(media.map(async (m, i) => [m.id, await loadPng(srcUrls[`../test/goldens/sources/src${i}.png`])] as const)));
  const provider = { image: async (m: MediaItem) => frames[m.id], video: () => undefined };
  const { frame } = await renderComp(p, main, 0, offscreenRaster, provider);
  // The CLI flattens onto the comp's background (black) as an export does.
  const d = frame.data;
  for (let i = 0; i < d.length; i += 4) { const a = d[i + 3] / 255; d[i] = d[i] * a; d[i + 1] = d[i + 1] * a; d[i + 2] = d[i + 2] * a; d[i + 3] = 255; }
  const OUTC = '../../native/apps/cli/tests/fixtures';
  await commands.writeFile(`${OUTC}/comp.mosh`, JSON.stringify(toFile(p, (a) => '../../../../../packages/engine/test' + a), null, 1));
  const c = new OffscreenCanvas(frame.width, frame.height);
  c.getContext('2d')!.putImageData(new ImageData(new Uint8ClampedArray(frame.data), frame.width, frame.height), 0, 0);
  const blob = await c.convertToBlob({ type: 'image/png' });
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  await commands.writeFile(`${OUTC}/comp.expected.png`, btoa(s), 'base64');
});