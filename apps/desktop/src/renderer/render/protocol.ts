import type { LiveFeatures, FeatureData, Timeline } from '@moshpit/engine';

export interface RawFrame {
  width: number;
  height: number;
  /** RGBA pixels. */
  data: ArrayBuffer;
}

export interface RenderRequest {
  /** The project's timeline (media, comps, tempo). */
  timeline: Timeline;
  comp: string;
  frame: number;
  longSide: number;
  /** Image media are decoded with their long side capped at this (the prototype used 2048). */
  sourceCap: number;
  /** Image media hashes the render may read; the pool makes sure each worker has their bytes. */
  images: string[];
  /** Audio analysis hashes the render's automation reads; the pool makes sure each worker has them. */
  analyses: string[];
  /** Decoded video frames by engine `videoKey`, as `framesNeeded` listed them. */
  videos: Record<string, RawFrame>;
  /** Composite over the comp's background (what the monitor and exports show). */
  flatten: boolean;
  /** Return PNG bytes instead of raw pixels. */
  png: boolean;
  /** Live audio input features right now (performance mode), for the 'live' audio track. */
  live?: LiveFeatures;
  /** Temporal comps: the worker shares the stages later frames read, through the pool. */
  shareHistory?: boolean;
  /** Render only up to each clip's first temporal effect and share that (the frame itself is discarded). */
  prerender?: boolean;
  /** Return one track's own picture instead of the comp (a freeze render). */
  onlyTrack?: string;
}

/** A cached stage on its way between workers: a frame under its stage key. */
export interface Seed {
  key: string;
  kind: 'mix' | 'step';
  width: number;
  height: number;
  data: ArrayBuffer;
  note?: string;
}

export type ToWorker =
  | { t: 'analysis'; hash: string; data: FeatureData }
  | { t: 'media'; hash: string; bytes: ArrayBuffer } | { t: 'render'; id: number; req: RenderRequest }
  /** The answer to a 'need': the stage, or null when no one has it. */
  | { t: 'stage'; id: number; seed: Seed | null }
  /** The worker's share of the stage-cache memory budget. */
  | { t: 'config'; cacheBytes: number };

export interface RenderOutput {
  width: number;
  height: number;
  /** RGBA pixels, or PNG bytes when requested. */
  data: ArrayBuffer;
  notes: Record<string, string>;
  /** Milliseconds each effect instance took in this render (history re-renders included), by id. */
  times?: Record<string, number>;
  /** Time spent rendering in the worker (not waiting in the queue). */
  ms: number;
  /** The worker's stage cache: lookups that hit and missed during this render. */
  cache?: { hits: number; misses: number };
}

export type FromWorker =
  | ({ t: 'done'; id: number } & RenderOutput)
  | { t: 'error'; id: number; message: string }
  /** A stage temporal effects read back later, shared as soon as it exists. */
  | { t: 'share'; seed: Seed }
  /** A stage this worker needs and lacks: the pool answers with 'stage' when it has it, or once no earlier frame can produce it. */
  | { t: 'need'; id: number; key: string };
