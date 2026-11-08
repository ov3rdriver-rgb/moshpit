// Extra command scenarios for the native port's oracle (oracle/trace.setup.ts records every call): the commands
// the project tests don't run, and edge cases (locks, frozen and return tracks, links, envelopes, groups,
// validation). Errors are part of the reference, so a failing step is recorded and the script goes on.
import { describe, it } from 'vitest';
import { newProject, runCommand, type Project } from '../src';

const IMG = { id: 'img', name: 'a.png', hash: 'h1', width: 400, height: 300, origin: 'file' as const, path: '/art/a.png' };
const IMG2 = { id: 'img2', name: 'b.png', hash: 'h2', width: 300, height: 400, origin: 'file' as const, path: '/art/b.png' };
const VID = {
  id: 'vid', name: 'clip.mp4', hash: 'qh', width: 640, height: 360, origin: 'file' as const, path: '/art/clip.mp4',
  video: { fps: 25, duration: 4, frames: 100, hasAudio: true },
};
const VID2 = { ...VID, id: 'vid2', name: 'other.mp4', hash: 'qh2' };
const SONG = { id: 'song', name: 'song.wav', hash: 'qs', width: 0, height: 0, origin: 'file' as const, path: '/a/song.wav', audio: { duration: 8, sampleRate: 48000, channels: 2 } };
const GEN = { id: 'gen', name: 'Text', hash: 'g', width: 64, height: 64, origin: 'generator' as const, generator: { type: 'text', params: { size: 100 } } };
const FROZEN = { ...VID, id: 'frz', name: 'frozen.mov', hash: 'fz', origin: 'resample' as const };

/** A project being edited: each step runs a command; a failing step is recorded and leaves the project as it was. */
class Script {
  constructor(public p: Project) {}
  do(name: string, args: Record<string, unknown> = {}): unknown {
    try {
      const r = runCommand(this.p, name, args);
      this.p = r.project;
      return r.result;
    } catch {
      return undefined;
    }
  }
  get main() {
    return this.p.comps.find((c) => c.id === this.p.mainComp)!;
  }
  track(i = 0) {
    return this.main.tracks[i].id;
  }
}

const video = () => {
  const s = new Script(newProject([]));
  for (const m of [IMG, IMG2, VID, VID2, SONG, GEN, FROZEN]) s.do('media.add', { item: m });
  s.do('comp.set', { comp: s.p.mainComp, frames: 200, fps: 25 });
  return s;
};

