import { describe, expect, it } from 'vitest';
import {
  audibleClips, audioFades, audioSpan, barBeat, drawSteps, COMMANDS, freezeStale, groupOf, locateAutoClip, patternUses, fromFile, gridLines, locateClip, migrate, newProject, PROJECT_VERSION, runCommand, snap, tapTempo, toFile, type Project,
} from '../src';

const IMG = { id: 'img', name: 'a.png', hash: 'h1', width: 400, height: 300, origin: 'file' as const, path: '/art/a.png' };
const VID = {
  id: 'vid', name: 'clip.mp4', hash: 'qh', width: 640, height: 360, origin: 'file' as const, path: '/art/clip.mp4',
  video: { fps: 25, duration: 4, frames: 100, hasAudio: true },
};

/** Run a sequence of commands, returning the final project and each result. */
function run(p: Project, ...steps: [string, Record<string, unknown>][]) {
  const results: unknown[] = [];
  for (const [name, args] of steps) {
    const r = runCommand(p, name, args);
    p = r.project;
    results.push(r.result);
  }
  return { p, results };
}
/** A source's in-point (tracks-below sources have none). */
const inOf = (c: { sources: object[] }, i: number) => (c.sources[i] as { in?: number }).in ?? 0;
const main = (p: Project) => p.comps.find((c) => c.id === p.mainComp)!;
const firstClip = (p: Project) => main(p).tracks[0].clips[0];

describe('file format', () => {
  it('opens a v1 (M1) project', () => {
    const v1 = {
      app: 'moshpit', version: 1, presets: [], tempo: null, modulators: [], routings: [],
      media: [{ ...IMG, path: 'a.png' }],
      comps: [{ id: 'main', name: 'Main', seed: 5, longSide: 768, aspect: '1:1', background: 'black',
        tracks: [{ id: 't1', clips: [{ id: 'c1', sources: ['img'], base: { mode: 'single' }, chain: [{ id: 'fx_1', type: 'rgb', on: true, params: {}, seedMode: { kind: 'fixed' } }] }] }] }],
    };
    const p = fromFile(JSON.stringify(v1), (r) => '/p/' + r);
    expect(p.mainComp).toBe('main');
    expect(main(p)).toMatchObject({ fps: 30, frames: 1, seed: 5, longSide: 768, finalChain: [] });
    expect(main(p).tracks[0]).toMatchObject({ name: 'Track 1', blend: 'normal', opacity: 1, mute: false, solo: false });
    expect(firstClip(p)).toMatchObject({ start: 0, length: 1, sources: [{ media: 'img' }] });
    expect(firstClip(p).chain[0].params.rx).toBeDefined();
    expect(p.media[0].path).toBe('/p/a.png');
    expect(p.tempo).toEqual({ bpm: 120, offset: 0, beatsPerBar: 4 });
  });

  it('v3 clips open as mosh clips', () => {
    const p = newProject([IMG]);
    const v3 = JSON.parse(JSON.stringify(toFile(p, (a) => a)));
    v3.version = 3;
    for (const c of v3.comps) for (const t of c.tracks) for (const k of t.clips) delete k.kind;
    expect(firstClip(fromFile(JSON.stringify(v3), (r) => r)).kind).toBe('mosh');
  });

  it('opens a v2 (M2) project with a video and in-point', () => {
    const v2 = {
      app: 'moshpit', version: 2, presets: [], tempo: null, modulators: [], routings: [],
      media: [{ ...VID, path: 'clip.mp4', video: { ...VID.video, proxy: 'x.mov' } }],
      comps: [{ id: 'main', name: 'Main', seed: 1, longSide: 1024, aspect: 'first image', background: 'transparent', fps: 25, frames: 100,
        tracks: [{ id: 't1', clips: [{ id: 'c1', sources: [{ media: 'vid', in: 1.5 }], base: {}, chain: [] }] }] }],
    };
    const p = fromFile(JSON.stringify(v2), (r) => '/p/' + r);
    expect(firstClip(p)).toMatchObject({ start: 0, length: 100, sources: [{ media: 'vid', in: 1.5 }] });
    expect(p.media[0].video).toEqual(VID.video);
  });

  it('round-trips v3 with relative paths', () => {
    const p = run(newProject([IMG]), ['marker.add', { frame: 0 }]).p;
    const back = fromFile(JSON.stringify(toFile(p, (a) => a.replace('/art/', '../art/'))), (r) => r.replace('../art/', '/art/'));
    expect(back).toEqual(p);
    expect(toFile(p, (a) => a).version).toBe(PROJECT_VERSION);
  });

  it('refuses newer files', () => {
    expect(() => migrate({ app: 'moshpit', version: PROJECT_VERSION + 1 })).toThrow(/newer/);
  });
});

describe('commands', () => {
  it('every command documents itself and its args', () => {
    expect(Object.keys(COMMANDS).length).toBeGreaterThan(30);
    for (const c of Object.values(COMMANDS)) {
      expect(c.description.length).toBeGreaterThan(10);
      for (const a of Object.values(c.args)) expect(a.description).toBeTruthy();
    }
  });

  it('validates arguments and leaves the input untouched', () => {
    const p = newProject([IMG]);
    const before = JSON.stringify(p);
    expect(() => runCommand(p, 'nope')).toThrow(/Unknown command/);
    expect(() => runCommand(p, 'track.set', { track: main(p).tracks[0].id, opacity: 2 })).toThrow(/at most 1/);
    expect(() => runCommand(p, 'track.set', { track: main(p).tracks[0].id, bogus: 1 })).toThrow(/unknown argument/);
    expect(() => runCommand(p, 'clip.move', { clip: firstClip(p).id })).toThrow(/missing argument "start"/);
    runCommand(p, 'comp.set', { comp: p.mainComp, frames: 60 });
    expect(JSON.stringify(p)).toBe(before);
  });

  it('a still comp adopts the first video\'s timing; length changes stretch clips that ran to the end', () => {
    let { p } = run(newProject([IMG]), ['media.add', { item: VID }]);
    p = run(p, ['source.add', { clip: firstClip(p).id, source: { media: 'vid' } }]).p;
    expect(main(p)).toMatchObject({ fps: 25, frames: 100 });
    expect(firstClip(p).length).toBe(100);
    p = run(p, ['comp.set', { comp: p.mainComp, frames: 150 }]).p;
    expect(firstClip(p).length).toBe(150);
  });

  it('move, trim, slip and split', () => {
    let { p } = run(newProject([IMG]), ['media.add', { item: VID }]);
    const t = main(p).tracks[0].id;
    const r = run(p, ['comp.set', { comp: p.mainComp, frames: 200, fps: 25 }], ['clip.add', { track: t, start: 120, sources: [{ media: 'vid', in: 1 }] }]);
    p = r.p;
    const id = r.results[1] as string;
    // Length defaults to the rest of the video: 4 s − 1 s in = 75 frames. It lands on the first clip and trims it.
    expect(locateClip(p, id).clip).toMatchObject({ start: 120, length: 75 });
    expect(firstClip(p)).toMatchObject({ start: 0, length: 120 });
    p = run(p, ['clip.trim', { clip: id, edge: 'start', frame: 130 }]).p;
    expect(locateClip(p, id).clip).toMatchObject({ start: 130, length: 65, sources: [{ media: 'vid', in: 1.4 }] });
    p = run(p, ['clip.slip', { clip: id, delta: -10 }]).p;
    expect(inOf(locateClip(p, id).clip, 0)).toBeCloseTo(1);
    p = run(p, ['clip.move', { clip: id, start: 100 }]).p;
    expect(firstClip(p).length).toBe(100);
    const s = run(p, ['clip.split', { clip: id, frame: 120 }]);
    p = s.p;
    const a = locateClip(p, id).clip, b = locateClip(p, s.results[0] as string).clip;
    expect([a.start, a.length, b.start, b.length]).toEqual([100, 20, 120, 45]);
    expect(inOf(b, 0)).toBeCloseTo(1 + 20 / 25);
    expect(b.chain.map((f) => f.seedKey ?? f.id)).toEqual(a.chain.map((f) => f.seedKey ?? f.id));
    p = run(p, ['clip.trim', { clip: s.results[0] as string, edge: 'end', frame: 150 }]).p;
    expect(locateClip(p, s.results[0] as string).clip.length).toBe(30);
  });

  it('tracks, nested comps and cycle protection', () => {
    let p = newProject([IMG]);
    const r = run(p, ['comp.add', { name: 'Inner' }], ['track.add', { comp: p.mainComp }]);
    p = r.p;
    const inner = r.results[0] as string, top = r.results[1] as string;
    expect(main(p).tracks[0].id).toBe(top);
    p = run(p, ['clip.add', { track: top, start: 0, sources: [{ comp: inner }] }], ['track.set', { track: top, blend: 'screen', opacity: 0.5, solo: true }]).p;
    expect(main(p).tracks[0]).toMatchObject({ blend: 'screen', opacity: 0.5, solo: true });
    const innerTrack = p.comps.find((c) => c.id === inner)!.tracks[0].id;
    expect(() => runCommand(p, 'clip.add', { track: innerTrack, start: 0, sources: [{ comp: p.mainComp }] })).toThrow(/itself/);
    expect(() => runCommand(p, 'comp.remove', { comp: inner })).toThrow(/uses/);
    p = run(p, ['track.move', { track: top, delta: 1 }]).p;
    expect(main(p).tracks[1].id).toBe(top);
  });

  it('effects, params, seed modes, recipes and presets', () => {
    let { p } = run(newProject([IMG]));
    const clip = firstClip(p).id;
    const r = run(p, ['effect.add', { target: clip, type: 'rgb', params: { rx: 30 } }], ['effect.add', { target: `final:${p.mainComp}`, type: 'noise' }]);
    p = r.p;
    const fx = r.results[0] as string;
    expect(firstClip(p).chain.at(-1)).toMatchObject({ id: fx, params: { rx: 30 } });
    expect(main(p).finalChain).toHaveLength(1);
    p = run(p, ['param.set', { effect: fx, key: 'rx', value: 9999 }], ['effect.set', { effect: fx, seedMode: { kind: 'everyN', n: 3 } }]).p;
    expect(firstClip(p).chain.at(-1)!.params.rx).toBeLessThan(9999);
    expect(firstClip(p).chain.at(-1)!.seedMode).toEqual({ kind: 'everyN', n: 3 });
    expect(() => runCommand(p, 'param.set', { effect: fx, key: 'nope', value: 1 })).toThrow(/no param/);
    p = run(p, ['recipe.apply', { clip, recipe: 'Landmark mesh' }]).p;
    expect(firstClip(p).chain.map((f) => f.type)).toEqual(['crush', 'tracker', 'noise']);
    expect(main(p).background).toBe('black');
    p = run(p, ['preset.import', { clip, preset: { app: 'moshpit', v: 1, seed: 7, size: 512, stack: [{ type: 'rgb' }] } }]).p;
    expect(main(p)).toMatchObject({ seed: 7, longSide: 512 });
  });

  it('tempo and markers', () => {
    const r = run(newProject(), ['tempo.set', { bpm: 128, offset: 0.25 }], ['marker.add', { frame: 40, name: 'drop' }], ['marker.add', { frame: 10 }]);
    expect(r.p.tempo).toMatchObject({ bpm: 128, offset: 0.25 });
    expect(r.p.markers.map((m) => m.frame)).toEqual([10, 40]);
  });
});

