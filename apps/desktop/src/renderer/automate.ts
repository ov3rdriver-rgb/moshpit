// Automation helpers for the UI: naming targets, creating clips from a slider, and live values while playing.
import {
  animatorValue, clipChains, clipPatternFrame, compAnimators, compBases, compEffects, applyAutomation, EFFECTS, followFeature, generatorAt, GENERATORS, makeSampler, normalize, patternValue, resolveParams, targetDef, targetValue, trackProp,
  type Animator, type AutoClip, type AutoTarget, type Comp, type FeatureSampler } from '@moshpit/engine';
import type { Project } from '@moshpit/project';
import { audioData } from './audio';
import { setStatus, tryRun } from './controller';
import { actions, currentComp, store } from './store';

/** A human name for what an automation clip drives, e.g. "RGB split › Red X" or "Track 2 › opacity". */
export function targetLabel(p: Project, comp: Comp, t: AutoTarget): string {
  if ('macro' in t) return `Macro › ${comp.macros?.find((m) => m.id === t.macro)?.name ?? 'missing macro'}`;
  if ('track' in t) {
    const name = comp.tracks.find((x) => x.id === t.track)?.name ?? 'missing track';
    return t.prop === 'send' ? `${name} › send to ${comp.tracks.find((x) => x.id === t.to)?.name ?? 'a missing return'}` : `${name} › opacity`;
  }
  const d = targetDef(comp, t, p.media);
  if ('media' in t) return `${p.media.find((m) => m.id === t.media)?.name ?? 'missing generator'} › ${d?.label ?? t.param}`;
  if ('base' in t) return `Base mix › ${d?.label ?? t.param}`;
  const fx = compEffects(comp).find((f) => f.id === t.effect);
  return fx ? `${EFFECTS[fx.type]?.label ?? fx.type} › ${d?.label ?? t.param}` : `missing effect › ${t.param}`;
}

export const sameTarget = (a: AutoTarget, b: AutoTarget) => JSON.stringify(a) === JSON.stringify(b);

/** The picture track a target belongs to (its opacity, its insert's effects, or its clips' effects and mixes), or null. */
export function targetTrack(comp: Comp, t: AutoTarget): string | null {
  if ('macro' in t) return null;
  if ('track' in t) return comp.tracks.some((x) => x.id === t.track) ? t.track : null;
  for (const tr of comp.tracks) {
    if ('effect' in t && (tr.chain ?? []).some((f) => f.id === t.effect)) return tr.id;
    for (const k of tr.clips) {
      if ('base' in t && (k.id === t.base || k.graph?.nodes.some((n) => n.id === t.base))) return tr.id;
      if ('effect' in t && clipChains(k).some((ch) => ch.some((f) => f.id === t.effect))) return tr.id;
      if ('media' in t && k.sources.some((s) => 'media' in s && s.media === t.media)) return tr.id;
    }
  }
  return null;
}

/** The animatable settings of a generator, as targets. */
function generatorTargets(p: Project, mediaId: string, where: string): { label: string; target: AutoTarget }[] {
  const m = p.media.find((x) => x.id === mediaId), def = m?.generator && GENERATORS[m.generator.type];
  if (!m || !def) return [];
  return Object.entries(def.params)
    .filter(([, d]) => d.animatable && (d.kind === 'number' || d.kind === 'enum' || d.kind === 'bool'))
    .map(([param, d]) => ({ label: `${where}${m.name} › ${d.label}`, target: { media: m.id, param } as AutoTarget }));
}

/** Everything on a picture track that can be automated, for a "+ setting" menu: opacity, the insert's params, its clips' params. */
export function trackTargets(comp: Comp, trackId: string, p: Project = store.getState().project): { label: string; target: AutoTarget }[] {
  const tr = comp.tracks.find((x) => x.id === trackId);
  if (!tr) return [];
  const out: { label: string; target: AutoTarget }[] = [{ label: 'Track › opacity', target: { track: tr.id, prop: 'opacity' } }];
  // Sends to the comp's returns (a return hears senders above and below it).
  for (const r of comp.tracks) if (r.return && r.id !== tr.id) out.push({ label: `Track › send to ${r.name}`, target: { track: tr.id, prop: 'send', to: r.id } });
  const params = (fx: { id: string; type: string }, where: string) =>
    Object.entries(EFFECTS[fx.type]?.params ?? {})
      .filter(([, d]) => d.animatable && (d.kind === 'number' || d.kind === 'enum' || d.kind === 'bool'))
      .map(([param, d]) => ({ label: `${where}${EFFECTS[fx.type]?.label ?? fx.type} › ${d.label}`, target: { effect: fx.id, param } as AutoTarget }));
  for (const fx of tr.chain ?? []) out.push(...params(fx, 'Insert › '));
  tr.clips.forEach((k, i) => {
    const where = tr.clips.length > 1 ? `Clip ${i + 1} › ` : '';
    for (const fx of clipChains(k).flat()) out.push(...params(fx, where));
    if (k.kind === 'mosh') out.push({ label: `${where}Base mix › Pieces`, target: { base: k.id, param: 'count' } }, { label: `${where}Fit › Scale`, target: { base: k.id, param: 'scale' } });
    else out.push({ label: `${where}Fit › Scale`, target: { base: k.id, param: 'scale' } }, { label: `${where}Fit › Position X`, target: { base: k.id, param: 'px' } });
    // Generators the clip shows (text, colours…): their settings animate on comp time.
    for (const s of k.sources) if ('media' in s) out.push(...generatorTargets(p, s.media, where));
  });
  return out;
}

