import { useEffect, useRef, useState } from 'react';
import { Tour, TourOffer } from './Tour';
import { actions, currentComp, store, useApp } from '../store';
import { attachMonitor, pickColour, randomSeed, renderVariation, setStatus, targetClip, tryRun } from '../controller';
import { StaleRender } from '../render/pool';
import { cancelExport, clearFinished } from '../exporter';
import { Gizmo } from './Gizmo';
import { Mixer } from './Mixer';
import { NodeEditor } from './Nodes';
import { Splitter } from './Resize';
import { Timeline } from './Timeline';
import { Transport } from './Transport';

/** Monitor view: zoom and pan are view-only (not saved, not undone). */
const MIN_VIEW = 0.1, MAX_VIEW = 32;

function Monitor() {
  const picking = useApp((s) => s.picking);
  const view = useApp((s) => s.view);
  const ref = useRef<HTMLDivElement>(null);
  const pan = useRef<{ x: number; y: number; vx: number; vy: number } | null>(null);

  useEffect(() => {
    const el = ref.current!;
    // Wheel zooms around the cursor; it can't be a passive listener because the page must not scroll.
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = el.getBoundingClientRect(), v = store.getState().view;
      const px = e.clientX - r.left - r.width / 2, py = e.clientY - r.top - r.height / 2;
      const z = Math.min(MAX_VIEW, Math.max(MIN_VIEW, v.z * Math.pow(1.0015, -e.deltaY)));
      // Keep the image point under the cursor fixed: p = t + z·q  ⇒  t' = p − (p − t)·z'/z.
      store.setState({ view: { z, x: px - ((px - v.x) * z) / v.z, y: py - ((py - v.y) * z) / v.z } });
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  return (
    <div
      className={'mon' + (pan.current ? ' panning' : '')}
      ref={ref}
      onMouseDown={(e) => {
        // Middle button: pan (and stop Windows' autoscroll).
        if (e.button !== 1) return;
        e.preventDefault();
        if (e.detail >= 2) {
          store.setState({ view: { z: 1, x: 0, y: 0 } });
          return;
        }
        const v = store.getState().view;
        pan.current = { x: e.clientX, y: e.clientY, vx: v.x, vy: v.y };
        const move = (m: MouseEvent) => {
          const p = pan.current!;
          store.setState({ view: { ...store.getState().view, x: p.vx + m.clientX - p.x, y: p.vy + m.clientY - p.y } });
        };
        const up = (m: MouseEvent) => {
          move(m);
          pan.current = null;
          window.removeEventListener('mousemove', move);
          window.removeEventListener('mouseup', up);
        };
        window.addEventListener('mousemove', move);
        window.addEventListener('mouseup', up);
      }}
      onAuxClick={(e) => e.button === 1 && e.preventDefault()}
    >
      <div className="view" style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.z})` }}>
        <canvas
          id="out"
          ref={attachMonitor}
          width={16}
          height={16}
          className={(picking ? 'picking' : '') + (view.z >= 2 ? ' pixelated' : '')}
          onClick={(e) => {
            if (!picking) return;
            const r = e.currentTarget.getBoundingClientRect();
            const fx = (e.clientX - r.left) / r.width, fy = (e.clientY - r.top) / r.height;
            store.setState({ picking: null });
            if (picking.point) {
              // A point: both params as fractions of the frame, one undo step.
              const key = `pick:${picking.effect}`;
              tryRun('param.set', { effect: picking.effect, key: picking.key, value: Math.round(fx * 200) / 200 }, key);
              tryRun('param.set', { effect: picking.effect, key: picking.point.y, value: Math.round(fy * 200) / 200 }, key);
              actions.endGesture();
              setStatus(`Point set: ${Math.round(fx * 100)}%, ${Math.round(fy * 100)}%`);
              return;
            }
            const hex = pickColour(fx, fy);
            if (hex) {
              tryRun('param.set', { effect: picking.effect, key: picking.key, value: hex });
              setStatus('Tracking ' + hex.toUpperCase());
            }
          }}
        />
        <Gizmo />
      </div>
    </div>
  );
}

/** Zoom readout with a reset, in the status bar. */
function ViewBadge() {
  const view = useApp((s) => s.view);
  const moved = view.z !== 1 || view.x !== 0 || view.y !== 0;
  return (
    <button
      type="button" className="viewbadge" id="viewZoom" title="Monitor zoom: scroll to zoom, middle-drag to pan, double middle-click or click here to fit"
      disabled={!moved} onClick={() => store.setState({ view: { z: 1, x: 0, y: 0 } })}
    >
      {Math.round(view.z * 100)}%{moved ? ' · fit' : ''}
    </button>
  );
}

function Tile({ seed, roll }: { seed: number; roll: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [label, setLabel] = useState(`seed ${seed} · rendering…`);
  useEffect(() => {
    let live = true;
    renderVariation(seed).then(
      (o) => {
        const c = ref.current;
        if (!live || !c) return;
        c.width = o.width;
        c.height = o.height;
        c.getContext('2d')!.putImageData(
          new ImageData(new Uint8ClampedArray(o.data), o.width, o.height),
          0,
          0,
        );
        setLabel(`seed ${seed}`);
      },
      (e) => {
        if (live && !(e instanceof StaleRender)) setLabel(`seed ${seed} · failed`);
      },
    );
    return () => {
      live = false;
    };
  }, [seed, roll]);
  return (
    <button
      type="button"
      className="vtile"
      onClick={() => {
        // A take of the target clip (kept in its list), or the comp's seed when no clip is in play.
        const clip = targetClip();
        if (clip) tryRun('clip.take', { clip, seed });
        else tryRun('comp.set', { comp: currentComp(store.getState()).id, seed });
        store.setState({ variations: false });
      }}
    >
      <canvas ref={ref} width={1} height={1} />
      <span>{label}</span>
    </button>
  );
}

function Variations() {
  const [roll, setRoll] = useState(0);
  // A fresh set of 6 seeds per roll; rendered in parallel across the worker pool.
  const [seeds, setSeeds] = useState(() => Array.from({ length: 6 }, randomSeed));
  const takes = !!targetClip();
  return (
    <div className="overlay" role="dialog" aria-label="Variations" data-takes={takes}>
      <div className="ph">
        <h2>{takes ? 'Takes · click one to keep it on the clip (Shift+R cycles them)' : 'Variations · click one to keep its seed'}</h2>
        <button type="button" className="btn" title="Close without changing the seed (Esc)" onClick={() => store.setState({ variations: false })}>
          Close
        </button>
      </div>
      <div className="vgrid">
        {seeds.map((s) => (
          <Tile key={`${roll}-${s}`} seed={s} roll={roll} />
        ))}
      </div>
      <button
        type="button"
        className="btn"
        onClick={() => {
          setSeeds(Array.from({ length: 6 }, randomSeed));
          setRoll(roll + 1);
        }}
      >
        Roll 6 more
      </button>
    </div>
  );
}

function Jobs() {
  const jobs = useApp((s) => s.jobs);
  if (!jobs.length) return null;
  return (
    <div className="jobs" aria-label="Exports">
      {jobs.map((j) => {
        const pctDone = Math.round((j.done / Math.max(1, j.frames)) * 100);
        const eta =
          j.state === 'running' && j.startedAt && j.done > 0
            ? Math.round(((Date.now() - j.startedAt) / j.done) * (j.frames - j.done) / 1000)
            : null;
        return (
          <div className={'job ' + j.state} key={j.id} data-state={j.state}>
            <span className="jn">{j.name}</span>
            <progress max={j.frames} value={j.done} />
            <span>
              {j.state === 'running' ? `${pctDone}%${eta !== null ? ` · ${eta}s left` : ''}` : j.state}
              {j.message ? ` · ${j.message}` : ''}
            </span>
            {(j.state === 'running' || j.state === 'queued') && (
              <button type="button" className="btn mini" title="Stop this export and delete the partial file" onClick={() => cancelExport(j.id)}>Cancel</button>
            )}
          </div>
        );
      })}
      {jobs.some((j) => j.state !== 'running' && j.state !== 'queued') && (
        <button type="button" className="btn mini" title="Remove finished, failed and cancelled exports from this list" onClick={clearFinished}>Clear finished</button>
      )}
    </div>
  );
}

export function Stage() {
  const status = useApp((s) => s.status);
  const dims = useApp((s) => s.dims);
  const variations = useApp((s) => s.variations);
  const mixer = useApp((s) => s.mixer);
  const stageView = useApp((s) => s.stageView);
  return (
    <div className="stage">
      <div className={'monwrap' + (stageView === 'nodes' ? ' split' : '')}>
        <div className="viewtabs" role="tablist" aria-label="Monitor area">
          {(['monitor', 'nodes'] as const).map((v) => (
            <button
              key={v} type="button" role="tab" aria-selected={stageView === v} className={stageView === v ? 'on' : ''}
              title={v === 'monitor' ? 'The monitor alone' : 'The node graph of the selected clip (or of the final chain, on the Comp tab), beside the monitor'}
              onClick={() => store.setState({ stageView: v })}
            >
              {v === 'monitor' ? 'Monitor' : 'Nodes'}
            </button>
          ))}
        </div>
        {stageView === 'nodes' && <NodeEditor />}
        <Monitor />
      </div>
      <div className="bar">
        <span id="status" className={status.kind}>
          {status.text}
        </span>
        <span id="dims">
          {dims} <ViewBadge />
        </span>
      </div>
      <Splitter />
      <Transport />
      {mixer && <Mixer />}
      <Timeline />
      <Jobs />
      {variations && <Variations />}
      <Tour />
      <TourOffer />
    </div>
  );
}