describe('uncovered commands', () => {
  it('media, comps, sources, effects, markers', () => {
    const s = video();
    s.do('media.relink', { media: 'img', item: { ...IMG, path: '/new/a.png', hash: 'h9' } });
    s.do('media.relink', { media: 'nope', item: IMG });
    const c2 = s.do('comp.add', { name: 'B' }) as string;
    s.do('comp.setMain', { comp: c2 });
    s.do('comp.setMain', { comp: 'missing' });
    s.do('comp.setMain', { comp: s.p.comps[0].id });
    const k = s.main.tracks[0].clips[0].id;
    s.do('source.add', { clip: k, source: { media: 'img' } });
    s.do('source.add', { clip: k, source: { media: 'vid', in: 1 }, index: 0 });
    s.do('source.add', { clip: k, source: { below: true } });
    s.do('source.move', { clip: k, index: 0, delta: 1 });
    s.do('source.move', { clip: k, index: 0, delta: -1 });
    s.do('source.move', { clip: k, index: 2, delta: 5 });
    s.do('source.set', { clip: k, index: 1, in: 2.5 });
    s.do('source.set', { clip: k, index: 2, in: 1 });
    s.do('source.set', { clip: k, index: 0, source: { media: 'img2' } });
    s.do('source.set', { clip: k, index: 9, in: 1 });
    s.do('source.set', { clip: k, index: 0, source: { media: 'song' } });
    s.do('source.remove', { clip: k, index: 2 });
    s.do('source.remove', { clip: k, index: 7 });
    s.do('resample.apply', { clip: k, media: 'vid2', mode: 'first' });
    s.do('resample.apply', { clip: k, media: 'vid2', mode: 'add' });
    s.do('resample.apply', { clip: k, media: 'img', mode: 'replace' });
    const m = s.do('clip.addMedia', { track: s.track(), start: 120, source: { media: 'vid' } }) as string;
    s.do('resample.apply', { clip: m, media: 'vid2', mode: 'add' });
    s.do('source.remove', { clip: s.do('clip.addMedia', { track: s.track(), start: 190, source: { media: 'img' }, length: 5 }) as string, index: 0 });
    const chain = s.main.tracks[0].clips[0].chain.map((f) => f.id);
    s.do('effect.move', { effect: chain[0], delta: 2 });
    s.do('effect.move', { effect: chain[0], delta: -9 });
    const dup = s.do('effect.duplicate', { effect: chain[1] }) as string;
    s.do('effect.set', { effect: dup, on: false, seedMode: { kind: 'everyN', n: 2.6 } });
    s.do('effect.duplicate', { effect: dup });
    s.do('effect.set', { effect: dup, seedMode: { kind: 'onset', track: 'x' } });
    s.do('effect.set', { effect: dup, seedMode: { kind: 'sometimes' } });
    s.do('param.set', { effect: dup, key: 'nope', value: 1 });
    const fx = s.do('effect.add', { target: `track:${s.track()}`, type: 'rgb', params: { rx: 999 } }) as string;
    s.do('effect.add', { target: `final:${s.p.mainComp}`, type: 'noise', index: 0 });
    s.do('effect.move', { effect: fx, delta: 1 });
    s.do('effect.remove', { effect: fx });
    const mk = s.do('marker.add', { frame: 40 }) as string;
    const sec = s.do('marker.add', { frame: 10, length: 20, color: 'teal' }) as string;
    s.do('marker.set', { marker: mk, frame: 5, name: 'Drop', length: 8, color: 'pink' });
    s.do('marker.set', { marker: sec, length: 0, color: 'none' });
    s.do('marker.set', { marker: 'mk_nope', frame: 1 });
    s.do('marker.remove', { marker: mk });
    s.do('tempo.set', { bpm: 128, offset: 0.25, beatsPerBar: 3 });
  });

  it('audio, automation and node edits', () => {
    const s = video();
    const at = s.do('audio.addTrack', { comp: s.p.mainComp }) as string;
    const a1 = s.do('audio.addClip', { track: at, start: 0, media: 'song' }) as string;
    s.do('audio.addClip', { track: at, start: 40, media: 'vid', in: 1, gain: 0.5 });
    s.do('audio.addClip', { track: at, start: 0, media: 'img' });
    s.do('audio.addClip', { track: at, start: 0, media: 'song', in: 9 });
    s.do('audio.setClip', { clip: a1, fadeIn: 12, fadeOut: 500, gain: 2 });
    s.do('audio.setClip', { clip: a1, fadeIn: 0, speed: 2, reverse: true });
    s.do('audio.setClip', { clip: a1, speed: 1, reverse: false });
    s.do('audio.removeClip', { clip: a1 });
    s.do('audio.removeClip', { clip: 'aclip_nope' });
    const at2 = s.do('audio.addTrack', { comp: s.p.mainComp, name: 'Stems' }) as string;
    s.do('audio.setTrack', { track: at2, gain: 0.8, solo: true, autoSelect: true });
    s.do('audio.setTrack', { track: at2, autoSelect: false });
    s.do('audio.removeTrack', { track: at2 });
    s.do('audio.removeTrack', { track: 'atrk_nope' });

    const tr = s.do('auto.addTrack', { comp: s.p.mainComp }) as string;
    s.do('auto.setTrack', { track: tr, name: 'Moves', mute: true });
    s.do('auto.setTrack', { track: 'autotrk_nope', mute: true });
    const fx = s.main.tracks[0].clips[0].chain[2].id;
    const k1 = s.do('auto.addClip', { track: tr, start: 0, length: 50, target: { effect: fx, param: 'quality' }, kind: 'curve', preset: 'random steps', beats: 2 }) as string;
    s.do('auto.addClip', { track: tr, start: 20, length: 10, target: { base: s.main.tracks[0].clips[0].id, param: 'count' }, kind: 'curve', preset: 'sine' });
    s.do('auto.addClip', { track: tr, start: 60, length: 30, target: { track: s.track(), prop: 'opacity' }, kind: 'audio', audio: { feature: 'flux', attack: 5 } });
    s.do('auto.addClip', { track: tr, start: 100, length: 30, target: { media: 'gen', param: 'size' }, kind: 'curve', preset: 'triangle' });
    s.do('auto.addClip', { track: tr, start: 100, length: 30, target: { effect: 'fx_nope', param: 'x' }, kind: 'curve' });
    s.do('auto.preset', { clip: k1, preset: 'square', beats: 1, steps: 3 });
    s.do('auto.preset', { clip: k1, preset: 'saw' });
    s.do('auto.setPoints', { clip: k1, points: [{ t: 5, v: 2, shape: 'curve', tension: 3 }, { t: '1', v: '0.25', shape: 'zigzag' }, { t: -3, v: null }], length: 40 });
    s.do('auto.setPoints', { clip: k1, points: [] });
    s.do('auto.removeClip', { clip: k1 });
    s.do('auto.removeTrack', { track: tr });

    s.do('clip.toGraph', { clip: s.main.tracks[0].clips[0].id });
    const g = s.main.tracks[0].clips[0].id;
    const src = s.do('node.add', { graph: g, kind: 'source', x: 10.4, y: -3.6, set: { source: { media: 'img2' } } }) as string;
    const blend = s.do('node.add', { graph: g, kind: 'blend' }) as string;
    const key = s.do('node.add', { graph: g, kind: 'key', set: { key: 'luma' } }) as string;
    const delay = s.do('node.add', { graph: g, kind: 'delay', set: { frames: 300.7 } }) as string;
    s.do('node.add', { graph: g, kind: 'source' });
    s.do('node.add', { graph: g, kind: 'mix', set: { blend: 'nope' } });
    s.do('node.move', { node: src, x: 33.5, y: -2.5 });
    s.do('node.set', { node: blend, set: { blend: 'screen', opacity: 1.7 } });
    s.do('node.set', { node: key, set: { key: 'sideways' } });
    s.do('node.set', { node: src, set: { source: { comp: s.p.mainComp } } });
    s.do('node.set', { node: blend, set: { source: { media: 'img' } } });
    s.do('node.connect', { from: src, to: blend, port: 1 });
    s.do('node.connect', { from: delay, to: blend, port: 0 });
    s.do('node.connect', { from: blend, to: delay, port: 0 });
    s.do('node.connect', { from: src, to: blend, port: 2 });
    s.do('node.disconnect', { to: blend, port: 1 });
    s.do('node.disconnect', { to: blend, port: 5 });
    s.do('node.remove', { node: key });
  });
});

