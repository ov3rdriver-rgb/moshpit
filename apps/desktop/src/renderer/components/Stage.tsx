import { useEffect, useRef, useState } from 'react';
import { actions, store, useApp } from '../store';
import { attachMonitor, pickColour, randomSeed, renderVariation, setStatus } from '../controller';
import { StaleRender } from '../render/pool';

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
      {variations && <Variations />}
    </div>
  );
}
