// The typed bridge between the renderer and the main process (exposed as window.moshpit).
import type { AudioAnalysis, AudioInfo, CodecMoshParams, EncodeOptions, VideoInfo } from '@moshpit/media/types';

/** An image comes with its bytes; a video is probed in main and stays on disk. */
export type PickedFile =
  | { kind: 'image'; path: string; name: string; bytes: Uint8Array }
  | { kind: 'video'; path: string; name: string; probe: ProbeResult }
  | { kind: 'audio'; path: string; name: string; probe: { info: AudioInfo; hash: string } };

/** A file's audio, ready for the renderer: a playback URL (moshpit-media://), analysis and waveform peaks. */
export interface AudioData {
  url: string;
  analysis: AudioAnalysis;
  /** Loudest sample per 10 ms, 0–255. */
  peaks: number[];
}

export interface ProbeResult {
  info: VideoInfo;
  hash: string;
}

export interface StreamRequest {
  path: string;
  hash: string;
  /** Decode the half-size proxy if it's ready. */
  useProxy: boolean;
  width: number;
  height: number;
  fps: number;
  /** First frame at `fps`, counted from the start of the file. */
  start: number;
  count?: number;
}

export type StreamMsg =
  | { t: 'frame'; index: number; data: Uint8Array }
  | { t: 'end'; index: number }
  | { t: 'error'; message: string };

/** A file to write into the project's media folder (resamples and samples have no file of their own). */
export interface EmbeddedMedia {
  /** Path relative to the project file. */
  rel: string;
  /** The file's bytes, or a file to copy (resampled videos in the app's cache). */
  bytes?: Uint8Array;
  from?: string;
}

export type MenuCommand =
  | 'new'
  | 'open'
  | 'save'
  | 'saveAs'
  | 'addImages'
  | 'exportPng'
  | 'playPause'
  | 'importPreset'
  | 'exportPreset'
  | 'undo'
  | 'redo'
  | 'variations'
  | 'resample'
  | 'reseed';

export interface MoshpitApi {
  platform: string;
  /** Open dialog for images and videos. */
  openMedia(multi: boolean): Promise<PickedFile[]>;
  /** Read dropped or pasted files by path (images get bytes, videos get probed). */
  readMedia(paths: string[]): Promise<PickedFile[]>;
  /** The disk path of a dropped File ('' for pasted data). */
  pathForFile(file: File): string;
  videoFilmstrip(path: string, duration: number): Promise<Uint8Array>;
  /** Playback copy, analysis and peaks for a file's audio (cached by content hash). */
  audioPrepare(path: string, hash: string): Promise<AudioData>;
  /** Make (or find) the scrubbing proxy. Progress arrives through onProxyProgress. */
  videoProxy(path: string, hash: string, duration: number): Promise<boolean>;
  onProxyProgress(fn: (hash: string, fraction: number) => void): () => void;
  videoFrame(req: StreamRequest): Promise<Uint8Array>;
  /**
   * Start streaming frames. Ports can't cross the context bridge, so the port arrives as a window
   * message `{ moshpitStream: id }`; it carries StreamMsg and takes `{credits}` and `{close}`.
   */
  videoStream(req: StreamRequest, id: number): void;
  pickExportPath(suggestedName: string, ext: string): Promise<string | null>;
  /** A fresh path for a resampled range in the app's cache (copied next to the project on save). */
  resamplePath(name: string): Promise<string>;
  /** Render a codec datamosh (@moshpit/media's codecMosh) into the app's cache; resolves to the file's path. */
  codecMosh(name: string, o: CodecMoshParams): Promise<string>;
  exportStart(id: number, o: EncodeOptions): Promise<void>;
  exportFrame(id: number, rgba: Uint8Array): Promise<void>;
  exportEnd(id: number): Promise<void>;
  exportCancel(id: number): Promise<void>;
  openProject(): Promise<{ path: string; text: string } | null>;
  /** Reads a file; null when it doesn't exist. */
  readFile(path: string): Promise<Uint8Array | null>;
  readText(path: string): Promise<string>;
  /** Asks where to save a project. Null if cancelled. */
  pickProjectPath(suggestedName: string): Promise<string | null>;
  /** Writes the project file and its embedded media (paths relative to the project). */
  writeProject(path: string, text: string, embedded: EmbeddedMedia[]): Promise<void>;
  savePng(suggestedName: string, bytes: Uint8Array): Promise<string | null>;
  savePreset(suggestedName: string, text: string): Promise<string | null>;
  openPreset(): Promise<{ name: string; text: string } | null>;
  setTitle(title: string, dirty: boolean): void;
  onMenu(fn: (cmd: MenuCommand) => void): () => void;
  /** Main asks to open a project (file association, second instance, recent files). */
  onOpenPath(fn: (path: string) => void): () => void;
}
