import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import {
  applyRecipe, compDependsOn, defaultLfo, defaultStill, framesNeeded, makeFrame, makeInstance, renderComp, renderStill,
  type Clip, type Comp, type Frame, type MediaItem, type SourceProvider, type Timeline, type Track,
} from '../src';

function img(W: number, H: number, seed: number): Frame {
  const data = new Uint8ClampedArray(W * H * 4);
  for (let i = 0; i < W * H; i++) data.set([(i * seed) % 255, (i * 3 + seed * 40) % 255, (i % W) * 3, 255], i * 4);
  return { width: W, height: H, data };
}
const IMG: Record<string, Frame> = { a: img(120, 80, 7), b: img(80, 120, 11) };
const media = (id: string): MediaItem => ({ id, name: id, hash: id, width: IMG[id].width, height: IMG[id].height, origin: 'file' });
const VID: MediaItem = { id: 'v', name: 'v', hash: 'v', width: 160, height: 90, origin: 'file', video: { fps: 10, duration: 2, frames: 20, hasAudio: false } };

const still = applyRecipe(defaultStill(), 'Classic mosh');
const clip = (id: string, start: number, length: number, sources: Clip['sources'], chain = still.clip.chain): Clip =>
  ({ id, kind: 'mosh', start, length, sources, base: still.clip.base, chain });
const track = (id: string, clips: Clip[], over: Partial<Track> = {}): Track =>
  ({ id, name: id, blend: 'normal', opacity: 1, mute: false, solo: false, clips, ...over });
const comp = (id: string, tracks: Track[], over: Partial<Comp> = {}): Comp => ({
  id, name: id, fps: 10, frames: 20, longSide: 128, aspect: 'first image', background: 'transparent', seed: 4417, tracks, finalChain: [], audio: [], automation: [], ...over,
});
const timeline = (comps: Comp[]): Timeline => ({ media: [media('a'), media('b'), VID], comps, tempo: { bpm: 120, offset: 0, beatsPerBar: 4 }, markers: [], patterns: {} });

const provider = (videoFrames: Record<string, Frame> = {}): SourceProvider => ({
  image: async (m) => IMG[m.id],
  video: (key) => videoFrames[key],
});
const render = (t: Timeline, id: string, frame: number, p = provider()) => renderComp(t, id, frame, offscreenRaster, p).then((r) => r.frame);
const mean = (f: Frame) => f.data.reduce((s, v) => s + v, 0) / f.data.length;

