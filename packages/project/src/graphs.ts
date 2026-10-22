// Node-graph commands: turn a clip (or a comp's final chain) into a graph and back, and edit graphs.
import {
  asStack, BASE_PARAMS, fixedPorts, isPlainLink, linkedGraph, KEY_MODES, NODE_BLENDS, NODE_KINDS, resolveParams, wouldLoop,
  type Graph, type GraphNode, type NodeKind,
} from '@moshpit/engine';
import { COMMANDS, type ArgSpec, type CommandDef } from './commands';
import { comp, locateClip, locateNode, uid, type Project } from './model';

const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const num = (description: string, optional = false): ArgSpec => ({ type: 'number', description, optional });
const json = (description: string, shape: string, optional = false): ArgSpec => ({ type: 'json', description, shape, optional });
const def = (d: CommandDef) => { COMMANDS[d.name] = d; };
const nodeId = () => uid('node');

/** The graph a target names: a clip id, or final:<compId>. */
function graphOf(p: Project, target: string): Graph {
  if (target.startsWith('final:')) {
    const g = comp(p, target.slice(6)).finalGraph;
    if (!g) throw new Error('That comp has no final graph.');
    return g;
  }
  const g = locateClip(p, target).clip.graph;
  if (!g) throw new Error('That clip is not a graph. Use clip.toGraph first.');
  return g;
}

/** The final chain's default graph: the composite → the final chain (linked) → output. */
function finalGraph(): Graph {
  const src: GraphNode = { id: nodeId(), kind: 'source', x: 0, y: 0, source: { composite: true } };
  const stack: GraphNode = { id: nodeId(), kind: 'stack', linked: true, x: 240, y: 0 };
  const out: GraphNode = { id: nodeId(), kind: 'output', x: 480, y: 0 };
  return { nodes: [src, stack, out], edges: [{ from: src.id, to: stack.id, port: 0 }, { from: stack.id, to: out.id, port: 0 }] };
}

def({
  name: 'clip.toGraph',
  description: 'Give a clip a node graph. The clip keeps its sources, base mix and chain (the rack edits them as usual); the graph starts as two linked nodes that read them, ready for extra nodes around them.',
  args: { clip: str('Clip id') },
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string);
    if (!clip.graph) clip.graph = linkedGraph(nodeId);
  },
});
def({
  name: 'clip.toStack',
  description: 'Remove a clip\'s node graph, when it adds nothing (only its linked nodes in a line). Graphs from before linked nodes turn back into a plain clip.',
  args: { clip: str('Clip id') },
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string);
    if (!clip.graph) return;
    if (isPlainLink(clip.graph)) {
      delete clip.graph;
      return;
    }
    const s = asStack(clip.graph);
    if (!s) throw new Error('This graph has extra nodes (branches, blends, keys, delays or stacks): remove them first, or keep the graph.');
    const mix = clip.graph.nodes.find((n) => n.kind === 'mix');
    clip.kind = 'mosh';
    clip.sources = s.sources as typeof clip.sources;
    clip.base = s.base;
    clip.chain = s.chain;
    if (mix?.baseAnim) clip.baseAnim = mix.baseAnim;
    delete clip.graph;
  },
});
def({
  name: 'final.toGraph',
  description: 'Give a comp\'s final chain a node graph: the composite → the final chain (linked, still edited in the rack) → output.',
  args: { comp: str('Comp id') },
  apply(p, a) {
    const c = comp(p, a.comp as string);
    if (!c.finalGraph) c.finalGraph = finalGraph();
  },
});
def({
  name: 'final.toStack',
  description: 'Remove a comp\'s final graph when it adds nothing (the composite → the linked chain → output).',
  args: { comp: str('Comp id') },
  apply(p, a) {
    const c = comp(p, a.comp as string), g = c.finalGraph;
    if (!g) return;
    const stacks = g.nodes.filter((n) => n.kind === 'stack');
    if (g.nodes.length !== 3 || stacks.length !== 1) throw new Error('This final graph has extra nodes: remove them first, or keep the graph.');
    if (!stacks[0].linked) c.finalChain = stacks[0].chain ?? [];
    delete c.finalGraph;
  },
});

