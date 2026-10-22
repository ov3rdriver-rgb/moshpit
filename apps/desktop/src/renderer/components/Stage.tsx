import { useEffect, useRef, useState } from 'react';
import { actions, store, useApp } from '../store';
import { attachMonitor, pickColour, randomSeed, renderVariation, setStatus } from '../controller';
import { StaleRender } from '../render/pool';
import { cancelExport, clearFinished } from '../exporter';
import { Transport } from './Transport';

function Monitor() {
  const picking = useApp((s) => s.picking);
  return (
    <div className="mon">
      <canvas
        id="out"
        ref={attachMonitor}
        width={16}
        height={16}
        className={picking ? 'picking' : ''}
        onClick={(e) => {
          if (!picking) return;
          const r = e.currentTarget.getBoundingClientRect();
          const hex = pickColour((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height);
          store.setState({ picking: null });
          if (hex) {
            actions.setParam(picking.scope, picking.key, hex);
            actions.endGesture();
            setStatus('Tracking ' + hex.toUpperCase());
          }
        }}
      />
    </div>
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
        actions.setSeed(seed);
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
  return (
    <div className="overlay" role="dialog" aria-label="Variations">
      <div className="ph">
        <h2>Variations · click one to keep its seed</h2>
        <button type="button" className="btn" onClick={() => store.setState({ variations: false })}>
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
              <button type="button" className="btn mini" onClick={() => cancelExport(j.id)}>Cancel</button>
            )}
          </div>
        );
      })}
      {jobs.some((j) => j.state !== 'running' && j.state !== 'queued') && (
        <button type="button" className="btn mini" onClick={clearFinished}>Clear finished</button>
      )}
    </div>
  );
}

export function Stage() {
  const status = useApp((s) => s.status);
  const dims = useApp((s) => s.dims);
  const variations = useApp((s) => s.variations);
  return (
    <div className="stage">
      <Monitor />
      <div className="bar">
        <span id="status" className={status.kind}>
          {status.text}
        </span>
        <span id="dims">{dims}</span>
      </div>
      <Transport />
      <Jobs />
      {variations && <Variations />}
    </div>
  );
}
