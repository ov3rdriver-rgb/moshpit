// App state. Every change to the project is a command from @moshpit/project, run through `actions.run`,
// which records undo history. UI state (selection, playhead, panels) lives beside it and isn't undone.
import type { AutoTarget, Clip, Comp, EffectInstance, Graph, GraphNode } from '@moshpit/engine';
import { groupOf, newProject, runCommand, type Project, type SnapMode } from '@moshpit/project';
import type { Track } from '@moshpit/engine';
import { createStore, useStore } from 'zustand';

export type ResampleMode = 'add' | 'replace' | 'first';
export type StatusKind = '' | 'busy' | 'err';
export type ExportFormatId = 'png' | 'png-seq' | 'prores4444' | 'h264' | 'vp9' | 'gif';

export interface ExportJob {
  id: number;
  name: string;
  format: ExportFormatId | 'resample';
  frames: number;
  done: number;
  state: 'queued' | 'running' | 'done' | 'failed' | 'cancelled';
  message?: string;
  startedAt?: number;
}

const HISTORY_LIMIT = 200;

const VIEW_KEY = 'moshpit.view';
/** Remembered layout sizes, if any. */
const VIEW: { panelH?: number; trackH?: Record<string, number>; rowH?: number; preview?: number; workers?: number; showStrips?: boolean; showWaves?: boolean } = (() => {
  try {
    return JSON.parse(localStorage.getItem(VIEW_KEY) ?? '{}');
  } catch {
    return {};
  }
})();
/** Edits with the same key this close together (one slider drag, one text field) merge into one undo step. */
const COALESCE_MS = 1500;

export interface AppState {
  project: Project;
  past: Project[];
  future: Project[];
  /** The project as last saved or opened; dirty when `project` differs. */
  saved: Project;
  projectPath: string | null;
  lastKey: string | null;
  lastAt: number;

