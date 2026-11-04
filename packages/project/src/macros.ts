// Macros (Ableton's rack macros): knobs of a comp that turn several settings at once, each over a range of its
// own. A macro is an automation target itself, so a curve, a follower or a MIDI knob can play it.
import { targetDef, type AutoTarget, type Macro } from '@moshpit/engine';
import { checkTarget } from './automation';
import { AFTER, COMMANDS, type ArgSpec, type CommandDef } from './commands';
import { comp, uid, type Project } from './model';

const def = (d: CommandDef) => { COMMANDS[d.name] = d; };
const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const num = (description: string, optional = false, min?: number, max?: number): ArgSpec => ({ type: 'number', description, optional, min, max });
const json = (description: string, shape: string, optional = false): ArgSpec => ({ type: 'json', description, shape, optional });

/** The most macros a comp holds (a rack's eight). */
export const MAX_MACROS = 8;

export function locateMacro(p: Project, id: string) {
  for (const c of p.comps) {
    const i = (c.macros ?? []).findIndex((m) => m.id === id);
    if (i >= 0) return { comp: c, macro: c.macros![i], index: i };
  }
  throw new Error(`No macro ${id}.`);
}

const same = (a: AutoTarget, b: AutoTarget) => JSON.stringify(a) === JSON.stringify(b);

def({
  name: 'macro.add',
  description: `Add a macro to a comp: a knob (0–1) that turns every setting mapped to it (macro.map). At most ${MAX_MACROS} per comp. Returns its id.`,
  args: { comp: str('Comp id'), name: str('Name', true), value: num('Starting value 0–1', true, 0, 1) },
  apply(p, a) {
    const c = comp(p, a.comp as string), macros = (c.macros ??= []);
    if (macros.length >= MAX_MACROS) throw new Error(`A comp has at most ${MAX_MACROS} macros.`);
    const m: Macro = { id: uid('macro'), name: (a.name as string) ?? `Macro ${macros.length + 1}`, value: (a.value as number) ?? 0, maps: [] };
    macros.push(m);
    return m.id;
  },
});
def({
  name: 'macro.remove',
  description: 'Remove a macro: the settings it turned stay where it left them.',
  args: { macro: str('Macro id') },
  apply(p, a) {
    const { comp: c, index } = locateMacro(p, a.macro as string);
    c.macros!.splice(index, 1);
    if (!c.macros!.length) delete c.macros;
  },
});
def({
  name: 'macro.set',
  description: 'Turn a macro (0–1), or rename it.',
  args: { macro: str('Macro id'), value: num('Value 0–1', true, 0, 1), name: str('Name', true) },
  apply(p, a) {
    const { macro } = locateMacro(p, a.macro as string);
    if (a.value !== undefined) macro.value = a.value as number;
    if (a.name !== undefined) macro.name = a.name as string;
  },
});
def({
  name: 'macro.map',
  description: 'Map a setting to a macro: as the macro goes 0 → 1 the setting goes lo → hi (0–1 of its range; default the whole range). A setting maps to one macro at a time; mapping it again moves it. Macros can\'t map macros.',
  args: {
    macro: str('Macro id'), target: json('The setting', '{effect, param} | {base: clipId, param} | {track, prop:"opacity"} | {track, prop:"send", to} | {media: generatorId, param}'),
    lo: num('Where the setting sits at macro 0 (0–1 of its range)', true, 0, 1), hi: num('Where it sits at macro 1', true, 0, 1),
  },
  apply(p, a) {
    const { comp: c, macro } = locateMacro(p, a.macro as string), t = a.target as AutoTarget;
    if ('macro' in t) throw new Error('A macro can\'t turn another macro: automate it with a curve instead.');
    const d = checkTarget(p, c.id, t);
    const old = (c.macros ?? []).flatMap((m) => m.maps).find((x) => same(x.target, t));
    for (const m of c.macros ?? []) m.maps = m.maps.filter((x) => !same(x.target, t));
    const lo = (a.lo as number) ?? old?.lo ?? 0, hi = (a.hi as number) ?? old?.hi ?? 1;
    macro.maps.push({ target: t, lo, hi });
    return d.label;
  },
});
def({
  name: 'macro.unmap',
  description: 'Take a setting off its macro (it stays where the macro left it).',
  args: { macro: str('Macro id'), target: json('The setting', 'AutoTarget') },
  apply(p, a) {
    const { macro } = locateMacro(p, a.macro as string), t = a.target as AutoTarget;
    const n = macro.maps.length;
    macro.maps = macro.maps.filter((x) => !same(x.target, t));
    if (macro.maps.length === n) throw new Error('That setting isn\'t mapped to this macro.');
  },
});

/** Drop mappings whose setting has gone (an effect removed, a clip deleted), after any command. */
export function pruneMacros(_before: Project, after: Project, name: string) {
  if (name.startsWith('macro.')) return;
  for (const c of after.comps) {
    if (!c.macros) continue;
    for (const m of c.macros) m.maps = m.maps.filter((x) => targetDef(c, x.target, after.media));
  }
}
AFTER.push(pruneMacros);
