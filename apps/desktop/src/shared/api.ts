// The typed bridge between the renderer and the main process (exposed as window.moshpit).

export interface PickedFile {
  path: string;
  name: string;
  bytes: Uint8Array;
}

/** A file to write into the project's media folder (resamples and samples have no file of their own). */
export interface EmbeddedMedia {
  /** Path relative to the project file. */
  rel: string;
  bytes: Uint8Array;
}

export type MenuCommand =
  | 'new'
  | 'open'
  | 'save'
  | 'saveAs'
  | 'addImages'
  | 'exportPng'
  | 'importPreset'
  | 'exportPreset'
  | 'undo'
  | 'redo'
  | 'variations'
  | 'resample'
  | 'reseed';

export interface MoshpitApi {
  platform: string;
  openImages(multi: boolean): Promise<PickedFile[]>;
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
