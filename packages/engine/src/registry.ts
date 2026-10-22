import type { EffectDef, ParamSchema } from './params';
import { echo, face, jpeg, labels, tracker } from './effects/drawn';
import { crush, datamosh, mirror, noise, pixelsort, rgb, slices } from './effects/pixel';
import { cutout, drag, quad } from './effects/subject';

/** In the prototype's menu order. */
export const EFFECT_LIST = [
  cutout, quad, drag, tracker, labels, face, datamosh, jpeg, pixelsort, rgb, slices, mirror, echo, crush, noise,
] as unknown as EffectDef<ParamSchema>[];

export const EFFECTS: Record<string, EffectDef<ParamSchema>> = Object.fromEntries(EFFECT_LIST.map((e) => [e.type, e]));