describe('timeline', () => {
  test('a one-clip comp renders exactly like the still it came from', async () => {
    const t = timeline([comp('c', [track('t', [clip('k', 0, 20, [{ media: 'a' }, { media: 'b' }])])])]);
    const s = { ...still, longSide: 128 };
    const ref = await renderStill(s, [IMG.a, IMG.b], offscreenRaster, 128, 0);
    expect((await render(t, 'c', 0)).data).toEqual(ref.frame.data);
  });

  test('clips are live only within their range; empty frames are transparent', async () => {
    const t = timeline([comp('c', [track('t', [clip('k', 5, 5, [{ media: 'a' }], [])])])]);
    expect(mean(await render(t, 'c', 2))).toBe(0);
    expect(mean(await render(t, 'c', 6))).toBeGreaterThan(0);
    expect(mean(await render(t, 'c', 10))).toBe(0);
  });

  test('seed modes count from the clip start, so moving a clip keeps its look', async () => {
    const chain = [{ ...still.clip.chain.at(-1)!, seedMode: { kind: 'everyFrame' as const } }];
    const at = (start: number) => timeline([comp('c', [track('t', [clip('k', start, 10, [{ media: 'a' }], chain)])])]);
    expect((await render(at(0), 'c', 3)).data).toEqual((await render(at(7), 'c', 10)).data);
  });

  test('mute, solo, opacity and blend', async () => {
    const top = track('top', [clip('k1', 0, 20, [{ media: 'a' }], [])]);
    const bottom = track('bottom', [clip('k2', 0, 20, [{ media: 'b' }], [])]);
    const base = await render(timeline([comp('c', [top, bottom])]), 'c', 0);
    const onlyTop = await render(timeline([comp('c', [top])]), 'c', 0);
    expect(base.data).toEqual(onlyTop.data); // opaque normal top track covers the bottom
    const muted = await render(timeline([comp('c', [{ ...top, mute: true }, bottom])]), 'c', 0);
    const onlyBottom = await render(timeline([comp('c', [bottom], { aspect: '120:80' })]), 'c', 0);
    expect(muted.data).toEqual(onlyBottom.data);
    const soloed = await render(timeline([comp('c', [top, { ...bottom, solo: true }])]), 'c', 0);
    expect(soloed.data).toEqual(onlyBottom.data);
    const half = await render(timeline([comp('c', [{ ...top, opacity: 0.5 }, bottom])]), 'c', 0);
    expect(half.data).not.toEqual(base.data);
    expect(half.data).not.toEqual(onlyBottom.data);
    const diff = await render(timeline([comp('c', [{ ...top, blend: 'difference' }, bottom])]), 'c', 0);
    expect(diff.data).not.toEqual(base.data);
  });

  test('video sources are requested by key and nested comps recurse', async () => {
    const inner = comp('inner', [track('t', [clip('k', 0, 20, [{ media: 'v', in: 0.5 }], [])])], { aspect: '16:9' });
    const outer = comp('outer', [track('t', [clip('k2', 2, 10, [{ comp: 'inner', in: 3 }], [])])], { aspect: '1:1' });
    const t = timeline([inner, outer]);
    const needs = framesNeeded(t, 'outer', 4);
    expect(needs).toHaveLength(1);
    // in-point 0.5 s at 10 fps = frame 5; nested in-point 3 + clip-local 2 = inner frame 5; 5 + 5 = 10.
    expect(needs[0]).toMatchObject({ index: 10, fps: 10 });
    const frames = Object.fromEntries(needs.map((n) => [n.key, makeFrame(n.width, n.height, new Uint8ClampedArray(n.width * n.height * 4).fill(200))]));
    const out = await render(t, 'outer', 4, provider(frames));
    expect([out.width, out.height]).toEqual([128, 128]);
    expect(mean(out)).toBeGreaterThan(100);
    await expect(render(t, 'outer', 4)).rejects.toThrow(/not supplied/);
  });

  test('a media clip is its one source fitted, then its chain', async () => {
    const media: Clip = { ...clip('m', 0, 20, [{ media: 'a' }, { media: 'b' }], still.clip.chain.slice(-2)), kind: 'media' };
    const t = timeline([comp('c', [track('t', [media])], { aspect: '1:1' })]);
    const single = { ...still, longSide: 128, aspect: '128:128', clip: { base: { ...still.clip.base, mode: 'single' as const, a: 0 }, chain: media.chain } };
    const ref = await renderStill(single, [IMG.a], offscreenRaster, 128, 0);
    expect((await render(t, 'c', 0)).data).toEqual(ref.frame.data);
  });

  test('a mosh clip can take the tracks below as a source (an adjustment layer that moshes)', async () => {
    const bottom = track('bottom', [clip('k1', 0, 20, [{ media: 'a' }], [])]);
    const passthrough = track('adj', [clip('k2', 0, 20, [{ below: true }], [])]);
    const base = await render(timeline([comp('c', [bottom])]), 'c', 0);
    // A plain "below" source with an empty chain reproduces what's underneath.
    expect((await render(timeline([comp('c', [passthrough, bottom])]), 'c', 0)).data).toEqual(base.data);
    // With effects, it changes it; outside its range the tracks below show untouched.
    const adj = track('adj', [clip('k3', 5, 5, [{ below: true }], still.clip.chain.slice(-2))]);
    const t = timeline([comp('c', [adj, bottom])]);
    expect((await render(t, 'c', 6)).data).not.toEqual(base.data);
    expect((await render(t, 'c', 2)).data).toEqual(base.data);
  });

  test('cycle detection', () => {
    const a = comp('a', [track('t', [clip('k', 0, 1, [{ comp: 'b' }])])]);
    const b = comp('b', [track('t', [clip('k', 0, 1, [{ media: 'a' }])])]);
    const t = timeline([a, b]);
    expect(compDependsOn(t, 'b', 'a')).toBe(false);
    expect(compDependsOn(t, 'a', 'b')).toBe(true);
    expect(compDependsOn(t, 'b', 'b')).toBe(true);
  });
});

