import type { EffectContext, Frame, GpuData } from './types';

type Common = { label: string; animatable: boolean; visibleWhen?: (p: Record<string, unknown>) => boolean };
/** `pick`: this number is the x (or y) of a point you can pick by clicking the monitor. */
export type NumberParam = Common & { kind: 'number'; min: number; max: number; step: number; default: number; pick?: 'x' | 'y' };
export type EnumParam<O extends string = string> = Common & { kind: 'enum'; options: readonly O[]; default: O };
export type BoolParam = Common & { kind: 'bool'; default: boolean };
export type ColorParam = Common & { kind: 'color'; default: string };
/** `suggest`: what a host can offer as completions (its installed fonts). */
export type TextParam = Common & { kind: 'text'; default: string; multiline?: boolean; suggest?: 'fonts' };
/** Index into the clip's sources; -1 means "this frame" when allowSelf. */
export type SourceParam = Common & { kind: 'source'; default: number; allowSelf: boolean };
export type ParamDef = NumberParam | EnumParam | BoolParam | ColorParam | TextParam | SourceParam;
export type ParamSchema = Record<string, ParamDef>;

type ValueOf<D> = D extends NumberParam
  ? number
  : D extends EnumParam<infer O>
    ? O
    : D extends BoolParam
      ? boolean
      : D extends SourceParam
        ? number
        : string;
export type Resolved<P extends ParamSchema> = { [K in keyof P]: ValueOf<P[K]> };

type Opts = { when?: (p: Record<string, unknown>) => boolean; animatable?: boolean; multiline?: boolean; pick?: 'x' | 'y'; suggest?: 'fonts' };
const common = (label: string, o: Opts | undefined, anim: boolean) => ({
  label,
  animatable: o?.animatable ?? anim,
  ...(o?.when ? { visibleWhen: o.when } : {}),
});

// Builders mirror the prototype's R / S / C / SRC helpers.
export const num = (label: string, min: number, max: number, d: number, step = 1, o?: Opts): NumberParam => ({
  kind: 'number', min, max, step, default: d, ...(o?.pick ? { pick: o.pick } : {}), ...common(label, o, true),
});
export const enumP = <const O extends string>(label: string, options: readonly O[], d: O, o?: Opts): EnumParam<O> => ({
  kind: 'enum', options, default: d, ...common(label, o, true),
});
export const bool = (label: string, d: boolean, o?: Opts): BoolParam => ({ kind: 'bool', default: d, ...common(label, o, true) });
export const color = (label: string, d: string, o?: Opts): ColorParam => ({ kind: 'color', default: d, ...common(label, o, true) });
export const text = (label: string, d: string, o?: Opts): TextParam => ({
  kind: 'text', default: d, ...(o?.multiline ? { multiline: true } : {}), ...(o?.suggest ? { suggest: o.suggest } : {}), ...common(label, o, false),
});
export const source = (label: string, d: number, allowSelf = false, o?: Opts): SourceParam => ({
  kind: 'source', default: d, allowSelf, ...common(label, o, false),
});

export interface EffectDef<P extends ParamSchema = ParamSchema> {
  type: string;
  label: string;
  params: P;
  backend: 'cpu' | 'gpu';
  temporal?: boolean;
  /** Temporal effects that carry on from their own previous output (ctx.previous): hosts render their frames in order on one worker. */
  carries?: boolean;
  /** Temporal effects: the most frames back they ever read (hosts pre-decode video that far back). */
  maxHistory?: number;
  /** Temporal effects: how far back these settings read (default: the `frames` param, capped by maxHistory). */
  historyFor?: (p: Record<string, unknown>) => number;
  analysis?: string[];
  /**
   * Optional GPU version: a shader and the uniforms (and data rows) for one run. Used when the host has a GPU;
   * results may differ slightly from `run` (owner's call: speed over cross-machine exactness).
   */
  gpu?: {
    frag: string;
    setup(p: Resolved<P>, ctx: EffectContext, width: number, height: number, input?: Frame): { uniforms: Record<string, number | number[]>; data?: GpuData[] };
    /** The setup reads the input's pixels (`input`): after other GPU steps, that costs a readback. */
    needsInput?: boolean;
    /** Run the shader this many times over its own output (default 1), with the same uniforms and data. */
    passes?(p: Resolved<P>): number;
  };
  /** The frame passed in is owned by the effect and may be mutated. */
  run(frame: Frame, params: Resolved<P>, ctx: EffectContext): Frame | Promise<Frame>;
}
export const defineEffect = <P extends ParamSchema>(def: EffectDef<P>): EffectDef<P> => def;

export function defaults<P extends ParamSchema>(schema: P): Resolved<P> {
  const o: Record<string, unknown> = {};
  for (const [k, d] of Object.entries(schema)) o[k] = d.default;
  return o as Resolved<P>;
}

/** Merge stored values over defaults, dropping unknown keys and clamping numbers. */
export function resolveParams<P extends ParamSchema>(schema: P, values: Record<string, unknown> = {}): Resolved<P> {
  const o: Record<string, unknown> = {};
  for (const [k, d] of Object.entries(schema)) {
    const v = values[k];
    if (d.kind === 'number') o[k] = typeof v === 'number' && Number.isFinite(v) ? Math.min(d.max, Math.max(d.min, v)) : d.default;
    else if (d.kind === 'enum') o[k] = typeof v === 'string' && d.options.includes(v) ? v : d.default;
    else if (d.kind === 'bool') o[k] = typeof v === 'boolean' ? v : d.default;
    else if (d.kind === 'source') o[k] = typeof v === 'number' && Number.isFinite(v) ? Math.floor(v) : d.default;
    else o[k] = typeof v === 'string' ? v : d.default;
  }
  return o as Resolved<P>;
}
