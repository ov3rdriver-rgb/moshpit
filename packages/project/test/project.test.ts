import { describe, expect, it } from 'vitest';
import {
  barBeat, COMMANDS, fromFile, gridLines, locateClip, migrate, newProject, PROJECT_VERSION, runCommand, snap, tapTempo, toFile, type Project,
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
    expect(locateClip(p, id).clip.sources[0].in).toBeCloseTo(1);
    p = run(p, ['clip.move', { clip: id, start: 100 }]).p;
    expect(firstClip(p).length).toBe(100);
    const s = run(p, ['clip.split', { clip: id, frame: 120 }]);
    p = s.p;
    const a = locateClip(p, id).clip, b = locateClip(p, s.results[0] as string).clip;
    expect([a.start, a.length, b.start, b.length]).toEqual([100, 20, 120, 45]);
    expect(b.sources[0].in).toBeCloseTo(1 + 20 / 25);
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