describe('media clips, combine and editing', () => {
  const setup = () => {
    let { p } = run(newProject([IMG]), ['media.add', { item: VID }]);
    p = run(p, ['comp.set', { comp: p.mainComp, frames: 200, fps: 25 }]).p;
    const t = main(p).tracks[0].id;
    p = run(p, ['clip.remove', { clip: firstClip(p).id }]).p;
    return { p, t };
  };

  it('media clips hold one source and default to the media length', () => {
    const { p: p0, t } = setup();
    const r = run(p0, ['clip.addMedia', { track: t, start: 10, source: { media: 'vid', in: 1 } }], ['clip.addMedia', { track: t, start: 100, source: { media: 'img' }, length: 20 }]);
    const [v, i] = r.results as string[];
    expect(locateClip(r.p, v).clip).toMatchObject({ kind: 'media', start: 10, length: 75, chain: [] });
    expect(locateClip(r.p, i).clip).toMatchObject({ kind: 'media', start: 100, length: 20 });
    expect(() => runCommand(r.p, 'source.add', { clip: v, source: { media: 'img' } })).toThrow(/one source/);
    expect(() => runCommand(r.p, 'base.set', { clip: v, key: 'mode', value: 'strips' })).toThrow(/no base mix/);
    expect(() => runCommand(r.p, 'clip.addMedia', { track: t, start: 0, source: { below: true } })).toThrow(/mosh clips/);
    const conv = run(r.p, ['clip.convert', { clip: v }], ['source.add', { clip: v, source: { below: true } }]).p;
    expect(locateClip(conv, v).clip).toMatchObject({ kind: 'mosh', sources: [{ media: 'vid', in: 1 }, { below: true }] });
  });

  it('insert pushes later clips right (splitting one that spans the point); overwrite trims', () => {
    const { p: p0, t } = setup();
    const r = run(p0, ['clip.addMedia', { track: t, start: 0, source: { media: 'img' }, length: 50 }], ['clip.addMedia', { track: t, start: 60, source: { media: 'img' }, length: 10 }]);
    const ins = run(r.p, ['clip.addMedia', { track: t, start: 20, source: { media: 'img' }, length: 15, insert: true }]).p;
    expect(main(ins).tracks[0].clips.map((k) => [k.start, k.length])).toEqual([[0, 20], [20, 15], [35, 30], [75, 10]]);
    const over = run(r.p, ['clip.addMedia', { track: t, start: 20, source: { media: 'img' }, length: 15 }]).p;
    expect(main(over).tracks[0].clips.map((k) => [k.start, k.length])).toEqual([[0, 20], [20, 15], [35, 15], [60, 10]]);
  });

  it('overwriting inside a video clip keeps its tail, content in place', () => {
    const { p: p0, t } = setup();
    const r = run(p0, ['clip.addMedia', { track: t, start: 0, source: { media: 'vid' } }], ['clip.addMedia', { track: t, start: 20, source: { media: 'img' }, length: 10 }]);
    const tail = main(r.p).tracks[0].clips[2];
    expect([tail.start, tail.length]).toEqual([30, 70]);
    expect(inOf(tail, 0)).toBeCloseTo(30 / 25);
  });

  it('combine and break apart round-trip sources onto tracks', () => {
    const { p: p0, t } = setup();
    const added = run(p0, ['track.add', { comp: p0.mainComp, index: 1 }]);
    let p = added.p;
    const results = added.results;
    const t2 = results[0] as string;
    const a = run(p, ['clip.addMedia', { track: t, start: 10, source: { media: 'vid', in: 1 } }], ['clip.addMedia', { track: t2, start: 20, source: { media: 'img' }, length: 30 }]);
    p = a.p;
    const [va, ib] = a.results as string[];
    p = run(p, ['effect.add', { target: va, type: 'rgb' }]).p;
    const c = run(p, ['clip.combine', { clips: [va, ib] }]);
    p = c.p;
    const combined = locateClip(p, c.results[0] as string);
    expect(combined.track.id).toBe(t);
    expect(combined.clip).toMatchObject({ kind: 'mosh', start: 10, length: 75, sources: [{ media: 'vid', in: 1 }, { media: 'img' }] });
    expect(combined.clip.chain.map((f) => f.type)).toEqual(['rgb']);
    expect(main(p).tracks.flatMap((x) => x.clips)).toHaveLength(1);
    const b = run(p, ['clip.breakApart', { clip: combined.clip.id }]);
    p = b.p;
    expect((b.results[0] as string[]).map((id) => locateClip(p, id).clip.kind)).toEqual(['media', 'media']);
    expect(main(p).tracks).toHaveLength(3);
  });

  it('media.remove refuses media in use', () => {
    const { p: p0, t } = setup();
    const p = run(p0, ['clip.addMedia', { track: t, start: 0, source: { media: 'img' }, length: 5 }]).p;
    expect(() => runCommand(p, 'media.remove', { media: 'img' })).toThrow(/used by a clip/);
    expect(run(p, ['media.remove', { media: 'vid' }]).p.media.map((m) => m.id)).toEqual(['img']);
  });

  it('duplicate, paste, ripple delete and close gap', () => {
    const { p: p0, t } = setup();
    const r = run(p0, ['clip.addMedia', { track: t, start: 0, source: { media: 'img' }, length: 10 }], ['clip.addMedia', { track: t, start: 30, source: { media: 'img' }, length: 10 }]);
    let p = r.p;
    const [a1, a2] = r.results as string[];
    p = run(p, ['effect.add', { target: a1, type: 'noise' }]).p;
    const d = run(p, ['clip.duplicate', { clip: a1 }]);
    p = d.p;
    const dup = locateClip(p, d.results[0] as string).clip, orig = locateClip(p, a1).clip;
    expect(dup.start).toBe(10);
    expect(dup.chain[0].id).not.toBe(orig.chain[0].id);
    expect(dup.chain[0].seedKey).toBe(orig.chain[0].id);
    const pasted = run(p, ['clip.paste', { track: t, start: 50, clip: orig }]);
    expect(locateClip(pasted.p, pasted.results[0] as string).clip.start).toBe(50);
    p = run(p, ['gap.close', { track: t, frame: 25 }]).p;
    expect(locateClip(p, a2).clip.start).toBe(20);
    p = run(p, ['clip.rippleDelete', { clip: d.results[0] as string }]).p;
    expect(locateClip(p, a2).clip.start).toBe(10);
    expect(() => runCommand(p, 'gap.close', { track: t, frame: 5 })).toThrow(/no gap/);
  });
});

describe('audio tracks', () => {
  const SONG = { id: 'song', name: 'song.wav', hash: 'qs', width: 0, height: 0, origin: 'file' as const, path: '/a/song.wav', audio: { duration: 8, sampleRate: 48000, channels: 2 } };
  it('a still comp takes the length of its first audio; clips overwrite, split and trim like video', () => {
    let { p } = run(newProject([IMG]), ['media.add', { item: SONG }], ['media.add', { item: VID }]);
    const r = run(p, ['audio.addTrack', { comp: p.mainComp, name: 'Drums' }], ['audio.addTrack', { comp: p.mainComp }]);
    p = r.p;
    const [drums, vox] = r.results as string[];
    const a = run(p, ['audio.addClip', { track: drums, start: 0, media: 'song' }]);
    p = a.p;
    expect(main(p).frames).toBe(240);
    expect(firstClip(p).length).toBe(240);
    const clip = a.results[0] as string;
    p = run(p, ['audio.addClip', { track: drums, start: 60, media: 'vid', length: 30 }]).p;
    expect(main(p).audio[0].clips.map((k) => [k.start, k.length, +k.in.toFixed(3)])).toEqual([[0, 60, 0], [60, 30, 0], [90, 150, 3]]);
    const s = run(p, ['audio.splitClip', { clip, frame: 30 }]);
    p = s.p;
    expect(main(p).audio[0].clips[1]).toMatchObject({ start: 30, length: 30, in: 1 });
    p = run(p, ['audio.trimClip', { clip, edge: 'start', frame: 15 }], ['audio.moveClip', { clip, start: 0, track: vox }], ['audio.setTrack', { track: drums, gain: 0.5, solo: true }]).p;
    expect(main(p).audio[1].clips[0]).toMatchObject({ start: 0, length: 15, in: 0.5 });
    expect(audibleClips(main(p)).every((x) => x.track.id === drums && x.gain === 0.5)).toBe(true);
    expect(() => runCommand(p, 'audio.addClip', { track: drums, start: 0, media: 'img' })).toThrow(/no audio/);
  });

  it('v4 projects open with no audio tracks', () => {
    const v4 = JSON.parse(JSON.stringify(toFile(newProject([IMG]), (x) => x)));
    v4.version = 4;
    delete v4.comps[0].audio;
    expect(main(fromFile(JSON.stringify(v4), (x) => x)).audio).toEqual([]);
  });
});