  // UI state, not part of undo.
  /** The comp being viewed and edited. */
  compId: string;
  /** The clip the rack edits. */
  clipId: string | null;
  /** Performance mode: the output window is open; a live audio input runs (and its level now). */
  performing: boolean;
  /** Recording live trigger hits as markers (so renders can replay them through marker triggers). */
  recordHits: boolean;
  /** Spout/Syphon output is running. */
  spouting: boolean;
  /** The quick guide overlay is open. */
  guide: boolean;
  /** The walkthrough's current step, or null when it isn't running. */
  tour: number | null;
  liveAudio: boolean;
  liveLevel: number;
  /** MIDI/OSC learn: the setting waiting for the next control message. */
  learn: AutoTarget | null;
  /** The last control message seen, and the MIDI/OSC input state (for the Controls panel). */
  lastControl: string;
  liveStatus: string;
  /** The selected node in the current graph (the rack edits it). */
  nodeId: string | null;
  /** The monitor area: the monitor alone, or the node editor beside it. */
  stageView: 'monitor' | 'nodes';
  /** Fit handles over the monitor for the selected clip (move, scale, rotate its source). */
  gizmo: boolean;
  /** Rack tab: the media bin, the selected clip, or the comp (settings and final chain). */
  tab: 'bin' | 'clip' | 'comp';
  /** All selected clips (the rack edits `clipId`, the primary one). */
  selected: string[];
  /** The track new tracks go above and pastes land on. */
  trackId: string | null;
  /** Selected tracks (Shift/Ctrl-click on headers): Ctrl+G groups them. */
  trackSel: string[];
  /** Group rows folded shut (their tracks hidden), by the group track's id. */
  collapsedGroups: Record<string, boolean>;
  /** Automation shown as lanes under the tracks it drives (off: as its own rows at the bottom, the old picture). */
  autoLanes: boolean;
  /** The timeline pages along to keep the playhead in view while playing. */
  follow: boolean;
  /** The fonts installed on this machine (family names), for the Text generator's completions. */
  fonts: string[];
  /** Tracks whose automation lanes are folded away. */
  autoFold: Record<string, boolean>;
  /** Comps opened into from a group clip, outermost first: the way back up, with where you were. */
  compStack: { comp: string; frame: number; loop: { in: number; out: number } | null }[];
  /** A copied clip, pasted with Ctrl/Cmd+V. */
  clipboard: Clip | null;
  /** Timeline track height in pixels. */
  rowH: number;
  open: Record<string, boolean>;
  resampleMode: ResampleMode;
  /** Export long side: 0 means the comp's long side. */
  exportSize: number;
  status: { text: string; kind: StatusKind };
  notes: Record<string, string>;
  dims: string;
  /** Picking from the monitor for a param: a colour (effect id + key), or a point (`point` names the y param). */
  picking: { effect: string; key: string; point?: { y: string } } | null;
  variations: boolean;
  /** The mixer view (every track as a channel strip) above the timeline. */
  mixer: boolean;
  /** View options: filmstrips on video clips, waveforms on audio clips (remembered). */
  showStrips: boolean;
  showWaves: boolean;
  /** Playhead, in comp frames. */
  frame: number;
  playing: boolean;
  /** Loop region in frames (inclusive start, exclusive end); null loops the whole comp. */
  loop: { in: number; out: number } | null;
  /** Video preview: the long side in pixels, or 0 for the comp's full size. Independent of the export size. */
  preview: number;
  /** Render workers (0: the default for this machine). */
  workers: number;
  /** Milliseconds per effect instance in the last render (by id). */
  times: Record<string, number>;
  dropped: number;
  exportFormat: ExportFormatId;
  jobs: ExportJob[];
  /** Filmstrip image URL per video hash. */
  strips: Record<string, string>;
  /** Proxy progress per video hash, 0–1. */
  proxyProgress: Record<string, number>;
  /** Media hashes whose audio (playback copy, analysis, peaks) is ready. */
  audioReady: Record<string, boolean>;
  /** The selected audio clip (audio clips select apart from picture clips). */
  audioClipId: string | null;
  /** The selected automation clip. */
  autoClipId: string | null;
  /** The automation clip whose curve is open in the editor. */
  /** Height of the timeline's track area, in pixels (the splitter above the transport sets it). */
  panelH: number;
  /** Heights of individually resized tracks (picture, automation or audio), by track id. */
  trackH: Record<string, number>;
  /** Timeline tool: selection (A), trim (T: ripple, roll, slip, slide), blade (B) or the pencil (P: draws steps on curves). */
  tool: 'select' | 'trim' | 'blade' | 'draw';
  /** The bin item F9–F12 edits use. */
  binSel: { media: string } | { comp: string } | null;
  /** The right-click menu on a clip, if open. */
  clipMenu: { x: number; y: number; clip: string; frame: number } | null;
  /** The right-click menu on audio (a bin item with sound, or an audio clip), if open. */
  audioMenu: { x: number; y: number; media: string; clip?: string } | null;
  /** The right-click menu on a param, if open. */
  menu: { x: number; y: number; target: AutoTarget } | null;
  /** What goes on a video export's soundtrack. */
  exportAudio: 'tracks' | 'video' | 'none';
  snap: SnapMode;
  /** Timeline zoom in pixels per frame. */
  zoom: number;
  /** Monitor view: zoom factor over "fit", and pan in screen pixels from centre. */
  view: { z: number; x: number; y: number };
}

const firstClip = (p: Project, compId: string) => p.comps.find((c) => c.id === compId)?.tracks.flatMap((t) => t.clips)[0];

const fresh = (project: Project) => ({
  project, past: [] as Project[], future: [] as Project[], saved: project, lastKey: null, lastAt: 0, notes: {},
  compId: project.mainComp, clipId: firstClip(project, project.mainComp)?.id ?? null,
  selected: firstClip(project, project.mainComp) ? [firstClip(project, project.mainComp)!.id] : [],
  trackId: null as string | null,
  trackSel: [] as string[],
  compStack: [] as { comp: string; frame: number; loop: { in: number; out: number } | null }[],
  collapsedGroups: {} as Record<string, boolean>,
  autoLanes: true,
  autoFold: {} as Record<string, boolean>,
  follow: true,
  fonts: [] as string[],
  frame: 0, playing: false, loop: null, picking: null,
});

