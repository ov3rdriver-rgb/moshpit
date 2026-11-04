import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import {
  animatorValue, applyAutomation, BASE_PARAMS, compAnimators, defaultLfo, drawGenerator, EFFECTS, followFeature, generatorAt, lfoValue, macroOf, makeSampler, targetDef, targetValue, triggerHits, type Marker, type Trigger, makeInstance, patternValue, renderComp, resolveParams, sourcePass,
  type AutoClip, type Comp, type FeatureSampler, type Frame, type Lfo, type MediaItem, type Pattern, type Timeline,
} from '../src';

const tempo = { bpm: 120, offset: 0, beatsPerBar: 4 };
const ramp: Pattern = { id: 'p', length: 10, points: [{ t: 0, v: 0, shape: 'linear', tension: 0 }, { t: 10, v: 1, shape: 'linear', tension: 0 }] };

function comp(chain = [makeInstance('rgb')], auto: AutoClip[] = []): Comp {
  return {
    id: 'c', name: 'c', fps: 10, frames: 40, longSide: 64, aspect: '1:1', background: 'transparent', seed: 1, finalChain: [], audio: [],
    tracks: [{ id: 't', name: 't', blend: 'normal', opacity: 1, mute: false, solo: false, clips: [{ id: 'k', kind: 'mosh', start: 0, length: 40, sources: [{ media: 'm' }], base: resolveParams(BASE_PARAMS), chain }] }],
    automation: [{ id: 'a', name: 'a', mute: false, clips: auto }],
  };
}

