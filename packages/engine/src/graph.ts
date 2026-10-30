// Node graphs ("graph of stacks"): an optional add-on around a clip (or a comp's final chain). The clip keeps its
// sources, base mix and chain, edited in the rack as always; its graph holds two *linked* nodes that read them
// (the clip's sources + base mix, and the clip's chain), plus whatever extra nodes are wired around them: sources,
// mixes, stacks, blends, keys and delays. The default graph is just the linked nodes in a line, so it changes no
// pixels.
import { BASE_PARAMS, baseMix, type BaseParams } from './basemix';
import type { Lfo } from './lfo';
import type { EffectInstance } from './model';
import type { Clip, ClipSource, Comp } from './timeline';
import { resolveParams } from './params';
import { fitSources, runChain, type ChainCache } from './pipeline';
import { baseMixRng } from './rng';
import { stageKey, type StageCache } from './cache';
import type { Frame, Raster, Source } from './types';
import { makeFrame } from './util';

export const NODE_KINDS = ['source', 'mix', 'stack', 'blend', 'key', 'delay', 'output'] as const;
export type NodeKind = (typeof NODE_KINDS)[number];
export const KEY_MODES = ['alpha', 'luma', 'inverse alpha', 'inverse luma'] as const;
export const NODE_BLENDS = ['normal', 'screen', 'multiply', 'difference', 'exclusion', 'overlay', 'hard-light', 'lighter', 'hue', 'color-dodge'] as const;

/** What a source node reads: a media item or comp (as a clip source), the tracks below, or (final graphs) the composite. */
export type NodeSource = { media: string; in?: number } | { comp: string; in?: number } | { below: true } | { composite: true };

export interface GraphNode {
  id: string;
  kind: NodeKind;
  /** Position in the node editor. */
  x: number;
  y: number;
  /** source */
  source?: NodeSource;
  /**
   * mix: reads the owner's sources and base mix (no inputs). stack: runs the owner's chain (its source ports
   * default to the owner's sources). Linked nodes hold no data of their own; the rack edits it.
   */
  linked?: boolean;
  /** mix: base-mix params (and their LFO animators) */
  base?: BaseParams;
  baseAnim?: Record<string, Lfo>;
  /** stack: the effect chain */
  chain?: EffectInstance[];
  /** blend: how input 1 lays over input 0 */
  blend?: (typeof NODE_BLENDS)[number];
  opacity?: number;
  /** key: input 1 becomes input 0's matte */
  key?: (typeof KEY_MODES)[number];
  /** delay: how many frames back input 0 is read */
  frames?: number;
}

/** A wire from a node's output to an input port of another node. */
export interface Edge {
  from: string;
  to: string;
  port: number;
}

export interface Graph {
  nodes: GraphNode[];
  edges: Edge[];
}

/**
 * Input ports of a node kind: blend and key take two, delay and output one, a source none. Mix and stack are
 * open-ended: a mix's ports are its sources in order; a stack's port 0 is the image and ports 1… are the sources
 * its effects' source params pick (source param i reads port i + 1).
 */
export function fixedPorts(kind: NodeKind): number | null {
  return kind === 'source' ? 0 : kind === 'blend' || kind === 'key' ? 2 : kind === 'delay' || kind === 'output' ? 1 : null;
}

/** Ids feeding a node, by port (holes are unconnected ports). */
export function inputsOf(g: Graph, id: string): (string | undefined)[] {
  const out: (string | undefined)[] = [];
  for (const e of g.edges) if (e.to === id) out[e.port] = e.from;
  return out;
}

/** The chains a graph holds itself (linked stacks run the owner's chain, which isn't in here). */
export const graphChains = (g: Graph) => g.nodes.filter((n) => n.kind === 'stack' && !n.linked).map((n) => n.chain ?? []);

/** Every effect chain a clip has: its own, plus its graph's stacks. */
export const clipChains = (c: { chain: EffectInstance[]; graph?: Graph }): EffectInstance[][] => [c.chain, ...(c.graph ? graphChains(c.graph) : [])];

/** True if adding from → to would make a cycle. */
export function wouldLoop(g: Graph, from: string, to: string): boolean {
  if (from === to) return true;
  const seen = new Set<string>(), stack = [from];
  while (stack.length) {
    const n = stack.pop()!;
    if (n === to) return true;
    if (seen.has(n)) continue;
    seen.add(n);
    for (const e of g.edges) if (e.to === n) stack.push(e.from);
  }
  return false;
}

