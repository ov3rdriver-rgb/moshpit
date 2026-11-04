// Clip envelopes: automation that drives a clip's own settings (its effects, its base mix and fit) travels with
// the clip, as clip keyframes do in an NLE and clip envelopes in Ableton. After every command, automation clips
// whose target lives in a picture clip follow that clip: they move when it moves (not when it is trimmed, where
// the content stays put), split when it splits, are copied when it is duplicated, and go when it is deleted.
// Track automation (opacity, the insert) is absolute and stays where it is.
import type { AutoClip, AutoTarget, Clip, Comp } from '@moshpit/engine';
import { AFTER, COMMANDS } from './commands';
import type { Project } from './model';

type Owner = { clip: Clip; comp: Comp };

/** The picture clip a target lives in (an effect of its chain or graph stacks, or its base / a mix node), with its comp. */
function ownerOf(p: Project, t: AutoTarget): Owner | null {
  if ('track' in t || 'macro' in t) return null;
  for (const comp of p.comps)
    for (const tr of comp.tracks)
      for (const clip of tr.clips) {
        if ('base' in t && (clip.id === t.base || clip.graph?.nodes.some((n) => n.id === t.base))) return { clip, comp };
        if ('effect' in t && (clip.chain.some((f) => f.id === t.effect) || clip.graph?.nodes.some((n) => n.chain?.some((f) => f.id === t.effect)))) return { clip, comp };
      }
  return null;
}

/** The same target on another clip made from `from` (a split half or a duplicate): effects map by chain position, the base by clip id. */
function retarget(t: AutoTarget, from: Clip, to: Clip): AutoTarget | null {
  if ('track' in t || 'media' in t || 'macro' in t) return null;
  if ('base' in t) return t.base === from.id ? { base: to.id, param: t.param } : null;
  const i = from.chain.findIndex((f) => f.id === t.effect);
  return i >= 0 && to.chain[i] ? { effect: to.chain[i].id, param: t.param } : null;
}

/** A clip made from another by split or duplicate keeps its seeds: the new chain's seedKeys are the old effects' ids (or seedKeys). */
function madeFrom(candidate: Clip, from: Clip) {
  return candidate.chain.length === from.chain.length && from.chain.length > 0 && candidate.chain.every((f, i) => f.seedKey === (from.chain[i].seedKey ?? from.chain[i].id));
}

const run = (p: Project, name: string, args: Record<string, unknown>) => COMMANDS[name].apply(p, args);
const REMOVES = new Set(['clip.remove', 'clip.rippleDelete', 'track.remove', 'track.flatten']);
const COPIES = new Set(['clip.duplicate', 'clip.paste']);

/** Automation clips (with their track) in a comp whose target lives in `clip`. */
function envelopes(p: Project, comp: Comp, clip: Clip) {
  return comp.automation.flatMap((tr) => tr.clips.filter((k) => ownerOf(p, k.target)?.clip.id === clip.id).map((k) => ({ clip: k, track: tr })));
}

export function syncEnvelopes(before: Project, after: Project, name: string) {
  if (name.startsWith('auto.')) return;
  for (const compBefore of before.comps) {
    const comp = after.comps.find((c) => c.id === compBefore.id);
    if (!comp || !compBefore.automation.some((t) => t.clips.length)) continue;
    const wasClips = new Map(compBefore.tracks.flatMap((t) => t.clips).map((k) => [k.id, k]));
    const nowClips = new Map(comp.tracks.flatMap((t) => t.clips).map((k) => [k.id, k]));

    for (const [id, was] of wasClips) {
      const now = nowClips.get(id);
      if (!now) {
        // Deleted: its envelopes go with it (an overwrite by another clip is a delete of the clip too).
        if (REMOVES.has(name) || name === 'clip.addMedia' || name === 'clip.add')
          for (const e of envelopes(before, compBefore, was)) if (comp.automation.some((t) => t.clips.some((k) => k.id === e.clip.id))) run(after, 'auto.removeClip', { clip: e.clip.id });
        continue;
      }
      // Moved as a whole (move, slide, ripple shift): envelopes move too. A trim keeps the content, so they stay.
      if (now.start !== was.start && now.length === was.length) {
        const d = now.start - was.start;
        for (const e of envelopes(after, comp, now)) run(after, 'auto.moveClip', { clip: e.clip.id, start: Math.max(0, e.clip.start + d) });
      }
    }

    // New clips made from an old one: the second half of a split, or a duplicate.
    for (const [id, made] of nowClips) {
      if (wasClips.has(id)) continue;
      const from = [...wasClips.values()].find((w) => madeFrom(made, w));
      if (!from) continue;
      const fromNow = nowClips.get(from.id);
      const split = name === 'clip.split' && fromNow && fromNow.start === from.start && fromNow.length + made.length === from.length && made.start === fromNow.start + fromNow.length;
      if (split) {
        const f = made.start;
        for (const e of envelopes(after, comp, fromNow)) {
          const end = e.clip.start + e.clip.length, target = retarget(e.clip.target, from, made);
          if (!target) continue;
          if (e.clip.start >= f) run(after, 'auto.setClip', { clip: e.clip.id, target });
          else if (end > f) run(after, 'auto.setClip', { clip: run(after, 'auto.splitClip', { clip: e.clip.id, frame: f }) as string, target });
        }
      } else if (COPIES.has(name)) {
        const d = made.start - from.start;
        for (const e of envelopes(after, comp, fromNow ?? from)) {
          const target = retarget(e.clip.target, from, made);
          if (!target) continue;
          // Only the part of the envelope over the clip travels; the copy is linked (shares the pattern), like the clip's look.
          const s0 = Math.max(e.clip.start, from.start), s1 = Math.min(e.clip.start + e.clip.length, from.start + from.length);
          if (s1 <= s0) continue;
          const id2 = run(after, 'auto.duplicateClip', { clip: e.clip.id, start: Math.max(0, e.clip.start + d), linked: true }) as string;
          run(after, 'auto.setClip', { clip: id2, target });
          if (e.clip.start < from.start) run(after, 'auto.trimClip', { clip: id2, edge: 'start', frame: Math.max(0, s0 + d) });
          if (e.clip.start + e.clip.length > from.start + from.length) run(after, 'auto.trimClip', { clip: id2, edge: 'end', frame: Math.max(s0 + d + 1, s1 + d) });
        }
      }
    }
  }
}
AFTER.push(syncEnvelopes);

/** Exported for the UI: which clip an automation clip is an envelope of (null for track automation). */
export const envelopeOwner = (p: Project, k: AutoClip) => ownerOf(p, k.target)?.clip ?? null;
