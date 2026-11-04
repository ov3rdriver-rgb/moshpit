// MIDI and OSC control: mappings from a MIDI CC or note, or an OSC address, to any animatable setting (an effect
// param, a base-mix param or a track's opacity), with the range it sweeps. The app applies them live.
import { compEffects, targetDef, type AutoTarget } from '@moshpit/engine';
import { COMMANDS, type ArgSpec, type CommandDef } from './commands';
import { locateEffect, uid, type Project } from './model';

export type ControlSource =
  | { kind: 'cc'; channel: number; number: number }
  | { kind: 'note'; channel: number; number: number }
  | { kind: 'osc'; address: string };

export interface ControlMapping {
  id: string;
  source: ControlSource;
  target: AutoTarget;
  /** The sweep, 0–1 of the setting's range (min > max runs it upside down). */
  min: number;
  max: number;
}

const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const json = (description: string, shape: string, optional = false): ArgSpec => ({ type: 'json', description, shape, optional });
const def = (d: CommandDef) => { COMMANDS[d.name] = d; };
const SOURCE = '{kind:"cc"|"note", channel: 1-16, number: 0-127} | {kind:"osc", address:"/path"}';
const TARGET = '{effect, param} | {base: clipId, param} | {track, prop:"opacity"} | {track, prop:"send", to: returnId} | {media: generatorId, param} | {macro: id}';

/** A readable name for a source, e.g. "CC 74 · ch 1" or "OSC /moshpit/a". */
export const sourceLabel = (s: ControlSource) =>
  s.kind === 'osc' ? `OSC ${s.address}` : `${s.kind === 'cc' ? 'CC' : 'Note'} ${s.number} · ch ${s.channel}`;

function cleanSource(s: ControlSource): ControlSource {
  if (s?.kind === 'osc') {
    if (typeof s.address !== 'string' || !s.address.startsWith('/')) throw new Error('An OSC address starts with "/".');
    return { kind: 'osc', address: s.address };
  }
  if (s?.kind !== 'cc' && s?.kind !== 'note') throw new Error(`A control source is ${SOURCE}.`);
  const n = Math.round(Number(s.number)), ch = Math.round(Number(s.channel));
  if (!(n >= 0 && n <= 127) || !(ch >= 1 && ch <= 16)) throw new Error('MIDI numbers are 0–127 and channels 1–16.');
  return { kind: s.kind, channel: ch, number: n };
}

/** Check a target exists and can be driven (numbers, enums, bools). */
function checkTarget(p: Project, t: AutoTarget) {
  if ('effect' in t) locateEffect(p, t.effect);
  const c = p.comps.find((x) =>
    'media' in t ? true
    : 'macro' in t ? (x.macros ?? []).some((m) => m.id === t.macro)
    : 'track' in t ? x.tracks.some((k) => k.id === t.track)
    : 'effect' in t ? compEffects(x).some((f) => f.id === t.effect)
    : x.tracks.some((k) => k.clips.some((cl) => cl.id === t.base || cl.graph?.nodes.some((n) => n.id === t.base))));
  const d = c && targetDef(c, t, p.media);
  if (!d || !['number', 'enum', 'bool'].includes(d.kind)) throw new Error('That setting can\'t be controlled (it must be a number, choice or switch).');
}

const unit = (v: unknown, d: number) => (Number.isFinite(Number(v)) ? Math.max(0, Math.min(1, Number(v))) : d);

def({
  name: 'control.add',
  description: 'Map a MIDI CC or note, or an OSC address, to a setting (MIDI-learn / OSC mapping). Returns the mapping id.',
  args: { source: json('What controls it', SOURCE), target: json('What it controls', TARGET), min: { type: 'number', description: 'Bottom of the sweep (0–1)', optional: true }, max: { type: 'number', description: 'Top of the sweep (0–1)', optional: true } },
  apply(p, a) {
    const target = a.target as AutoTarget, source = cleanSource(a.source as ControlSource);
    checkTarget(p, target);
    const m: ControlMapping = { id: uid('ctl'), source, target, min: unit(a.min, 0), max: unit(a.max, 1) };
    // One mapping per source and target: re-learning replaces it.
    p.controls = (p.controls ?? []).filter((x) => !(JSON.stringify(x.source) === JSON.stringify(source) && JSON.stringify(x.target) === JSON.stringify(target)));
    p.controls.push(m);
    return m.id;
  },
});
def({
  name: 'control.set',
  description: 'Change a mapping\'s source or sweep.',
  args: { id: str('Mapping id'), set: json('Fields', '{source?, min?, max?}') },
  apply(p, a) {
    const m = (p.controls ?? []).find((x) => x.id === a.id);
    if (!m) throw new Error(`No mapping ${a.id}.`);
    const o = a.set as Partial<ControlMapping>;
    if (o.source) m.source = cleanSource(o.source);
    if (o.min !== undefined) m.min = unit(o.min, m.min);
    if (o.max !== undefined) m.max = unit(o.max, m.max);
  },
});
def({
  name: 'control.remove',
  description: 'Remove a MIDI/OSC mapping.',
  args: { id: str('Mapping id') },
  apply(p, a) {
    p.controls = (p.controls ?? []).filter((x) => x.id !== a.id);
    if (!p.controls.length) delete p.controls;
  },
});
def({
  name: 'effect.reseed',
  description: 'Give an effect a new random look (a fresh seed key), as a live trigger hit does.',
  args: { effect: str('Effect instance id'), key: str('The new seed key (default: random)', true) },
  apply(p, a) {
    const { fx } = locateEffect(p, a.effect as string);
    fx.seedKey = (a.key as string) ?? `${fx.id}:${uid('seed')}`;
  },
});