/** How far back a graph can read: the longest stack history plus every delay (an upper bound). */
export function graphHistory(g: Graph, chainHistory: (chain: EffectInstance[]) => number, linkedChain: EffectInstance[] = []) {
  let stacks = 0, delays = 0;
  for (const n of g.nodes) {
    if (n.kind === 'stack') stacks = Math.max(stacks, chainHistory(n.linked ? linkedChain : (n.chain ?? [])));
    if (n.kind === 'delay') delays += Math.max(0, Math.round(n.frames ?? 0));
  }
  return stacks + delays;
}

/** The default graph: the owner's sources + base mix → the owner's chain → output, all linked (no pixel change). */
export function linkedGraph(ids: () => string, withMix = true): Graph {
  const mix: GraphNode = { id: ids(), kind: 'mix', linked: true, x: 0, y: 0 };
  const stack: GraphNode = { id: ids(), kind: 'stack', linked: true, x: 240, y: 0 };
  const out: GraphNode = { id: ids(), kind: 'output', x: 480, y: 0 };
  return withMix
    ? { nodes: [mix, stack, out], edges: [{ from: mix.id, to: stack.id, port: 0 }, { from: stack.id, to: out.id, port: 0 }] }
    : { nodes: [stack, out], edges: [{ from: stack.id, to: out.id, port: 0 }] };
}

/** True when a graph adds nothing to its owner: only the linked nodes, in their default line. */
export function isPlainLink(g: Graph): boolean {
  if (g.nodes.some((n) => !(n.linked || n.kind === 'output'))) return false;
  const mix = g.nodes.find((n) => n.kind === 'mix'), stack = g.nodes.find((n) => n.kind === 'stack'), out = g.nodes.find((n) => n.kind === 'output');
  if (!stack || !out || inputsOf(g, out.id)[0] !== stack.id) return false;
  const ins = inputsOf(g, stack.id);
  return mix ? ins[0] === mix.id && ins.length === 1 && g.edges.length === 2 : ins.length === 0 && g.edges.length === 1;
}

/**
 * A graph whose nodes hold their own sources, base mix and chain (the first M6.5 shape): each source → base mix →
 * stack (the chain, with the sources on its extra ports) → output. `ids` makes node ids.
 */
export function defaultGraph(sources: NodeSource[], base: BaseParams, chain: EffectInstance[], ids: () => string): Graph {
  const src = sources.map((s, i) => ({ id: ids(), kind: 'source' as const, x: 0, y: i * 90, source: s }));
  const mix: GraphNode = { id: ids(), kind: 'mix', x: 240, y: 0, base };
  const stack: GraphNode = { id: ids(), kind: 'stack', x: 460, y: 0, chain };
  const out: GraphNode = { id: ids(), kind: 'output', x: 680, y: 0 };
  const edges: Edge[] = [
    ...src.map((s, i) => ({ from: s.id, to: mix.id, port: i })),
    { from: mix.id, to: stack.id, port: 0 },
    ...src.map((s, i) => ({ from: s.id, to: stack.id, port: i + 1 })),
    { from: stack.id, to: out.id, port: 0 },
  ];
  return { nodes: [...src, mix, stack, out], edges };
}

/**
 * The reverse of defaultGraph, if the graph still has that shape: sources → one mix → one stack (with the same
 * sources on its extra ports, in order) → output. Null otherwise.
 */
export function asStack(g: Graph): { sources: NodeSource[]; base: BaseParams; chain: EffectInstance[] } | null {
  const kinds = (k: NodeKind) => g.nodes.filter((n) => n.kind === k);
  const [mix] = kinds('mix'), [stack] = kinds('stack'), [out] = kinds('output');
  if (kinds('mix').length !== 1 || kinds('stack').length !== 1 || kinds('output').length !== 1) return null;
  if (g.nodes.some((n) => !['source', 'mix', 'stack', 'output'].includes(n.kind))) return null;
  const mixIn = inputsOf(g, mix.id), stackIn = inputsOf(g, stack.id);
  if (inputsOf(g, out.id)[0] !== stack.id || stackIn[0] !== mix.id) return null;
  const srcIds = kinds('source').map((n) => n.id);
  if (mixIn.length !== srcIds.length || mixIn.some((id) => !id || !srcIds.includes(id))) return null;
  if (stackIn.slice(1).some((id, i) => id !== mixIn[i]) || g.edges.length !== mixIn.length * 2 + 2) return null;
  const byId = new Map(g.nodes.map((n) => [n.id, n]));
  const sources = mixIn.map((id) => byId.get(id!)!.source!);
  if (sources.some((s) => 'composite' in s)) return null;
  return { sources, base: mix.base ?? resolveParams(BASE_PARAMS), chain: stack.chain ?? [] };
}

