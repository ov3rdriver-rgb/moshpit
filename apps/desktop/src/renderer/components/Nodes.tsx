// The node editor (the monitor area's Nodes view): the current clip's graph, or the comp's final graph. Drag a
// node's header to move it, drag from an output (right) to an input (left) to wire it, click a wired input to
// unwire it. Selecting a node shows its settings in the rack. Navigation works like Blender's node editor:
// middle-drag pans, the wheel zooms around the cursor (Ctrl/Shift + wheel pan), Home frames everything.
import { EFFECTS, fixedPorts, inputsOf, type EffectInstance, type Graph, type GraphNode, type NodeKind } from '@moshpit/engine';
import { useEffect, useRef, useState } from 'react';
import { sourceName } from '../names';
import { setStatus, tryRun } from '../controller';
import { actions, currentClip, currentComp, currentGraph, store, useApp } from '../store';

const W = 160, HEAD = 30, PORT = 22;
const KIND_LABEL: Record<NodeKind, string> = { source: 'Source', mix: 'Base mix', stack: 'Stack', blend: 'Blend', key: 'Key', delay: 'Delay', output: 'Output' };
const KIND_TIP: Record<string, string> = {
  mix: 'Base mix: combines its inputs with one of the base-mix modes',
  stack: 'Stack: an effect chain. Port 0 is the image; ports 1… are the sources its effects can pick',
  blend: 'Blend: lays input 1 over input 0 with a blend mode and opacity',
  key: 'Key: uses input 1 (its alpha or brightness) as a matte that cuts input 0',
  delay: 'Delay: input 0 as it was some frames ago (blend it back for echoes and trails)',
};

/** How many input ports to draw: the fixed count, or (mix, stack) one past the highest wired port. */
function portCount(g: Graph, n: GraphNode) {
  // The linked Clip node reads the clip's own sources: it takes no inputs.
  if (n.linked && n.kind === 'mix') return 0;
  const fixed = fixedPorts(n.kind);
  if (fixed !== null) return fixed;
  const used = inputsOf(g, n.id).length;
  return Math.max(n.kind === 'stack' ? 2 : 1, used + 1);
}

const inPort = (n: GraphNode, i: number) => ({ x: n.x, y: n.y + HEAD + 12 + i * PORT });
const outPort = (n: GraphNode) => ({ x: n.x + W, y: n.y + HEAD + 12 });
const wire = (a: { x: number; y: number }, b: { x: number; y: number }) => {
  const dx = Math.max(40, Math.abs(b.x - a.x) / 2);
  return `M${a.x},${a.y} C${a.x + dx},${a.y} ${b.x - dx},${b.y} ${b.x},${b.y}`;
};

/** A node's title: linked nodes are the clip (or final chain) itself. */
const title = (n: GraphNode, final: boolean) => (n.linked ? (n.kind === 'mix' ? 'Clip' : final ? 'Final chain' : 'Clip chain') : KIND_LABEL[n.kind]);

function summary(n: GraphNode, owner: { chain: EffectInstance[]; sources: string[]; mode: string }): string {
  const p = store.getState().project;
  const chain = (c: EffectInstance[]) => (c.length ? c.map((f) => EFFECTS[f.type]?.label ?? f.type).join(' › ') : 'empty');
  switch (n.kind) {
    case 'source': return n.source ? ('composite' in n.source ? 'the composite' : sourceName(p, n.source)) : '—';
    case 'mix': return n.linked ? `${owner.sources.join(', ') || 'no sources'} · ${owner.mode}` : String(n.base?.mode ?? 'single');
    case 'stack': return chain(n.linked ? owner.chain : (n.chain ?? []));
    case 'blend': return `${n.blend ?? 'normal'} · ${Math.round((n.opacity ?? 1) * 100)}%`;
    case 'key': return `${n.key ?? 'alpha'} matte`;
    case 'delay': return `${n.frames ?? 0} frames back`;
    case 'output': return 'the result';
  }
}