describe('edge cases', () => {
  it('validation', () => {
    const s = video();
    s.do('clip.move', { start: 3 });
    s.do('clip.move', { clip: 5, start: 3 });
    s.do('clip.move', { clip: 'x', start: -1 });
    s.do('clip.move', { clip: 'x', start: 1.5 });
    s.do('clip.move', { clip: 'x', start: 'soon' });
    s.do('clip.move', { clip: 'x', start: 1, wobble: true });
    s.do('comp.set', { comp: s.p.mainComp, fps: 500 });
    s.do('comp.set', { comp: s.p.mainComp, background: 'grey' });
    s.do('track.set', { track: s.track(), mute: 'yes' });
    s.do('nope.nope', {});
  });

  it('locked, frozen and return tracks', () => {
    const s = video();
    const t = s.track(), k = s.main.tracks[0].clips[0].id;
    s.do('track.set', { track: t, locked: true });
    s.do('clip.toGraph', { clip: k });
    s.do('clip.toStack', { clip: k });
    s.do('clip.move', { clip: k, start: 5 });
    s.do('clip.rippleTrim', { clip: k, edge: 'end', frames: 3 });
    s.do('clip.addMedia', { track: t, start: 0, source: { media: 'img' } });
    s.do('clip.transition', { clip: k, type: 'wipe' });
    s.do('effect.add', { target: k, type: 'rgb' });
    s.do('track.set', { track: t, locked: false });
    s.do('track.freeze', { track: t, media: 'frz', from: 0 });
    s.do('clip.move', { clip: k, start: 5 });
    s.do('effect.add', { target: k, type: 'rgb' });
    s.do('param.set', { effect: s.main.tracks[0].clips[0].chain[0].id, key: 'rx', value: 3 });
    s.do('track.set', { track: t, opacity: 0.5 });
    s.do('track.freeze', { track: t });
    const r = s.do('track.addReturn', { comp: s.p.mainComp }) as string;
    s.do('clip.addMedia', { track: r, start: 0, source: { media: 'img' } });
    s.do('track.send', { track: t, to: r, level: 0.4567 });
    s.do('track.send', { track: t, to: t, level: 0.5 });
    s.do('track.send', { track: t, to: s.track(1), level: 0.5 });
    s.do('track.remove', { track: r });
  });

  it('linked picture and sound follow each other', () => {
    const s = video();
    const t = s.track();
    const at = s.do('audio.addTrack', { comp: s.p.mainComp }) as string;
    const v = s.do('clip.addMedia', { track: t, start: 10, source: { media: 'vid' } }) as string;
    const a = s.do('audio.addClip', { track: at, start: 10, media: 'vid' }) as string;
    s.do('clip.link', { clip: v, audio: a });
    s.do('clip.move', { clip: v, start: 20 });
    s.do('audio.trimClip', { clip: a, edge: 'start', frame: 30 });
    s.do('clip.trim', { clip: v, edge: 'end', frame: 80 });
    s.do('clip.split', { clip: v, frame: 50 });
    s.do('clip.set', { clip: v, speed: 2 });
    s.do('clip.duplicate', { clip: v });
    s.do('clips.nudge', { clips: [v], frames: -5 });
    s.do('clip.rippleDelete', { clip: v });
    s.do('clip.unlink', { clip: a });
  });

  it('envelopes travel with their clips', () => {
    const s = video();
    const t = s.track();
    const k = s.do('clip.add', { track: t, start: 0, length: 60, sources: [{ media: 'img' }], recipe: 'Classic mosh' }) as string;
    const tr = s.do('auto.addTrack', { comp: s.p.mainComp }) as string;
    const fx = s.main.tracks[0].clips.find((c) => c.id === k)!.chain[1].id;
    s.do('auto.addClip', { track: tr, start: 0, length: 60, target: { effect: fx, param: 'amount' }, kind: 'curve', preset: 'ramp up' });
    s.do('auto.addClip', { track: tr, start: 70, length: 20, target: { base: k, param: 'count' }, kind: 'curve' });
    s.do('clip.move', { clip: k, start: 10 });
    s.do('clip.split', { clip: k, frame: 40 });
    s.do('clip.duplicate', { clip: k, start: 120 });
    s.do('clip.paste', { track: t, start: 150, clip: s.main.tracks[0].clips[0] });
    s.do('clip.remove', { clip: k });
    const m = s.do('macro.add', { comp: s.p.mainComp, value: 0.3 }) as string;
    s.do('macro.map', { macro: m, target: { effect: s.main.tracks[0].clips[0].chain[0].id, param: 'amount' }, lo: 0.2 });
    s.do('macro.map', { macro: m, target: { track: t, prop: 'opacity' } });
    s.do('clip.remove', { clip: s.main.tracks[0].clips[0].id });
  });

  it('groups, triggers, controls and copies', () => {
    const s = video();
    s.do('track.add', { comp: s.p.mainComp, name: 'Over' });
    s.do('clip.addMedia', { track: s.track(0), start: 0, source: { media: 'img2' }, length: 50 });
    const g = s.do('track.group', { comp: s.p.mainComp, tracks: [s.track(0), s.track(1)] }) as string;
    s.do('comp.set', { comp: s.p.mainComp, frames: 120, longSide: 512, aspect: '16:9' });
    s.do('clip.move', { clip: g, start: 7 });
    s.do('comp.duplicate', { comp: s.p.mainComp });
    s.do('track.ungroup', { clip: g });
    const fx = s.main.tracks[0].clips[0]?.chain[0]?.id;
    for (const trigger of [
      { source: 'midi note', note: 200.4, channel: 0, action: 'gate', hold: 0, effect: fx },
      { source: 'osc', address: 'nope', action: 'recipe', recipes: ['VHS melt', 'No such'] },
      { source: 'onset', track: 'x', every: 2.6, chance: 3, action: 'toggle' },
      { source: 'bar', action: 'take', clip: 'clip_nope' },
      { source: 'sometimes' },
    ]) s.do('trigger.add', { comp: s.p.mainComp, trigger });
    s.do('control.add', { source: { kind: 'cc', channel: 1.4, number: 74 }, target: { track: s.track(), prop: 'opacity' }, min: -1, max: 0.5 });
    s.do('control.add', { source: { kind: 'osc', address: '/a' }, target: { media: 'gen', param: 'size' } });
    s.do('control.add', { source: { kind: 'note', channel: 20, number: 1 }, target: { track: s.track(), prop: 'opacity' } });
    s.do('control.add', { source: { kind: 'osc', address: 'a' }, target: { track: s.track(), prop: 'opacity' } });
    s.do('control.add', { source: { kind: 'cc', channel: 1, number: 1 }, target: { effect: 'fx_nope', param: 'x' } });
    if (fx) s.do('effect.reseed', { effect: fx, key: 'fixed:key' });
    s.do('param.animate', { media: 'gen', param: 'size', lfo: { shape: 'saw', rate: 999, min: -2 } });
    s.do('param.animate', { media: 'gen', param: 'size', lfo: { sync: 'fortnight' } });
    s.do('param.animate', { media: 'gen', param: 'size', lfo: null });
    s.do('media.set', { media: 'gen', name: 'Title', generator: { type: 'solid', params: { color: '#ff0000' } }, width: 128 });
    const k = s.do('clip.add', { track: s.track(), start: 0, sources: [{ media: 'img' }, { media: 'vid', in: 2 }, { below: true }], recipe: 'Kaleido tunnel' }) as string;
    s.do('clip.breakApart', { clip: k });
    s.do('clip.combine', { clips: s.main.tracks.slice(0, 2).flatMap((t) => t.clips.map((c) => c.id)) });
    s.do('preset.import', { clip: s.main.tracks[0].clips[0].id, preset: { app: 'moshpit', v: 1, seed: 7, size: 768, bg: 'black', stack: [{ type: 'rgb', p: { rx: 3 } }, { type: 'nope' }] } });
    s.do('track.set', { track: s.track(1), autoSelect: true });
    s.do('clip.paste', { track: s.track(), start: 30, clip: s.main.tracks[0].clips[0], insert: true });
    s.do('gap.close', { track: s.track(), frame: 1000 });
  });
});
