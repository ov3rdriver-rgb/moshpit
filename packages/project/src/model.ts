// The in-memory project and constructors for its parts.
import {
  applyRecipe, BASE_PARAMS, defaultStill, resolveParams, type Clip, type Comp, type EffectInstance, type Graph, type MediaItem, type Tempo, type Timeline, type Track,
} from '@moshpit/engine';

// Web Crypto exists in every host (Node, workers, Electron); this package has no DOM types.
declare const crypto: { randomUUID(): string };
import type { ControlMapping } from './controls';

export interface Project extends Timeline {
  /** The comp the app opens on and exports by default. */
  mainComp: string;
  /** MIDI/OSC mappings (controls.ts). */
  controls?: ControlMapping[];
}

export const uid = (prefix: string) => `${prefix}_${crypto.randomUUID().replace(/-/g, '').slice(0, 10)}`;

export const DEFAULT_TEMPO: Tempo = { bpm: 120, offset: 0, beatsPerBar: 4 };

export const newClip = (start: number, length: number, sources: Clip['sources'] = [], kind: Clip['kind'] = 'mosh'): Clip => ({
  id: uid('clip'), kind, start, length, sources, base: resolveParams(BASE_PARAMS), chain: [],
});

export const newTrack = (name: string, clips: Clip[] = []): Track => ({
  id: uid('trk'), name, blend: 'normal', opacity: 1, mute: false, solo: false, clips,
});

export const newComp = (name: string, over: Partial<Comp> = {}): Comp => ({
  id: uid('comp'), name, fps: 30, frames: 1, longSide: 1024, aspect: 'first image', background: 'transparent', seed: 4417,
  tracks: [newTrack('Track 1')], finalChain: [], audio: [], automation: [], ...over,
});

/** A new project: one still comp with one clip running the prototype's default chain over `sources`. */
export function newProject(media: MediaItem[] = []): Project {
  const s = applyRecipe(defaultStill(), 'Classic mosh');
  const clip = { ...newClip(0, 1, media.map((m) => ({ media: m.id }))), base: s.clip.base, chain: s.clip.chain };
  const comp = newComp('Main', { seed: s.seed, longSide: s.longSide, aspect: s.aspect, background: s.background, tracks: [newTrack('Track 1', [clip])] });
  return { media, comps: [comp], tempo: { ...DEFAULT_TEMPO }, markers: [], patterns: {}, mainComp: comp.id };
}

// ---------- lookups ----------

export const comp = (p: Project, id: string) => {
  const c = p.comps.find((x) => x.id === id);
  if (!c) throw new Error(`No comp ${id}.`);
  return c;
};

export function locateTrack(p: Project, trackId: string) {
  for (const c of p.comps) {
    const i = c.tracks.findIndex((t) => t.id === trackId);
    if (i >= 0) return { comp: c, track: c.tracks[i], index: i };
  }
  throw new Error(`No track ${trackId}.`);
}

export function locateClip(p: Project, clipId: string) {
  for (const c of p.comps)
    for (const t of c.tracks) {
      const i = t.clips.findIndex((k) => k.id === clipId);
      if (i >= 0) return { comp: c, track: t, clip: t.clips[i], index: i };
    }
  throw new Error(`No clip ${clipId}.`);
}

/** Every graph in the project: each clip's and each comp's final graph, with what owns it. */
export function allGraphs(p: Project): { graph: Graph; comp: Comp; clip?: Clip }[] {
  return p.comps.flatMap((c) => [
    ...(c.finalGraph ? [{ graph: c.finalGraph, comp: c }] : []),
    ...c.tracks.flatMap((t) => t.clips.flatMap((k) => (k.graph ? [{ graph: k.graph, comp: c, clip: k }] : []))),
  ]);
}

/** A graph node by id, with its graph and owner. */
export function locateNode(p: Project, nodeId: string) {
  for (const g of allGraphs(p)) {
    const node = g.graph.nodes.find((n) => n.id === nodeId);
    if (node) return { ...g, node };
  }
  throw new Error(`No node ${nodeId}.`);
}

/** Every effect chain in a comp (final chain, clip chains and graph stacks), as the arrays themselves. */
function chainsOf(c: Comp): EffectInstance[][] {
  const stacks = (g?: Graph) => (g?.nodes ?? []).filter((n) => n.kind === 'stack').map((n) => (n.chain ??= []));
  return [c.finalChain, ...stacks(c.finalGraph), ...c.tracks.flatMap((t) => [(t.chain ??= []), ...t.clips.flatMap((k) => [k.chain, ...stacks(k.graph)])])];
}

/** The chain an effect instance lives in: a clip's chain, a comp's final chain, or a graph's stack. */
export function locateEffect(p: Project, fxId: string) {
  for (const c of p.comps)
    for (const chain of chainsOf(c)) {
      const i = chain.findIndex((f) => f.id === fxId);
      if (i >= 0) return { chain, index: i, fx: chain[i] };
    }
  throw new Error(`No effect ${fxId}.`);
}

/** A chain target: a clip id, `track:<trackId>` for a track's insert, or `final:<compId>` for a comp's final chain. */
export function chainOf(p: Project, target: string) {
  if (target.startsWith('final:')) return comp(p, target.slice(6)).finalChain;
  if (target.startsWith('track:')) return (locateTrack(p, target.slice(6)).track.chain ??= []);
  if (target.startsWith('node:')) {
    const { node, clip, comp: c } = locateNode(p, target.slice(5));
    if (node.kind !== 'stack') throw new Error('Effects go in a Stack node.');
    // The linked stack is the clip's own chain (or the comp's final chain).
    if (node.linked) return clip ? clip.chain : c.finalChain;
    return (node.chain ??= []);
  }
  return locateClip(p, target).clip.chain;
}

/** Last frame any clip in the comp covers. */
export const compContentEnd = (c: Comp) => Math.max(0, ...c.tracks.flatMap((t) => t.clips.map((k) => k.start + k.length)));