describe('curves', () => {
  test('linear, hold and curved segments', () => {
    expect(patternValue(ramp, 5)).toBeCloseTo(0.5);
    expect(patternValue(ramp, -3)).toBe(0);
    expect(patternValue(ramp, 99)).toBe(1);
    const hold = { ...ramp, points: [{ ...ramp.points[0], shape: 'hold' as const }, ramp.points[1]] };
    expect(patternValue(hold, 9)).toBe(0);
    const slowFast = { ...ramp, points: [{ ...ramp.points[0], shape: 'curve' as const, tension: 1 }, ramp.points[1]] };
    expect(patternValue(slowFast, 5)).toBeLessThan(0.2);
    const fastSlow = { ...ramp, points: [{ ...ramp.points[0], shape: 'curve' as const, tension: -1 }, ramp.points[1]] };
    expect(patternValue(fastSlow, 5)).toBeGreaterThan(0.8);
  });

  test('a curve clip sets a param across its range, looping and offset', () => {
    const fx = makeInstance('rgb');
    const clip: AutoClip = { id: 'x', start: 10, length: 20, target: { effect: fx.id, param: 'rx' }, kind: 'curve', pattern: 'p', loop: true };
    const c = comp([fx], [clip]);
    const at = (f: number) => applyAutomation(c, f, { p: ramp }, tempo).tracks[0].clips[0].chain[0].params.rx;
    expect(at(5)).toBe(fx.params.rx); // outside the clip: untouched
    expect(at(10)).toBe(-120);
    expect(at(15)).toBe(0);
    expect(at(25)).toBe(0); // looped: 15 frames in = 5 into the 10-frame pattern
    expect(applyAutomation(c, 5, { p: ramp }, tempo)).toBe(c); // nothing live: same object
  });

  test('enums step through options, bools switch at halfway, track opacity', () => {
    const fx = makeInstance('pixelsort');
    const c = comp([fx], [
      { id: 'e', start: 0, length: 40, target: { effect: fx.id, param: 'key' }, kind: 'curve', pattern: 'p' },
      { id: 'b', start: 0, length: 40, target: { effect: fx.id, param: 'rev' }, kind: 'curve', pattern: 'p' },
      { id: 'o', start: 0, length: 40, target: { track: 't', prop: 'opacity' }, kind: 'curve', pattern: 'p' },
    ]);
    const r = (f: number) => applyAutomation(c, f, { p: ramp }, tempo);
    expect([0, 3, 6, 9].map((f) => r(f).tracks[0].clips[0].chain[0].params.key)).toEqual(['brightness', 'hue', 'red', 'blue']);
    expect([r(4), r(6)].map((x) => x.tracks[0].clips[0].chain[0].params.rev)).toEqual([false, true]);
    expect(r(5).tracks[0].opacity).toBeCloseTo(0.5);
  });

  test('a macro turns the settings mapped to it over their ranges; a curve on the setting wins, a curve on the macro drives it, followers add', () => {
    const fx = makeInstance('rgb', { rx: 0, ry: 0 }), def = EFFECTS.rgb.params as Record<string, { min: number; max: number }>;
    const c = comp([fx]);
    c.macros = [{ id: 'm1', name: 'Glitch', value: 0.5, maps: [{ target: { effect: fx.id, param: 'rx' }, lo: 0, hi: 1 }, { target: { effect: fx.id, param: 'ry' }, lo: 0.5, hi: 0.75 }] }];
    expect(targetDef(c, { macro: 'm1' })).toMatchObject({ label: 'Glitch', min: 0, max: 1 });
    expect(targetValue(c, { macro: 'm1' })).toBe(0.5);
    expect(macroOf(c, { effect: fx.id, param: 'rx' })?.macro.id).toBe('m1');
    expect(macroOf(c, { effect: fx.id, param: 'bx' })).toBeNull();
    const at = (x: Comp, f = 0) => applyAutomation(x, f, { p: ramp }, tempo).tracks[0].clips[0].chain[0].params as Record<string, number>;
    // At 0.5: rx halfway across its range; ry at 0.5 + 0.25 × 0.5 of its range.
    const span = (k: string) => def[k].max - def[k].min;
    expect(at(c).rx).toBeCloseTo(def.rx.min + 0.5 * span('rx'), 0);
    expect(at(c).ry).toBeCloseTo(def.ry.min + 0.625 * span('ry'), 0);
    // A curve on the macro drives it: the ramp is 0 at frame 0 and 0.5 at frame 5.
    const driven = { ...c, automation: [{ id: 'a', name: 'a', mute: false, clips: [{ id: 'mc', start: 0, length: 40, target: { macro: 'm1' }, kind: 'curve' as const, pattern: 'p' }] }] };
    expect(applyAutomation(driven, 5, { p: ramp }, tempo).macros![0].value).toBeCloseTo(0.5);
    expect(at(driven, 0).rx).toBeCloseTo(def.rx.min, 0);
    expect(at(driven, 5).rx).toBeCloseTo(def.rx.min + 0.5 * span('rx'), 0);
    // A curve on the setting itself wins over the macro.
    const own = { ...c, automation: [{ id: 'a', name: 'a', mute: false, clips: [{ id: 'oc', start: 0, length: 40, target: { effect: fx.id, param: 'rx' }, kind: 'curve' as const, pattern: 'p' }] }] };
    expect(at(own, 0).rx).toBeCloseTo(def.rx.min, 0);
    // Nothing mapped and nothing else live: the same comp comes back.
    const empty = { ...c, macros: [{ id: 'm1', name: 'Glitch', value: 0.5, maps: [] }] };
    expect(applyAutomation(empty, 0, {}, tempo)).toBe(empty);
  });

  test('a send to a return is a target of its own: it reads the send level and writes it back', () => {
    const c = comp([], [{ id: 's', start: 0, length: 40, target: { track: 't', prop: 'send', to: 'ret' }, kind: 'curve', pattern: 'p' }]);
    c.tracks.unshift({ id: 'ret', name: 'Return A', blend: 'normal', opacity: 1, mute: false, solo: false, clips: [], return: true });
    expect(targetDef(c, { track: 't', prop: 'send', to: 'ret' })).toMatchObject({ label: 'Send to Return A', default: 0 });
    expect(targetDef(c, { track: 't', prop: 'send', to: 'nope' })).toBeNull();
    expect(targetValue(c, { track: 't', prop: 'send', to: 'ret' })).toBe(0);
    c.tracks[1].sends = { ret: 0.25 };
    expect(targetValue(c, { track: 't', prop: 'send', to: 'ret' })).toBe(0.25);
    const r = (f: number) => applyAutomation(c, f, { p: ramp }, tempo);
    expect(r(5).tracks[1].sends?.ret).toBeCloseTo(0.5);
    expect(r(0).tracks[1].sends?.ret).toBe(0);
    expect(r(5).tracks[1].opacity).toBe(1);
  });
});

