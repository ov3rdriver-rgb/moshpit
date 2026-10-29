// Fit handles over the monitor: the selected clip's source as a box you drag to move, scale by its corners and
// rotate by the handle above it. Edits go through base.set on the clip's fit params (px, py, scale, turn).
import { BASE_PARAMS, compSize, fitRect, resolveParams } from '@moshpit/engine';
import { useLayoutEffect, useRef, useState } from 'react';
import { tryRun } from '../controller';
import { actions, currentClip, currentComp, useApp } from '../store';

type Drag = {
  kind: 'move' | 'scale' | 'rot';
  x0: number;
  y0: number;
  px: number;
  py: number;
  scale: number;
  turn: number;
  rect: DOMRect;
  d0: number;
  a0: number;
};

export function Gizmo() {
  const on = useApp((s) => s.gizmo);
  const clip = useApp(currentClip);
  const project = useApp((s) => s.project);
  const comp = useApp(currentComp);
  const dims = useApp((s) => s.dims);
  const [box, setBox] = useState<{ left: number; top: number; width: number; height: number } | null>(null);
  const drag = useRef<Drag | null>(null);

  // Where the canvas sits inside the (zoomed, panned) view: the overlay takes the same box.
  useLayoutEffect(() => {
    const c = document.getElementById('out');
    if (!on || !c) return;
    const read = () =>
      setBox({ left: c.offsetLeft, top: c.offsetTop, width: c.offsetWidth, height: c.offsetHeight });
    read();
    const ro = new ResizeObserver(read);
    ro.observe(c);
    return () => ro.disconnect();
  }, [on, dims]);

  const src = clip?.sources.find((s) => !('below' in s));
  if (!on || !clip || !src || !box) return null;
  const [W, H] = compSize(project, comp);
  // The source's natural size: a picture's own, or a nested comp's.
  let sw = W,
    sh = H;
  if ('media' in src) {
    const m = project.media.find((x) => x.id === src.media);
    if (m && m.width > 0) [sw, sh] = [m.width, m.height];
  } else if ('comp' in src) {
    const n = project.comps.find((x) => x.id === src.comp);
    if (n) [sw, sh] = compSize(project, n);
  }
  const fit = resolveParams(BASE_PARAMS, clip.base);
  const r = fitRect(sw, sh, W, H, fit);
  const k = box.width / W; // canvas pixels → overlay pixels
  const key = `gizmo:${clip.id}`;
  const set = (name: string, value: number) => tryRun('base.set', { clip: clip.id, key: name, value }, key);
  const start = (e: React.PointerEvent, kind: Drag['kind']) => {
    e.stopPropagation();
    e.preventDefault();
    const rect = document.getElementById('out')!.getBoundingClientRect();
    const cx = rect.left + (r.cx / W) * rect.width,
      cy = rect.top + (r.cy / H) * rect.height;
    drag.current = {
      kind,
      x0: e.clientX,
      y0: e.clientY,
      px: fit.px,
      py: fit.py,
      scale: fit.scale,
      turn: fit.turn,
      rect,
      d0: Math.hypot(e.clientX - cx, e.clientY - cy) || 1,
      a0: Math.atan2(e.clientY - cy, e.clientX - cx),
    };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };
  const move = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const round = (v: number, step: number) => Math.round(v / step) * step;
    if (d.kind === 'move') {
      // Screen pixels → fractions of the frame (the canvas may be zoomed in the monitor).
      let px = d.px + (e.clientX - d.x0) / d.rect.width,
        py = d.py + (e.clientY - d.y0) / d.rect.height;
      if (e.shiftKey) {
        if (Math.abs(px - d.px) > Math.abs(py - d.py)) py = d.py;
        else px = d.px;
      }
      set('px', Math.max(-1, Math.min(1, round(px, 0.005))));
      set('py', Math.max(-1, Math.min(1, round(py, 0.005))));
    } else if (d.kind === 'scale') {
      const cx = d.rect.left + (r.cx / W) * d.rect.width,
        cy = d.rect.top + (r.cy / H) * d.rect.height;
      const s = (d.scale * Math.hypot(e.clientX - cx, e.clientY - cy)) / d.d0;
      set('scale', Math.max(0.05, Math.min(8, round(s, 0.01))));
    } else {
      const cx = d.rect.left + (r.cx / W) * d.rect.width,
        cy = d.rect.top + (r.cy / H) * d.rect.height;
      let deg = d.turn + ((Math.atan2(e.clientY - cy, e.clientX - cx) - d.a0) * 180) / Math.PI;
      deg = ((((deg + 180) % 360) + 360) % 360) - 180;
      set('turn', Math.max(-180, Math.min(180, round(deg, e.shiftKey ? 15 : 0.5))));
    }
  };
  const end = () => {
    if (drag.current) actions.endGesture();
    drag.current = null;
  };
  const reset = () => {
    for (const [name, v] of [
      ['px', 0],
      ['py', 0],
      ['scale', 1],
      ['turn', 0],
    ] as const)
      set(name, v);
    actions.endGesture();
  };
  const bw = r.w * k,
    bh = r.h * k,
    bx = (r.cx - r.w / 2) * k,
    by = (r.cy - r.h / 2) * k;
  return (
    <div
      className="gizmo"
      style={{ left: box.left, top: box.top, width: box.width, height: box.height }}
      data-fit={fit.fit}
    >
      <div
        className="gbox"
        style={{ left: bx, top: by, width: bw, height: bh, transform: `rotate(${fit.turn}deg)` }}
        title="Drag to move (Shift locks an axis); corners scale; the top handle rotates (Shift snaps to 15°); double-click resets"
        onPointerDown={(e) => start(e, 'move')}
        onPointerMove={move}
        onPointerUp={end}
        onPointerCancel={end}
        onDoubleClick={reset}
      >
        {(['nw', 'ne', 'sw', 'se'] as const).map((c) => (
          <div
            key={c}
            className={'gh ' + c}
            onPointerDown={(e) => start(e, 'scale')}
            onPointerMove={move}
            onPointerUp={end}
            onPointerCancel={end}
          />
        ))}
        <div className="gstem" />
        <div
          className="gh rot"
          onPointerDown={(e) => start(e, 'rot')}
          onPointerMove={move}
          onPointerUp={end}
          onPointerCancel={end}
        />
      </div>
    </div>
  );
}