def({
  name: 'node.add',
  description: 'Add a node to a graph. Returns the node id.',
  args: {
    graph: str('Clip id, or final:<compId>'),
    kind: { type: 'enum', description: 'Node kind', options: NODE_KINDS.filter((k) => k !== 'output') },
    x: num('Editor x', true), y: num('Editor y', true),
    set: json('Initial settings', '{source?, blend?, opacity?, key?, frames?}', true),
  },
  apply(p, a) {
    const g = graphOf(p, a.graph as string), kind = a.kind as NodeKind;
    const n: GraphNode = { id: nodeId(), kind, x: (a.x as number) ?? 0, y: (a.y as number) ?? 0 };
    if (kind === 'mix') n.base = resolveParams(BASE_PARAMS);
    if (kind === 'stack') n.chain = [];
    if (kind === 'blend') Object.assign(n, { blend: 'normal', opacity: 1 });
    if (kind === 'key') n.key = 'alpha';
    if (kind === 'delay') n.frames = 4;
    g.nodes.push(n);
    if (a.set) applySet(p, n, a.set as Partial<GraphNode>);
    if (kind === 'source' && !n.source) throw new Error('A source node needs set.source ({media}, {comp}, {below} or {composite}).');
    return n.id;
  },
});
def({
  name: 'node.remove',
  description: 'Remove a node and its wires (not the output).',
  args: { node: str('Node id') },
  apply(p, a) {
    const { graph, node } = locateNode(p, a.node as string);
    if (node.kind === 'output') throw new Error('The output node stays.');
    if (node.linked) throw new Error('This node is the clip itself (its sources, base mix or chain): it stays. Edit it in the rack.');
    graph.nodes = graph.nodes.filter((n) => n !== node);
    graph.edges = graph.edges.filter((e) => e.from !== node.id && e.to !== node.id);
  },
});
def({
  name: 'node.connect',
  description: 'Wire a node\'s output into another node\'s input port (replacing what was on that port).',
  args: { from: str('Node id'), to: str('Node id'), port: { type: 'integer', description: 'Input port', min: 0 } },
  apply(p, a) {
    const src = locateNode(p, a.from as string), dst = locateNode(p, a.to as string), port = a.port as number;
    if (src.graph !== dst.graph) throw new Error('Those nodes are in different graphs.');
    if (src.node.kind === 'output') throw new Error('The output node has no output.');
    const max = fixedPorts(dst.node.kind);
    if (max !== null && port >= max) throw new Error(`${dst.node.kind} nodes have ${max} input${max === 1 ? '' : 's'}.`);
    if (wouldLoop(dst.graph, src.node.id, dst.node.id)) throw new Error('That wire would make a loop (use a Delay node for feedback-style effects).');
    dst.graph.edges = dst.graph.edges.filter((e) => !(e.to === dst.node.id && e.port === port));
    dst.graph.edges.push({ from: src.node.id, to: dst.node.id, port });
  },
});
def({
  name: 'node.disconnect',
  description: 'Remove the wire into a node\'s input port.',
  args: { to: str('Node id'), port: { type: 'integer', description: 'Input port', min: 0 } },
  apply(p, a) {
    const { graph, node } = locateNode(p, a.to as string);
    graph.edges = graph.edges.filter((e) => !(e.to === node.id && e.port === a.port));
  },
});
def({
  name: 'node.move',
  description: 'Move a node in the editor.',
  args: { node: str('Node id'), x: num('x'), y: num('y') },
  apply(p, a) {
    const { node } = locateNode(p, a.node as string);
    node.x = Math.round(a.x as number);
    node.y = Math.round(a.y as number);
  },
});
def({
  name: 'node.set',
  description: 'Change a node\'s settings: a source\'s source, a blend\'s mode and opacity, a key\'s mode, a delay\'s frames.',
  args: { node: str('Node id'), set: json('Settings', '{source?, blend?, opacity?, key?, frames?}') },
  apply(p, a) {
    applySet(p, locateNode(p, a.node as string).node, a.set as Partial<GraphNode>);
  },
});

