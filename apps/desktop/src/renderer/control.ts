// The control API's methods (main/control.ts carries them over WebSocket JSON-RPC). Everything that changes the
// project goes through the command layer, so it's validated and undoable like an edit in the UI.
import { EFFECTS, RECIPES } from '@moshpit/engine';
import { COMMANDS } from '@moshpit/project';
import { errMsg, finalFrames, loadProject, MAX_EXPORT, render, reseed, saveProject, targetClip } from './controller';
import { pause, play, seek } from './player';
import { actions, currentComp, store } from './store';

type Params = Record<string, unknown>;

/** A compact view of the project for scripts and assistants: comps, tracks, clips and their effects. */
function state() {
  const s = store.getState(), p = s.project, comp = currentComp(s);
  return {
    projectPath: s.projectPath, dirty: s.project !== s.saved, comp: comp.id, frame: s.frame, playing: s.playing,
    selectedClip: s.clipId, tempo: p.tempo,
    media: p.media.map((m) => ({ id: m.id, name: m.name, kind: m.audio && !m.video ? 'audio' : m.video ? 'video' : 'image' })),
    comps: p.comps.map((c) => ({
      id: c.id, name: c.name, fps: c.fps, frames: c.frames, seed: c.seed, longSide: c.longSide,
      finalChain: c.finalChain.map((f) => ({ id: f.id, type: f.type, on: f.on, params: f.params })),
      tracks: c.tracks.map((t) => ({
        id: t.id, name: t.name, blend: t.blend, opacity: t.opacity, mute: t.mute,
        clips: t.clips.map((k) => ({
          id: k.id, kind: k.kind, start: k.start, length: k.length, sources: k.sources, graph: !!k.graph,
          chain: k.chain.map((f) => ({ id: f.id, type: f.type, on: f.on, params: f.params })),
        })),
      })),
      audio: c.audio.map((t) => ({ id: t.id, name: t.name, clips: t.clips.length })),
      triggers: c.triggers ?? [],
    })),
  };
}

const METHODS: Record<string, (p: Params) => unknown> = {
  /** Every project command with its description and arguments (ArgSpecs, which map onto JSON Schema). */
  commands: () => Object.values(COMMANDS).map((c) => ({ name: c.name, description: c.description, args: c.args })),
  /** Run any project command (undoable). */
  run: (p) => actions.run(String(p.name), (p.args as Params) ?? {}),
  state,
  effects: () => Object.values(EFFECTS).map((e) => ({ type: e.type, label: e.label, params: Object.keys(e.params) })),
  recipes: () => Object.keys(RECIPES),
  // The SPEC's control API.
  setParam: (p) => actions.run('param.set', { effect: p.effect, key: p.key, value: p.value }),
  loadRecipe: (p) => {
    const clip = (p.clip as string) ?? targetClip();
    if (!clip) throw new Error('No clip to load the recipe into: pass clip, or select one.');
    return actions.run('recipe.apply', { clip, recipe: p.recipe });
  },
  trigger: (p) => {
    // A manual hit: reseed the comp, or toggle an effect.
    if (p.action === 'reseed' || !p.action) return reseed();
    if (p.action === 'toggle') {
      const fx = currentComp(store.getState()).tracks.flatMap((t) => t.clips.flatMap((k) => k.chain)).concat(currentComp(store.getState()).finalChain).find((f) => f.id === p.effect);
      if (!fx) throw new Error(`No effect ${p.effect} in this comp.`);
      return actions.run('effect.set', { effect: fx.id, on: !fx.on });
    }
    throw new Error('trigger action is "reseed" or "toggle".');
  },
  render: async (p) => {
    const s = store.getState(), comp = currentComp(s);
    const frame = typeof p.frame === 'number' ? Math.max(0, Math.min(comp.frames - 1, p.frame)) : s.frame;
    const size = Math.min(MAX_EXPORT, typeof p.size === 'number' ? p.size : comp.longSide);
    const o = await render(s.project, comp.id, frame, size, 'batch', true, finalFrames);
    return { png: new Uint8Array(o.data), width: o.width, height: o.height };
  },
  seek: (p) => seek(Number(p.frame) || 0),
  play: () => play(),
  pause: () => pause(),
  undo: () => actions.undo(),
  redo: () => actions.redo(),
  open: async (p) => {
    const path = String(p.path);
    const r = await loadProject(path, await window.moshpit.readText(path));
    if (!r) throw new Error(store.getState().status.text);
    await r.audio;
    return { missing: r.missing };
  },
  save: async (p) => {
    // Saving needs a path when the project has none yet (no dialogs from a script).
    if (typeof p.path === 'string') store.setState({ projectPath: p.path });
    if (!store.getState().projectPath) throw new Error('The project has no file yet: pass path.');
    if (!(await saveProject())) throw new Error(store.getState().status.text);
    return { path: store.getState().projectPath };
  },
};

/** Answer control calls from main. */
export function listenForControl() {
  return window.moshpit.onControlCall(async (id, method, params) => {
    const fn = METHODS[method];
    if (!fn) return window.moshpit.controlReply(id, false, `Unknown method "${method}". Methods: ${Object.keys(METHODS).join(', ')}.`);
    try {
      window.moshpit.controlReply(id, true, await fn(params));
    } catch (e) {
      window.moshpit.controlReply(id, false, errMsg(e));
    }
  });
}
