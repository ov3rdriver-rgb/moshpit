import { runCliJob } from './cli';
import { listenForControl } from './control';
import { collectErrors, reportBug } from './bugreport';
import { Guide } from './components/Guide';
import { recipeKey } from './perform';
import { startLive } from './live';
import { InfoView } from './components/InfoView';
import { RECIPES, compSize } from '@moshpit/engine';
import { useEffect, useState } from 'react';
import type { MenuCommand } from '../shared/api';
import { ParamMenu } from './components/AutoPanel';
import { AudioMenu } from './components/AudioMenu';
import { ClipMenu } from './components/ClipMenu';
import { appendFromBin, editFromBin, jumpEdit, nudge, placeOnTop, replaceFromBin, selectForward, toggleEnabled, toggleLink, toggleTransition, zoomToFit } from './edits';
import { Rack } from './components/Rack';
import { Stage } from './components/Stage';
import {
  addBrowserFiles,
  addImagesDialog,
  boot,
  exportPreset,
  importPreset,
  MAX_EXPORT,
  newProjectCmd,
  nextTake,
  openProjectDialog,
  openProjectPath,
  reseed,
  resample,
  saveProject,
  setStatus,
  targetClip,
  tryRun,
} from './controller';
import { addMarker, combineSelected, copySelected, deleteSelectedClip, duplicateSelected, groupSelectedTracks, pasteClip, splitAtPlayhead } from './components/Timeline';
import { consolidateSelected, EXPORT_FORMATS, queueExport } from './exporter';
import { seek, setLoop, shuttle, step, togglePlay } from './player';
import { loadFonts } from './fonts';
import { actions, currentComp, store, useApp, type ExportFormatId } from './store';

/** Which chain card each recipe opens, matching the prototype. */
const RECIPE_OPEN: Record<string, number> = {
  'Mosaic drip portrait': 1, 'Body-part collage': 1, 'Landmark mesh': 2, 'Blob tracker': 2, 'Colour blob tracker': 0, 'Classic mosh': 1,
};
/** Output sizes: social, video and print (the long side sets how big effects draw). */
const SIZE_PRESETS: [string, number, number][] = [
  ['1080 × 1080 · square', 1080, 1080],
  ['1080 × 1350 · 4:5 portrait', 1080, 1350],
  ['1080 × 1920 · 9:16 story', 1080, 1920],
  ['1280 × 720 · 720p', 1280, 720],
  ['1920 × 1080 · 1080p', 1920, 1080],
  ['3840 × 2160 · 4K', 3840, 2160],
  ['3600 × 3600 · 12″ sleeve, 300 dpi', 3600, 3600],
  ['2480 × 3508 · A4, 300 dpi', 2480, 3508],
  ['3508 × 4961 · A3, 300 dpi', 3508, 4961],
  ['3600 × 5400 · 24 × 36″ poster, 150 dpi', 3600, 5400],
];
const MAX_SIDE = 8192;
const EXPORT_SIZES = [0, 2048, 4096, 6144, MAX_EXPORT];

const isTextField = (t: EventTarget | null) =>
  t instanceof HTMLElement && !!t.closest('input,select,textarea');
/** Typing into a field: text-like inputs and textareas (not sliders, checkboxes or dropdowns). */
const isTyping = (t: EventTarget | null) =>
  t instanceof HTMLTextAreaElement ||
  (t instanceof HTMLInputElement && !['range', 'checkbox', 'radio', 'button', 'color'].includes(t.type));

function undoRedo(redo: boolean) {
  // In a text field, undo edits the text; elsewhere it undoes the last document edit.
  if (isTextField(document.activeElement) && (document.activeElement as HTMLInputElement).type === 'text') {
    document.execCommand(redo ? 'redo' : 'undo');
    return;
  }
  if (!(redo ? actions.redo() : actions.undo())) setStatus(redo ? 'Nothing to redo' : 'Nothing to undo');
}