export const createAppStore = (project = newProject()) =>
  createStore<AppState>(() => ({
    ...fresh(project),
    projectPath: null,
    tab: 'clip',
    nodeId: null,
    learn: null,
    performing: false,
    recordHits: false,
    spouting: false,
    guide: false,
    tour: null,
    liveAudio: false,
    liveLevel: 0,
    lastControl: '',
    liveStatus: '',
    stageView: 'monitor',
    gizmo: false,
    // The prototype opens the second card of its default chain.
    open: Object.fromEntries((firstClip(project, project.mainComp)?.chain ?? []).slice(1, 2).map((f) => [f.id, true])),
    resampleMode: 'add',
    exportSize: 0,
    status: { text: 'Ready', kind: '' },
    dims: '',
    variations: false,
    mixer: false,
    showStrips: VIEW.showStrips ?? true,
    showWaves: VIEW.showWaves ?? true,
    preview: VIEW.preview ?? 960,
    workers: VIEW.workers ?? 0,
    times: {},
    dropped: 0,
    exportFormat: 'png',
    jobs: [],
    strips: {},
    proxyProgress: {},
    audioReady: {},
    audioClipId: null,
    autoClipId: null,
    menu: null,
    tool: 'select',
    binSel: null,
    clipMenu: null,
    audioMenu: null,
    panelH: VIEW.panelH ?? 200,
    trackH: VIEW.trackH ?? {},
    exportAudio: 'tracks',
    snap: 'beats',
    zoom: 6,
    view: { z: 1, x: 0, y: 0 },
    clipboard: null,
    rowH: VIEW.rowH ?? 44,
  }));

export type AppStore = ReturnType<typeof createAppStore>;

/** Runs commands with undo history. Pure state logic: no workers, no IPC. */
export function projectActions(store: AppStore) {
  const get = store.getState, set = store.setState;

  return {
    /**
     * Run a command. `key` merges consecutive edits with the same key into one undo step (slider drags,
     * typing, clip drags). Returns the command's result. Throws if the command rejects its arguments.
     */
    run<T = unknown>(name: string, args: Record<string, unknown> = {}, key: string | null = null): T {
      const s = get(), now = Date.now();
      const { project, result } = runCommand(s.project, name, args);
      const merge = key !== null && key === s.lastKey && now - s.lastAt < COALESCE_MS;
      set({
        project,
        past: merge ? s.past : [...s.past, s.project].slice(-HISTORY_LIMIT),
        future: [],
        lastKey: key,
        lastAt: now,
      });
      return result as T;
    },
    /**
     * Run a command against a fixed base project (the state when a drag began), replacing the current project.
     * Dragging a clip across another then shows each position from the start, so passing over a clip
     * doesn't trim it. The whole drag is one undo step back to `base`.
     */
    runFrom<T = unknown>(base: Project, name: string, args: Record<string, unknown>): T {
      const s = get();
      const { project, result } = runCommand(base, name, args);
      const first = s.project === base;
      set({ project, past: first ? [...s.past, base].slice(-HISTORY_LIMIT) : s.past, future: [], lastKey: null });
      return result as T;
    },
    /** Ends a gesture so the next edit with the same key starts a new undo step. */
    endGesture: () => set({ lastKey: null }),
    undo() {
      const s = get();
      if (!s.past.length) return false;
      set({ project: s.past[s.past.length - 1], past: s.past.slice(0, -1), future: [s.project, ...s.future], lastKey: null });
      return true;
    },
    redo() {
      const s = get();
      if (!s.future.length) return false;
      set({ project: s.future[0], future: s.future.slice(1), past: [...s.past, s.project], lastKey: null });
      return true;
    },
    /** Replace the whole project (new / open), clearing history. */
    load(project: Project, projectPath: string | null) {
      set({ ...fresh(project), projectPath, open: {} });
    },
    markSaved(projectPath: string) {
      set({ saved: get().project, projectPath });
    },
    selectComp(compId: string) {
      const c = firstClip(get().project, compId);
      set({ compId, clipId: c?.id ?? null, selected: c ? [c.id] : [], trackId: null, trackSel: [], frame: 0, loop: null, playing: false });
    },
    /** Select one clip, or with `add` toggle it in a multi-selection. */
    selectClip(clipId: string | null, add = false) {
      if (!clipId) return set({ clipId: null, selected: [] });
      const sel = get().selected;
      if (add) {
        const next = sel.includes(clipId) ? sel.filter((x) => x !== clipId) : [...sel, clipId];
        return set({ selected: next, clipId: next.at(-1) ?? null, tab: 'clip' });
      }
      set({ clipId, selected: [clipId], tab: 'clip' });
    },
    toggleOpen: (id: string) => set({ open: { ...get().open, [id]: !get().open[id] } }),
  };
}

