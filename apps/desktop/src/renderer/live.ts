// Live control: MIDI (Web MIDI) and OSC (main/osc.ts) messages drive mapped settings, fire 'midi note' and 'osc'
// triggers, and complete MIDI/OSC-learn. Edits go through the command layer; each knob turn is one undo step.
import { compEffects, denormalize, RECIPES, targetDef, type AutoTarget } from '@moshpit/engine';
import { sourceLabel, type ControlSource } from '@moshpit/project';
import { reseed, setStatus, targetClip, tryRun } from './controller';
import { targetLabel } from './automate';
import { LIVE_TRACK, onLiveOnset } from './perform';
import { actions, currentComp, store } from './store';

/** One incoming control message: a CC (value 0–1), a note (on/off, velocity 0–1) or an OSC message. */
export type ControlEvent =
  | { kind: 'cc'; channel: number; number: number; value: number }
  | { kind: 'note'; channel: number; number: number; on: boolean; value: number }
  | { kind: 'osc'; address: string; args: (number | string | boolean)[] };

const sourceOf = (e: ControlEvent): ControlSource =>
  e.kind === 'osc' ? { kind: 'osc', address: e.address } : { kind: e.kind, channel: e.channel, number: e.number };
const same = (a: ControlSource, b: ControlSource) => JSON.stringify(a) === JSON.stringify(b);

/** The 0–1 value a message carries: a CC or velocity, or an OSC message's first number (clamped). */
function valueOf(e: ControlEvent) {
  if (e.kind !== 'osc') return e.kind === 'note' && !e.on ? 0 : e.value;
  const n = e.args.find((a) => typeof a === 'number') as number | undefined;
  return n === undefined ? 1 : Math.max(0, Math.min(1, n));
}

/** Write a value (in the setting's own units) to a target, merging a burst of moves into one undo step. */
function write(t: AutoTarget, value: unknown, key: string) {
  if ('macro' in t) actions.run('macro.set', { macro: t.macro, value: value as number }, key);
  else if ('effect' in t) actions.run('param.set', { effect: t.effect, key: t.param, value }, key);
  else if ('base' in t) actions.run('base.set', { clip: t.base, key: t.param, value }, key);
  else if ('media' in t) actions.run('media.set', { media: t.media, generator: { params: { [t.param]: value } } }, key);
  else if (t.prop === 'send') actions.run('track.send', { track: t.track, to: t.to, level: value }, key);
  else actions.run('track.set', { track: t.track, opacity: value }, key);
}
const idle = new Map<string, ReturnType<typeof setTimeout>>();
function settleLater(key: string) {
  clearTimeout(idle.get(key));
  idle.set(key, setTimeout(() => { idle.delete(key); actions.endGesture(); }, 400));
}

/** Per-trigger hit counts (every Nth) and recipe positions, for live triggers. */
const hits = new Map<string, number>();

/** Recording hits: drop a marker at the playhead (once per frame), so marker triggers replay them in renders. */
let lastMarked = -1;
function recordHit(label: string) {
  const s = store.getState();
  if (!s.recordHits || s.frame === lastMarked) return;
  lastMarked = s.frame;
  tryRun('marker.add', { frame: s.frame, name: `hit · ${label}` }, 'record-hits');
  settleLater('record-hits');
}

function fireTrigger(id: string) {
  const comp = currentComp(store.getState()), tr = comp.triggers?.find((t) => t.id === id);
  if (!tr?.on) return;
  recordHit(tr.source === 'osc' ? `OSC ${tr.address}` : tr.source === 'midi note' ? `note ${tr.note ?? 'any'}` : 'live onset');
  const n = (hits.get(id) ?? 0) + 1;
  hits.set(id, n);
  if (n % Math.max(1, tr.every) !== 0 || Math.random() >= tr.chance) return;
  const fx = tr.effect ? compEffects(comp).find((f) => f.id === tr.effect) : undefined;
  switch (tr.action) {
    case 'reseed':
      if (fx) tryRun('effect.reseed', { effect: fx.id });
      else reseed();
      break;
    case 'toggle':
      if (fx) tryRun('effect.set', { effect: fx.id, on: !fx.on });
      break;
    case 'gate':
      // On now, off after `hold` frames.
      if (fx) {
        tryRun('effect.set', { effect: fx.id, on: true }, `gate:${id}`);
        setTimeout(() => { tryRun('effect.set', { effect: fx.id, on: false }, `gate:${id}`); actions.endGesture(); }, ((tr.hold ?? 4) / comp.fps) * 1000);
      }
      break;
    case 'recipe': {
      const list = (tr.recipes ?? []).filter((r) => r in RECIPES), clip = tr.clip ?? targetClip();
      if (list.length && clip) tryRun('recipe.apply', { clip, recipe: list[(Math.floor(n / Math.max(1, tr.every)) - 1) % list.length] });
      break;
    }
    case 'take': {
      const clip = tr.clip ?? targetClip();
      if (clip) tryRun('clip.take', { clip, step: 1 });
      break;
    }
    case 'resample':
      setStatus('Resample triggers work in renders (on beats, bars, onsets or markers), not live.', 'err');
      break;
  }
}

