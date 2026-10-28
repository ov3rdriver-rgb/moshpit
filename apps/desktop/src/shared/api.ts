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
  /** A scrub: when the proxy isn't ready, take the nearest earlier keyframe of the original (instant) rather than the exact frame. */
  fast?: boolean;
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
  | 'reseed'
  | 'reportBug'
  | 'guide'
  | 'tour';

/** A command-line job (main/cli.ts), run by the hidden window. */
export type CliJob =
  | { command: 'render'; project: string; out: string; comp?: string; size?: number; frame?: number; range?: { in: number; out: number }; watch: boolean }
  | { command: 'variations'; project: string; out: string; comp?: string; size?: number; frame?: number; count: number }
  | { command: 'batch'; recipe: string; input: string; out: string; count: number; size?: number };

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
  /** Autosave: a snapshot per project key (its path, or untitled), listed at launch for recovery. */
  autosaveWrite(key: string, text: string): Promise<void>;
  autosaveClear(key: string | null): Promise<void>;
  autosaveList(): Promise<{ file: string; text: string }[]>;
  onMenu(fn: (cmd: MenuCommand) => void): () => void;
  /** Main asks to open a project (file association, second instance, recent files). */
  onOpenPath(fn: (path: string) => void): () => void;
  /** Command-line mode: the job (null in the normal app), progress lines, file writes and the exit. */
  cliJob(): Promise<CliJob | null>;
  cliLog(line: string): void;
  cliWrite(path: string, bytes: Uint8Array): Promise<void>;
  cliImages(dir: string): Promise<string[]>;
  cliWaitChange(paths: string[]): Promise<string>;
  cliDone(code: number, message?: string): void;
  /** The control API (main/control.ts): calls in, replies out. */
  onControlCall(fn: (id: number, method: string, params: Record<string, unknown>) => void): () => void;
  controlReply(id: number, ok: boolean, value: unknown): void;
  /** OSC input (main/osc.ts): incoming messages, and whether the UDP port is open. */
  onOscMessage(fn: (address: string, args: (number | string | boolean)[]) => void): () => void;
  oscStatus(): Promise<{ port: number; listening: boolean; error: string }>;
  /** Performance mode: the displays, and which one the output window opens on (null: a second one if any). */
  displays(): Promise<{ id: number; label: string; primary: boolean }[]>;
  setOutputDisplay(id: number | null): Promise<unknown>;
  /** Spout/Syphon output (main/spout.ts): whether it's available and running, frames sent, senders visible. */
  /** Tests and command-line runs: no first-run offers. */
  quiet: boolean;
  /** Tests: offer autosave recovery even though quiet (MOSHPIT_E2E_RECOVER). */
  recover: boolean;
  /** Render workers to use (MOSHPIT_WORKERS), 0 for the default. */
  workers: number;
  spoutStatus(): Promise<{ available: boolean; running: boolean; frames: number; dropped: number; error: string; senders: string[] }>;
  /** Start (at a frame size), stop or resize the Spout/Syphon output; frames then go over a MessagePort. */
  spoutStart(width: number, height: number): Promise<void>;
  spoutStop(): Promise<void>;
  spoutResize(width: number, height: number): Promise<void>;
  /** Help → Report a bug: write these files (plus a window screenshot and versions) to a new folder; its path. */
  saveBugReport(files: { name: string; text?: string; bytes?: Uint8Array }[]): Promise<string>;
}
