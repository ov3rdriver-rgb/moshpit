// The .mosh project file: versioned JSON, with a migration for every schema change.
import { BASE_PARAMS, EFFECTS, resolveParams, type EffectInstance, type Still } from '@moshpit/engine';

export const PROJECT_VERSION = 1;

/** Where a source's pixels live. Files are referenced; samples and resamples are written next to the project. */
export type MediaOrigin = 'file' | 'sample' | 'resample';

export interface MediaRef {
  id: string;
  name: string;
  /** SHA-256 of the encoded file. */
  hash: string;
  width: number;
  height: number;
  origin: MediaOrigin;
  /** Absolute path in memory; relative to the project in the file. Absent until a sample or resample is saved. */
  path?: string;
}

/** The editable document: what undo/redo snapshots. */
export interface Doc {
  still: Still;
  /** Clip sources, in order. */
  sources: MediaRef[];
}

interface ClipV1 {
  id: string;
  sources: string[];
  base: Record<string, unknown>;
  chain: EffectInstance[];
}
interface CompV1 {
  id: string;
  name: string;
  seed: number;
  longSide: number;
  aspect: string;
  background: string;
  tracks: { id: string; clips: ClipV1[] }[];
}
export interface ProjectV1 {
  app: 'moshpit';
  version: 1;
  media: MediaRef[];
  comps: CompV1[];
  presets: unknown[];
  tempo: null;
  modulators: unknown[];
  routings: unknown[];
}

/** Build the file form. `rel` maps an absolute media path to the path written in the file. */
export function toProject(doc: Doc, rel: (abs: string) => string): ProjectV1 {
  const { still } = doc;
  return {
    app: 'moshpit',
    version: 1,
    media: doc.sources.map((m) => ({ ...m, ...(m.path ? { path: rel(m.path) } : {}) })),
    comps: [
      {
        id: 'main',
        name: 'Main',
        seed: still.seed,
        longSide: still.longSide,
        aspect: still.aspect,
        background: still.background,
        tracks: [
          {
            id: 't1',
            clips: [
              {
                id: 'c1',
                sources: doc.sources.map((m) => m.id),
                base: { ...still.clip.base },
                chain: still.clip.chain,
              },
            ],
          },
        ],
      },
    ],
    presets: [],
    tempo: null,
    modulators: [],
    routings: [],
  };
}

type Migration = (p: Record<string, unknown>) => Record<string, unknown>;
/** migrations[n] upgrades a version-n file to n+1. */
export const MIGRATIONS: Record<number, Migration> = {};

export function migrate(raw: unknown): ProjectV1 {
  if (!raw || typeof raw !== 'object' || (raw as { app?: unknown }).app !== 'moshpit')
    throw new Error('That file is not a Moshpit project.');
  let p = raw as Record<string, unknown>;
  let v = Number(p.version);
  if (!Number.isInteger(v) || v < 0) throw new Error('That project has no valid version.');
  if (v > PROJECT_VERSION)
    throw new Error(`That project was saved by a newer Moshpit (format ${v}). Update the app to open it.`);
  while (v < PROJECT_VERSION) {
    const step = MIGRATIONS[v];
    if (!step) throw new Error(`No migration from project format ${v}.`);
    p = { ...step(p), version: ++v };
  }
  return p as unknown as ProjectV1;
}

/** Parse a project file into a Doc. `abs` maps a path stored in the file to an absolute path. */
export function fromProject(text: string, abs: (rel: string) => string): Doc {
  const p = migrate(JSON.parse(text));
  const comp = p.comps[0],
    clip = comp?.tracks[0]?.clips[0];
  if (!comp || !clip) throw new Error('That project has no composition.');
  const byId = new Map(p.media.map((m) => [m.id, m]));
  const sources = clip.sources.map((id) => {
    const m = byId.get(id);
    if (!m) throw new Error(`Project media ${id} is missing.`);
    return { ...m, ...(m.path ? { path: abs(m.path) } : {}) };
  });
  const chain = clip.chain
    .filter((f) => EFFECTS[f.type])
    .map((f) => ({
      ...f,
      params: resolveParams(EFFECTS[f.type].params, f.params),
      seedMode: f.seedMode ?? { kind: 'fixed' as const },
    }));
  return {
    sources,
    still: {
      version: 1,
      seed: comp.seed,
      longSide: comp.longSide,
      aspect: comp.aspect,
      background: comp.background,
      clip: { base: resolveParams(BASE_PARAMS, clip.base), chain },
    },
  };
}
