// Trigger commands: add, change and remove a comp's triggers (see the engine's triggers.ts).
import { RECIPES, TRIGGER_ACTIONS, TRIGGER_SOURCES, type Trigger } from '@moshpit/engine';
import { COMMANDS, type ArgSpec } from './commands';
import { comp, locateClip, locateEffect, uid, type Project } from './model';

const json = (description: string, shape: string, optional = false): ArgSpec => ({ type: 'json', description, shape, optional });
const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const SHAPE = '{on?, source?: "onset"|"beat"|"bar"|"marker", track?, every?, chance?, action?: "reseed"|"toggle"|"gate"|"recipe"|"resample"|"take", effect?, clip?, recipes?: string[], hold?}';

function locateTrigger(p: Project, id: string) {
  for (const c of p.comps) {
    const i = (c.triggers ?? []).findIndex((t) => t.id === id);
    if (i >= 0) return { comp: c, index: i, trigger: c.triggers![i] };
  }
  throw new Error(`No trigger ${id}.`);
}

/** Validate a trigger against the project: its target must exist and suit the action. */
function clean(p: Project, t: Trigger): Trigger {
  if (!TRIGGER_SOURCES.includes(t.source)) throw new Error(`Unknown trigger source "${t.source}".`);
  if (!TRIGGER_ACTIONS.includes(t.action)) throw new Error(`Unknown trigger action "${t.action}".`);
  const out: Trigger = {
    id: t.id, on: t.on !== false, source: t.source, action: t.action,
    every: Math.max(1, Math.round(Number(t.every) || 1)), chance: Math.max(0, Math.min(1, Number.isFinite(t.chance) ? t.chance : 1)),
  };
  if (t.source === 'onset' && t.track) out.track = t.track;
  if (t.source === 'midi note') {
    if (t.note !== undefined && t.note !== null) out.note = Math.max(0, Math.min(127, Math.round(Number(t.note))));
    if (t.channel !== undefined && t.channel !== null) out.channel = Math.max(1, Math.min(16, Math.round(Number(t.channel))));
  }
  if (t.source === 'osc') out.address = typeof t.address === 'string' && t.address.startsWith('/') ? t.address : '/moshpit/hit';
  if (t.action === 'recipe' || t.action === 'resample' || t.action === 'take') {
    if (t.clip) {
      locateClip(p, t.clip);
      out.clip = t.clip;
    }
    if (t.action === 'recipe') out.recipes = (t.recipes ?? []).filter((r) => r in RECIPES);
  } else {
    if (t.effect) {
      locateEffect(p, t.effect);
      out.effect = t.effect;
    }
    if (t.action === 'gate') out.hold = Math.max(1, Math.round(Number(t.hold) || 4));
  }
  return out;
}

COMMANDS['trigger.add'] = {
  name: 'trigger.add',
  description: 'Add a trigger to a comp: on onsets, beats, bars or markers, reseed/toggle/gate an effect, step a clip through recipes or its takes, or resample a clip.',
  args: { comp: str('Comp id'), trigger: json('Trigger settings', SHAPE, true) },
  apply(p, a) {
    const c = comp(p, a.comp as string), id = uid('trg');
    const t = clean(p, { id, on: true, source: 'beat', every: 1, chance: 1, action: 'reseed', ...((a.trigger as Partial<Trigger>) ?? {}) } as Trigger);
    (c.triggers ??= []).push(t);
    return id;
  },
};
COMMANDS['trigger.set'] = {
  name: 'trigger.set',
  description: 'Change a trigger (fields merge over the current ones).',
  args: { trigger: str('Trigger id'), set: json('Fields to change', SHAPE) },
  apply(p, a) {
    const { comp: c, index, trigger } = locateTrigger(p, a.trigger as string);
    c.triggers![index] = clean(p, { ...trigger, ...(a.set as Partial<Trigger>), id: trigger.id });
  },
};
COMMANDS['trigger.remove'] = {
  name: 'trigger.remove',
  description: 'Remove a trigger.',
  args: { trigger: str('Trigger id') },
  apply(p, a) {
    const { comp: c, index } = locateTrigger(p, a.trigger as string);
    c.triggers!.splice(index, 1);
    if (!c.triggers!.length) delete c.triggers;
  },
};
