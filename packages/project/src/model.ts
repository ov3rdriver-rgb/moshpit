// The in-memory project and constructors for its parts.
import {
  applyRecipe, BASE_PARAMS, defaultStill, resolveParams, type Clip, type Comp, type MediaItem, type Tempo, type Timeline, type Track,
} from '@moshpit/engine';

// Web Crypto exists in every host (Node, workers, Electron); this package has no DOM types.
declare const crypto: { randomUUID(): string };

export interface Project extends Timeline {
  /** The comp the app opens on and exports by default. */
  mainComp: string;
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

/** The chain an effect instance lives in: a clip's chain or a comp's final chain. */
export function locateEffect(p: Project, fxId: string) {
  for (const c of p.comps) {
    let i = c.finalChain.findIndex((f) => f.id === fxId);
    if (i >= 0) return { chain: c.finalChain, index: i, fx: c.finalChain[i] };
    for (const t of c.tracks)
      for (const k of t.clips) {
        i = k.chain.findIndex((f) => f.id === fxId);
        if (i >= 0) return { chain: k.chain, index: i, fx: k.chain[i] };
      }
  }
  throw new Error(`No effect ${fxId}.`);
}

/** A chain target: a clip id, or `final:<compId>` for a comp's final chain. */
export function chainOf(p: Project, target: string) {
  if (target.startsWith('final:')) return comp(p, target.slice(6)).finalChain;
  return locateClip(p, target).clip.chain;
}

/** Last frame any clip in the comp covers. */
export const compContentEnd = (c: Comp) => Math.max(0, ...c.tracks.flatMap((t) => t.clips.map((k) => k.start + k.length)));