/** What a graph render needs from its host (renderComp): sources, the graph at other frames, and caching. */
export interface GraphEnv {
  W: number;
  H: number;
  raster: Raster;
  seed: number;
  notes: Record<string, string>;
  /** Frame index seed modes count from, for a comp frame (clip-local, or the comp frame for final graphs). */
  local(f: number): number;
  /** The graph as automation makes it at comp frame `f`, or null where it doesn't exist (outside the clip). */
  graphAt(f: number): Graph | null;
  /** A source's raw frame at comp frame `f` (and a cache key for it, when it has one). */
  source(s: NodeSource, f: number): Promise<{ frame: Frame; key: string | null } | null>;
  /** What linked nodes read at comp frame `f`: the owner's raw sources, base mix and chain (null: not there). */
  linked(f: number): Promise<{ sources: { frame: Frame; key: string | null }[]; base: BaseParams; chain: EffectInstance[] } | null>;
  cache?: StageCache;
  temporalSig?: string;
  memo: Map<string, Promise<Result>>;
  /** Unique per graph (clip id or 'final'), so memo keys don't collide. */
  scope: string;
}

type Result = { frame: Frame; key: string | null } | null;

const toSource = (f: Frame, raster: Raster): Source => ({ frame: f, canvas: raster.fromFrame(f) });

/** Evaluate a graph's output at comp frame `f`. */
export async function runGraph(env: GraphEnv, f: number): Promise<Frame | null> {
  const g = env.graphAt(f), out = g?.nodes.find((n) => n.kind === 'output');
  return out ? ((await evalNode(env, out.id, f)) ?? null)?.frame ?? null : null;
}

function evalNode(env: GraphEnv, id: string, f: number, cut?: number): Promise<Result> {
  const k = `${env.scope}:${id}:${f}:${cut ?? ''}`;
  let r = env.memo.get(k);
  if (!r) {
    r = compute(env, id, f, cut);
    env.memo.set(k, r);
  }
  return r;
}

