// Triggers: events (audio onsets, beats, bars, markers) that act on the comp: reseed an effect, toggle or gate
// it, cycle a clip through recipes or its takes, or resample a clip's output at the hit back into its sources.
// Everything is worked out from the frame, so any frame renders the same on its own.
import type { FeatureSampler } from './automation';
import { applyRecipe, defaultStill, RECIPES } from './model';
import { compEffects } from './graph';
import { hashStr, mulberry32 } from './rng';
import type { Comp, Marker, Tempo } from './timeline';

/** 'midi note' and 'osc' fire live (the app applies their action as they arrive); renders don't see them. */
export const TRIGGER_SOURCES = ['onset', 'beat', 'bar', 'marker', 'midi note', 'osc'] as const;
export type TriggerSource = (typeof TRIGGER_SOURCES)[number];
export const TRIGGER_ACTIONS = ['reseed', 'toggle', 'gate', 'recipe', 'resample', 'take'] as const;
export type TriggerAction = (typeof TRIGGER_ACTIONS)[number];

export interface Trigger {
  id: string;
  on: boolean;
  source: TriggerSource;
  /** Onsets: the audio track to listen to (absent: the first audio track with clips). */
  track?: string;
  /** MIDI note: the note (0–127; absent: any) and channel (1–16; absent: any). */
  note?: number;
  channel?: number;
  /** OSC: the address that fires it (e.g. /moshpit/hit). */
  address?: string;
  /** Fire on every Nth event. */
  every: number;
  /** The chance (0–1) that an event fires, seeded per event. */
  chance: number;
  action: TriggerAction;
  /** reseed / toggle / gate: the effect instance. */
  effect?: string;
  /** recipe / resample / take: the clip. */
  clip?: string;
  /** recipe: the recipes to step through, one per hit. */
  recipes?: string[];
  /** gate: how many frames the effect stays on after each hit. */
  hold?: number;
}

/** Times (comp seconds, ascending) of a trigger's source events up to `upTo`. */
function eventTimes(tr: Trigger, comp: Comp, tempo: Tempo, markers: Marker[], s: FeatureSampler | undefined, upTo: number): number[] {
  if (tr.source === 'midi note' || tr.source === 'osc') return [];
  if (tr.source === 'marker') return markers.map((m) => m.frame / comp.fps).filter((t) => t <= upTo).sort((a, b) => a - b);
  if (tr.source === 'onset') {
    const track = tr.track ?? comp.audio.find((a) => a.clips.length)?.id;
    return track && s?.onsets ? s.onsets(track).filter((t) => t <= upTo) : [];
  }
  const step = (60 / tempo.bpm) * (tr.source === 'bar' ? tempo.beatsPerBar : 1), out: number[] = [];
  for (let t = tempo.offset - Math.floor(tempo.offset / step) * step; t <= upTo + 1e-9; t += step) out.push(t);
  return out;
}

/** Comp frames of the hits (fired events) up to `frame`, ascending. */
export function triggerHits(tr: Trigger, comp: Comp, frame: number, tempo: Tempo, markers: Marker[], s?: FeatureSampler): number[] {
  const every = Math.max(1, Math.round(tr.every));
  return eventTimes(tr, comp, tempo, markers, s, (frame + 0.5) / comp.fps)
    .map((t, k) => ({ f: Math.round(t * comp.fps), k: k + 1 }))
    .filter(({ f, k }) => f <= frame && k % every === 0 && (tr.chance >= 1 || mulberry32(hashStr(`${comp.seed}:${tr.id}:${k}`))() < tr.chance))
    .map(({ f }) => f);
}

/** The most hits a resample chain looks back through (each one renders the clip once more). */
export const RESAMPLE_DEPTH = 4;

/**
 * Apply a comp's triggers at `frame`, in place on `out` (a copy the caller owns). Returns true if anything changed.
 * Resample sets `clip.resampleFrom`: the last hit before this frame, whose output feeds back in as a source.
 */
export function applyTriggers(out: Comp, frame: number, tempo: Tempo, markers: Marker[], s?: FeatureSampler): boolean {
  let changed = false;
  const effects = () => compEffects(out);
  for (const tr of out.triggers ?? []) {
    if (!tr.on) continue;
    const hits = triggerHits(tr, out, frame, tempo, markers, s), n = hits.length;
    if (tr.action === 'recipe' || tr.action === 'resample' || tr.action === 'take') {
      const clip = out.tracks.flatMap((t) => t.clips).find((k) => k.id === tr.clip);
      // Recipes replace a clip's chain: graph clips keep their graph.
      if (!clip || !n || (tr.action === 'recipe' && clip.graph)) continue;
      if (tr.action === 'take') {
        // Each hit steps to the clip's next take, from the one it is on.
        const takes = clip.takes ?? [];
        if (!takes.length) continue;
        const at = clip.seed === undefined ? -1 : takes.indexOf(clip.seed);
        clip.seed = takes[(((at + n) % takes.length) + takes.length) % takes.length];
      } else if (tr.action === 'recipe') {
        const list = (tr.recipes ?? []).filter((r) => r in RECIPES);
        if (!list.length) continue;
        const r = applyRecipe(defaultStill(), list[(n - 1) % list.length]);
        clip.kind = 'mosh';
        clip.base = r.clip.base;
        clip.chain = r.clip.chain.map((fx, i) => ({ ...fx, id: `${clip.id}:r${i}`, seedKey: `${clip.id}:${fx.seedKey}` }));
      } else {
        clip.kind = 'mosh';
        const before = hits.filter((h) => h < frame);
        if (!before.length) continue;
        clip.resampleFrom = before[before.length - 1];
      }
      changed = true;
      continue;
    }
    const fx = effects().find((f) => f.id === tr.effect);
    if (!fx) continue;
    if (tr.action === 'reseed') fx.seedMode = { kind: 'index', i: n + 1 };
    else if (tr.action === 'toggle') fx.on = n % 2 === 0 ? fx.on : !fx.on;
    else fx.on = n > 0 && frame - hits[n - 1] < Math.max(1, tr.hold ?? 4);
    changed = true;
  }
  return changed;
}