describe('automation', () => {
  it('drawSteps: the pencil writes hold steps over a run of the curve and brings it back after, in the shape it had', () => {
    const ramp = [{ t: 0, v: 0, shape: 'linear' as const, tension: 0 }, { t: 40, v: 1, shape: 'linear' as const, tension: 0 }];
    const out = drawSteps(ramp, new Map([[1, 0.2], [2, 0.9]]), 10, 40, false);
    // Steps at 10 and 20 (hold), then at 30 the ramp's value there (0.75).
    expect(out).toEqual([
      ramp[0],
      { t: 10, v: 0.2, shape: 'hold', tension: 0 },
      { t: 20, v: 0.9, shape: 'hold', tension: 0 },
      { t: 30, v: 0.75, shape: 'linear', tension: 0 },
      ramp[1],
    ]);
    // The point after the run takes the shape the curve had there (a held start stays held, at its value).
    const held = [{ t: 0, v: 0.3, shape: 'hold' as const, tension: 0 }, ramp[1]];
    expect(drawSteps(held, new Map([[1, 0.2]]), 10, 40, false)[2]).toEqual({ t: 20, v: 0.3, shape: 'hold', tension: 0 });
    // Points under the run go; a run to the end of a looping pattern wraps with no point after it.
    const busy = [...ramp, { t: 15, v: 0.5, shape: 'linear' as const, tension: 0 }].sort((a, b) => a.t - b.t);
    expect(drawSteps(busy, new Map([[1, 0.2]]), 10, 40, false).map((p) => p.t)).toEqual([0, 10, 20, 40]);
    expect(drawSteps(ramp, new Map([[3, 0.1]]), 10, 40, true).map((p) => [p.t, p.shape])).toEqual([[0, 'linear'], [30, 'hold']]);
    expect(drawSteps(ramp, new Map(), 10, 40, true)).toBe(ramp);
  });

  const setup = () => {
    let p = newProject([IMG]);
    p = run(p, ['comp.set', { comp: p.mainComp, frames: 120, fps: 30 }]).p;
    const fx = firstClip(p).chain.find((f) => f.type === 'rgb')!;
    const r = run(p, ['auto.addTrack', { comp: p.mainComp }]);
    return { p: r.p, track: r.results[0] as string, fx };
  };

  it('clip.set: speed, reverse and end behaviour, with defaults left out of the file', () => {
    const { p: p0 } = setup();
    const id = firstClip(p0).id;
    let p = run(p0, ['clip.set', { clip: id, speed: 2, reverse: true, end: 'loop' }]).p;
    expect(firstClip(p)).toMatchObject({ speed: 2, reverse: true, end: 'loop' });
    p = run(p, ['clip.set', { clip: id, speed: 1, reverse: false, end: 'hold' }]).p;
    expect('speed' in firstClip(p) || 'reverse' in firstClip(p) || 'end' in firstClip(p)).toBe(false);
    expect(() => runCommand(p, 'clip.set', { clip: id, speed: 0 })).toThrow();
  });

  it('clip.transition: set, change, remove; a split keeps it on the half that touches the next clip; locks apply', () => {
    const { p: p0, track } = setup();
    const id = firstClip(p0).id;
    let p = run(p0, ['clip.transition', { clip: id, type: 'dissolve' }]).p;
    expect(firstClip(p).transition).toEqual({ type: 'dissolve', length: Math.round(main(p).fps / 2) });
    p = run(p, ['clip.transition', { clip: id, type: 'bleed', length: 20 }]).p;
    expect(firstClip(p).transition).toEqual({ type: 'bleed', length: 20 });
    const second = runCommand(p, 'clip.split', { clip: id, frame: firstClip(p).start + 10 }).project;
    expect(firstClip(second).transition).toBeUndefined();
    expect(main(second).tracks[0].clips[1].transition).toEqual({ type: 'bleed', length: 20 });
    // A direction sticks to wipes and slit-scans only, and the default (left to right) is left out of the file.
    p = run(p, ['clip.transition', { clip: id, type: 'wipe', dir: 'up' }]).p;
    expect(firstClip(p).transition).toEqual({ type: 'wipe', length: 20, dir: 'up' });
    p = run(p, ['clip.transition', { clip: id, type: 'slitscan' }]).p;
    expect(firstClip(p).transition!.dir).toBe('up');
    p = run(p, ['clip.transition', { clip: id, type: 'dissolve' }]).p;
    expect('dir' in firstClip(p).transition!).toBe(false);
    expect('dir' in run(p, ['clip.transition', { clip: id, type: 'wipe', dir: 'right' }]).p.comps[0].tracks[0].clips[0].transition!).toBe(false);
    p = run(p, ['clip.transition', { clip: id, type: 'none' }]).p;
    expect('transition' in firstClip(p)).toBe(false);
    expect(() => runCommand(run(p, ['track.set', { track, locked: true }]).p, 'clip.transition', { clip: id, type: 'wipe' })).toThrow();
  });

  it('clip.take: a pick joins the takes, step cycles them, forget drops one, clear goes back to the comp seed', () => {
    const { p: p0 } = setup();
    const id = firstClip(p0).id;
    let p = run(p0, ['clip.take', { clip: id, seed: 7 }], ['clip.take', { clip: id, seed: 9 }], ['clip.take', { clip: id, seed: 9 }]).p;
    expect(firstClip(p)).toMatchObject({ seed: 9, takes: [7, 9] });
    expect(runCommand(p, 'clip.take', { clip: id, step: 1 }).result).toBe(7);
    p = run(p, ['clip.take', { clip: id, step: -1 }]).p;
    expect(firstClip(p).seed).toBe(7);
    p = run(p, ['clip.take', { clip: id, clear: true }]).p;
    expect('seed' in firstClip(p)).toBe(false);
    expect(firstClip(p).takes).toEqual([7, 9]);
    // From the comp seed, next is the first take and previous the last.
    expect(runCommand(p, 'clip.take', { clip: id, step: 1 }).result).toBe(7);
    expect(runCommand(p, 'clip.take', { clip: id, step: -1 }).result).toBe(9);
    p = run(p, ['clip.take', { clip: id, seed: 7 }], ['clip.take', { clip: id, forget: 7 }]).p;
    expect(firstClip(p).takes).toEqual([9]);
    expect('seed' in firstClip(p)).toBe(false);
    const none = run(p, ['clip.take', { clip: id, forget: 9 }]).p;
    expect('takes' in firstClip(none)).toBe(false);
    expect(() => runCommand(none, 'clip.take', { clip: id, step: 1 })).toThrow(/no takes/);
    expect(() => runCommand(p, 'clip.take', { clip: id })).toThrow();
    // A trigger can step a clip's takes.
    const tr = run(p, ['trigger.add', { comp: p.mainComp, trigger: { action: 'take', clip: id } }]).p;
    expect(main(tr).triggers![0]).toMatchObject({ action: 'take', clip: id });
  });

  it('generator settings take LFO animators and automation clips, and edits keep the animators', () => {
    const { p: p0 } = setup();
    const g = { id: 'gen', name: 'Text', hash: 'g', width: 64, height: 64, origin: 'generator' as const, generator: { type: 'text', params: { size: 100 } } };
    let p = run(p0, ['media.add', { item: g }], ['param.animate', { media: 'gen', param: 'size', lfo: { shape: 'saw' } }]).p;
    const gen = (q: Project) => q.media.find((m) => m.id === 'gen')!.generator!;
    expect(gen(p).anim?.size).toMatchObject({ shape: 'saw' });
    p = run(p, ['media.set', { media: 'gen', generator: { params: { size: 120 } } }]).p;
    expect(gen(p)).toMatchObject({ params: { size: 120 }, anim: { size: { shape: 'saw' } } });
    expect(() => runCommand(p, 'param.animate', { media: 'gen', param: 'text', lfo: {} })).toThrow(/can't be animated/);
    expect(() => runCommand(p, 'param.animate', { media: 'img', param: 'size', lfo: {} })).toThrow(/generators/);
    p = run(p, ['param.animate', { media: 'gen', param: 'size', lfo: null }]).p;
    expect('anim' in gen(p)).toBe(false);
    const r = run(p, ['auto.addTrack', { comp: p.mainComp }]);
    const added = run(r.p, ['auto.addClip', { track: r.results[0] as string, start: 0, length: 30, target: { media: 'gen', param: 'size' }, kind: 'curve', preset: 'flat' }]);
    const clip = main(added.p).automation.flatMap((t) => t.clips).find((k) => k.id === added.results[0])!;
    // A flat curve starts at the slider's value: 120 of 8–600.
    expect(added.p.patterns[clip.pattern!].points[0].v).toBeCloseTo((120 - 8) / (600 - 8), 3);
    expect(() => runCommand(r.p, 'auto.addClip', { track: r.results[0] as string, start: 0, length: 30, target: { media: 'gen', param: 'text' }, kind: 'curve' })).toThrow();
  });

  it('clip speed and reverse reach the linked sound and back, and audioSpan picks the stretch of the file to play', () => {
    const { p: p0 } = setup();
    const id = firstClip(p0).id;
    const r = run(p0, ['media.add', { item: VID }], ['audio.addTrack', { comp: p0.mainComp }]);
    const at = r.results[1] as string;
    const r2 = run(r.p, ['audio.addClip', { track: at, start: 0, media: 'vid', length: 60 }]);
    const aid = r2.results[0] as string;
    let p = run(r2.p, ['clip.link', { clip: id, audio: aid }], ['clip.set', { clip: id, speed: 0.5, reverse: true }]).p;
    const sound = (q: Project) => main(q).audio[0].clips[0];
    expect(sound(p)).toMatchObject({ speed: 0.5, reverse: true });
    p = run(p, ['audio.setClip', { clip: aid, speed: 1, reverse: false }]).p;
    expect('speed' in firstClip(p) || 'reverse' in firstClip(p) || 'speed' in sound(p) || 'reverse' in sound(p)).toBe(false);
    p = run(p, ['clip.unlink', { clip: id }], ['clip.set', { clip: id, speed: 2 }]).p;
    expect(sound(p).speed).toBeUndefined();
    // Forward: the in-point plus clip time at speed, cut at the file's end. Reversed: from the end back, cut at the in-point.
    expect(audioSpan({ in: 1, speed: 2 }, 10, 0.5, 2)).toEqual({ start: 2, duration: 3, speed: 2, reverse: false });
    expect(audioSpan({ in: 1 }, 10, 8, 12)).toEqual({ start: 9, duration: 1, speed: 1, reverse: false });
    expect(audioSpan({ in: 1 }, 10, 9, 12)).toBeNull();
    expect(audioSpan({ in: 1, reverse: true }, 10, 0, 2)).toEqual({ start: 8, duration: 2, speed: 1, reverse: true });
    expect(audioSpan({ in: 1, speed: 0.5, reverse: true }, 10, 16, 20)).toEqual({ start: 1, duration: 1, speed: 0.5, reverse: true });
    expect(audioSpan({ in: 1, reverse: true }, 10, 9.5, 12)).toBeNull();
  });

  it('audioFades: linked sound crosses a transition on its picture (the outgoing plays on and fades out, the incoming fades in)', () => {
    let { p } = run(newProject([IMG]), ['media.add', { item: VID }]);
    const t = main(p).tracks[0].id;
    const r = run(p, ['clip.addMedia', { track: t, start: 0, source: { media: 'vid' } }], ['audio.addTrack', { comp: p.mainComp }]);
    const [v, at] = r.results as string[];
    const len = locateClip(r.p, v).clip.length, fps = main(r.p).fps;
    const a = run(r.p, ['audio.addClip', { track: at, start: 0, media: 'vid', length: len }]);
    p = run(a.p, ['clip.link', { clip: v, audio: a.results[0] }], ['clip.split', { clip: v, frame: 30 }]).p;
    const sounds = () => main(p).audio[0].clips.map((k) => audioFades(p, main(p), k));
    const second = main(p).audio[0].clips[1];
    // No transition: the clips' own fades, no tail.
    p = run(p, ['audio.setClip', { clip: second.id, fadeIn: 6 }]).p;
    expect(sounds()).toEqual([{ fadeIn: 0, fadeOut: 0, tail: 0 }, { fadeIn: 6 / fps, fadeOut: 0, tail: 0 }]);
    // A 12-frame dissolve on the first picture clip: its sound plays 12 frames on, fading out over them; the next
    // sound fades in over them instead of its own 6.
    p = run(p, ['clip.transition', { clip: v, type: 'dissolve', length: 12 }]).p;
    expect(sounds()).toEqual([{ fadeIn: 0, fadeOut: 12 / fps, tail: 12 / fps }, { fadeIn: 12 / fps, fadeOut: 0, tail: 0 }]);
    // A disabled picture clip has no transition to cross; unlinked sound keeps its own fades.
    const off = run(p, ['clip.set', { clip: v, disabled: true }]).p;
    expect(audioFades(off, main(off), main(off).audio[0].clips[0]).tail).toBe(0);
    p = run(p, ['clip.unlink', { clip: v }]).p;
    expect(sounds()[0].tail).toBe(0);
  });

  it('returns and sends: a return goes on top with no clips, sends are 0–1 to a return of the comp, and leave with it', () => {
    const { p: p0 } = setup();
    const track = main(p0).tracks[0].id;
    const r = run(p0, ['track.addReturn', { comp: p0.mainComp }]);
    const ret = r.results[0] as string;
    let p = r.p;
    expect(main(p).tracks[0]).toMatchObject({ id: ret, name: 'Return A', return: true, clips: [] });
    expect(run(p, ['track.addReturn', { comp: p.mainComp }]).p.comps[0].tracks[0].name).toBe('Return B');
    expect(() => runCommand(p, 'clip.addMedia', { track: ret, start: 0, source: { media: 'img' }, length: 5 })).toThrow(/return/);
    expect(() => runCommand(p, 'clip.move', { clip: main(p).tracks[1].clips[0].id, start: 0, track: ret })).toThrow(/return/);
    p = run(p, ['track.send', { track, to: ret, level: 0.5 }]).p;
    expect(main(p).tracks[1].sends).toEqual({ [ret]: 0.5 });
    expect(() => runCommand(p, 'track.send', { track, to: track, level: 1 })).toThrow(/itself/);
    expect(() => runCommand(p, 'track.send', { track: ret, to: track, level: 1 })).toThrow(/return/);
    expect(() => runCommand(p, 'track.send', { track, to: ret, level: 2 })).toThrow();
    p = run(p, ['track.send', { track, to: ret, level: 0 }]).p;
    expect('sends' in main(p).tracks[1]).toBe(false);
    p = run(p, ['track.send', { track, to: ret, level: 1 }], ['track.remove', { track: ret }]).p;
    expect(main(p).tracks.some((t) => t.return)).toBe(false);
    expect('sends' in main(p).tracks[0]).toBe(false);
  });

  it('track.freeze: the video stands in for the track, edits to it are refused until it thaws, its mixer stays live', () => {
    const { p: p0, fx } = setup();
    const id = firstClip(p0).id, track = main(p0).tracks[0].id;
    const fz = { ...VID, id: 'fz', name: 'frozen', origin: 'freeze' as const };
    let p = run(p0, ['media.add', { item: fz }], ['track.freeze', { track, media: 'fz', from: 0, to: 100 }]).p;
    expect(main(p).tracks[0].frozen).toMatchObject({ media: 'fz', from: 0, to: 100 });
    expect(() => runCommand(p, 'clip.move', { clip: id, start: 5 })).toThrow(/frozen/);
    expect(() => runCommand(p, 'clip.take', { clip: id, seed: 3 })).toThrow(/frozen/);
    expect(() => runCommand(p, 'param.set', { effect: fx.id, key: 'rx', value: 1 })).toThrow(/frozen/);
    expect(() => runCommand(p, 'clip.addMedia', { track, start: 50, source: { media: 'img' }, length: 5 })).toThrow(/frozen/);
    expect(() => runCommand(p, 'track.set', { track, mute: true, opacity: 0.5 })).not.toThrow();
    expect(() => runCommand(p, 'comp.set', { comp: p.mainComp, seed: 9 })).not.toThrow();
    // Unfreeze: the video leaves the project and edits work again.
    p = run(p, ['track.freeze', { track }]).p;
    expect(main(p).tracks[0].frozen).toBeUndefined();
    expect(p.media.some((m) => m.id === 'fz')).toBe(false);
    expect(() => runCommand(p, 'clip.move', { clip: id, start: 5 })).not.toThrow();
    // The span defaults to the video's length at the comp rate; a non-video can't freeze a track.
    p = run(p, ['media.add', { item: fz }], ['track.freeze', { track, media: 'fz' }]).p;
    expect(main(p).tracks[0].frozen).toMatchObject({ media: 'fz', from: 0, to: 4 * main(p).fps });
    expect(() => runCommand(p, 'track.freeze', { track, media: 'img' })).toThrow(/video/);
  });

  it('a freeze carries a signature of what it depended on; edits to that make it stale, others leave it fresh', () => {
    const { p: p0, fx, track: lane } = setup();
    const track = main(p0).tracks[0].id;
    const fz = { ...VID, id: 'fz', name: 'frozen', origin: 'freeze' as const };
    // A curve on the track's effect, and a second track under it with a clip of its own, before freezing.
    const r0 = run(p0, ['auto.addClip', { track: lane, start: 0, length: 10, target: { effect: fx.id, param: 'rx' }, kind: 'curve' }], ['track.add', { comp: p0.mainComp, index: 1 }]);
    const curve = r0.results[0] as string, underId = r0.results[1] as string;
    const r1 = run(r0.p, ['clip.addMedia', { track: underId, start: 0, source: { media: 'img' }, length: 10 }], ['media.add', { item: fz }], ['track.freeze', { track, media: 'fz', from: 0, to: 100 }]);
    const p = r1.p, underClip = r1.results[0] as string;
    expect(main(p).tracks[0].frozen?.sig).toMatch(/^[0-9a-f]{8}$/);
    expect(freezeStale(p, track)).toBe(false);
    // Mixer settings and the freeze itself don't count; the comp seed, the tempo and the curve on its effect do.
    expect(freezeStale(run(p, ['track.set', { track, opacity: 0.5, mute: true, blend: 'screen' }]).p, track)).toBe(false);
    expect(freezeStale(run(p, ['comp.set', { comp: p.mainComp, seed: 9 }]).p, track)).toBe(true);
    expect(freezeStale(run(p, ['tempo.set', { bpm: 99 }]).p, track)).toBe(true);
    expect(freezeStale(run(p, ['auto.setPoints', { clip: curve, points: [{ t: 0, v: 1, shape: 'hold', tension: 0 }] }]).p, track)).toBe(true);
    expect(freezeStale(run(p, ['media.set', { media: 'img', name: 'renamed' }]).p, track)).toBe(false);
    // The track under it, and automation aimed at it, count only when a clip of this track mixes from below.
    expect(freezeStale(run(p, ['clip.move', { clip: underClip, start: 5 }]).p, track)).toBe(false);
    const lane2 = run(p, ['auto.addTrack', { comp: p.mainComp }]);
    expect(freezeStale(run(lane2.p, ['auto.addClip', { track: lane2.results[0] as string, start: 0, length: 10, target: { base: underClip, param: 'scale' }, kind: 'curve' }]).p, track)).toBe(false);
    const mixes = run(r0.p, ['clip.addMedia', { track: underId, start: 0, source: { media: 'img' }, length: 10 }], ['source.add', { clip: firstClip(p0).id, source: { below: true } }], ['media.add', { item: fz }], ['track.freeze', { track, media: 'fz', from: 0, to: 100 }]);
    const under2 = mixes.results[0] as string;
    expect(freezeStale(mixes.p, track)).toBe(false);
    expect(freezeStale(run(mixes.p, ['clip.move', { clip: under2, start: 5 }]).p, track)).toBe(true);
    const lane3 = run(mixes.p, ['auto.addTrack', { comp: p.mainComp }]);
    expect(freezeStale(lane3.p, track)).toBe(false);
    expect(freezeStale(run(lane3.p, ['auto.addClip', { track: lane3.results[0] as string, start: 0, length: 10, target: { base: under2, param: 'scale' }, kind: 'curve' }]).p, track)).toBe(true);
    // Refreezing with a new video takes a fresh signature; old files without one are never stale.
    const changed = run(p, ['comp.set', { comp: p.mainComp, seed: 9 }], ['media.add', { item: { ...fz, id: 'fz2' } }], ['track.freeze', { track, media: 'fz2', from: 0, to: 100 }]).p;
    expect(freezeStale(changed, track)).toBe(false);
    expect(changed.media.some((m) => m.id === 'fz')).toBe(false);
    const old = structuredClone(changed);
    delete main(old).tracks[0].frozen!.sig;
    expect(freezeStale(run(old, ['comp.set', { comp: p.mainComp, seed: 10 }]).p, track)).toBe(false);
  });

  it('track.flatten: the frozen video becomes the track\'s one clip; its clips, insert and their envelopes go', () => {
    const { p: p0, fx, track: lane } = setup();
    const track = main(p0).tracks[0].id;
    expect(() => runCommand(p0, 'track.flatten', { track })).toThrow(/isn't frozen/);
    const fz = { ...VID, id: 'fz', name: 'frozen', origin: 'freeze' as const };
    let p = run(p0,
      ['auto.addClip', { track: lane, start: 0, length: 10, target: { effect: fx.id, param: 'rx' }, kind: 'curve' }],
      ['media.add', { item: fz }], ['track.freeze', { track, media: 'fz', from: 10, to: 60 }]).p;
    const r = run(p, ['track.flatten', { track }]);
    p = r.p;
    const t = main(p).tracks[0];
    expect(t.frozen).toBeUndefined();
    expect(t.chain).toBeUndefined();
    expect(t.clips).toHaveLength(1);
    expect(t.clips[0]).toMatchObject({ id: r.results[0], kind: 'media', start: 10, length: 50, sources: [{ media: 'fz' }] });
    expect(p.media.find((m) => m.id === 'fz')).toMatchObject({ origin: 'resample', name: 'Track 1 (flattened)' });
    expect(main(p).automation.flatMap((a) => a.clips)).toHaveLength(0);
    expect(() => runCommand(p, 'clip.move', { clip: t.clips[0].id, start: 5 })).not.toThrow();
  });

  it('clip envelopes: automation of a clip\'s own effect moves, splits, copies and goes with the clip; trims leave it', () => {
    const { p: p0, track, fx } = setup();
    const clipId = firstClip(p0).id;
    let p = run(p0, ['clip.trim', { clip: clipId, edge: 'end', frame: 120 }], ['auto.addClip', { track, start: 0, length: 120, target: { effect: fx.id, param: 'rx' }, kind: 'curve' }]).p;
    const autos = (q: Project) => main(q).automation.flatMap((t) => t.clips).map((k) => ({ start: k.start, length: k.length, effect: (k.target as { effect: string }).effect }));
    // Move: the envelope moves with the clip (and is clamped at 0 like the clip).
    p = run(p, ['clip.move', { clip: clipId, start: 10 }]).p;
    expect(autos(p)).toEqual([{ start: 10, length: 120, effect: fx.id }]);
    // Trim the start: the content stays put, so the envelope stays.
    p = run(p, ['clip.trim', { clip: clipId, edge: 'start', frame: 20 }]).p;
    expect(autos(p)[0].start).toBe(10);
    // Split: the envelope splits at the cut and the second part drives the second clip's copy of the effect.
    const r = run(p, ['clip.split', { clip: clipId, frame: 60 }]);
    p = r.p;
    const second = locateClip(p, r.results[0] as string).clip, rgb2 = second.chain.find((f) => f.type === 'rgb')!;
    expect(rgb2.id).not.toBe(fx.id);
    expect(autos(p).sort((a, b) => a.start - b.start)).toEqual([{ start: 10, length: 50, effect: fx.id }, { start: 60, length: 70, effect: rgb2.id }]);
    // Duplicate the second clip: its envelope is copied (linked) after it, driving the copy's effect.
    const d = run(p, ['clip.duplicate', { clip: second.id }]);
    p = d.p;
    const dup = locateClip(p, d.results[0] as string).clip, rgb3 = dup.chain.find((f) => f.type === 'rgb')!;
    expect(autos(p).some((a) => a.effect === rgb3.id && a.start === dup.start)).toBe(true);
    // Delete the first clip: its envelope goes; the others stay.
    p = run(p, ['clip.remove', { clip: clipId }]).p;
    expect(autos(p).some((a) => a.effect === fx.id)).toBe(false);
    expect(autos(p).length).toBe(2);
    // Track automation (opacity) is absolute: it never follows a clip.
    const t2 = main(p).tracks[0].id;
    p = run(p, ['auto.addClip', { track, start: 0, length: 30, target: { track: t2, prop: 'opacity' }, kind: 'curve' }], ['clip.move', { clip: second.id, start: 100 }]).p;
    expect(main(p).automation.flatMap((t) => t.clips).find((k) => 'track' in k.target)!.start).toBe(0);
  });

  it('a curve clip starts flat at the slider value; presets cycle on the beat; points edit the shared pattern', () => {
    const { p: p0, track, fx } = setup();
    const r = run(p0, ['auto.addClip', { track, start: 0, length: 120, target: { effect: fx.id, param: 'rx' }, kind: 'curve' }]);
    let p = r.p;
    const id = r.results[0] as string, clip = locateAutoClip(p, id).clip;
    const pat = p.patterns[clip.pattern!];
    // rx is 14 in -120…120: (14 + 120) / 240.
    expect(pat.points.map((q) => q.v)).toEqual([134 / 240, 134 / 240]);
    p = run(p, ['auto.preset', { clip: id, preset: 'square', beats: 2 }]).p;
    // 120 BPM at 30 fps: 15 frames a beat, 30 frames a cycle.
    expect(p.patterns[clip.pattern!]).toMatchObject({ length: 30 });
    expect(locateAutoClip(p, id).clip.loop).toBe(true);
    const dup = run(p, ['auto.duplicateClip', { clip: id }]);
    p = dup.p;
    const copy = locateAutoClip(p, dup.results[0] as string).clip;
    expect(copy.pattern).toBe(clip.pattern);
    expect(patternUses(p, clip.pattern!)).toBe(2);
    p = run(p, ['auto.setPoints', { clip: dup.results[0] as string, points: [{ t: 0, v: 2, shape: 'nope', tension: 9 }] }]).p;
    expect(p.patterns[clip.pattern!].points).toEqual([{ t: 0, v: 1, shape: 'linear', tension: 1 }]);
    p = run(p, ['auto.makeUnique', { clip: dup.results[0] as string }]).p;
    expect(locateAutoClip(p, dup.results[0] as string).clip.pattern).not.toBe(clip.pattern);
  });

  it('audio clips follow an audio track; bad targets are refused', () => {
    const { p: p0, track, fx } = setup();
    expect(() => runCommand(p0, 'auto.addClip', { track, start: 0, length: 10, target: { effect: fx.id, param: 'rx' }, kind: 'audio' })).toThrow(/audio track/);
    expect(() => runCommand(p0, 'auto.addClip', { track, start: 0, length: 10, target: { effect: 'gone', param: 'rx' }, kind: 'curve' })).toThrow(/no longer exists/);
    const SONG = { id: 'song', name: 's.wav', hash: 'q', width: 0, height: 0, origin: 'file' as const, path: '/s.wav', audio: { duration: 4, sampleRate: 48000, channels: 2 } };
    let { p } = run(p0, ['media.add', { item: SONG }]);
    const at = run(p, ['audio.addTrack', { comp: p.mainComp }]);
    p = run(at.p, ['audio.addClip', { track: at.results[0] as string, start: 0, media: 'song' }]).p;
    const r = run(p, ['auto.addClip', { track, start: 0, length: 60, target: { track: main(p).tracks[0].id, prop: 'opacity' }, kind: 'audio', audio: { feature: 'bass', amount: -0.5 } }]);
    const clip = locateAutoClip(r.p, r.results[0] as string).clip;
    expect(clip.audio).toMatchObject({ track: at.results[0], feature: 'bass', amount: -0.5, attack: 10, release: 150 });
    expect(() => runCommand(r.p, 'auto.setClip', { clip: clip.id, audio: { feature: 'kazoo' } })).toThrow(/Unknown audio feature/);
  });

  it('move, trim (keeps the curve in place) and split', () => {
    const { p: p0, track, fx } = setup();
    const r = run(p0, ['auto.addClip', { track, start: 0, length: 60, target: { effect: fx.id, param: 'rx' }, kind: 'curve', preset: 'ramp up' }]);
    const id = r.results[0] as string;
    let p = run(r.p, ['auto.trimClip', { clip: id, edge: 'start', frame: 20 }]).p;
    expect(locateAutoClip(p, id).clip).toMatchObject({ start: 20, length: 40, offset: 20 });
    const sp = run(p, ['auto.splitClip', { clip: id, frame: 40 }]);
    p = sp.p;
    expect(locateAutoClip(p, sp.results[0] as string).clip).toMatchObject({ start: 40, length: 20, offset: 40 });
    p = run(p, ['auto.moveClip', { clip: id, start: 80 }]).p;
    expect(main(p).automation[0].clips.map((k) => k.start)).toEqual([40, 80]);
  });

  it('duplicating a comp re-targets its automation; v5 files open with none', () => {
    const { p: p0, track, fx } = setup();
    const p1 = run(p0, ['auto.addClip', { track, start: 0, length: 10, target: { effect: fx.id, param: 'rx' }, kind: 'curve' }]).p;
    const d = run(p1, ['comp.duplicate', { comp: p1.mainComp }]);
    const copy = d.p.comps.find((c) => c.id === d.results[0])!;
    const target = copy.automation[0].clips[0].target as { effect: string };
    expect(target.effect).not.toBe(fx.id);
    expect(copy.tracks[0].clips[0].chain.some((f) => f.id === target.effect)).toBe(true);
    const v5 = JSON.parse(JSON.stringify(toFile(newProject([IMG]), (x) => x)));
    v5.version = 5;
    delete v5.patterns;
    delete v5.comps[0].automation;
    const back = fromFile(JSON.stringify(v5), (x) => x);
    expect([main(back).automation, back.patterns]).toEqual([[], {}]);
  });
});

describe('editor trims (Resolve style)', () => {
  /** Three touching image clips: [0,10) [10,20) [20,30) on one track, plus the video for in-point checks. */
  const setup = () => {
    let p = newProject([IMG]);
    p = run(p, ['media.add', { item: VID }], ['comp.set', { comp: p.mainComp, frames: 100, fps: 25 }]).p;
    const t = main(p).tracks[0].id;
    p = run(p, ['clip.remove', { clip: firstClip(p).id }]).p;
    const r = run(p,
      ['clip.addMedia', { track: t, start: 0, source: { media: 'img' }, length: 10 }],
      ['clip.addMedia', { track: t, start: 10, source: { media: 'vid', in: 1 }, length: 10 }],
      ['clip.addMedia', { track: t, start: 20, source: { media: 'img' }, length: 10 }]);
    return { p: r.p, t, ids: r.results as string[] };
  };
  const spans = (p: Project) => main(p).tracks[0].clips.map((k) => [k.start, k.length]);

  it('ripple trim moves later clips', () => {
    const { p, ids } = setup();
    expect(spans(run(p, ['clip.rippleTrim', { clip: ids[0], edge: 'end', frames: 4 }]).p)).toEqual([[0, 6], [6, 10], [16, 10]]);
    const head = run(p, ['clip.rippleTrim', { clip: ids[1], edge: 'start', frames: 5 }]).p;
    expect(spans(head)).toEqual([[0, 10], [10, 5], [15, 10]]);
    expect(inOf(locateClip(head, ids[1]).clip, 0)).toBeCloseTo(1.2);
  });

  it('roll moves an edit point, slide moves a clip between its neighbours', () => {
    const { p, ids } = setup();
    const rolled = run(p, ['clip.roll', { clip: ids[0], edge: 'end', frames: 3 }]).p;
    expect(spans(rolled)).toEqual([[0, 13], [13, 7], [20, 10]]);
    expect(inOf(locateClip(rolled, ids[1]).clip, 0)).toBeCloseTo(1.12);
    expect(() => runCommand(p, 'clip.roll', { clip: ids[0], edge: 'start', frames: 1 })).toThrow(/no clip on the other side/);
    const slid = run(p, ['clip.slide', { clip: ids[1], frames: -4 }]).p;
    expect(spans(slid)).toEqual([[0, 6], [6, 10], [16, 14]]);
    expect(inOf(locateClip(slid, ids[1]).clip, 0)).toBe(1);
    expect(spans(run(p, ['clip.slide', { clip: ids[1], frames: 99 }]).p)).toEqual([[0, 19], [19, 10], [29, 1]]);
  });

  it('nudge, replace, enable, colour and lock', () => {
    const { p, t, ids } = setup();
    expect(spans(run(p, ['clips.nudge', { clips: [ids[2]], frames: 5 }]).p)).toEqual([[0, 10], [10, 10], [25, 10]]);
    const rep = run(p, ['clip.replace', { clip: ids[1], source: { media: 'img' } }]).p;
    expect(locateClip(rep, ids[1]).clip).toMatchObject({ start: 10, length: 10, sources: [{ media: 'img' }] });
    const set = run(p, ['clip.set', { clip: ids[0], disabled: true, color: 'teal' }]).p;
    expect(locateClip(set, ids[0]).clip).toMatchObject({ disabled: true, color: 'teal' });
    const locked = run(p, ['track.set', { track: t, locked: true }]).p;
    for (const [n, a] of [['clip.move', { clip: ids[0], start: 50 }], ['clip.split', { clip: ids[0], frame: 5 }], ['clip.rippleTrim', { clip: ids[0], edge: 'end', frames: 1 }], ['clip.addMedia', { track: t, start: 60, source: { media: 'img' } }]] as const)
      expect(() => runCommand(locked, n, a as Record<string, unknown>), n).toThrow(/locked/);
    expect(spans(run(locked, ['clips.nudge', { clips: [ids[0]], frames: 3 }]).p)).toEqual(spans(locked));
  });
});

describe('auto-select (Resolve)', () => {
  const SONG = { id: 'song', name: 'song.wav', hash: 'qs', width: 0, height: 0, origin: 'file' as const, path: '/a/song.wav', audio: { duration: 8, sampleRate: 48000, channels: 2 } };
  /**
   * Track A (top): [0,10) [10,20) [20,30). Track B under it: one video clip [0,40) (in 0). A song [0,60) on an
   * audio track. B and the song are auto-selected.
   */
  const setup = () => {
    let p = newProject([IMG]);
    p = run(p, ['media.add', { item: VID }], ['media.add', { item: SONG }], ['comp.set', { comp: p.mainComp, frames: 100, fps: 25 }]).p;
    const a = main(p).tracks[0].id;
    p = run(p, ['clip.remove', { clip: firstClip(p).id }]).p;
    const r = run(p,
      ['clip.addMedia', { track: a, start: 0, source: { media: 'img' }, length: 10 }],
      ['clip.addMedia', { track: a, start: 10, source: { media: 'img' }, length: 10 }],
      ['clip.addMedia', { track: a, start: 20, source: { media: 'img' }, length: 10 }],
      ['track.add', { comp: p.mainComp, index: 1, name: 'B' }]);
    p = r.p;
    const ids = r.results.slice(0, 3) as string[], b = r.results[3] as string;
    const r2 = run(p, ['clip.addMedia', { track: b, start: 0, source: { media: 'vid' }, length: 40 }], ['audio.addTrack', { comp: p.mainComp, name: 'Song' }]);
    p = r2.p;
    const vid = r2.results[0] as string, snd = r2.results[1] as string;
    const r3 = run(p, ['audio.addClip', { track: snd, start: 0, media: 'song', length: 60 }], ['track.set', { track: b, autoSelect: true }], ['audio.setTrack', { track: snd, autoSelect: true }]);
    return { p: r3.p, a, b, snd, ids, vid, song: r3.results[0] as string };
  };
  const spansOf = (p: Project, i: number) => main(p).tracks[i].clips.map((k) => [k.start, k.length]);
  const sound = (p: Project) => main(p).audio[0].clips.map((k) => [k.start, k.length, +k.in.toFixed(2)]);

  it('a ripple delete takes the same frames out of the auto-selected tracks, cutting what spans them', () => {
    const { p, ids, vid } = setup();
    const d = run(p, ['clip.rippleDelete', { clip: ids[1] }]).p;
    expect(spansOf(d, 0)).toEqual([[0, 10], [10, 10]]);
    // The video [0,40) loses frames 10–20: a head [0,10) and a tail that continues from its 20th frame (0.8 s in).
    expect(spansOf(d, 1)).toEqual([[0, 10], [10, 20]]);
    const tail = main(d).tracks[1].clips[1];
    expect(tail.id).not.toBe(vid);
    expect(inOf(tail, 0)).toBeCloseTo(0.8);
    expect(sound(d)).toEqual([[0, 10, 0], [10, 40, 0.8]]);
  });

  it('a ripple trim and closing a gap do the same; extending opens the frames instead', () => {
    const { p, a, ids } = setup();
    const t = run(p, ['clip.rippleTrim', { clip: ids[2], edge: 'start', frames: 5 }]).p;
    expect(spansOf(t, 0)).toEqual([[0, 10], [10, 10], [20, 5]]);
    expect(spansOf(t, 1)).toEqual([[0, 25], [25, 10]]);
    expect(sound(t)).toEqual([[0, 25, 0], [25, 30, 1.2]]);
    // Extending the last clip's head by 5 frames opens 5 frames at its old end (30): nothing there on B, the song is split around it.
    const x = run(p, ['clip.rippleTrim', { clip: ids[2], edge: 'start', frames: -5 }]).p;
    expect(spansOf(x, 0)).toEqual([[0, 10], [10, 10], [20, 15]]);
    expect(spansOf(x, 1)).toEqual([[0, 30], [35, 10]]);
    expect(sound(x)).toEqual([[0, 30, 0], [35, 30, 1.2]]);
    const g = run(p, ['clip.remove', { clip: ids[1] }], ['gap.close', { track: a, frame: 15 }]).p;
    expect(spansOf(g, 0)).toEqual([[0, 10], [10, 10]]);
    expect(spansOf(g, 1)).toEqual([[0, 10], [10, 20]]);
  });

  it('an insert pushes the auto-selected tracks too; locked tracks and tracks without it stay put', () => {
    const { p, a, b, snd } = setup();
    const i = run(p, ['clip.addMedia', { track: a, start: 10, source: { media: 'img' }, length: 5, insert: true }]).p;
    expect(spansOf(i, 0)).toEqual([[0, 10], [10, 5], [15, 10], [25, 10]]);
    expect(spansOf(i, 1)).toEqual([[0, 10], [15, 30]]);
    expect(inOf(main(i).tracks[1].clips[1], 0)).toBeCloseTo(0.4);
    expect(sound(i)).toEqual([[0, 10, 0], [15, 50, 0.4]]);
    const off = run(p, ['track.set', { track: b, locked: true }], ['audio.setTrack', { track: snd, autoSelect: false }], ['clip.rippleDelete', { clip: main(p).tracks[0].clips[0].id }]).p;
    expect(spansOf(off, 1)).toEqual([[0, 40]]);
    expect(sound(off)).toEqual([[0, 60, 0]]);
    expect(main(off).audio[0].autoSelect).toBeUndefined();
  });
});

describe('macros', () => {
  it('add, map (one macro per setting, range kept when remapped), set, unmap, remove; a gone setting drops off', () => {
    let p = newProject([IMG]);
    const fx = firstClip(p).chain.find((f) => f.type === 'rgb')!, clip = firstClip(p).id;
    const r = run(p, ['macro.add', { comp: p.mainComp, name: 'Glitch' }], ['macro.add', { comp: p.mainComp }]);
    p = r.p;
    const [m1, m2] = r.results as string[];
    expect(main(p).macros!.map((m) => [m.name, m.value])).toEqual([['Glitch', 0], ['Macro 2', 0]]);
    expect(run(p, ['macro.map', { macro: m1, target: { effect: fx.id, param: 'rx' } }]).results[0]).toBe('Red X');
    p = run(p, ['macro.map', { macro: m1, target: { effect: fx.id, param: 'rx' }, lo: 0.2, hi: 0.8 }], ['macro.map', { macro: m1, target: { base: clip, param: 'scale' } }]).p;
    expect(main(p).macros![0].maps).toEqual([{ target: { effect: fx.id, param: 'rx' }, lo: 0.2, hi: 0.8 }, { target: { base: clip, param: 'scale' }, lo: 0, hi: 1 }]);
    // Mapping the setting to the other macro moves it, keeping its range unless given.
    p = run(p, ['macro.map', { macro: m2, target: { effect: fx.id, param: 'rx' } }]).p;
    expect(main(p).macros![0].maps.map((x) => x.target)).toEqual([{ base: clip, param: 'scale' }]);
    expect(main(p).macros![1].maps).toEqual([{ target: { effect: fx.id, param: 'rx' }, lo: 0.2, hi: 0.8 }]);
    expect(() => runCommand(p, 'macro.map', { macro: m1, target: { macro: m2 } })).toThrow(/can't turn another macro/);
    expect(() => runCommand(p, 'macro.map', { macro: m1, target: { effect: 'nope', param: 'rx' } })).toThrow();
    expect(() => runCommand(p, 'macro.unmap', { macro: m1, target: { effect: fx.id, param: 'rx' } })).toThrow(/isn't mapped/);
    p = run(p, ['macro.set', { macro: m2, value: 0.5, name: 'Split' }]).p;
    expect(main(p).macros![1]).toMatchObject({ name: 'Split', value: 0.5 });
    // Removing the effect drops its mapping; removing a macro leaves the settings where they are.
    p = run(p, ['effect.remove', { effect: fx.id }]).p;
    expect(main(p).macros![1].maps).toEqual([]);
    p = run(p, ['macro.remove', { macro: m2 }], ['macro.remove', { macro: m1 }]).p;
    expect(main(p).macros).toBeUndefined();
    const full = [...Array(8)].reduce((q: Project) => run(q, ['macro.add', { comp: q.mainComp }]).p, p);
    expect(() => runCommand(full, 'macro.add', { comp: p.mainComp })).toThrow(/at most 8/);
  });
});

describe('timing', () => {
  const tempo = { bpm: 120, offset: 0.5, beatsPerBar: 4 };
  it('beat grid and labels', () => {
    // 120 bpm at 30 fps: 15 frames a beat, first downbeat at frame 15.
    expect(gridLines(tempo, 30, 0, 80, 'beat').map((g) => g.frame)).toEqual([0, 15, 30, 45, 60, 75]);
    expect(gridLines(tempo, 30, 0, 200, 'bar').map((g) => g.frame)).toEqual([15, 75, 135, 195]);
    expect(barBeat(tempo, 30, 15)).toBe('1.1');
    expect(barBeat(tempo, 30, 60)).toBe('1.4');
    expect(barBeat(tempo, 30, 75)).toBe('2.1');
  });
  it('snaps to beats, bars, markers and edges', () => {
    const comp = { fps: 30, frames: 300 } as never;
    const base = { comp, tempo, markers: [{ id: 'm', frame: 52, name: '' }], playhead: 200, edges: [100], tolerance: 4 };
    expect(snap(33, { ...base, mode: 'beats' })).toBe(30);
    expect(snap(33, { ...base, mode: 'off' })).toBe(33);
    expect(snap(70, { ...base, mode: 'bars' })).toBe(75);
    expect(snap(54, { ...base, mode: 'frames' })).toBe(52);
    expect(snap(98, { ...base, mode: 'frames' })).toBe(100);
    expect(snap(90, { ...base, mode: 'frames' })).toBe(90);
  });
  it('tap tempo', () => {
    expect(tapTempo([0, 500])).toBeNull();
    expect(tapTempo([0, 500, 1000, 1500])).toBe(120);
  });
});

describe('LFO animators', () => {
  it('param.animate adds, merges, survives save and removes an animator', () => {
    let p = newProject([IMG]);
    const fx = firstClip(p).chain.find((f) => f.type === 'rgb')!, clip = firstClip(p).id;
    p = run(p, ['param.animate', { effect: fx.id, param: 'rx', lfo: { shape: 'triangle', rate: 2 } }], ['param.animate', { effect: fx.id, param: 'rx', lfo: { max: 5 } }]).p;
    const l = firstClip(p).chain.find((f) => f.id === fx.id)!.anim!.rx;
    expect(l).toMatchObject({ shape: 'triangle', rate: 2, max: 1, min: 0 });
    expect(() => runCommand(p, 'param.animate', { effect: fx.id, param: 'rx', lfo: { shape: 'wobble' } })).toThrow(/shape/);
    p = run(p, ['param.animate', { clip, param: 'alpha', lfo: {} }]).p;
    expect(firstClip(p).baseAnim?.alpha.shape).toBe('sine');
    const back = fromFile(JSON.stringify(toFile(p, (a) => a)), (r) => r);
    expect(firstClip(back).chain.find((f) => f.id === fx.id)!.anim!.rx.rate).toBe(2);
    p = run(p, ['param.animate', { effect: fx.id, param: 'rx', lfo: null }]).p;
    expect(firstClip(p).chain.find((f) => f.id === fx.id)!.anim).toBeUndefined();
  });
});

describe('triggers', () => {
  it('add, change and remove; targets are checked; survives save', () => {
    let p = newProject([IMG]);
    const fx = firstClip(p).chain[0].id;
    const r = run(p, ['trigger.add', { comp: p.mainComp, trigger: { source: 'onset', action: 'gate', effect: fx } }]);
    p = r.p;
    const id = r.results[0] as string;
    expect(main(p).triggers![0]).toMatchObject({ source: 'onset', action: 'gate', effect: fx, hold: 4, every: 1 });
    p = run(p, ['trigger.set', { trigger: id, set: { action: 'recipe', clip: firstClip(p).id, recipes: ['Classic mosh', 'nope'] } }]).p;
    expect(main(p).triggers![0]).toMatchObject({ action: 'recipe', recipes: ['Classic mosh'] });
    expect(main(p).triggers![0].effect).toBeUndefined();
    expect(() => runCommand(p, 'trigger.set', { trigger: id, set: { clip: 'missing' } })).toThrow();
    expect(fromFile(JSON.stringify(toFile(p, (a) => a)), (x) => x).comps[0].triggers![0].action).toBe('recipe');
    p = run(p, ['trigger.remove', { trigger: id }]).p;
    expect(main(p).triggers).toBeUndefined();
  });
});

describe('node graphs', () => {
  it('a graph is an add-on: the clip keeps its sources, base mix and chain, and the rack commands still edit them', () => {
    let p = newProject([IMG]);
    const clip = firstClip(p).id, types = firstClip(p).chain.map((f) => f.type), rgb = firstClip(p).chain.find((f) => f.type === 'rgb')!.id;
    p = run(p, ['clip.toGraph', { clip }]).p;
    const g = firstClip(p).graph!;
    expect(g.nodes.map((n) => [n.kind, !!n.linked])).toEqual([['mix', true], ['stack', true], ['output', false]]);
    expect(firstClip(p).chain.map((f) => f.type)).toEqual(types);
    // Rack-style edits go to the clip as before.
    p = run(p, ['param.set', { effect: rgb, key: 'rx', value: 33 }], ['effect.add', { target: clip, type: 'wave' }]).p;
    expect(firstClip(p).chain.at(-1)!.type).toBe('wave');
    // Linked nodes stay; extra nodes come and go.
    const stack = g.nodes.find((n) => n.kind === 'stack')!.id, out = g.nodes.find((n) => n.kind === 'output')!.id;
    expect(() => runCommand(p, 'node.remove', { node: stack })).toThrow(/clip itself/);
    const r = run(p, ['node.add', { graph: clip, kind: 'delay', set: { frames: 3 } }]);
    p = r.p;
    const delay = r.results[0] as string;
    p = run(p, ['node.connect', { from: stack, to: delay, port: 0 }], ['node.connect', { from: delay, to: out, port: 0 }]).p;
    expect(() => runCommand(p, 'node.connect', { from: delay, to: stack, port: 0 })).toThrow(/loop/);
    expect(() => runCommand(p, 'clip.toStack', { clip })).toThrow(/extra nodes/);
    // Saved, reopened and duplicated intact (fresh node ids on the copy).
    const back = fromFile(JSON.stringify(toFile(p, (x) => x)), (x) => x);
    expect(firstClip(back).graph!.nodes.find((n) => n.kind === 'delay')!.frames).toBe(3);
    const dup = run(p, ['clip.duplicate', { clip }]);
    const copy = main(dup.p).tracks[0].clips.find((k) => k.id !== clip)!;
    expect(copy.graph!.nodes.some((n) => firstClip(p).graph!.nodes.some((m) => m.id === n.id))).toBe(false);
    // Take the delay out again and the graph can go: the clip is just as it was.
    p = run(p, ['node.remove', { node: delay }], ['node.connect', { from: stack, to: out, port: 0 }], ['clip.toStack', { clip }]).p;
    expect(firstClip(p).graph).toBeUndefined();
    expect(firstClip(p).chain.find((f) => f.id === rgb)!.params.rx).toBe(33);
  });

  it('extra mix nodes take base.set and animators', () => {
    let p = newProject([IMG]);
    const clip = firstClip(p).id;
    p = run(p, ['clip.toGraph', { clip }]).p;
    const r = run(p, ['node.add', { graph: clip, kind: 'mix' }]);
    p = run(r.p, ['base.set', { clip: r.results[0], key: 'count', value: 9 }], ['param.animate', { clip: r.results[0], param: 'count', lfo: {} }]).p;
    const mix = firstClip(p).graph!.nodes.find((n) => n.id === r.results[0])!;
    expect([mix.base!.count, mix.baseAnim!.count.shape]).toEqual([9, 'sine']);
  });

  it('final chain graph keeps the final chain', () => {
    let p = newProject([IMG]);
    p = run(p, ['effect.add', { target: `final:${p.mainComp}`, type: 'noise' }], ['final.toGraph', { comp: p.mainComp }]).p;
    expect(main(p).finalGraph!.nodes.map((n) => n.kind)).toEqual(['source', 'stack', 'output']);
    expect(main(p).finalChain.map((f) => f.type)).toEqual(['noise']);
    p = run(p, ['final.toStack', { comp: p.mainComp }]).p;
    expect(main(p).finalGraph).toBeUndefined();
  });
});

describe('splitting stacks', () => {
  it('split the clip chain into an extra stack and join it back', () => {
    let p = newProject([IMG]);
    const clip = firstClip(p).id, types = firstClip(p).chain.map((f) => f.type);
    p = run(p, ['clip.toGraph', { clip }]).p;
    const stack = firstClip(p).graph!.nodes.find((n) => n.kind === 'stack')!.id;
    const r = run(p, ['node.split', { node: stack, at: 2 }]);
    p = r.p;
    const g = firstClip(p).graph!, second = r.results[0] as string;
    // The clip keeps the first two effects; the rest live in the new stack, wired after it.
    expect(firstClip(p).chain.map((f) => f.type)).toEqual(types.slice(0, 2));
    expect(g.nodes.find((n) => n.id === second)!.chain!.map((f) => f.type)).toEqual(types.slice(2));
    expect(g.edges.some((e) => e.from === stack && e.to === second && e.port === 0)).toBe(true);
    expect(g.edges.find((e) => e.to === g.nodes.find((n) => n.kind === 'output')!.id)!.from).toBe(second);
    expect(() => runCommand(p, 'node.split', { node: stack, at: 0 })).toThrow();
    p = run(p, ['node.join', { node: stack }]).p;
    expect(firstClip(p).chain.map((f) => f.type)).toEqual(types);
    expect(firstClip(p).graph!.nodes.filter((n) => n.kind === 'stack')).toHaveLength(1);
    p = run(p, ['clip.toStack', { clip }]).p;
    expect(firstClip(p).graph).toBeUndefined();
  });
});

describe('MIDI and OSC controls', () => {
  it('map, re-learn, change, save and remove', () => {
    let p = newProject([IMG]);
    const fx = firstClip(p).chain.find((f) => f.type === 'rgb')!.id;
    const target = { effect: fx, param: 'rx' };
    let r = run(p, ['control.add', { source: { kind: 'cc', channel: 1, number: 74 }, target }]);
    p = r.p;
    const id = r.results[0] as string;
    expect(p.controls).toEqual([{ id, source: { kind: 'cc', channel: 1, number: 74 }, target, min: 0, max: 1 }]);
    // Learning the same source onto the same target again replaces the mapping.
    r = run(p, ['control.add', { source: { kind: 'cc', channel: 1, number: 74 }, target, min: 0.2 }]);
    p = r.p;
    expect(p.controls).toHaveLength(1);
    p = run(p, ['control.add', { source: { kind: 'osc', address: '/moshpit/rx' }, target }]).p;
    p = run(p, ['control.set', { id: r.results[0], set: { max: 0.5 } }]).p;
    expect(p.controls!.map((c) => [c.source.kind, c.min, c.max])).toEqual([['cc', 0.2, 0.5], ['osc', 0, 1]]);
    expect(() => runCommand(p, 'control.add', { source: { kind: 'cc', channel: 0, number: 1 }, target })).toThrow(/channels/);
    expect(() => runCommand(p, 'control.add', { source: { kind: 'osc', address: 'x' }, target })).toThrow(/starts with/);
    expect(() => runCommand(p, 'control.add', { source: { kind: 'osc', address: '/x' }, target: { effect: fx, param: 'nope' } })).toThrow(/can't be controlled/);
    expect(fromFile(JSON.stringify(toFile(p, (x) => x)), (x) => x).controls).toHaveLength(2);
    for (const c of p.controls!) p = run(p, ['control.remove', { id: c.id }]).p;
    expect(p.controls).toBeUndefined();
  });

  it('live trigger sources and effect.reseed', () => {
    let p = newProject([IMG]);
    const fx = firstClip(p).chain[0];
    const r = run(p, ['trigger.add', { comp: p.mainComp, trigger: { source: 'midi note', note: 36, channel: 10, action: 'reseed', effect: fx.id } }], ['trigger.add', { comp: p.mainComp, trigger: { source: 'osc', action: 'toggle', effect: fx.id } }]);
    p = r.p;
    expect(main(p).triggers!.map((t) => [t.source, t.note, t.channel, t.address])).toEqual([['midi note', 36, 10, undefined], ['osc', undefined, undefined, '/moshpit/hit']]);
    const before = firstClip(p).chain[0].seedKey ?? fx.id;
    p = run(p, ['effect.reseed', { effect: fx.id }]).p;
    expect(firstClip(p).chain[0].seedKey).not.toBe(before);
  });
});

describe('linked picture and sound', () => {
  it('move, trim, split and delete follow each other; copies and unlinked clips edit alone', () => {
    let { p } = run(newProject([IMG]), ['media.add', { item: VID }]);
    const t = main(p).tracks[0].id;
    const r = run(p, ['clip.addMedia', { track: t, start: 0, source: { media: 'vid' } }], ['audio.addTrack', { comp: p.mainComp }]);
    p = r.p;
    const [v, at] = r.results as string[];
    const len = locateClip(p, v).clip.length;
    const a = run(p, ['audio.addClip', { track: at, start: 0, media: 'vid', length: len }]);
    p = run(a.p, ['clip.link', { clip: v, audio: a.results[0] }]).p;
    const sound = () => main(p).audio[0].clips.map((k) => [k.start, k.length, +k.in.toFixed(2)]);

    p = run(p, ['clip.move', { clip: v, start: 30 }]).p;
    expect(sound()).toEqual([[30, len, 0]]);
    p = run(p, ['audio.trimClip', { clip: a.results[0], edge: 'start', frame: 40 }]).p;
    expect(locateClip(p, v).clip).toMatchObject({ start: 40, length: len - 10 });
    expect(sound()).toEqual([[40, len - 10, 10 / main(p).fps].map((x) => +x.toFixed(2))]);
    p = run(p, ['clip.split', { clip: v, frame: 50 }]).p;
    expect(sound().map((x) => x[0])).toEqual([40, 50]);
    const halves = main(p).audio[0].clips;
    expect(halves[0].link).not.toBe(halves[1].link);
    p = run(p, ['clip.remove', { clip: v }]).p;
    expect(sound().map((x) => x[0])).toEqual([50]);

    // Unlinked: the sound stays put.
    const second = main(p).tracks[0].clips.find((k) => k.start === 50)!.id;
    p = run(p, ['clip.unlink', { clip: second }], ['clip.move', { clip: second, start: 90 }]).p;
    expect(sound().map((x) => x[0])).toEqual([50]);
    expect(main(p).audio[0].clips[0].link).toBeUndefined();
  });
});

describe('track groups', () => {
  it('group moves tracks into a comp behind one clip; its chain runs on top; ungroup puts them back', () => {
    let { p } = run(newProject([IMG]), ['media.add', { item: VID }]);
    const t1 = main(p).tracks[0].id;
    const r = run(p, ['track.add', { comp: p.mainComp, name: 'Over' }]);
    p = r.p;
    const t2 = r.results[0] as string;
    p = run(p, ['comp.set', { comp: p.mainComp, frames: 100 }], ['clip.addMedia', { track: t2, start: 20, source: { media: 'vid' }, length: 50 }]).p;
    const g = run(p, ['track.group', { comp: p.mainComp, tracks: [t1, t2] }]);
    p = g.p;
    const clipId = g.results[0] as string;
    expect(p.comps.length).toBe(2);
    const inner = p.comps[1];
    expect(inner.name).toBe('Group 1');
    // In comp order: the added track is on top.
    expect(inner.tracks.map((t) => t.id)).toEqual([t2, t1]);
    expect(inner.frames).toBe(100);
    expect(main(p).tracks.length).toBe(1);
    const clip = locateClip(p, clipId).clip;
    // Spans the grouped clips: the still from 0 to 100 and the video from 20 to 70.
    expect([clip.start, clip.length]).toEqual([0, 100]);
    expect(clip.sources).toEqual([{ comp: inner.id, in: 0 }]);
    expect(groupOf(p, clipId)?.inner).toBe(inner.id);
    // Effects go on the group clip like any other.
    p = run(p, ['effect.add', { target: clipId, type: 'rgb' }]).p;
    expect(locateClip(p, clipId).clip.chain[0].type).toBe('rgb');
    // Moved group, then ungrouped: the tracks come back, shifted with it, and the comp goes.
    p = run(p, ['clip.move', { clip: clipId, start: 10 }]).p;
    const u = run(p, ['track.ungroup', { clip: clipId }]);
    p = u.p;
    expect(p.comps.length).toBe(1);
    expect(main(p).tracks.length).toBe(2);
    expect(main(p).tracks.map((t) => t.name)).toEqual(['Over', 'Track 1']);
    expect(main(p).tracks[0].clips[0].start).toBe(30);
    // A comp used twice is not a group.
    const r2 = run(p, ['comp.add', { name: 'Shared' }]);
    p = r2.p;
    const shared = r2.results[0] as string, t = main(p).tracks[0].id;
    p = run(p, ['clip.add', { track: t, start: 0, length: 10, sources: [{ comp: shared }] }], ['clip.add', { track: t, start: 10, length: 10, sources: [{ comp: shared }] }]).p;
    expect(groupOf(p, main(p).tracks[0].clips.at(-1)!.id)).toBeNull();
    expect(() => runCommand(p, 'track.ungroup', { clip: main(p).tracks[0].clips.at(-1)!.id })).toThrow(/Only a group/);
  });
});