export function NodeEditor() {
  const graph = useApp(currentGraph);
  const tab = useApp((s) => s.tab);
  const clip = useApp(currentClip);
  const compId = useApp((s) => currentComp(s).id);
  const nodeId = useApp((s) => s.nodeId);
  const media = useApp((s) => s.project.media);
  const ref = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<{ id: string; dx: number; dy: number; x: number; y: number } | null>(null);
  const [link, setLink] = useState<{ from: string; x: number; y: number } | null>(null);
  // The view: graph point p shows at (p * z + x, p * z + y) in the canvas.
  const [view, setView] = useState({ x: 20, y: 20, z: 1 });
  const viewRef = useRef(view);
  viewRef.current = view;
  const pan = useRef<{ x: number; y: number; vx: number; vy: number } | null>(null);
  const hasGraph = graph !== undefined;
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    // Wheel zooms around the cursor; Ctrl + wheel pans sideways, Shift + wheel up and down (as in Blender).
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const v = viewRef.current, r = el.getBoundingClientRect();
      if (e.ctrlKey) return setView({ ...v, x: v.x - e.deltaY });
      if (e.shiftKey) return setView({ ...v, y: v.y - e.deltaY });
      const z = Math.min(3, Math.max(0.2, v.z * Math.pow(1.0015, -e.deltaY))), px = e.clientX - r.left, py = e.clientY - r.top;
      setView({ z, x: px - ((px - v.x) * z) / v.z, y: py - ((py - v.y) * z) / v.z });
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [hasGraph]);
  const owner = tab === 'comp' ? `final:${compId}` : clip?.id;
  const finalChain = useApp((s) => currentComp(s).finalChain);
  // What linked nodes show: the clip's (or final chain's) own data.
  const own = tab === 'comp'
    ? { chain: finalChain, sources: ['the composite'], mode: '' }
    : { chain: clip?.chain ?? [], sources: (clip?.sources ?? []).map((x) => sourceName(store.getState().project, x)), mode: clip?.kind === 'media' ? 'media clip' : String(clip?.base.mode ?? '') };

  if (!graph) {
    const final = tab === 'comp';
    return (
      <div className="nodes empty">
        <p>{final ? 'The final chain has no node graph.' : clip ? 'Nodes are optional: add a graph around this clip to branch, blend, key or delay it. Its sources, base mix and chain stay in the rack.' : 'Select a clip to see its nodes.'}</p>
        {(final || clip) && (
          <button
            type="button" className="btn" title="Add a node graph around it (it looks exactly the same until you wire extra nodes)"
            onClick={() => tryRun(final ? 'final.toGraph' : 'clip.toGraph', final ? { comp: compId } : { clip: clip!.id })}
          >
            Open as nodes
          </button>
        )}
      </div>
    );
  }

  const pos = (n: GraphNode) => (drag?.id === n.id ? { ...n, x: drag.x, y: drag.y } : n);
  const nodes = graph.nodes.map(pos);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  /** A pointer position in graph coordinates. */
  const local = (e: { clientX: number; clientY: number }) => {
    const r = ref.current!.getBoundingClientRect();
    return { x: (e.clientX - r.left - view.x) / view.z, y: (e.clientY - r.top - view.y) / view.z };
  };
  /** Fit every node in the canvas (Home). */
  const frameAll = () => {
    const r = ref.current!.getBoundingClientRect();
    const x0 = Math.min(...nodes.map((n) => n.x)), y0 = Math.min(...nodes.map((n) => n.y));
    const x1 = Math.max(...nodes.map((n) => n.x + W)), y1 = Math.max(...nodes.map((n) => n.y + 140));
    const z = Math.min(1.5, Math.max(0.2, Math.min((r.width - 40) / (x1 - x0 || 1), (r.height - 40) / (y1 - y0 || 1))));
    setView({ z, x: (r.width - (x1 - x0) * z) / 2 - x0 * z, y: (r.height - (y1 - y0) * z) / 2 - y0 * z });
  };
  /** New nodes go in the middle of the view. */
  const add = (kind: NodeKind, set?: Record<string, unknown>) => {
    const r = ref.current!.getBoundingClientRect();
    const at = { x: Math.round((r.width / 2 - view.x) / view.z - W / 2), y: Math.round((r.height / 2 - view.y) / view.z - 40) };
    const id = tryRun<string>('node.add', { graph: owner, kind, ...at, ...(set ? { set } : {}) });
    if (id) store.setState({ nodeId: id });
  };
  const sources = [
    ...(tab === 'comp' ? [{ label: 'the composite', value: JSON.stringify({ composite: true }) }] : [{ label: 'tracks below', value: JSON.stringify({ below: true }) }]),
    ...media.filter((m) => !(m.audio && !m.video)).map((m) => ({ label: m.name, value: JSON.stringify({ media: m.id }) })),
  ];

  return (
    <div className="nodes">
      <div className="nodebar">
        <select
          aria-label="Add source node" title="Add a source node: media from the bin, or the tracks below (the composite, in a final graph)" value=""
          onChange={(e) => e.target.value && add('source', { source: JSON.parse(e.target.value) })}
        >
          <option value="">+ Source…</option>
          {sources.map((s) => <option key={s.value} value={s.value}>{s.label}</option>)}
        </select>
        {(['mix', 'stack', 'blend', 'key', 'delay'] as const).map((k) => (
          <button key={k} type="button" className="btn mini" title={`Add a ${KIND_TIP[k]}`} onClick={() => add(k)}>+ {KIND_LABEL[k]}</button>
        ))}
        <span className="grow" />
        <button type="button" className="btn mini" title="Frame all: fit every node in view (Home). Middle-drag pans, the wheel zooms" onClick={frameAll}>Frame all</button>
        <button
          type="button" className="btn mini" title="Remove the node graph (once there are no extra nodes left)"
          onClick={() => {
            tryRun(tab === 'comp' ? 'final.toStack' : 'clip.toStack', tab === 'comp' ? { comp: compId } : { clip: clip!.id });
            if (!currentGraph(store.getState())) store.setState({ nodeId: null });
          }}
        >
          Remove graph
        </button>
      </div>
      <div
        className="nodecanvas" ref={ref} tabIndex={-1}
        style={{ backgroundPosition: `${view.x}px ${view.y}px`, backgroundSize: `${20 * view.z}px ${20 * view.z}px` }}
        onKeyDown={(e) => {
          if (e.key === 'Home') {
            e.preventDefault();
            e.stopPropagation();
            frameAll();
          }
        }}
        onAuxClick={(e) => e.button === 1 && e.preventDefault()}
        onPointerMove={(e) => {
          if (pan.current) {
            const p = pan.current;
            setView({ ...view, x: p.vx + e.clientX - p.x, y: p.vy + e.clientY - p.y });
            return;
          }
          if (drag) setDrag({ ...drag, ...((p) => ({ x: Math.max(0, p.x - drag.dx), y: Math.max(0, p.y - drag.dy) }))(local(e)) });
          if (link) setLink({ ...link, ...local(e) });
        }}
        onPointerUp={(e) => {
          if (pan.current) {
            pan.current = null;
            return;
          }
          if (drag) {
            tryRun('node.move', { node: drag.id, x: drag.x, y: drag.y });
            setDrag(null);
          }
          if (link) {
            const t = (e.target as Element).closest<HTMLElement>('[data-in]');
            if (t) tryRun('node.connect', { from: link.from, to: t.dataset.node!, port: Number(t.dataset.in) });
            setLink(null);
          }
        }}
        onPointerDown={(e) => {
          // Middle button pans from anywhere (and keeps the OS autoscroll off).
          if (e.button === 1) {
            e.preventDefault();
            e.currentTarget.setPointerCapture(e.pointerId);
            pan.current = { x: e.clientX, y: e.clientY, vx: view.x, vy: view.y };
            return;
          }
          if (e.target === e.currentTarget || (e.target as Element).classList.contains('nodeworld')) store.setState({ nodeId: null });
        }}
      >
        <div className="nodeworld" style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.z})` }}>
        <svg className="wires" width={Math.max(...nodes.map((n) => n.x + W)) + 200} height={Math.max(...nodes.map((n) => n.y + 200)) + 200}>
          {graph.edges.map((e) => {
            const a = byId.get(e.from), b = byId.get(e.to);
            return a && b ? <path key={`${e.to}:${e.port}`} d={wire(outPort(a), inPort(b, e.port))} /> : null;
          })}
          {link && byId.get(link.from) && <path className="live" d={wire(outPort(byId.get(link.from)!), link)} />}
        </svg>
        {nodes.map((n) => {
          const ins = inputsOf(graph, n.id), count = portCount(graph, n);
          return (
            <div
              key={n.id} className={`node k-${n.kind}` + (n.linked ? ' linked' : '') + (n.id === nodeId ? ' sel' : '')} data-node={n.id}
              style={{ left: n.x, top: n.y, width: W, minHeight: HEAD + 24 + Math.max(1, count) * PORT }}
              onPointerDown={(e) => e.button === 0 && store.setState({ nodeId: n.id })}
            >
              <header
                title={n.linked ? 'This is the clip itself: edit its sources, base mix and chain in the rack' : (KIND_TIP[n.kind] ?? KIND_LABEL[n.kind])}
                onPointerDown={(e) => {
                  if (e.button !== 0) return;
                  const p = local(e);
                  setDrag({ id: n.id, dx: p.x - n.x, dy: p.y - n.y, x: n.x, y: n.y });
                }}
              >
                {title(n, tab === 'comp')}
                {n.kind !== 'output' && !n.linked && (
                  <button
                    type="button" className="x" title="Remove this node" onPointerDown={(e) => e.stopPropagation()}
                    onClick={() => { tryRun('node.remove', { node: n.id }); store.setState({ nodeId: null }); }}
                  >
                    ✕
                  </button>
                )}
              </header>
              <div className="sum" title={summary(n, own)}>{summary(n, own)}</div>
              {Array.from({ length: count }, (_, i) => (
                <span
                  key={i} className={'port in' + (ins[i] ? ' on' : '')} data-node={n.id} data-in={i}
                  style={{ top: HEAD + 12 + i * PORT - 6 }}
                  title={ins[i] ? `Input ${i}: click to unwire` : `Input ${i}${n.kind === 'stack' && i > 0 ? ` (source ${i} for its effects)` : ''}: drag a wire here`}
                  onClick={() => ins[i] && tryRun('node.disconnect', { to: n.id, port: i })}
                />
              ))}
              {n.kind !== 'output' && (
                <span
                  className="port out" style={{ top: HEAD + 12 - 6 }} title="Output: drag to another node's input"
                  onPointerDown={(e) => {
                    if (e.button !== 0) return;
                    e.stopPropagation();
                    setLink({ from: n.id, ...local(e) });
                  }}
                />
              )}
            </div>
          );
        })}
        </div>
      </div>
    </div>
  );
}

/** Show the Nodes view (and, for a stack clip, offer to open it as nodes). */
export function showNodes() {
  store.setState({ stageView: 'nodes' });
  actions.endGesture();
  setStatus('Nodes: drag from an output (right) to an input (left) to wire; click a wired input to unwire');
}