describe('motion and temporal effects', () => {
  // A still that moves: Transform with a saw LFO on Move X across the clip.
  const moving = (extra: string[], frames = 20) => {
    const tf = makeInstance('transform');
    tf.anim = { x: { ...defaultLfo(), shape: 'saw', min: 0.5, max: 0.75 } };
    const chain = [tf, ...extra.map((type) => makeInstance(type, type === 'feedback' ? { frames: 4 } : type === 'bleed' ? { frames: 4, block: 8, search: 8 } : {}))];
    return timeline([comp('c', [track('t', [{ ...clip('k', 0, frames, [{ media: 'a' }]), kind: 'media', chain }])])]);
  };
  const diff = (a: Frame, b: Frame) => a.data.reduce((s, v, i) => s + Math.abs(v - b.data[i]), 0) / a.data.length;

  test('an animated transform moves a still', async () => {
    const t = moving([]);
    expect(diff(await render(t, 'c', 0), await render(t, 'c', 10))).toBeGreaterThan(5);
  });

  test('wave ripples with its phase', async () => {
    const w = makeInstance('wave', { amount: 20, size: 40 });
    const t = (phase: number) => timeline([comp('c', [track('t', [{ ...clip('k', 0, 20, [{ media: 'a' }]), kind: 'media', chain: [{ ...w, params: { ...w.params, phase } }] }])])]);
    expect(diff(await render(t(0), 'c', 0), await render(t(0.25), 'c', 0))).toBeGreaterThan(5);
  });

  for (const type of ['feedback', 'bleed'])
    test(`${type} reads earlier frames, deterministically`, async () => {
      const t = moving([type]), plain = moving([]);
      const a = await render(t, 'c', 8);
      expect((await render(t, 'c', 8)).data).toEqual(a.data);
      // On the first frame there's no history: the effect passes the frame through (bleed) or leaves it as is.
      expect(diff(await render(t, 'c', 0), await render(plain, 'c', 0))).toBeLessThan(1);
      expect(diff(a, await render(plain, 'c', 8))).toBeGreaterThan(2);
    });

  test('temporal clips need their earlier video frames', () => {
    const fb = makeInstance('feedback', { frames: 3 });
    const t = timeline([comp('c', [track('t', [{ ...clip('k', 0, 20, [{ media: 'v' }]), kind: 'media', chain: [fb] }])])], );
    expect(framesNeeded(t, 'c', 10).map((n) => n.index).sort((a, b) => a - b)).toEqual([7, 8, 9, 10]);
    expect(framesNeeded(t, 'c', 1).map((n) => n.index).sort((a, b) => a - b)).toEqual([0, 1]);
  });
});

describe('resample trigger', () => {
  test('feeds the clip back in at each hit, deterministically', async () => {
    const tf = makeInstance('transform');
    tf.anim = { x: { ...defaultLfo(), shape: 'saw' } };
    const base = comp('c', [track('t', [{ ...clip('k', 0, 20, [{ media: 'a' }]), chain: [tf] }])]);
    const t = (triggers: Comp['triggers']) => timeline([{ ...base, triggers }]);
    const res = t([{ id: 'r', on: true, source: 'beat', every: 1, chance: 1, action: 'resample', clip: 'k' }]);
    const a = await render(res, 'c', 12);
    expect((await render(res, 'c', 12)).data).toEqual(a.data);
    expect(a.data).not.toEqual((await render(t([]), 'c', 12)).data);
  });
});
