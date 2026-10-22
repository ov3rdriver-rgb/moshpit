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
  /** Pass this file's audio through, starting `start` seconds in. */
  audio?: { path: string; start: number };
}