export const isDirty = (s: AppState) => s.project !== s.saved;

/** The comp being viewed (falls back to the main comp if it was removed, e.g. by undo). */
export const currentComp = (s: AppState): Comp =>
  s.project.comps.find((c) => c.id === s.compId) ?? s.project.comps.find((c) => c.id === s.project.mainComp)!;

/** The selected clip, if it still exists in the current comp. */
/**
 * The timeline's rows: the current comp's tracks, and under each group row the group's tracks (indented), unless
 * the group is collapsed. Everything on these tracks is editable in place.
 */
export function visibleTracks(s: AppState): { track: Track; comp: Comp; depth: number; group: Comp | null }[] {
  const out: { track: Track; comp: Comp; depth: number; group: Comp | null }[] = [];
  const walk = (comp: Comp, depth: number, seen: Set<string>) => {
    for (const t of comp.tracks) {
      const g = t.clips.length === 1 ? groupOf(s.project, t.clips[0].id) : null;
      const inner = g ? (s.project.comps.find((c) => c.id === g.inner) ?? null) : null;
      out.push({ track: t, comp, depth, group: inner });
      if (inner && !s.collapsedGroups[t.id] && !seen.has(inner.id)) walk(inner, depth + 1, new Set([...seen, inner.id]));
    }
  };
  walk(currentComp(s), 0, new Set([currentComp(s).id]));
  return out;
}

/** Clips on the visible tracks (the comp's and its open groups'). */
export const visibleClips = (s: AppState): Clip[] => visibleTracks(s).flatMap((r) => r.track.clips);

export function currentClip(s: AppState): Clip | null {
  if (!s.clipId) return null;
  return visibleClips(s).find((c) => c.id === s.clipId) ?? null;
}

/** The chain the rack shows: the selected clip's, or the comp's final chain on the comp tab. */
/** The node graph the rack and the Nodes view work on: the comp's final graph, or the selected clip's. */
export const currentGraph = (s: AppState): Graph | undefined => (s.tab === 'comp' ? currentComp(s).finalGraph : currentClip(s)?.graph);
export const currentNode = (s: AppState): GraphNode | undefined => currentGraph(s)?.nodes.find((n) => n.id === s.nodeId);

/** A chain by rack target: "final:<comp>", "node:<stack node>" (an extra stack), or a clip id. */
export const chainFor = (s: AppState, target: string): EffectInstance[] => {
  if (target.startsWith('final:')) return currentComp(s).finalChain;
  if (target.startsWith('track:')) return visibleTracks(s).find((r) => r.track.id === target.slice(6))?.track.chain ?? EMPTY;
  if (target.startsWith('node:')) return currentGraph(s)?.nodes.find((n) => n.id === target.slice(5))?.chain ?? EMPTY;
  return visibleClips(s).find((k) => k.id === target)?.chain ?? EMPTY;
};
const EMPTY: EffectInstance[] = [];

export const store = createAppStore();

// Layout sizes are per-viewer conveniences: remembered in localStorage (which may be unavailable).
store.subscribe((s, prev) => {
  if (s.panelH === prev.panelH && s.trackH === prev.trackH && s.rowH === prev.rowH && s.preview === prev.preview && s.workers === prev.workers && s.showStrips === prev.showStrips && s.showWaves === prev.showWaves) return;
  try {
    localStorage.setItem(VIEW_KEY, JSON.stringify({ panelH: s.panelH, trackH: s.trackH, rowH: s.rowH, preview: s.preview, workers: s.workers, showStrips: s.showStrips, showWaves: s.showWaves }));
  } catch {
    /* not remembered this time */
  }
});
export const actions = projectActions(store);
export const useApp = <T,>(sel: (s: AppState) => T) => useStore(store, sel);

// Read-only view of the state for end-to-end tests and debugging from the devtools console.
const debug = globalThis as unknown as { __moshpitState?: () => AppState; __moshpitRun?: (name: string, args: Record<string, unknown>) => unknown };
debug.__moshpitState = () => store.getState();
// Run a command on the app's project, as the UI would (tests and debugging).
debug.__moshpitRun = (name, args) => actions.run(name, args);
(globalThis as unknown as { __moshpitSet?: (patch: Partial<AppState>) => void }).__moshpitSet = (patch) => store.setState(patch);
