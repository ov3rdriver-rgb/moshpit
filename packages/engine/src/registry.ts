import type { EffectDef, ParamSchema } from './params';
import { echo, face, jpeg, labels, tracker } from './effects/drawn';
import { crush, datamosh, mirror, noise, pixelsort, rgb, slices } from './effects/pixel';
import { cutout, drag, quad } from './effects/subject';
import { bleed, feedback, transform, wave } from './effects/motion';
import { flowsort, slitscan, stutter, vectors } from './effects/time';
import { LOOK_EFFECTS } from './effects/look';
import { GLITCH_EFFECTS } from './effects/glitch';
import { track } from './effects/track';
import './effects/gpu';

/** The prototype's effects, in its menu order (the parity tests check these). */
export const PROTOTYPE_EFFECTS = [
  cutout, quad, drag, tracker, labels, face, datamosh, jpeg, pixelsort, rgb, slices, mirror, echo, crush, noise,
] as unknown as EffectDef<ParamSchema>[];

/** Every effect: the prototype's, the motion and temporal effects added for animating stills, then the look and glitch sets. */
export const EFFECT_LIST = [
  ...PROTOTYPE_EFFECTS,
  ...([transform, wave, feedback, bleed, stutter, slitscan, flowsort, vectors, track] as unknown as EffectDef<ParamSchema>[]),
  ...(GLITCH_EFFECTS as unknown as EffectDef<ParamSchema>[]),
  ...(LOOK_EFFECTS as unknown as EffectDef<ParamSchema>[]),
];

export const EFFECTS: Record<string, EffectDef<ParamSchema>> = Object.fromEntries(EFFECT_LIST.map((e) => [e.type, e]));
