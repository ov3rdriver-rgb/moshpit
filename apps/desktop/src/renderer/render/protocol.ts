import type { Still } from '@moshpit/engine';

export interface RawFrame {
  width: number;
  height: number;
  /** RGBA pixels. */
  data: ArrayBuffer;
}

export interface RenderRequest {
  still: Still;
  /** The clip's sources, in order: a media hash (images, decoded and cached by the worker) or raw pixels (video frames). */
  sources: (string | RawFrame)[];
  /** Comp frame index, for seed modes that re-roll over time. */
  frame: number;
  longSide: number;
  /** Sources are decoded with their long side capped at this (the prototype used 2048). */
  sourceCap: number;
  /** Composite over the still's background (what the monitor and exports show). */
  flatten: boolean;
  /** Return PNG bytes instead of raw pixels. */
  png: boolean;
}

export type ToWorker =
  { t: 'media'; hash: string; bytes: ArrayBuffer } | { t: 'render'; id: number; req: RenderRequest };

export interface RenderOutput {
  width: number;
  height: number;
  /** RGBA pixels, or PNG bytes when requested. */
  data: ArrayBuffer;
  notes: Record<string, string>;
  ms: number;
}

export type FromWorker =
  ({ t: 'done'; id: number } & RenderOutput) | { t: 'error'; id: number; message: string };