function applySet(p: Project, n: GraphNode, o: Partial<GraphNode>) {
  if (o.source !== undefined) {
    if (n.kind !== 'source') throw new Error('Only source nodes have a source.');
    const s = o.source;
    if ('media' in s && !p.media.some((m) => m.id === s.media)) throw new Error(`No media ${s.media}.`);
    if ('comp' in s) comp(p, s.comp);
    n.source = s;
  }
  if (o.blend !== undefined) {
    if (!NODE_BLENDS.includes(o.blend)) throw new Error(`Unknown blend ${o.blend}.`);
    n.blend = o.blend;
  }
  if (o.opacity !== undefined) n.opacity = Math.max(0, Math.min(1, Number(o.opacity)));
  if (o.key !== undefined) {
    if (!KEY_MODES.includes(o.key)) throw new Error(`Unknown key mode ${o.key}.`);
    n.key = o.key;
  }
  if (o.frames !== undefined) n.frames = Math.max(0, Math.min(240, Math.round(Number(o.frames))));
}

type Located = ReturnType<typeof locateNode>;
/** A stack's chain: its own, or (linked) the clip's chain or the comp's final chain. */
const chainOfNode = (l: Located, n: GraphNode) => (n.linked ? (l.clip ? l.clip.chain : l.comp.finalChain) : (n.chain ??= []));
function setChainOf(l: Located, n: GraphNode, chain: GraphNode['chain'] & object) {
  if (!n.linked) n.chain = chain;
  else if (l.clip) l.clip.chain = chain;
  else l.comp.finalChain = chain;
}

def({
  name: 'node.split',
  description: 'Split a Stack in two at an effect: effects before `at` stay (in the clip\'s own chain, for the linked stack); the rest go to a new Stack wired after it, with the same source ports. Returns the new node id.',
  args: { node: str('Stack node id'), at: { type: 'integer', description: 'Index of the first effect of the second stack', min: 1 } },
  apply(p, a) {
    const l = locateNode(p, a.node as string), { graph, node } = l, at = a.at as number;
    if (node.kind !== 'stack') throw new Error('Only Stack nodes split.');
    const chain = chainOfNode(l, node);
    if (at < 1 || at >= chain.length) throw new Error('Split between two effects.');
    const next: GraphNode = { id: nodeId(), kind: 'stack', x: node.x + 200, y: node.y, chain: chain.slice(at) };
    setChainOf(l, node, chain.slice(0, at));
    // What the stack fed now comes from the second half; the halves are wired in series and share the sources.
    for (const e of graph.edges) if (e.from === node.id) e.from = next.id;
    const sources = graph.edges.filter((e) => e.to === node.id && e.port > 0).map((e) => ({ ...e, to: next.id }));
    graph.edges.push({ from: node.id, to: next.id, port: 0 }, ...sources);
    graph.nodes.push(next);
    return next.id;
  },
});
def({
  name: 'node.join',
  description: 'Join a Stack with the Stack it feeds (only that one, on its image port) into one. The linked (clip) stack keeps the joined chain.',
  args: { node: str('Stack node id (the first of the two)') },
  apply(p, a) {
    const l = locateNode(p, a.node as string), { graph, node } = l;
    const out = graph.edges.filter((e) => e.from === node.id);
    const into = out.length === 1 && out[0].port === 0 ? graph.nodes.find((n) => n.id === out[0].to) : undefined;
    if (node.kind !== 'stack' || into?.kind !== 'stack') throw new Error('Join needs a Stack whose only output goes into another Stack\'s image input.');
    const chain = [...chainOfNode(l, node), ...chainOfNode(l, into)];
    // Keep whichever is linked to the clip (else the second); the other goes, its wires moving to the keeper.
    const [keep, gone] = node.linked ? [node, into] : [into, node];
    setChainOf(l, keep, chain);
    graph.edges = graph.edges.filter((e) => !(e.from === node.id && e.to === into.id));
    const moved: typeof graph.edges = [];
    for (const e of graph.edges) {
      if (e.from === gone.id) moved.push({ ...e, from: keep.id });
      else if (e.to === gone.id) {
        // The first stack's image becomes the joined one's; sources fill ports the keeper doesn't use.
        if ((gone === node && e.port === 0) || !graph.edges.some((x) => x.to === keep.id && x.port === e.port)) moved.push({ ...e, to: keep.id });
      } else moved.push(e);
    }
    graph.edges = moved.filter((e) => e.from !== gone.id && e.to !== gone.id);
    graph.nodes = graph.nodes.filter((n) => n !== gone);
    keep.x = Math.min(keep.x, gone.x);
    return keep.id;
  },
});