describe('audio-driven automation and musical seeds', () => {
  // A beat every 0.5 s: the feature is 1 for 50 ms on each beat.
  const sampler: FeatureSampler = {
    sample: (_t, _f, s) => ((s + 1e-9) % 0.5 < 0.05 ? 1 : 0),
    onsetCount: (_t, s) => Math.floor(s / 0.5 + 1e-9) + 1,
  };

  test('the follower rises on hits and falls with the release', () => {
    const d = { track: 'a', feature: 'level' as const, amount: 1, attack: 5, release: 200, invert: false };
    const onBeat = followFeature(sampler, d, 1.04), after = followFeature(sampler, d, 1.3), before = followFeature(sampler, d, 1.49);
    expect(onBeat).toBeGreaterThan(0.8);
    expect(after).toBeLessThan(onBeat);
    expect(before).toBeLessThan(after);
    expect(followFeature(sampler, { ...d, invert: true }, 1.04)).toBeCloseTo(1 - onBeat);
  });

  test('audio clips add to the curve (or the static value) and clamp', () => {
    const fx = makeInstance('noise', { grain: 0.2 });
    const drive = { track: 'a', feature: 'onsets' as const, amount: 0.5, attack: 1, release: 100, invert: false };
    const c = comp([fx], [{ id: 'au', start: 0, length: 40, target: { effect: fx.id, param: 'grain' }, kind: 'audio', audio: drive }]);
    const grain = (f: number, x = c) => applyAutomation(x, f, {}, tempo, sampler).tracks[0].clips[0].chain[0].params.grain as number;
    expect(grain(10)).toBeGreaterThan(0.6); // on a beat (1.0 s): 0.2 + ~0.5
    expect(grain(13)).toBeLessThan(0.3);
    const big = comp([fx], [{ id: 'au', start: 0, length: 40, target: { effect: fx.id, param: 'grain' }, kind: 'audio', audio: { ...drive, amount: 5 } }]);
    expect(grain(10, big)).toBe(1); // clamped
  });

  test('every beat, every bar and onset seed modes resolve to indices', () => {
    const fx = { ...makeInstance('noise'), seedMode: { kind: 'everyBeat' as const } };
    const bar = { ...makeInstance('rgb'), seedMode: { kind: 'everyBar' as const } };
    const ons = { ...makeInstance('crush'), seedMode: { kind: 'onset' as const, track: 'a' } };
    const c = comp([fx, bar, ons]);
    const idx = (f: number) => applyAutomation(c, f, {}, tempo, sampler).tracks[0].clips[0].chain.map((x) => (x.seedMode as { i: number }).i);
    // 120 BPM: a beat every 5 frames at 10 fps, a bar every 20. The sampler's first onset is at 0 s.
    expect(idx(0)).toEqual([1, 1, 2]);
    expect(idx(4)).toEqual([1, 1, 2]);
    expect(idx(5)).toEqual([2, 1, 3]);
    expect(idx(20)).toEqual([5, 2, 6]);
  });

  test('the per-loop seed mode counts the passes of a looping or ping-ponging source; holds and stills stay on pass 0', () => {
    const fx = { ...makeInstance('noise'), seedMode: { kind: 'everyLoop' as const } };
    const c = comp([fx]);
    const clip = c.tracks[0].clips[0];
    clip.start = 4;
    // A 1 s video at 10 fps: 10 frames from in 0; from in 0.3 s, 7 frames.
    const lib = { media: [{ id: 'm', name: 'm', hash: 'm', width: 64, height: 64, origin: 'file' as const, video: { fps: 10, duration: 1, frames: 10, hasAudio: false } }], comps: [c] };
    const idx = (f: number, x = c) => (applyAutomation(x, f, {}, tempo, undefined, [], lib).tracks[0].clips[0].chain[0].seedMode as { i: number }).i;
    expect([4, 13, 14, 23, 24].map((f) => idx(f))).toEqual([0, 0, 0, 0, 0]); // hold: one pass
    clip.end = 'loop';
    expect([4, 13, 14, 23, 24, 34].map((f) => idx(f))).toEqual([0, 0, 1, 1, 2, 3]);
    clip.speed = 2;
    expect([4, 8, 9, 14].map((f) => idx(f))).toEqual([0, 0, 1, 2]);
    delete clip.speed;
    clip.end = 'ping-pong';
    expect([4, 21, 22, 40].map((f) => idx(f))).toEqual([0, 0, 1, 2]); // period 2n-2 = 18
    clip.end = 'loop';
    clip.sources = [{ media: 'm', in: 0.3 }];
    expect([4, 10, 11].map((f) => idx(f))).toEqual([0, 0, 1]);
    expect(sourcePass(c, clip, 25, lib)).toBe(3);
    // A still source never repeats; a nested comp loops by its length (from its in-point).
    clip.sources = [{ media: 's' }];
    expect(idx(40)).toBe(0);
    clip.sources = [{ comp: 'c2', in: 2 }];
    expect(sourcePass(c, clip, 4 + 5, { comps: [{ ...c, id: 'c2', frames: 6 }] })).toBe(1);
    // Off a clip (an insert) there is no loop: pass 0.
    const insert = { ...makeInstance('rgb'), seedMode: { kind: 'everyLoop' as const } };
    c.tracks[0].chain = [insert];
    expect((applyAutomation(c, 30, {}, tempo, undefined, [], lib).tracks[0].chain![0].seedMode as { i: number }).i).toBe(0);
  });

  test('renderComp applies automation: the picture changes along a curve', async () => {
    const img: Frame = { width: 64, height: 64, data: new Uint8ClampedArray(64 * 64 * 4).map((_, i) => (i % 4 === 3 ? 255 : (i * 7) % 255)) };
    const fx = makeInstance('rgb');
    const c = comp([fx], [{ id: 'x', start: 0, length: 40, target: { effect: fx.id, param: 'rx' }, kind: 'curve', pattern: 'p' }]);
    const t: Timeline = { media: [{ id: 'm', name: 'm', hash: 'm', width: 64, height: 64, origin: 'file' }], comps: [c], tempo, markers: [], patterns: { p: ramp } };
    const r = (f: number) => renderComp(t, 'c', f, offscreenRaster, { image: async () => img, video: () => undefined }).then((o) => o.frame.data);
    expect(await r(0)).not.toEqual(await r(9));
    expect(await r(9)).toEqual(await r(9));
  });
});