/** Handle one message: learn, mappings, then live triggers. */
export function handleControl(e: ControlEvent) {
  const s = store.getState(), source = sourceOf(e);
  // Learn: the first CC, note-on or OSC message maps to the setting waiting for it.
  if (s.learn && (e.kind !== 'note' || e.on)) {
    const target = s.learn;
    store.setState({ learn: null });
    if (tryRun('control.add', { source, target }) !== undefined) setStatus(`Mapped ${sourceLabel(source)} → ${targetLabel(s.project, currentComp(s), target)}`);
    return;
  }
  for (const m of s.project.controls ?? []) {
    if (!same(m.source, source)) continue;
    const comp = s.project.comps.find((c) => targetDef(c, m.target, s.project.media)), def = comp && targetDef(comp, m.target, s.project.media);
    if (!def) continue;
    const key = `ctl:${m.id}`;
    try {
      write(m.target, denormalize(def, m.min + (m.max - m.min) * valueOf(e)), key);
    } catch (err) {
      setStatus(`${sourceLabel(source)}: ${err instanceof Error ? err.message : err}`, 'err');
    }
    settleLater(key);
  }
  // Live triggers: a note-on on the trigger's note and channel (or any), or its OSC address.
  for (const tr of currentComp(s).triggers ?? []) {
    if (tr.source === 'midi note' && e.kind === 'note' && e.on && (tr.note === undefined || tr.note === e.number) && (tr.channel === undefined || tr.channel === e.channel)) fireTrigger(tr.id);
    if (tr.source === 'osc' && e.kind === 'osc' && e.address === tr.address) fireTrigger(tr.id);
  }
  store.setState({ lastControl: sourceLabel(source) });
}

/** Parse a raw MIDI message (status byte and data) into an event, or null for anything else. */
export function midiEvent(data: Uint8Array): ControlEvent | null {
  const [st, d1 = 0, d2 = 0] = data, type = st & 0xf0, channel = (st & 0x0f) + 1;
  if (type === 0xb0) return { kind: 'cc', channel, number: d1, value: d2 / 127 };
  if (type === 0x90 || type === 0x80) return { kind: 'note', channel, number: d1, on: type === 0x90 && d2 > 0, value: d2 / 127 };
  return null;
}

/** Start listening: every MIDI input (and inputs plugged in later), OSC from main, and live audio onsets. */
export async function startLive() {
  const offOsc = window.moshpit.onOscMessage((address, args) => handleControl({ kind: 'osc', address, args }));
  const offOnset = onLiveOnset(() => {
    for (const tr of currentComp(store.getState()).triggers ?? []) if (tr.source === 'onset' && tr.track === LIVE_TRACK) fireTrigger(tr.id);
  });
  const osc = await window.moshpit.oscStatus().catch(() => null);
  let midi = 'MIDI unavailable';
  try {
    const access = await navigator.requestMIDIAccess();
    const attach = () => {
      for (const input of access.inputs.values())
        input.onmidimessage = (m) => {
          const ev = m.data && midiEvent(m.data);
          if (ev) handleControl(ev);
        };
      midi = `${access.inputs.size} MIDI input${access.inputs.size === 1 ? '' : 's'}`;
      store.setState({ liveStatus: `${midi} · ${osc?.listening ? `OSC on UDP ${osc.port}` : `OSC off${osc?.error ? ` (${osc.error})` : ''}`}` });
    };
    access.onstatechange = attach;
    attach();
  } catch {
    store.setState({ liveStatus: `${midi} · ${osc?.listening ? `OSC on UDP ${osc.port}` : 'OSC off'}` });
  }
  return () => {
    offOsc();
    offOnset();
  };
}

// For tests and debugging: feed a message as if it came from MIDI or OSC.
(globalThis as unknown as { __moshpitControl?: (e: ControlEvent) => void }).__moshpitControl = handleControl;
