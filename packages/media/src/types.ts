// Plain types and tables, free of Node imports so the renderer can use them too.

export interface VideoInfo {
  width: number;
  height: number;
  /** Frames per second (from the stream's average frame rate). */
  fps: number;
  /** Seconds. */
  duration: number;
  frames: number;
  codec: string;
  hasAudio: boolean;
  /** Display rotation in degrees; width/height are already swapped for 90/270. */
  rotation: number;
}

export interface AudioInfo {
  /** Seconds. */
  duration: number;
  sampleRate: number;
  channels: number;
  codec: string;
}

/** Offline audio features at `rate` per second; arrays hold 0–255 (normalised per file). */
export interface AudioAnalysis {
  rate: number;
  duration: number;
  rms: number[];
  /** Eight log-spaced bands, sub to air (see BAND_NAMES). */
  bands: number[][];
  flux: number[];
  /** Onset times in seconds. */
  onsets: number[];
  tempo: { bpm: number; offset: number; confidence: number };
  /** Musical key (Krumhansl-Schmuckler over the whole file's chroma): e.g. "F minor"; confidence 0–1. */
  key?: { name: string; root: number; mode: 'major' | 'minor'; confidence: number };
}

/**
 * One piece of audio in an export mix: `duration` seconds of `path` from `start`, placed at `at` seconds, at `gain`.
 * Played at `speed` (tape-style: the pitch moves with it, so it lasts duration/speed seconds), backwards if `reverse`.
 */
export interface AudioInput {
  path: string;
  speed?: number;
  reverse?: boolean;
  start: number;
  at: number;
  duration: number;
  gain: number;
  /**
   * Fades of the clip this piece comes from, in seconds: the piece begins `offset` seconds into a clip
   * `length` seconds long, which fades in over `fadeIn` and out over `fadeOut`.
   */
  fades?: { fadeIn: number; fadeOut: number; offset: number; length: number };
}

export type ExportFormat = 'png-seq' | 'prores4444' | 'h264' | 'vp9' | 'gif';

export const FORMATS: Record<ExportFormat, { label: string; ext: string; alpha: 'yes' | 'no' | '1-bit'; audio: boolean }> = {
  'png-seq': { label: 'PNG sequence', ext: 'png', alpha: 'yes', audio: false },
  prores4444: { label: 'ProRes 4444 (.mov)', ext: 'mov', alpha: 'yes', audio: true },
  h264: { label: 'H.264 (.mp4)', ext: 'mp4', alpha: 'no', audio: true },
  vp9: { label: 'VP9 (.webm)', ext: 'webm', alpha: 'yes', audio: true },
  gif: { label: 'GIF', ext: 'gif', alpha: '1-bit', audio: false },
};

export interface EncodeOptions {
  /** Output file. For a PNG sequence, a path containing `%05d`. */
  out: string;
  format: ExportFormat;
  width: number;
  height: number;
  fps: number;
  frames: number;
  /** The audio mix: pieces of files placed in time (stems, a video's sound). Silence fills any gaps. */
  audio?: AudioInput[];
}

// Codec datamosh (mosh.ts).
export interface MoshPiece {
  path: string;
  /** Seconds into the file. */
  in: number;
  /** Seconds of it to use. */
  duration: number;
}

export interface CodecMoshParams {
  /** One piece drops keyframes within it; two pieces splice the second's motion onto the first's picture. */
  pieces: MoshPiece[];
  width: number;
  height: number;
  fps: number;
  /** Encoder quantiser, 2 (clean) to 31 (blocky): coarser makes chunkier blocks. */
  quality: number;
  /**
   * Single piece: also put a keyframe (to be dropped) at these seconds, besides the encoder's own scene cuts.
   * Splices always cut where the second piece starts.
   */
  cuts?: number[];
}