describe('animated generators', () => {
  const gen = (anim?: Record<string, Lfo>): MediaItem => ({
    id: 'g', name: 'g', hash: 'g0', width: 64, height: 64, origin: 'generator', generator: { type: 'gradient', params: { angle: 0 }, ...(anim ? { anim } : {}) },
  });
  const withGen = (m: MediaItem, auto: AutoClip[] = []): Timeline => {
    const c = comp([], auto);
    c.tracks[0].clips[0].sources = [{ media: 'g' }];
    return { media: [m], comps: [c], tempo, markers: [], patterns: { p: ramp } };
  };
  // The host draws generators (as the worker does): the test's provider draws them on an OffscreenCanvas.
  const provider = {
    image: async (m: MediaItem) => {
      const c = new OffscreenCanvas(m.width, m.height), x = c.getContext('2d', { willReadFrequently: true })!;
      drawGenerator(x as never, m.width, m.height, m.generator!);
      const d = x.getImageData(0, 0, m.width, m.height);
      return { width: m.width, height: m.height, data: d.data } as Frame;
    },
    video: () => undefined,
  };

  test('a curve on a generator setting resolves per frame, with a hash to match', () => {
    const t = withGen(gen(), [{ id: 'x', start: 0, length: 40, target: { media: 'g', param: 'angle' }, kind: 'curve', pattern: 'p' }]);
    const at = (f: number) => generatorAt(t.comps[0], f, t.patterns, tempo, t.media[0]);
    expect(at(0).generator!.params.angle).toBe(0);
    expect(at(5).generator!.params.angle).toBe(180);
    expect(at(5).hash).not.toBe(at(0).hash);
    expect(at(5).hash).toBe(at(5).hash);
    expect(at(99)).toBe(t.media[0]); // outside the clip: untouched
    expect(targetDef(t.comps[0], { media: 'g', param: 'angle' }, t.media)?.label).toBe('Angle°');
    expect(targetDef(t.comps[0], { media: 'g', param: 'angle' })).toBeNull();
  });

  test('an LFO on a generator setting runs on comp time and reaches the picture', async () => {
    const lfo = { ...defaultLfo(), shape: 'saw' as const, sync: 'clip' as const };
    const t = withGen(gen({ angle: lfo }));
    const r = (f: number) => renderComp(t, 'c', f, offscreenRaster, provider).then((o) => o.frame.data);
    expect(await r(0)).not.toEqual(await r(10));
    expect(await r(10)).toEqual(await r(10));
    // A curve wins over the LFO; nothing driving it leaves the item alone.
    const both = withGen(gen({ angle: lfo }), [{ id: 'x', start: 0, length: 40, target: { media: 'g', param: 'angle' }, kind: 'curve', pattern: 'p' }]);
    expect(generatorAt(both.comps[0], 5, both.patterns, tempo, both.media[0]).generator!.params.angle).toBe(180);
    const plain = gen();
    expect(generatorAt(t.comps[0], 5, {}, tempo, plain)).toBe(plain);
  });
});

