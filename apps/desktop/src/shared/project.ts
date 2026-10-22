// The .mosh project file: versioned JSON, with a migration for every schema change.
import { BASE_PARAMS, EFFECTS, resolveParams, type EffectInstance, type Still } from '@moshpit/engine';

export const PROJECT_VERSION = 2;

/** Where a source's pixels live. Files are referenced; samples and resamples are written next to the project. */
export type MediaOrigin = 'file' | 'sample' | 'resample';

export interface VideoMeta {
  fps: number;
  /** Seconds. */
  duration: number;
  frames: number;
  hasAudio: boolean;
  /** All-intra proxy for scrubbing: absolute in memory, project-relative in the file. */
  proxy?: string;
}

export interface MediaRef {
  id: string;
  name: string;
  /** SHA-256 of the encoded image, or a quick hash (size + head + tail) of a video. */
  hash: string;
  width: number;
  height: number;
  origin: MediaOrigin;
  /** Absolute path in memory; relative to the project in the file. Absent until a sample or resample is saved. */
  path?: string;
  /** Present for videos. */
  video?: VideoMeta;
  /** Clip in-point in seconds (videos only). */
  in?: number;
}

/** Comp timing. A still is one frame. */
export interface Timing {
  fps: number;
  frames: number;
}

/** The editable document: what undo/redo snapshots. */
export interface Doc {
  still: Still;
  /** Clip sources, in order. */
  sources: MediaRef[];
  timing: Timing;
}

export const STILL_TIMING: Timing = { fps: 30, frames: 1 };

type FileMedia = Omit<MediaRef, 'in'>;
interface ClipV2 {
  id: string;
  sources: { media: string; in?: number }[];
  base: Record<string, unknown>;
  chain: EffectInstance[];
}
interface CompV2 {
  id: string;
  name: string;
  seed: number;
  longSide: number;
  aspect: string;
  background: string;
  fps: number;
  frames: number;
  tracks: { id: string; clips: ClipV2[] }[];
}
export interface ProjectV2 {
  app: 'moshpit';
  version: 2;
  media: FileMedia[];
  comps: CompV2[];
  presets: unknown[];
  tempo: null;
  modulators: unknown[];
  routings: unknown[];
}

/** Build the file form. `rel` maps an absolute media path to the path written in the file. */
export function toProject(doc: Doc, rel: (abs: string) => string): ProjectV2 {
  const { still } = doc;
  const media = new Map<string, FileMedia>();
  // The in-point belongs to the clip, not the media item.
  // eslint-disable-next-line @typescript-eslint/no-unused-vars
  for (const { in: _in, ...m } of doc.sources) {
    media.set(m.id, {
      ...m,
      ...(m.path ? { path: rel(m.path) } : {}),
      ...(m.video ? { video: { ...m.video, ...(m.video.proxy ? { proxy: rel(m.video.proxy) } : {}) } } : {}),
    });
  }
  return {
    app: 'moshpit',
    version: 2,
    media: [...media.values()],
    comps: [
      {
        id: 'main',
        name: 'Main',
        seed: still.seed,
        longSide: still.longSide,
        aspect: still.aspect,
        background: still.background,
        fps: doc.timing.fps,
        frames: doc.timing.frames,
        tracks: [
          {
            id: 't1',
            clips: [
              {
                id: 'c1',
                sources: doc.sources.map((m) => (m.in ? { media: m.id, in: m.in } : { media: m.id })),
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
};

export function migrate(raw: unknown): ProjectV2 {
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
  return p as unknown as ProjectV2;
}

/** Parse a project file into a Doc. `abs` maps a path stored in the file to an absolute path. */
export function fromProject(text: string, abs: (rel: string) => string): Doc {
  const p = migrate(JSON.parse(text));
  const comp = p.comps[0],
    clip = comp?.tracks[0]?.clips[0];
  if (!comp || !clip) throw new Error('That project has no composition.');
  const byId = new Map(p.media.map((m) => [m.id, m]));
  const sources = clip.sources.map(({ media, in: inPoint }) => {
    const m = byId.get(media);
    if (!m) throw new Error(`Project media ${media} is missing.`);
    return {
      ...m,
      ...(m.path ? { path: abs(m.path) } : {}),
      ...(m.video ? { video: { ...m.video, ...(m.video.proxy ? { proxy: abs(m.video.proxy) } : {}) } } : {}),
      ...(inPoint ? { in: inPoint } : {}),
    };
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
    timing: { fps: comp.fps, frames: comp.frames },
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