export const COMMANDS: Record<MenuCommand, () => unknown> = {
  new: newProjectCmd,
  open: openProjectDialog,
  save: () => saveProject(),
  saveAs: () => saveProject(true),
  addImages: () => addImagesDialog(),
  exportPng: queueExport,
  playPause: togglePlay,
  importPreset,
  exportPreset,
  undo: () => undoRedo(false),
  redo: () => undoRedo(true),
  variations: () => store.setState({ variations: true }),
  resample,
  reseed,
  reportBug,
  guide: () => store.setState({ guide: true }),
  tour: () => store.setState({ tour: 0, tab: 'clip', guide: false }),
};

function TopBar() {
  const comp = useApp(currentComp);
  const exportSize = useApp((s) => s.exportSize);
  const exportFormat = useApp((s) => s.exportFormat);
  const exportAudio = useApp((s) => s.exportAudio);
  const frames = comp.frames;
  const set = (args: Record<string, unknown>) => tryRun('comp.set', { comp: comp.id, ...args });
  const canUndo = useApp((s) => s.past.length > 0);
  const canRedo = useApp((s) => s.future.length > 0);
  return (
    <div className="top">
      <div className="logo">
        moshpit<small>image glitch rack</small>
      </div>
      <div className="ctl">
        <button
          type="button"
          className="btn"
          disabled={!canUndo}
          onClick={COMMANDS.undo}
          title="Undo (Ctrl/Cmd+Z)"
        >
          Undo
        </button>
        <button type="button" className="btn" disabled={!canRedo} onClick={COMMANDS.redo} title="Redo">
          Redo
        </button>
      </div>
      <div className="ctl">
        <label htmlFor="seed">seed</label>
        <input
          id="seed"
          title="Project seed: the same seed always gives the same look (R picks a new one)"
          type="number"
          min={0}
          max={999999}
          key={comp.seed}
          defaultValue={comp.seed}
          onBlur={(e) => {
            const v = Math.min(999999, Math.max(0, Math.floor(+e.target.value) || 0));
            if (v !== comp.seed) set({ seed: v });
            else e.target.value = String(v);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter') e.currentTarget.blur();
          }}
        />
        <button type="button" className="btn" onClick={reseed} title="New random seed (R)">
          Reseed
        </button>
      </div>
      <SizeControl />
      <div className="ctl">
        <label htmlFor="recipe">recipe</label>
        <select
          id="recipe"
          title="Load a ready-made look (base mix and chain) into the selected clip"
          value=""
          onChange={(e) => {
            const clip = targetClip();
            if (!e.target.value) return;
            if (!clip) return setStatus('Select a clip to apply a recipe to.', 'err');
            tryRun('recipe.apply', { clip, recipe: e.target.value });
            const chain = store.getState().project.comps.flatMap((c) => c.tracks.flatMap((t) => t.clips)).find((c) => c.id === clip)?.chain ?? [];
            const open = RECIPE_OPEN[e.target.value] ?? 0;
            store.setState({ open: chain[open] ? { [chain[open].id]: true } : {} });
            setStatus('Loaded recipe ' + e.target.value);
          }}
        >
          <option value="">Load a recipe…</option>
          {Object.keys(RECIPES).map((n) => (
            <option key={n}>{n}</option>
          ))}
        </select>
      </div>
      <div className="ctl">
        <label htmlFor="bg">background</label>
        <select id="bg" title="Background behind transparent areas (transparent keeps alpha in exports)" value={comp.background} onChange={(e) => set({ background: e.target.value })}>
          {['transparent', 'white', 'black'].map((b) => (
            <option key={b}>{b}</option>
          ))}
        </select>
      </div>
      <button type="button" className="btn" onClick={resample} title="Add the current render to Sources (S)">
        Resample
      </button>
      <button type="button" className="btn" title="Preview six random seeds side by side and pick one" onClick={COMMANDS.variations}>
        Variations
      </button>
      <button type="button" className="btn" title="Save the selected clip's look as a preset file" onClick={exportPreset}>
        Save preset
      </button>
      <button type="button" className="btn" title="Load a preset file into the selected clip" onClick={importPreset}>
        Load preset
      </button>
      <div className="ctl">
        <select
          aria-label="Export size"
          title="Export size: the comp's long side, or bigger (up to 8K)"
          value={exportSize}
          onChange={(e) => store.setState({ exportSize: +e.target.value })}
        >
          {EXPORT_SIZES.map((n) => (
            <option key={n} value={n}>
              {n ? `${n}px` : 'at long side'}
            </option>
          ))}
        </select>
        <select
          aria-label="Export format"
          title="PNG exports this frame; the others export the loop (or the whole comp) through the queue"
          id="format"
          value={exportFormat}
          onChange={(e) => store.setState({ exportFormat: e.target.value as ExportFormatId })}
        >
          {EXPORT_FORMATS.map((f) => (
            <option key={f.id} value={f.id} disabled={f.id !== 'png' && frames <= 1}>
              {f.label}
            </option>
          ))}
        </select>
        <select
          aria-label="Export soundtrack"
          id="exportAudio"
          title="Soundtrack for video exports: the audio tracks mixed, the first video's own sound, or silence"
          value={exportAudio}
          onChange={(e) => store.setState({ exportAudio: e.target.value as 'tracks' | 'video' | 'none' })}
        >
          <option value="tracks">audio tracks</option>
          <option value="video">video sound</option>
          <option value="none">no sound</option>
        </select>
        <button type="button" className="btn primary" id="export" title="Export in the chosen format and size (video formats go to the export queue)" onClick={queueExport}>
          Export
        </button>
      </div>
    </div>
  );
}