describe('LFO animators', () => {
  const t = (local: number, length = 40) => ({ local, length, fps: 10, frame: local, tempo });

  test('shapes and the sweep', () => {
    const l = { ...defaultLfo(), shape: 'triangle' as const, min: 0.2, max: 0.6 };
    expect(lfoValue(l, t(0), 'k')).toBeCloseTo(0.2);
    expect(lfoValue(l, t(20), 'k')).toBeCloseTo(0.6);
    expect(lfoValue({ ...l, shape: 'sine', rate: 2 }, t(10), 'k')).toBeCloseTo(0.6);
    expect(lfoValue({ ...l, shape: 'saw', sync: 'second', rate: 1 }, t(5), 'k')).toBeCloseTo(0.4);
    // 120 bpm at 10 fps: a beat is 5 frames.
    expect(lfoValue({ ...l, shape: 'square', sync: 'beat' }, t(3), 'k')).toBeCloseTo(0.6);
    expect(lfoValue({ ...l, from: 0.5 }, t(10), 'k')).toBeNull();
  });

  test('random shapes are deterministic, and chance holds values', () => {
    const l = { ...defaultLfo(), shape: 'random' as const };
    expect(lfoValue(l, t(7), 'k')).toBe(lfoValue(l, t(7), 'k'));
    expect(lfoValue(l, t(7), 'k')).not.toBe(lfoValue(l, t(7), 'other'));
    const rare = { ...l, chance: 0.1 }, vals = new Set(Array.from({ length: 40 }, (_, i) => lfoValue(rare, t(i), 'k')));
    expect(vals.size).toBeLessThan(15);
  });

  test('an LFO drives an effect param; a curve clip wins over it', () => {
    const fx = makeInstance('rgb');
    fx.anim = { rx: { ...defaultLfo(), shape: 'saw' } };
    const at = (c: Comp, f: number) => applyAutomation(c, f, { p: ramp }, tempo).tracks[0].clips[0].chain[0].params.rx;
    const plain = comp([fx]);
    expect(at(plain, 0)).toBe(-120);
    expect(at(plain, 20)).toBe(0);
    const curve: AutoClip = { id: 'x', start: 0, length: 40, target: { effect: fx.id, param: 'rx' }, kind: 'curve', pattern: 'p' };
    expect(at(comp([fx], [curve]), 20)).toBe(120);
  });

  test('animators are listed with their span and time base, and read the same as the render', () => {
    const fx = makeInstance('rgb');
    fx.anim = { rx: { ...defaultLfo(), shape: 'saw' } };
    const insert = makeInstance('rgb');
    insert.anim = { ry: { ...defaultLfo(), shape: 'triangle', from: 0.5 } };
    const c = comp([fx]);
    c.tracks[0].chain = [insert];
    c.tracks[0].clips[0].start = 10;
    c.tracks[0].clips[0].length = 20;
    const list = compAnimators(c);
    expect(list.map((a) => [a.target, a.start, a.length])).toEqual([[{ effect: fx.id, param: 'rx' }, 10, 20], [{ effect: insert.id, param: 'ry' }, 0, 40]]);
    // The clip's LFO counts from the clip start; outside the clip, or before the insert LFO's window, there's no value.
    expect(animatorValue(list[0], c, 5, tempo)).toBeNull();
    expect(animatorValue(list[0], c, 20, tempo)).toBeCloseTo(0.5);
    expect(animatorValue(list[1], c, 10, tempo)).toBeNull();
    expect(applyAutomation(c, 20, {}, tempo).tracks[0].clips[0].chain[0].params.rx).toBe(0);
    expect(targetValue(c, { effect: fx.id, param: 'rx' })).toBe(fx.params.rx);
    expect(targetValue(c, { track: 't', prop: 'opacity' })).toBe(1);
  });
});

