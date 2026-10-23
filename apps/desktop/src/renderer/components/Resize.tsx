// Resizing the lower section (transport + timeline) against the monitor, and individual track heights.
// Both are view settings: kept in the store (not the project, not undo) and remembered between sessions.
import { store, useApp } from '../store';

export const PANEL_DEFAULT = 200;
const PANEL_MIN = 60;

/** Drag bar between the monitor and the transport: up gives the tracks more room. Double-click resets. */
export function Splitter() {
  return (
    <div
      className="splitter" role="separator" aria-orientation="horizontal" aria-label="Resize the timeline"
      title="Drag to resize the timeline against the monitor (double-click to reset)"
      onPointerDown={(e) => {
        e.preventDefault();
        const y0 = e.clientY, h0 = store.getState().panelH, el = e.currentTarget;
        el.setPointerCapture(e.pointerId);
        const move = (m: PointerEvent) => {
          const max = Math.round(window.innerHeight * 0.75);
          store.setState({ panelH: Math.max(PANEL_MIN, Math.min(max, Math.round(h0 + (y0 - m.clientY)))) });
        };
        // The release position counts too: a quick drag can end before its last move is handled.
        const up = (m: PointerEvent) => {
          move(m);
          el.removeEventListener('pointermove', move);
          el.removeEventListener('pointerup', up);
        };
        el.addEventListener('pointermove', move);
        el.addEventListener('pointerup', up);
      }}
      onDoubleClick={() => store.setState({ panelH: PANEL_DEFAULT })}
    />
  );
}

/** A track's height: its own if resized, else the global track height. */
export const useTrackH = (id: string) => useApp((s) => s.trackH[id] ?? s.rowH);

/** Grip on the bottom edge of a track header: drag to resize that track, double-click to reset. */
export function RowGrip({ id, fallback = 0 }: { id: string; fallback?: number }) {
  return (
    <div
      className="rowgrip" role="separator" aria-label="Resize this track" title="Drag to resize this track (double-click to reset)"
      onPointerDown={(e) => {
        e.preventDefault();
        e.stopPropagation();
        const s = store.getState(), y0 = e.clientY, h0 = s.trackH[id] ?? Math.max(s.rowH, fallback), el = e.currentTarget;
        el.setPointerCapture(e.pointerId);
        const move = (m: PointerEvent) => {
          const h = Math.max(24, Math.min(240, Math.round(h0 + m.clientY - y0)));
          store.setState((st) => ({ trackH: { ...st.trackH, [id]: h } }));
        };
        const up = (m: PointerEvent) => {
          move(m);
          el.removeEventListener('pointermove', move);
          el.removeEventListener('pointerup', up);
        };
        el.addEventListener('pointermove', move);
        el.addEventListener('pointerup', up);
      }}
      onDoubleClick={() =>
        store.setState((st) => {
          const next = { ...st.trackH };
          delete next[id];
          return { trackH: next };
        })
      }
    />
  );
}