/**
 * The comp's output size: a preset, "match first source", or any width × height (locked to the current shape
 * unless you unlock it). The preview size (transport bar) is separate, so a big export never slows playback.
 */
function SizeControl() {
  const comp = useApp(currentComp);
  // Selected as a string: a selector must not return a fresh array on every read.
  const [w, h] = useApp((s) => compSize(s.project, currentComp(s)).join('x')).split('x').map(Number);
  const [lock, setLock] = useState(true);
  const first = comp.aspect === 'first image';
  const preset = SIZE_PRESETS.find(([, pw, ph]) => !first && pw === w && ph === h);
  const value = first ? 'first' : preset ? `${preset[1]}x${preset[2]}` : 'custom';
  const set = (patch: Record<string, unknown>) => tryRun('comp.set', { comp: comp.id, ...patch });
  const clampSide = (v: number) => Math.max(8, Math.min(MAX_SIDE, Math.round(v) || 8));
  /** One side typed: scale the other with it (locked), or take it as is. */
  const typed = (side: 'w' | 'h', raw: number) => {
    const v = clampSide(raw);
    if (lock) {
      // Keep the shape: the long side follows the typed side in proportion (the first-source shape stays as such).
      const longSide = clampSide(side === 'w' ? (v * comp.longSide) / w : (v * comp.longSide) / h);
      if (longSide !== comp.longSide) set({ longSide });
      return;
    }
    const nw = side === 'w' ? v : w, nh = side === 'h' ? v : h;
    set({ longSide: Math.max(nw, nh), aspect: `${nw}:${nh}` });
  };
  const sideInput = (side: 'w' | 'h', px: number) => (
    <input
      id={side === 'w' ? 'sizeW' : 'sizeH'} type="number" min={8} max={MAX_SIDE} key={`${side}${px}`} defaultValue={px} aria-label={side === 'w' ? 'Width' : 'Height'}
      title={`${side === 'w' ? 'Width' : 'Height'} in pixels (8 to ${MAX_SIDE})`}
      onBlur={(e) => (clampSide(+e.target.value) !== px ? typed(side, +e.target.value) : (e.target.value = String(px)))}
      onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
    />
  );
  return (
    <div className="ctl sizebox">
      <label htmlFor="size">size</label>
      <select
        id="size" title="Output size: a preset, the first source's shape, or type any width and height" value={value}
        onChange={(e) => {
          const v = e.target.value;
          if (v === 'first') set({ aspect: 'first image' });
          else if (v !== 'custom') {
            const [pw, ph] = v.split('x').map(Number);
            set({ longSide: Math.max(pw, ph), aspect: `${pw}:${ph}` });
          }
        }}
      >
        <option value="first">match first source</option>
        {SIZE_PRESETS.map(([label, pw, ph]) => <option key={label} value={`${pw}x${ph}`}>{label}</option>)}
        <option value="custom">custom</option>
      </select>
      {sideInput('w', w)}
      <span className="aux">×</span>
      {sideInput('h', h)}
      <button
        type="button" className={'btn mini lock' + (lock ? ' on' : '')} aria-pressed={lock}
        title={lock ? 'Shape locked: typing one side scales the other. Click to set width and height separately' : 'Shape free: width and height are set separately. Click to lock the shape'}
        onClick={() => setLock(!lock)}
      >
        {lock ? '🔗' : '⛓️‍💥'}
      </button>
    </div>
  );
}