async function compute(env: GraphEnv, id: string, f: number, cut?: number): Promise<Result> {
  const g = env.graphAt(f), node = g?.nodes.find((n) => n.id === id);
  if (!g || !node) return null;
  const { W, H, raster } = env, k = Math.max(W, H) / 1024;
  const ins = await Promise.all(inputsOf(g, id).map((from) => (from ? evalNode(env, from, f) : Promise.resolve(null))));
  const keyOf = (...parts: unknown[]) => (env.cache && ins.every((i) => !i || i.key) ? stageKey(env.scope, node.kind, ins.map((i) => i?.key ?? null), ...parts) : null);
  switch (node.kind) {
    case 'source': {
      const s = node.source && (await env.source(node.source, f));
      if (!s) return null;
      // Every frame in a graph is W×H: a source is cover-fitted, as a clip's sources are.
      return { frame: fitSources([s.frame], W, H, raster)[0].frame, key: s.key && env.cache ? stageKey('src', s.key, W, H) : null };
    }
    case 'mix': {
      const own = node.linked ? await env.linked(f) : null;
      if (node.linked && !own) return null;
      const base = resolveParams(BASE_PARAMS, own ? own.base : node.base);
      // A linked mix reads the owner's sources (fitted together, as a clip does); others read their inputs.
      const inputs: Result[] = own ? own.sources.map((s) => ({ frame: s.frame, key: s.key })) : ins;
      const key = env.cache && inputs.every((i) => !i || i.key) ? stageKey(env.scope, 'mix', inputs.map((i) => i?.key ?? null), base, env.seed, W, H) : null;
      const hit = key ? env.cache!.get<Frame>(key) : undefined;
      if (hit) return { frame: hit, key };
      const srcs = own
        ? fitSources(own.sources.map((s) => s.frame), W, H, raster, base)
        : ins.filter((i): i is NonNullable<Result> => !!i).map((i) => toSource(i.frame, raster));
      const frame = srcs.length ? baseMix(srcs, W, H, baseMixRng(env.seed), base, k, raster) : makeFrame(W, H);
      if (key) env.cache!.set(key, frame, frame.data.length);
      return { frame, key };
    }
    case 'stack': {
      const own = node.linked ? await env.linked(f) : null;
      if (node.linked && !own) return null;
      const full = own ? own.chain : (node.chain ?? []);
      const chain = cut === undefined ? full : full.slice(0, cut);
      const img = ins[0]?.frame ?? makeFrame(W, H);
      // Source ports: what's wired, else (linked) the owner's own sources, fitted.
      const fallback = own ? fitSources(own.sources.map((s) => s.frame), W, H, raster, resolveParams(BASE_PARAMS, own.base)) : [];
      const n = Math.max(ins.length - 1, fallback.length);
      const sources = Array.from({ length: n }, (_, i) => (ins[i + 1] ? toSource(ins[i + 1]!.frame, raster) : (fallback[i] ?? toSource(makeFrame(W, H), raster))));
      const ownKeys = own ? own.sources.map((s) => s.key) : [];
      const base = env.cache && !ownKeys.includes(null) ? keyOf(cut ?? 'all', ownKeys) : null;
      const cache: ChainCache | undefined = base ? { cache: env.cache!, key: base, temporalSig: env.temporalSig } : undefined;
      const frame = await runChain(img, chain, env.seed, env.local(f), sources, raster, env.notes, (i, n) => evalNode(env, id, f - n, i).then((r) => r?.frame ?? null), cache);
      return { frame, key: base };
    }
    case 'blend': {
      const [a, b] = ins;
      if (!a || !b) return a ?? b ?? null;
      const c = raster.fromFrame(a.frame), x = raster.ctx(c);
      x.globalAlpha = Math.max(0, Math.min(1, node.opacity ?? 1));
      x.globalCompositeOperation = (node.blend ?? 'normal') === 'normal' ? 'source-over' : node.blend!;
      x.drawImage(raster.fromFrame(b.frame), 0, 0);
      return { frame: raster.toFrame(c), key: keyOf(node.blend, node.opacity) };
    }
    case 'key': {
      const [a, m] = ins;
      if (!a || !m) return a ?? null;
      const o = makeFrame(W, H, new Uint8ClampedArray(a.frame.data)), d = o.data, md = m.frame.data, mode = node.key ?? 'alpha';
      for (let i = 0; i < d.length; i += 4) {
        let v = mode.endsWith('luma') ? (md[i] * 0.299 + md[i + 1] * 0.587 + md[i + 2] * 0.114) * (md[i + 3] / 255) : md[i + 3];
        if (mode.startsWith('inverse')) v = 255 - v;
        d[i + 3] = (d[i + 3] * v) / 255;
      }
      return { frame: o, key: keyOf(mode) };
    }
    case 'delay': {
      const from = inputsOf(g, id)[0], n = Math.max(0, Math.round(node.frames ?? 0));
      if (!from) return null;
      const r = await evalNode(env, from, f - n);
      return r ? { frame: r.frame, key: r.key } : { frame: makeFrame(W, H), key: null };
    }
    case 'output':
      return ins[0] ?? null;
  }
}

/** Every effect instance in a comp: final chain and graph, and every clip's chain and graph stacks. */
export function compEffects(c: Comp): EffectInstance[] {
  return [
    ...c.finalChain, ...(c.finalGraph ? graphChains(c.finalGraph).flat() : []),
    ...c.tracks.flatMap((t) => [...(t.chain ?? []), ...t.clips.flatMap((k) => clipChains(k).flat())]),
  ];
}

/** Every base mix in a comp: a clip's own (keyed by clip id) and its graph's mix nodes (keyed by node id). */
export function compBases(c: Comp): { id: string; base: BaseParams; baseAnim?: Record<string, Lfo>; clip: Clip }[] {
  return c.tracks.flatMap((t) =>
    t.clips.flatMap((k) => [
      { id: k.id, base: k.base, baseAnim: k.baseAnim, clip: k },
      ...(k.graph?.nodes ?? []).filter((n) => n.kind === 'mix' && !n.linked).map((n) => ({ id: n.id, base: (n.base ??= resolveParams(BASE_PARAMS)), baseAnim: n.baseAnim, clip: k })),
    ]),
  );
}

/** A graph's source nodes' sources, as clip sources (the composite is left out), in node order. */
export const graphSources = (g: Graph): ClipSource[] =>
  g.nodes.flatMap((n) => (n.kind === 'source' && n.source && !('composite' in n.source) ? [n.source as ClipSource] : []));

/** A clip's sources: its own, plus any its graph's extra source nodes read. */
export const sourcesOf = (c: { sources: ClipSource[]; graph?: Graph }) => (c.graph ? [...c.sources, ...graphSources(c.graph)] : c.sources);
