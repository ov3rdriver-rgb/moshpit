// Tempo maths and snapping.
import type { Comp, Marker, Tempo } from '@moshpit/engine';

export const framesPerBeat = (t: Tempo, fps: number) => (fps * 60) / t.bpm;

/** The beat number (fractional) at a frame; beat 0 is the first downbeat at `offset`. */
export const beatAt = (t: Tempo, fps: number, frame: number) => (frame - t.offset * fps) / framesPerBeat(t, fps);

/** Frame of a beat number (may be fractional). */
export const frameOfBeat = (t: Tempo, fps: number, beat: number) => t.offset * fps + beat * framesPerBeat(t, fps);

/** Bar.beat label (1-based, as DAWs show it) for a frame. */
export function barBeat(t: Tempo, fps: number, frame: number) {
  const b = Math.floor(beatAt(t, fps, frame) + 1e-6);
  const bar = Math.floor(b / t.beatsPerBar);
  return `${bar + 1}.${b - bar * t.beatsPerBar + 1}`;
}

/** Beat (or bar) line frames within [from, to), rounded to whole frames. */
export function gridLines(t: Tempo, fps: number, from: number, to: number, unit: 'beat' | 'bar') {
  const step = unit === 'bar' ? t.beatsPerBar : 1;
  const first = Math.ceil(beatAt(t, fps, from) / step) * step;
  const out: { frame: number; beat: number }[] = [];
  for (let b = first; ; b += step) {
    const f = Math.round(frameOfBeat(t, fps, b));
    if (f >= to) break;
    if (f >= from) out.push({ frame: f, beat: b });
    if (out.length > 10000) break;
  }
  return out;
}

export type SnapMode = 'off' | 'frames' | 'beats' | 'bars';

export interface SnapOptions {
  mode: SnapMode;
  comp: Comp;
  tempo: Tempo;
  markers: Marker[];
  playhead: number;
  /** Clip edges to snap to (other clips). */
  edges: number[];
  /** How far (in frames) a snap reaches. */
  tolerance: number;
}

/**
 * Snap a frame. Markers, clip edges and the playhead always attract within the tolerance;
 * in beat or bar mode the tempo grid does too. The nearest target wins.
 */
export function snap(frame: number, o: SnapOptions): number {
  const f = Math.round(frame);
  if (o.mode === 'off') return f;
  let best = f, dist = Infinity;
  if (o.mode === 'beats' || o.mode === 'bars') {
    // The grid always quantises to its nearest line…
    const step = o.mode === 'bars' ? o.tempo.beatsPerBar : 1;
    const b = beatAt(o.tempo, o.comp.fps, frame) / step;
    for (const n of [Math.floor(b), Math.ceil(b)]) {
      const g = Math.round(frameOfBeat(o.tempo, o.comp.fps, n * step)), d = Math.abs(g - frame);
      if (d < dist) { best = g; dist = d; }
    }
  }
  // …while markers, clip edges and the playhead pull within the tolerance when they're closer.
  for (const t of [...o.edges, ...o.markers.map((m) => m.frame), o.playhead, 0, o.comp.frames]) {
    const d = Math.abs(t - frame);
    if (d <= o.tolerance && d < dist) { best = t; dist = d; }
  }
  return best;
}

/** Tap tempo: BPM from tap times (ms), using the last few intervals. Null until there are enough taps. */
export function tapTempo(times: number[]): number | null {
  const recent = times.slice(-8);
  if (recent.length < 3) return null;
  const gaps = recent.slice(1).map((t, i) => t - recent[i]);
  const avg = gaps.reduce((a, b) => a + b, 0) / gaps.length;
  return avg > 0 ? Math.round((60000 / avg) * 10) / 10 : null;
}