export function App() {
  useEffect(() => {
    collectErrors();
    boot();
    void loadFonts();
    // Command-line mode (a hidden window): run the job instead of waiting for the user.
    void window.moshpit.cliJob().then((job) => job && runCliJob(job));
    const offControl = listenForControl();
    let offLive: (() => void) | undefined;
    void startLive().then((off) => (offLive = off));
    const offMenu = window.moshpit.onMenu((cmd) => COMMANDS[cmd]?.());
    const offOpen = window.moshpit.onOpenPath(openProjectPath);
    const onKey = (e: KeyboardEvent) => {
      // Performing: 1–6 load a recipe onto the selected clip.
      if (store.getState().performing && /^[1-6]$/.test(e.key) && !isTyping(e.target) && !e.ctrlKey && !e.metaKey && !e.altKey) {
        if (recipeKey(Number(e.key), Object.keys(RECIPES))) {
          e.preventDefault();
          return;
        }
      }
      if (e.key === 'F1') {
        e.preventDefault();
        store.setState({ guide: !store.getState().guide });
        return;
      }
      if (e.key === 'Escape' && store.getState().guide) {
        store.setState({ guide: false });
        return;
      }
      if (e.key === 'Escape' && store.getState().learn) {
        store.setState({ learn: null });
        setStatus('Learning cancelled');
        return;
      }
      if (e.key === 'Escape' && store.getState().picking) {
        store.setState({ picking: null });
        setStatus('Colour pick cancelled');
        return;
      }
      if (e.key === 'Escape' && store.getState().variations) {
        store.setState({ variations: false });
        return;
      }
      // Space plays from anywhere except while typing, so it still works after using a dropdown or slider.
      if (e.key === ' ' && !isTyping(e.target) && !(e.target instanceof HTMLButtonElement)) {
        e.preventDefault();
        togglePlay();
        return;
      }
      if (isTextField(e.target)) return;
      if (e.ctrlKey || e.metaKey) {
        const k = e.key.toLowerCase();
        const cmd = k === 'k' ? splitAtPlayhead : k === 'g' ? () => groupSelectedTracks() || combineSelected() : k === 'd' ? duplicateSelected : k === 'j' ? consolidateSelected : k === 't' ? toggleTransition : null;
        if (cmd) {
          e.preventDefault();
          cmd();
          return;
        }
      }
      if (e.shiftKey && (e.key === 'Delete' || e.key === 'Backspace')) {
        deleteSelectedClip(true);
        return;
      }
      // Function keys: edits from the selected bin item.
      const fn: Record<string, () => void> = {
        F9: () => editFromBin('insert'), F10: () => editFromBin('overwrite'), F11: replaceFromBin, F12: e.shiftKey ? appendFromBin : placeOnTop,
      };
      if (fn[e.key]) {
        e.preventDefault();
        fn[e.key]();
        return;
      }
      if (e.altKey && (e.key === 'y' || e.key === 'Y')) {
        selectForward(true);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.key === 'l' || e.key === 'L')) {
        e.preventDefault();
        toggleLink();
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const k = e.key.toLowerCase();
      if (k === 'r') {
        // R reseeds the comp; Shift+R steps the clip under the playhead (or selected) to its next take.
        if (e.shiftKey) nextTake();
        else reseed();
      } else if (e.key === 's' || e.key === 'S') resample();
      else if (e.key === ' ') {
        // A focused button already treats Space as a click.
        if (e.target instanceof HTMLButtonElement) return;
        e.preventDefault();
        togglePlay();
      } else if (e.key === 'ArrowLeft') step(e.shiftKey ? -10 : -1);
      else if (e.key === 'ArrowRight') step(e.shiftKey ? 10 : 1);
      else if (e.key === 'Home') seek(0);
      else if (e.key === 'i' || e.key === 'I') setLoop('in');
      else if (e.key === 'o' || e.key === 'O') setLoop('out');
      else if (e.key === 'm' || e.key === 'M') addMarker();
      else if (e.key === 'n' || e.key === 'N') {
        const order = ['off', 'frames', 'beats', 'bars'] as const, s = store.getState().snap;
        store.setState({ snap: order[(order.indexOf(s) + 1) % order.length] });
        setStatus('Snap: ' + store.getState().snap);
      } else if (e.key === 'Delete' || e.key === 'Backspace') deleteSelectedClip(e.shiftKey);
      else if (e.key === 'End') seek(currentComp(store.getState()).frames - 1);
      // Editor keys (as in DaVinci Resolve).
      else if (k === 'a') store.setState({ tool: 'select' });
      else if (k === 't') store.setState({ tool: 'trim' });
      else if (k === 'b') store.setState({ tool: 'blade' });
      else if (k === 'p') store.setState({ tool: 'draw' });
      else if (k === 'j') shuttle(-1);
      else if (k === 'k') shuttle(0);
      else if (k === 'l') shuttle(1);
      else if (e.key === ',' || e.key === '<') nudge(e.shiftKey ? -5 : -1);
      else if (e.key === '.' || e.key === '>') nudge(e.shiftKey ? 5 : 1);
      else if (e.key === 'ArrowUp') {
        e.preventDefault();
        jumpEdit(-1);
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        jumpEdit(1);
      } else if (k === 'y') selectForward(false);
      else if (k === 'd') toggleEnabled();
      else if (e.key === 'Z' && e.shiftKey) zoomToFit();
    };
    // Copy and paste: images from the system clipboard import; otherwise a copied clip pastes at the playhead.
    const onCopy = (e: ClipboardEvent) => {
      if (isTextField(document.activeElement)) return;
      if (copySelected()) e.preventDefault();
    };
    const onPaste = (e: ClipboardEvent) => {
      if (isTyping(document.activeElement)) return;
      const fs = [...(e.clipboardData?.files ?? [])];
      if (fs.length) addBrowserFiles(fs);
      else if (pasteClip()) e.preventDefault();
    };
    const onDragOver = (e: DragEvent) => e.preventDefault();
    const onDrop = (e: DragEvent) => {
      e.preventDefault();
      if (e.dataTransfer?.files.length) addBrowserFiles(e.dataTransfer.files);
    };
    document.addEventListener('keydown', onKey);
    document.addEventListener('paste', onPaste);
    document.addEventListener('copy', onCopy);
    document.addEventListener('dragover', onDragOver);
    document.addEventListener('drop', onDrop);
    return () => {
      offMenu();
      offOpen();
      offControl();
      offLive?.();
      document.removeEventListener('keydown', onKey);
      document.removeEventListener('paste', onPaste);
      document.removeEventListener('copy', onCopy);
      document.removeEventListener('dragover', onDragOver);
      document.removeEventListener('drop', onDrop);
    };
  }, []);
  return (
    <div className="app">
      <TopBar />
      <div className="main">
        <div className="side">
          <Rack />
          <InfoView />
        </div>
        <Stage />
        <ParamMenu />
        <ClipMenu />
      <AudioMenu />
        <Guide />
      </div>
    </div>
  );
}
