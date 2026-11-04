import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import {
  applyAutomation, applyRecipe, asStack, compDependsOn, compEffects, defaultGraph, isPlainLink, linkedGraph, defaultLfo, defaultStill, wouldLoop, framesNeeded, makeFrame, makeInstance, renderComp, renderStill, sourceLocal, StageCache, trace, videoFrameIndex,
  type Clip, type Comp, type Frame, type Graph, type Pattern, type MediaItem, type SourceProvider, type Timeline, type Track,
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
const diff = (a: Frame, b: Frame) => a.data.reduce((s, v, i) => s + Math.abs(v - b.data[i]), 0) / a.data.length;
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
    const opts: Record<string, Record<string, unknown>> = {
      feedback: { frames: 4 }, bleed: { frames: 4, block: 8, search: 8 }, stutter: { length: 4, chance: 1, mode: 'hold' },
      slitscan: { frames: 6 }, flowsort: { block: 8, thr: 0, lo: 0, hi: 255 }, vectors: { block: 8, scale: 4, bg: 'black' },
    };
    const chain = [tf, ...extra.map((type) => makeInstance(type, opts[type] ?? {}))];
    return timeline([comp('c', [track('t', [{ ...clip('k', 0, frames, [{ media: 'a' }]), kind: 'media', chain }])])]);
  };

  test('an animated transform moves a still', async () => {
    const t = moving([]);
    expect(diff(await render(t, 'c', 0), await render(t, 'c', 10))).toBeGreaterThan(5);
  });

  test('wave ripples with its phase', async () => {
    const w = makeInstance('wave', { amount: 20, size: 40 });
    const t = (phase: number) => timeline([comp('c', [track('t', [{ ...clip('k', 0, 20, [{ media: 'a' }]), kind: 'media', chain: [{ ...w, params: { ...w.params, phase } }] }])])]);
    expect(diff(await render(t(0), 'c', 0), await render(t(0.25), 'c', 0))).toBeGreaterThan(5);
  });

  for (const type of ['feedback', 'bleed', 'stutter', 'slitscan', 'flowsort', 'vectors'])
    test(`${type} reads earlier frames, deterministically`, async () => {
      const t = moving([type]), plain = moving([]);
      // Frame 9: inside a stutter window (8–11), so it holds frame 8.
      const a = await render(t, 'c', 9);
      expect((await render(t, 'c', 9)).data).toEqual(a.data);
      // On the first frame there's no history: the effect passes the frame through (vectors draws on black).
      if (type !== 'vectors') expect(diff(await render(t, 'c', 0), await render(plain, 'c', 0))).toBeLessThan(1);
      expect(diff(a, await render(plain, 'c', 9))).toBeGreaterThan(2);
    });

  test('tracker trails: nothing extra on the first frame, trails later, the same every time', async () => {
    const t = (trail: number) => {
      const tf = makeInstance('transform');
      tf.anim = { x: { ...defaultLfo(), shape: 'saw' } };
      const tr = makeInstance('tracker', { mode: 'blobs', from: 'bright', thr: 120, trail, gate: 200, labels: false });
      return timeline([comp('c', [track('t', [{ ...clip('k', 0, 20, [{ media: 'a' }]), kind: 'media', chain: [tf, tr] }])])]);
    };
    expect(diff(await render(t(6), 'c', 0), await render(t(0), 'c', 0))).toBeLessThan(0.01);
    const a = await render(t(6), 'c', 9);
    expect((await render(t(6), 'c', 9)).data).toEqual(a.data);
    expect(diff(a, await render(t(0), 'c', 9))).toBeGreaterThan(0.05);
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

describe('node graphs', () => {
  let n = 0;
  const ids = () => `n${n++}`;
  const asGraph = (k: Clip): Clip => ({ ...k, graph: defaultGraph(k.sources, k.base, k.chain, ids), sources: [], chain: [] });
  const one = (k: Clip, over: Partial<Comp> = {}) => timeline([comp('c', [track('t', [k])], over)]);

  test('the default graph renders exactly like the clip it came from', async () => {
    const k = clip('k', 0, 20, [{ media: 'a' }, { media: 'b' }]);
    expect((await render(one(asGraph(k)), 'c', 3)).data).toEqual((await render(one(k), 'c', 3)).data);
    expect(asStack(asGraph(k).graph!)).toMatchObject({ sources: k.sources, chain: k.chain });
  });

  test('a linked graph (the clip keeps its data) renders exactly like the clip, media or mosh', async () => {
    for (const k of [clip('k', 0, 20, [{ media: 'a' }, { media: 'b' }]), { ...clip('m', 0, 20, [{ media: 'b' }]), kind: 'media' as const }]) {
      const g = { ...k, graph: linkedGraph(ids) };
      expect((await render(one(g), 'c', 3)).data).toEqual((await render(one(k), 'c', 3)).data);
      expect(isPlainLink(g.graph)).toBe(true);
    }
  });

  test('blend, key and delay nodes', async () => {
    const tf = makeInstance('transform');
    tf.anim = { x: { ...defaultLfo(), shape: 'saw' } };
    const g: Graph = {
      nodes: [
        { id: 'a', kind: 'source', x: 0, y: 0, source: { media: 'a' } },
        { id: 'b', kind: 'source', x: 0, y: 0, source: { media: 'b' } },
        { id: 's', kind: 'stack', x: 0, y: 0, chain: [tf] },
        { id: 'd', kind: 'delay', x: 0, y: 0, frames: 4 },
        { id: 'm', kind: 'blend', x: 0, y: 0, blend: 'difference', opacity: 1 },
        { id: 'k', kind: 'key', x: 0, y: 0, key: 'luma' },
        { id: 'o', kind: 'output', x: 0, y: 0 },
      ],
      edges: [
        { from: 'a', to: 's', port: 0 }, { from: 's', to: 'd', port: 0 },
        { from: 's', to: 'm', port: 0 }, { from: 'd', to: 'm', port: 1 },
        { from: 'm', to: 'k', port: 0 }, { from: 'b', to: 'k', port: 1 }, { from: 'k', to: 'o', port: 0 },
      ],
    };
    const t = one({ ...clip('k', 0, 20, []), chain: [], graph: g });
    const f8 = await render(t, 'c', 8);
    expect((await render(t, 'c', 8)).data).toEqual(f8.data);
    // Without the delay the difference blend is black where both inputs match: the delay makes them differ.
    const g0 = { ...g, nodes: g.nodes.map((x) => (x.id === 'd' ? { ...x, frames: 0 } : x)) };
    expect(mean(f8)).toBeGreaterThan(mean(await render(one({ ...clip('k', 0, 20, []), chain: [], graph: g0 }), 'c', 8)) + 2);
    expect(wouldLoop(g, 'k', 's')).toBe(true);
    expect(wouldLoop(g, 'b', 's')).toBe(false);
  });

  test('automation reaches effects and base mixes inside graphs; graphs ask for history video', () => {
    const fx = makeInstance('rgb'), fb = makeInstance('feedback', { frames: 3 });
    const g = defaultGraph([{ media: 'v' }], still.clip.base, [fx, fb], ids);
    const mix = g.nodes.find((x) => x.kind === 'mix')!;
    const c = comp('c', [track('t', [{ ...clip('k', 0, 20, []), chain: [], graph: g }])], {
      automation: [{ id: 'a', name: 'a', mute: false, clips: [
        { id: 'x', start: 0, length: 20, target: { effect: fx.id, param: 'rx' }, kind: 'curve', pattern: 'p' },
        { id: 'y', start: 0, length: 20, target: { base: mix.id, param: 'count' }, kind: 'curve', pattern: 'p' },
      ] }],
    });
    const flat: Pattern = { id: 'p', length: 10, points: [{ t: 0, v: 1, shape: 'linear', tension: 0 }] };
    const out = applyAutomation(c, 5, { p: flat }, { bpm: 120, offset: 0, beatsPerBar: 4 });
    const g2 = out.tracks[0].clips[0].graph!;
    expect(g2.nodes.find((x) => x.kind === 'stack')!.chain![0].params.rx).toBe(120);
    expect(g2.nodes.find((x) => x.kind === 'mix')!.base!.count).toBeGreaterThan(1);
    expect(framesNeeded(timeline([c]), 'c', 10).map((v) => v.index).sort((a, b) => a - b)).toEqual([7, 8, 9, 10]);
  });
});

describe('clip time: speed, reverse, end behaviour', () => {
  test('sourceLocal maps clip frames to source frames', () => {
    // 10 source frames. Hold: stops at 9. Loop: wraps. Ping-pong: 0..9..1..0.
    expect([0, 5, 9, 12, 30].map((f) => sourceLocal(undefined, f, 10))).toEqual([0, 5, 9, 9, 9]);
    expect([0, 9, 10, 12, 25].map((f) => sourceLocal({ end: 'loop' }, f, 10))).toEqual([0, 9, 0, 2, 5]);
    expect([0, 9, 10, 12, 18, 19].map((f) => sourceLocal({ end: 'ping-pong' }, f, 10))).toEqual([0, 9, 8, 6, 0, 1]);
    // Speed 2 skips, 0.5 repeats (frame-exact); reverse counts down from the end.
    expect([0, 1, 2, 3].map((f) => sourceLocal({ speed: 2 }, f, 10))).toEqual([0, 2, 4, 6]);
    expect([0, 1, 2, 3].map((f) => sourceLocal({ speed: 0.5 }, f, 10))).toEqual([0, 1, 1, 2]);
    expect([0, 1, 9, 12].map((f) => sourceLocal({ reverse: true }, f, 10))).toEqual([9, 8, 0, 0]);
    expect([0, 1, 9, 12].map((f) => sourceLocal({ reverse: true, end: 'loop' }, f, 10))).toEqual([9, 8, 0, 7]);
  });

  test('a looping, double-speed video clip asks for the frames it plays', () => {
    const k = { ...clip('kv', 0, 40, [{ media: 'v' }], []), speed: 2, end: 'loop' as const };
    const t = timeline([comp('c', [track('t', [k])])]);
    // VID has 20 frames at the comp's 10 fps: frame 25 of the clip plays source frame (25 × 2) mod 20 = 10.
    expect(framesNeeded(t, 'c', 25).map((n) => n.index)).toEqual([10]);
    expect(videoFrameIndex(VID, 0, 25, 10, k)).toBe(10);
    expect(videoFrameIndex(VID, 0.5, 3, 10, { reverse: true })).toBe(5 + 14 - 3);
  });
});

describe('transitions on edit points', () => {
  const pair = (tr: Clip['transition'], aSources: Clip['sources'] = [{ media: 'a' }]) =>
    timeline([comp('c', [track('t', [{ ...clip('k1', 0, 10, aSources, []), transition: tr }, clip('k2', 10, 10, [{ media: 'b' }], [])])], { frames: 30 })]);

  test('a dissolve mixes the outgoing clip (played on) into the incoming one, then the incoming clip plays clean', async () => {
    const plain = pair(undefined), t = pair({ type: 'dissolve', length: 4 });
    const a = await render(plain, 'c', 9), b = await render(plain, 'c', 12);
    // Before the cut nothing changes; half-way the picture is the mean of the two; after the transition it's the next clip.
    expect((await render(t, 'c', 9)).data).toEqual(a.data);
    const mid = await render(t, 'c', 11);
    for (let i = 0; i < 64; i += 4) expect(Math.abs(mid.data[i] - (a.data[i] + b.data[i]) / 2)).toBeLessThanOrEqual(1);
    expect((await render(t, 'c', 14)).data).toEqual(b.data);
    expect((await render(t, 'c', 13)).data).toEqual(b.data);
  });

  test('every type renders, deterministically, and differs from both clips in the middle', async () => {
    const plain = pair(undefined);
    const a = await render(plain, 'c', 9), b = await render(plain, 'c', 12);
    for (const type of ['dissolve', 'wipe', 'bleed', 'stutter', 'slitscan'] as const) {
      const t = pair({ type, length: 6 });
      const x = await render(t, 'c', 12), y = await render(t, 'c', 12);
      expect(x.data, type).toEqual(y.data);
      if (type === 'stutter') {
        // A stutter cut shows one clip or the other, and both within the transition.
        const seen = new Set<string>();
        for (let f = 10; f < 16; f++) {
          const d = diff(await render(t, 'c', f), a) === 0 ? 'a' : diff(await render(t, 'c', f), b) === 0 ? 'b' : '?';
          seen.add(d);
        }
        expect([...seen].sort()).toEqual(['a', 'b']);
        continue;
      }
      expect(diff(x, a), type).toBeGreaterThan(0.5);
      expect(diff(x, b), type).toBeGreaterThan(0.5);
      // The last transition frame hands over completely, apart from a slit-scan's frozen columns.
      if (type !== 'slitscan') expect(diff(await render(t, 'c', 15), b), type).toBe(0);
    }
  });

  test('wipes and slit-scans travel in the chosen direction', async () => {
    const plain = pair(undefined);
    const a = await render(plain, 'c', 9), b = await render(plain, 'c', 12);
    const at = (type: 'wipe' | 'slitscan', dir: 'right' | 'left' | 'down' | 'up', f = 12) => render(pair({ type, length: 6, dir }), 'c', f);
    for (const type of ['wipe', 'slitscan'] as const) {
      const right = await at(type, 'right'), left = await at(type, 'left'), down = await at(type, 'down'), up = await at(type, 'up');
      expect(diff(right, left), type).toBeGreaterThan(0.5);
      expect(diff(down, up), type).toBeGreaterThan(0.5);
      expect(diff(right, down), type).toBeGreaterThan(0.5);
      expect((await at(type, 'up')).data).toEqual(up.data);
      // Half-way through a left-to-right wipe the left edge is the new picture and the right edge the old.
      const W = right.width, H = right.height, px = (fr: Frame, x: number, y: number) => fr.data[(y * W + x) * 4];
      if (type === 'wipe') {
        expect(px(right, 1, H >> 1)).toBe(px(b, 1, H >> 1));
        expect(px(right, W - 2, H >> 1)).toBe(px(a, W - 2, H >> 1));
        expect(px(left, W - 2, H >> 1)).toBe(px(b, W - 2, H >> 1));
        expect(px(down, W >> 1, 1)).toBe(px(b, W >> 1, 1));
        expect(px(up, W >> 1, H - 2)).toBe(px(b, W >> 1, H - 2));
      }
    }
  });

  test('a transition with memory is the same cold as played in order', async () => {
    const t = pair({ type: 'bleed', length: 6 });
    const cold = await render(t, 'c', 13);
    const memo = new Map();
    let last: Frame | null = null;
    for (let f = 8; f <= 13; f++) last = (await renderComp(t, 'c', f, offscreenRaster, provider(), undefined, 0, { memo })).frame;
    expect(last!.data).toEqual(cold.data);
  });

  test('the outgoing clip asks for its video past its end, and a bleed for the frames back to the cut', () => {
    const t = pair({ type: 'dissolve', length: 4 }, [{ media: 'v' }]);
    expect(framesNeeded(t, 'c', 12).map((n) => n.index)).toEqual([12]);
    expect(framesNeeded(t, 'c', 15).map((n) => n.index)).toEqual([]);
    const m = pair({ type: 'bleed', length: 4 }, [{ media: 'v' }]);
    expect(framesNeeded(m, 'c', 12).map((n) => n.index).sort((x, y) => x - y)).toEqual([9, 10, 11, 12]);
    // A host playing in order needs one frame back only.
    expect(framesNeeded(m, 'c', 12, undefined, 1).map((n) => n.index).sort((x, y) => x - y)).toEqual([11, 12]);
  });

  test('no clip right after: nothing happens', async () => {
    const t = timeline([comp('c', [track('t', [{ ...clip('k1', 0, 10, [{ media: 'a' }], []), transition: { type: 'dissolve', length: 4 } }, clip('k2', 12, 10, [{ media: 'b' }], [])])], { frames: 30 })]);
    expect(mean(await render(t, 'c', 11))).toBe(0);
    expect((await render(t, 'c', 13)).data).toEqual((await render(t, 'c', 18)).data);
  });
});

describe('fit on media clips', () => {
  test('a media clip honours its fit params (position, scale) like a mosh clip', async () => {
    const mk = (base: Partial<Clip['base']>): Timeline =>
      timeline([comp('c', [track('t', [{ ...clip('k', 0, 10, [{ media: 'a' }], []), kind: 'media', base: { ...still.clip.base, ...base } }])])]);
    const plain = await render(mk({}), 'c', 0);
    const small = await render(mk({ scale: 0.5 }), 'c', 0);
    const moved = await render(mk({ px: 0.4 }), 'c', 0);
    expect(diff(plain, small)).toBeGreaterThan(1);
    expect(diff(plain, moved)).toBeGreaterThan(1);
    // Scaled to half, the corners are empty.
    expect(small.data[3]).toBe(0);
    expect(plain.data[3]).toBe(255);
  });
});

describe('track inserts', () => {
  test('a track chain runs on every clip of the track, before the blend; a temporal one reads earlier frames', async () => {
    const k1 = clip('k1', 0, 10, [{ media: 'a' }], []), k2 = clip('k2', 10, 10, [{ media: 'b' }], []);
    const plain = timeline([comp('c', [track('t', [k1, k2])])]);
    const crushed = timeline([comp('c', [track('t', [k1, k2], { chain: [makeInstance('crush', { block: 24, levels: 4 })] })])]);
    const a0 = await render(plain, 'c', 2), b0 = await render(crushed, 'c', 2);
    const a1 = await render(plain, 'c', 12), b1 = await render(crushed, 'c', 12);
    expect(diff(a0, b0)).toBeGreaterThan(1);
    expect(diff(a1, b1)).toBeGreaterThan(1);
    expect(mean(b1)).toBeGreaterThan(0);
    // An insert's history: Stutter at frame 5 reads the track's frames before it without throwing, and differs from plain.
    const stutter = timeline([comp('c', [track('t', [k1, k2], { chain: [makeInstance('feedback', { amount: 0.8 })] })])]);
    const s5 = await render(stutter, 'c', 5);
    expect(diff(s5, await render(plain, 'c', 5))).toBeGreaterThan(0.5);
    // The insert's effects are the comp's effects (automation and triggers find them).
    expect(compEffects(stutter.comps[0]).some((f) => f.type === 'feedback')).toBe(true);
    // Frames needed: the insert's history asks for earlier video frames too.
    const v = timeline([comp('c', [track('t', [clip('kv', 0, 20, [{ media: 'v' }], [])], { chain: [makeInstance('feedback', {})] })])]);
    expect(framesNeeded(v, 'c', 6).length).toBeGreaterThan(1);
  });

  test('an insert\'s stages are cached on the clip picture they start from: the same frame again does not re-run it', async () => {
    const crush = makeInstance('crush', { block: 24, levels: 4 });
    const t = timeline([comp('c', [track('t', [clip('k1', 0, 10, [{ media: 'a' }], [])], { chain: [crush] })])]);
    const p = { ...provider(), cache: new StageCache(64 * 1024 ** 2) };
    const first = await render(t, 'c', 2, p);
    trace.times = {};
    const again = await render(t, 'c', 2, p);
    const ran = crush.id in trace.times;
    trace.times = null;
    expect(ran).toBe(false);
    expect(again.data).toEqual(first.data);
    // A change to the insert's own step renders it again, with the same result as a cold render.
    const louder = timeline([comp('c', [track('t', [clip('k1', 0, 10, [{ media: 'a' }], [])], { chain: [{ ...crush, params: { ...crush.params, levels: 2 } }] })])]);
    expect((await render(louder, 'c', 2, p)).data).toEqual((await render(louder, 'c', 2)).data);
  });
});

describe('takes and freeze', () => {
  test('a clip take is its own seed: it renders as the comp would at that seed and leaves other clips alone', async () => {
    const with_ = (seed?: number, compSeed = 4417) =>
      timeline([comp('c', [track('t', [{ ...clip('k', 0, 20, [{ media: 'a' }]), seed }, clip('k2', 0, 20, [{ media: 'b' }])])], { seed: compSeed })]);
    const base = await render(with_(), 'c', 3), taken = await render(with_(99), 'c', 3);
    expect(taken.data).not.toEqual(base.data);
    // The clip on a take renders as it would with the comp at that seed (the comp seed means nothing to it).
    expect((await render(with_(99, 1), 'c', 3)).data).toEqual(taken.data);
    expect(taken.data).toEqual((await render(with_(undefined, 99), 'c', 3)).data);
  });

  test('a take trigger steps the clip through its takes, one per hit, worked out from the frame', () => {
    const k = { ...clip('k', 0, 20, [{ media: 'a' }]), takes: [11, 22, 33], seed: 22 };
    const triggers = [{ id: 'tr', on: true, source: 'beat' as const, every: 1, chance: 1, action: 'take' as const, clip: 'k' }];
    const t = timeline([comp('c', [track('t', [k])], { triggers })]);
    // 120 bpm at 10 fps: a hit every 5 frames; from take 22 the first hit steps to 33, then 11, 22, 33.
    const seedAt = (f: number) => applyAutomation(t.comps[0], f, {}, t.tempo, undefined, t.markers).tracks[0].clips[0].seed;
    expect([0, 4, 5, 10, 15].map(seedAt)).toEqual([33, 33, 11, 22, 33]);
    expect(seedAt(10)).toBe(seedAt(10));
  });

  test('a frozen track plays its video in place of its clips; a freeze render is the track alone', async () => {
    const top = (over: Partial<Track> = {}) => track('top', [clip('k', 0, 20, [{ media: 'a' }])], over);
    const bottom = track('bottom', [clip('k2', 0, 20, [{ media: 'b' }], [])]);
    const t = timeline([comp('c', [top({ frozen: { media: 'v', from: 2, to: 12 } }), bottom], { aspect: '16:9' })]);
    // Inside the span the frozen video's frame (local frame 3 at frame 5) is all the track asks for and shows.
    const need = framesNeeded(t, 'c', 5);
    expect(need.map((n) => [n.media.id, n.index])).toEqual([['v', 3]]);
    const v = img(need[0].width, need[0].height, 5);
    expect((await render(t, 'c', 5, provider({ [need[0].key]: v }))).data).toEqual(v.data);
    // Outside it the track is empty, so the bottom track shows through.
    expect(framesNeeded(t, 'c', 15)).toEqual([]);
    const bottomOnly = await render(timeline([comp('c', [bottom], { aspect: '16:9' })]), 'c', 15);
    expect((await render(t, 'c', 15)).data).toEqual(bottomOnly.data);
    // onlyTrack: the track's own picture, before its blend and opacity, with nothing above and no final chain.
    const mixed = timeline([comp('c', [top({ blend: 'difference', opacity: 0.5 }), bottom], { aspect: '16:9' })]);
    const alone = await render(timeline([comp('c', [top()], { aspect: '16:9' })]), 'c', 0);
    const only = (await renderComp(mixed, 'c', 0, offscreenRaster, provider(), undefined, 0, { onlyTrack: 'top' })).frame;
    expect(only.data).toEqual(alone.data);
    expect((await render(mixed, 'c', 0)).data).not.toEqual(alone.data);
  });
});

describe('sends and returns', () => {
  const chain = still.clip.chain;
  const src = (over: Partial<Track> = {}) => track('src', [clip('k', 0, 20, [{ media: 'a' }], [])], over);
  const ret = (over: Partial<Track> = {}) => ({ ...track('ret', [], over), return: true });

  test('a return shows what the tracks under it send, through its insert, and nothing when no one sends', async () => {
    // A return with an insert over a track sending all of itself: the same as that track with the chain on it, over itself.
    const sent = await render(timeline([comp('c', [ret({ chain }), src({ sends: { ret: 1 } })])]), 'c', 3);
    const same = await render(timeline([comp('c', [track('x', [clip('k', 0, 20, [{ media: 'a' }], [])], { chain }), src()])]), 'c', 3);
    expect(sent.data).toEqual(same.data);
    const alone = await render(timeline([comp('c', [src()])]), 'c', 3);
    expect(sent.data).not.toEqual(alone.data);
    // No send, or a send of nothing: the return draws nothing.
    expect((await render(timeline([comp('c', [ret({ chain }), src()])]), 'c', 3)).data).toEqual(alone.data);
    expect((await render(timeline([comp('c', [ret({ chain }), src({ sends: { ret: 0 } })])]), 'c', 3)).data).toEqual(alone.data);
  });

  test('a send level scales the picture; a return hears senders above it too, unless they mix from below', async () => {
    const full = await render(timeline([comp('c', [ret({ blend: 'difference' }), src({ sends: { ret: 1 } })])]), 'c', 3);
    const half = await render(timeline([comp('c', [ret({ blend: 'difference' }), src({ sends: { ret: 0.5 } })])]), 'c', 3);
    const alone = await render(timeline([comp('c', [src()])]), 'c', 3);
    // Full send in difference over itself cancels (black); half leaves half; nothing sent leaves the track.
    expect(mean(full) / mean(alone)).toBeLessThan(0.4);
    expect(diff(half, full)).toBeGreaterThan(1);
    expect(diff(half, alone)).toBeGreaterThan(1);
    // A return under its sender hears it (as a bus would): the sender at half opacity over the return's copy of
    // it differs from the sender alone at half opacity.
    const under = await render(timeline([comp('c', [src({ sends: { ret: 1 }, opacity: 0.5 }), ret()])]), 'c', 3);
    const aloneHalf = await render(timeline([comp('c', [src({ opacity: 0.5 })])]), 'c', 3);
    expect(diff(under, aloneHalf)).toBeGreaterThan(1);
    // Not a sender above it that mixes from below: its picture would need the return's. The send is ignored.
    const mixer = (sends?: Record<string, number>) => ({ ...src({ opacity: 0.5, ...(sends ? { sends } : {}) }), clips: [clip('k', 0, 20, [{ media: 'a' }, { below: true }], [])] });
    const ignored = await render(timeline([comp('c', [mixer({ ret: 1 }), ret()])]), 'c', 3);
    expect(ignored.data).toEqual((await render(timeline([comp('c', [mixer(), ret()])]), 'c', 3)).data);
  });
});

describe("Moshpit's own recipes", () => {
  const ours = ['Moving datamosh', 'Kaleido tunnel', 'Slit-scan drift', 'Stutter cut', 'VHS melt', 'Motion map'];
  for (const name of ours)
    test(`${name} renders and moves`, async () => {
      const r = applyRecipe(defaultStill(), name);
      expect(r.clip.chain.some((f) => f.anim)).toBe(true);
      const t = timeline([comp('c', [track('t', [{ ...clip('k', 0, 20, [{ media: 'a' }, { media: 'b' }]), base: r.clip.base, chain: r.clip.chain }])])]);
      const a = await render(t, 'c', 2), b = await render(t, 'c', 12);
      expect(diff(a, b)).toBeGreaterThan(1);
    });
});