describe('triggers', () => {
  // 120 bpm at 10 fps: a beat every 5 frames (0, 5, 10…), a bar every 20.
  const withTrigger = (tr: Partial<Trigger>, chain = [makeInstance('rgb')]) => ({ ...comp(chain), triggers: [{ id: 'tr', on: true, source: 'beat', every: 1, chance: 1, action: 'reseed', ...tr } as Trigger] });
  const fxAt = (c: Comp, f: number, markers: Marker[] = []) => applyAutomation(c, f, {}, tempo, undefined, markers).tracks[0].clips[0];

  test('hits: every Nth, chance and markers', () => {
    const c = withTrigger({});
    expect(triggerHits(c.triggers[0], c, 12, tempo, [])).toEqual([0, 5, 10]);
    expect(triggerHits({ ...c.triggers[0], every: 2 }, c, 12, tempo, [])).toEqual([5]);
    expect(triggerHits({ ...c.triggers[0], source: 'bar' }, c, 39, tempo, [])).toEqual([0, 20]);
    expect(triggerHits({ ...c.triggers[0], source: 'marker' }, c, 39, tempo, [{ id: 'm', frame: 17, name: '' }])).toEqual([17]);
    const some = triggerHits({ ...c.triggers[0], chance: 0.5 }, { ...c, frames: 400 }, 399, tempo, []);
    expect(some.length).toBeGreaterThan(20);
    expect(some.length).toBeLessThan(60);
  });

  test('reseed, toggle and gate an effect', () => {
    const fx = makeInstance('rgb');
    expect(fxAt(withTrigger({ effect: fx.id }, [fx]), 7).chain[0].seedMode).toEqual({ kind: 'index', i: 3 });
    const tog = withTrigger({ effect: fx.id, action: 'toggle' }, [fx]);
    expect([0, 5, 10].map((f) => fxAt(tog, f).chain[0].on)).toEqual([false, true, false]);
    const gate = withTrigger({ effect: fx.id, action: 'gate', hold: 2 }, [fx]);
    expect([5, 6, 7, 9].map((f) => fxAt(gate, f).chain[0].on)).toEqual([true, true, false, false]);
  });

  test('recipes step on each hit; resample points at the last hit', () => {
    const rec = withTrigger({ action: 'recipe', clip: 'k', recipes: ['Classic mosh', 'Landmark mesh'] });
    expect(fxAt(rec, 1).chain.map((f) => f.type)).toContain('datamosh');
    expect(fxAt(rec, 6).chain.map((f) => f.type)).toContain('tracker');
    expect(fxAt(rec, 11).chain.map((f) => f.type)).toContain('datamosh');
    const res = withTrigger({ action: 'resample', clip: 'k' });
    expect(fxAt(res, 0).resampleFrom).toBeUndefined();
    expect(fxAt(res, 7).resampleFrom).toBe(5);
  });
});

describe('live audio input', () => {
  test('the live track reads the features now, at any time; other tracks are untouched', () => {
    const live = { level: 0.4, flux: 0.2, bands: [0, 0.9, 0, 0, 0, 0, 0, 0], onset: 1, onsets: 7 };
    const s = makeSampler([], [], () => undefined, live);
    expect([s.sample('live', 'level', 0), s.sample('live', 'bass', 99), s.sample('live', 'onsets', 3)]).toEqual([0.4, 0.9, 1]);
    expect(s.onsetCount('live', 5)).toBe(7);
    expect(s.sample('other', 'level', 0)).toBe(0);
    expect(followFeature(s, { track: 'live', feature: 'level', amount: 1, attack: 10, release: 100, invert: false }, 1)).toBeCloseTo(0.4, 2);
  });
});
