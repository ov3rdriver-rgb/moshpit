// The .mosh file: versioned JSON, with a migration for every schema change. Old files always open.
import { BASE_PARAMS, EFFECTS, resolveParams, type Comp, type EffectInstance, type Graph, type MediaItem } from '@moshpit/engine';
import { DEFAULT_TEMPO, type Project } from './model';

export const PROJECT_VERSION = 6;

export interface ProjectFile {
  app: 'moshpit';
  version: 6;
  mainComp: string;
  patterns: Project['patterns'];
  /** MIDI/OSC mappings (optional). */
  controls?: Project['controls'];
  media: MediaItem[];
  comps: Comp[];
  tempo: Project['tempo'];
  markers: Project['markers'];
  presets: unknown[];
  modulators: unknown[];
  routings: unknown[];
}

/** The file form. `rel` maps an absolute media path to the path stored in the file. */
export function toFile(p: Project, rel: (abs: string) => string): ProjectFile {
  return {
    app: 'moshpit',
    version: 6,
    mainComp: p.mainComp,
    patterns: p.patterns,
    ...(p.controls?.length ? { controls: p.controls } : {}),
    media: p.media.map((m) => (m.path ? { ...m, path: rel(m.path) } : m)),
    comps: p.comps,
    tempo: p.tempo,
    markers: p.markers,
    presets: [],
    modulators: [],
    routings: [],
  };
}

type Obj = Record<string, unknown>;
type Migration = (p: Obj) => Obj;

/** MIGRATIONS[n] upgrades a version-n file to n+1. */
export const MIGRATIONS: Record<number, Migration> = {
  // v2: comps gain fps and frames (stills are one frame); clip sources become {media, in} for video in-points.
  1: (p) => ({
    ...p,
    comps: (p.comps as Obj[]).map((c) => ({
      ...c,
      fps: 30,
      frames: 1,
      tracks: (c.tracks as Obj[]).map((t) => ({
        ...t,
        clips: (t.clips as Obj[]).map((cl) => ({ ...cl, sources: (cl.sources as string[]).map((media) => ({ media })) })),
      })),
    })),
  }),
  // v3: the timeline. Tracks get blend/opacity/mute/solo, clips get start and length (the single v2 clip
  // spans the comp), comps get a final chain, and the project gets a tempo, markers and a main comp.
  2: (p) => ({
    ...p,
    mainComp: (p.comps as Obj[])[0]?.id,
    tempo: { ...DEFAULT_TEMPO },
    markers: [],
    comps: (p.comps as Obj[]).map((c) => ({
      ...c,
      finalChain: [],
      tracks: (c.tracks as Obj[]).map((t, i) => ({
        name: `Track ${i + 1}`, blend: 'normal', opacity: 1, mute: false, solo: false,
        ...t,
        clips: (t.clips as Obj[]).map((cl) => ({ start: 0, length: c.frames, ...cl })),
      })),
    })),
  }),
  // v4: clips have a kind. Everything before was a container, so existing clips become mosh clips.
  3: (p) => ({
    ...p,
    comps: (p.comps as Obj[]).map((c) => ({
      ...c,
      tracks: (c.tracks as Obj[]).map((t) => ({ ...t, clips: (t.clips as Obj[]).map((cl) => ({ kind: 'mosh', ...cl })) })),
    })),
  }),
  // v5: comps gain audio tracks (none in older files).
  4: (p) => ({ ...p, comps: (p.comps as Obj[]).map((c) => ({ audio: [], ...c })) }),
  // v6: automation tracks per comp, and the project's shared automation patterns.
  5: (p) => ({ ...p, patterns: {}, comps: (p.comps as Obj[]).map((c) => ({ automation: [], ...c })) }),
};

export function migrate(raw: unknown): ProjectFile {
  if (!raw || typeof raw !== 'object' || (raw as { app?: unknown }).app !== 'moshpit')
    throw new Error('That file is not a Moshpit project.');
  let p = raw as Obj;
  let v = Number(p.version);
  if (!Number.isInteger(v) || v < 0) throw new Error('That project has no valid version.');
  if (v > PROJECT_VERSION)
    throw new Error(`That project was saved by a newer Moshpit (format ${v}). Update the app to open it.`);
  while (v < PROJECT_VERSION) {
    const step = MIGRATIONS[v];
    if (!step) throw new Error(`No migration from project format ${v}.`);
    p = { ...step(p), version: ++v };
  }
  return p as unknown as ProjectFile;
}

/** Fill params added since the file was saved, and drop effects this build doesn't know. */
/** A graph's stacks and mixes cleaned like a clip's chain and base. */
const cleanGraph = (g: Graph): Graph => ({
  nodes: g.nodes.map((n) => ({
    ...n,
    ...(n.kind === 'stack' ? { chain: cleanChain(n.chain ?? []) } : {}),
    ...(n.kind === 'mix' ? { base: resolveParams(BASE_PARAMS, n.base) } : {}),
  })),
  edges: g.edges ?? [],
});

const cleanChain = (chain: EffectInstance[]) =>
  chain
    .filter((f) => EFFECTS[f.type])
    .map((f) => ({ ...f, params: resolveParams(EFFECTS[f.type].params, f.params), seedMode: f.seedMode ?? { kind: 'fixed' as const } }));

/** Parse a project file. `abs` maps a stored path to an absolute one. */
export function fromFile(text: string, abs: (rel: string) => string): Project {
  const f = migrate(JSON.parse(text));
  if (!f.comps?.length) throw new Error('That project has no composition.');
  return {
    mainComp: f.comps.some((c) => c.id === f.mainComp) ? f.mainComp : f.comps[0].id,
    media: f.media.map((m) => {
      // v2 stored a proxy path; proxies now live in the app's cache.
      const { proxy: _proxy, ...video } = (m.video ?? {}) as NonNullable<MediaItem['video']> & { proxy?: string };
      void _proxy;
      return { ...m, ...(m.path ? { path: abs(m.path) } : {}), ...(m.video ? { video } : {}) };
    }),
    comps: f.comps.map((c) => ({
      ...c,
      audio: c.audio ?? [],
      automation: c.automation ?? [],
      finalChain: cleanChain(c.finalChain ?? []),
      ...(c.finalGraph ? { finalGraph: cleanGraph(c.finalGraph) } : {}),
      tracks: c.tracks.map((t) => ({
        ...t,
        ...(t.chain?.length ? { chain: cleanChain(t.chain) } : {}),
        clips: t.clips.map((k) => ({ ...k, base: resolveParams(BASE_PARAMS, k.base), chain: cleanChain(k.chain), ...(k.graph ? { graph: cleanGraph(k.graph) } : {}) })),
      })),
    })),
    tempo: { ...DEFAULT_TEMPO, ...f.tempo },
    markers: f.markers ?? [],
    patterns: f.patterns ?? {},
    ...(f.controls?.length ? { controls: f.controls } : {}),
  };
}
