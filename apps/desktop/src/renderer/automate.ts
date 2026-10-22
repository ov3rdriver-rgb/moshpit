// Automation helpers for the UI: naming targets, creating clips from a slider, and live values while playing.
import { applyAutomation, EFFECTS, makeSampler, targetDef, type AutoTarget, type Comp } from '@moshpit/engine';
import type { Project } from '@moshpit/project';
import { audioData } from './audio';
import { setStatus, tryRun } from './controller';
import { actions, currentComp, store } from './store';

/** A human name for what an automation clip drives, e.g. "RGB split › Red X" or "Track 2 › opacity". */
export function targetLabel(p: Project, comp: Comp, t: AutoTarget): string {
  if ('track' in t) return `${comp.tracks.find((x) => x.id === t.track)?.name ?? 'missing track'} › opacity`;
  const d = targetDef(comp, t);
  if ('base' in t) return `Base mix › ${d?.label ?? t.param}`;
  const fx = [...comp.finalChain, ...comp.tracks.flatMap((x) => x.clips.flatMap((k) => k.chain))].find((f) => f.id === t.effect);
  return fx ? `${EFFECTS[fx.type]?.label ?? fx.type} › ${d?.label ?? t.param}` : `missing effect › ${t.param}`;
}

export const sameTarget = (a: AutoTarget, b: AutoTarget) => JSON.stringify(a) === JSON.stringify(b);

/** The picture clip a target lives in (for the clip's time range), if any. */
function clipOf(comp: Comp, t: AutoTarget) {
  if ('base' in t) return comp.tracks.flatMap((x) => x.clips).find((k) => k.id === t.base);
  if ('effect' in t) return comp.tracks.flatMap((x) => x.clips).find((k) => k.chain.some((f) => f.id === t.effect));
  return undefined;
}

/**
 * Automate a target: a new automation clip on its own track, spanning the loop region, else the target's clip,
 * else the whole comp. Curve clips open in the curve editor. One undo step.
 */
export function automate(target: AutoTarget, kind: 'curve' | 'audio') {
  const s = store.getState(), comp = currentComp(s), p = s.project;
  if (kind === 'audio' && !comp.audio.some((t) => t.clips.length)) {
    setStatus('Audio automation follows an audio track: add some audio first (+ Audio).', 'err');
    return;
  }
  const host = clipOf(comp, target);
  const start = s.loop ? s.loop.in : (host?.start ?? 0);
  const length = s.loop ? s.loop.out - s.loop.in : (host?.length ?? comp.frames);
  const key = `automate:${Date.now()}`;
  try {
    const track = actions.run<string>('auto.addTrack', { comp: comp.id, name: targetLabel(p, comp, target) }, key);
    const id = actions.run<string>('auto.addClip', { track, start, length: Math.max(1, length), target, kind, ...(kind === 'curve' ? { preset: 'flat' } : {}) }, key);
    actions.endGesture();
    store.setState({ autoClipId: id, audioClipId: null, selected: [], clipId: s.clipId, editingCurve: kind === 'curve' ? id : null, tab: 'clip' });
  } catch (e) {
    setStatus(e instanceof Error ? e.message : String(e), 'err');
  }
}

/** Automation clips (with their tracks) that drive a target in the current comp. */
export function clipsFor(comp: Comp, t: AutoTarget) {
  return comp.automation.flatMap((tr) => tr.clips.filter((c) => sameTarget(c.target, t)).map((c) => ({ clip: c, track: tr })));
}

/** The target's value at the playhead with automation applied (for the live readout on automated sliders). */
export function liveValue(p: Project, comp: Comp, frame: number, t: AutoTarget): unknown {
  const sampler = makeSampler(p.comps, p.media, (h) => audioData(h)?.analysis);
  const c = applyAutomation(comp, frame, p.patterns, p.tempo, sampler);
  if ('track' in t) return c.tracks.find((x) => x.id === t.track)?.opacity;
  if ('base' in t) return (c.tracks.flatMap((x) => x.clips).find((k) => k.id === t.base)?.base as Record<string, unknown> | undefined)?.[t.param];
  return [...c.finalChain, ...c.tracks.flatMap((x) => x.clips.flatMap((k) => k.chain))].find((f) => f.id === t.effect)?.params[t.param];
}

/** Remove the selected automation clip. */
export function deleteAutoClip() {
  const id = store.getState().autoClipId;
  if (!id) return false;
  tryRun('auto.removeClip', { clip: id });
  store.setState({ autoClipId: null, editingCurve: null });
  return true;
}

// For tests and debugging: a target's automated value at a frame.
(globalThis as unknown as { __moshpitLive?: (c: Comp, f: number, t: AutoTarget) => unknown }).__moshpitLive = (c, f, t) =>
  liveValue(store.getState().project, c, f, t);