// ---------- modulation, for the lanes ----------

/**
 * What the lanes draw as a band around a target's curve: the audio followers (unmuted) that add to it, and the
 * LFO animator that sets it where no curve does. Followers push the value by up to their amount (0–1 of the
 * range); `reach` sums the pushes of the ones live at a frame, below and above.
 */
export function modulators(p: Project, comp: Comp, t: AutoTarget) {
  const followers = comp.automation.flatMap((tr) => (tr.mute ? [] : tr.clips.filter((c) => c.kind === 'audio' && c.audio && sameTarget(c.target, t))));
  const animator = compAnimators(comp, p.media).find((a) => sameTarget(a.target, t)) ?? null;
  return { followers, animator };
}

export function reach(followers: AutoClip[], frame: number): { lo: number; hi: number } | null {
  let lo = 0, hi = 0, any = false;
  for (const c of followers) {
    if (frame < c.start || frame >= c.start + c.length) continue;
    any = true;
    const a = c.audio!.amount;
    if (a < 0) lo += a;
    else hi += a;
  }
  return any ? { lo, hi } : null;
}

/** The curve value (0–1) a target has at a frame: the last live curve clip on the lowest track, as the render picks it. */
export function curveAt(p: Project, comp: Comp, t: AutoTarget, frame: number): number | null {
  let v: number | null = null;
  for (const tr of comp.automation) {
    if (tr.mute) continue;
    for (const c of tr.clips) {
      if (c.kind !== 'curve' || !c.pattern || frame < c.start || frame >= c.start + c.length || !sameTarget(c.target, t)) continue;
      const pat = p.patterns[c.pattern];
      if (pat) v = patternValue(pat, clipPatternFrame(c, pat, frame));
    }
  }
  return v;
}

/** What an audio follower adds to (0–1): the curve at the frame, else the animator, else the slider's own value. */
export function followerBase(p: Project, comp: Comp, t: AutoTarget, animator: Animator | null, frame: number): number {
  const curve = curveAt(p, comp, t, frame);
  if (curve !== null) return curve;
  const lfo = animator ? animatorValue(animator, comp, frame, p.tempo) : null;
  if (lfo !== null) return lfo;
  const def = targetDef(comp, t, p.media);
  return def ? Math.max(0, Math.min(1, normalize(def, targetValue(comp, t, p.media)))) : 0;
}

/** A sampler over the project's analysed audio (silence where the analysis isn't in yet), and a follower's push through it. */
export const featureSampler = (p: Project) => makeSampler(p.comps, p.media, (h) => audioData(h)?.analysis);
export const followerPush = (s: FeatureSampler, comp: Comp, c: AutoClip, frame: number) => followFeature(s, c.audio!, frame / comp.fps) * c.audio!.amount;

/** The picture clip a target lives in (for the clip's time range), if any. */
export function clipOf(comp: Comp, t: AutoTarget) {
  if ('base' in t) return compBases(comp).find((b) => b.id === t.base)?.clip;
  if ('effect' in t) return comp.tracks.flatMap((x) => x.clips).find((k) => clipChains(k).some((ch) => ch.some((f) => f.id === t.effect)));
  if ('media' in t) return comp.tracks.flatMap((x) => x.clips).find((k) => k.sources.some((s) => 'media' in s && s.media === t.media));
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
    store.setState({ autoClipId: id, audioClipId: null, selected: [], clipId: s.clipId, tab: 'clip' });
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
  const sampler = featureSampler(p);
  const c = applyAutomation(comp, frame, p.patterns, p.tempo, sampler, p.markers, p);
  if ('media' in t) {
    const m = p.media.find((x) => x.id === t.media);
    const g = m && generatorAt(c, frame, p.patterns, p.tempo, m, sampler).generator;
    return g ? (resolveParams(GENERATORS[g.type]?.params ?? {}, g.params) as Record<string, unknown>)[t.param] : undefined;
  }
  if ('macro' in t) return c.macros?.find((m) => m.id === t.macro)?.value;
  if ('track' in t) return trackProp(c, t);
  if ('base' in t) return (compBases(c).find((b) => b.id === t.base)?.base as Record<string, unknown> | undefined)?.[t.param];
  return compEffects(c).find((f) => f.id === t.effect)?.params[t.param];
}

/** Remove the selected automation clip. */
export function deleteAutoClip() {
  const id = store.getState().autoClipId;
  if (!id) return false;
  tryRun('auto.removeClip', { clip: id });
  store.setState({ autoClipId: null });
  return true;
}

// For tests and debugging: a target's automated value at a frame.
(globalThis as unknown as { __moshpitLive?: (c: Comp, f: number, t: AutoTarget) => unknown }).__moshpitLive = (c, f, t) =>
  liveValue(store.getState().project, c, f, t);
