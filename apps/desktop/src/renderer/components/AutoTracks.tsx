// Automation tracks on the timeline: curve clips (drawn as their curve) and audio clips (follow an audio track).
// Drag to move, edges to trim. A selected curve clip is edited in place: its points and segment handles live in the lane.
import { animatorValue, patternValue, clipPatternFrame, targetDef, type Animator, type AutoClip, type AutoTarget, type AutoTrack, type Comp, type CurvePoint, type Pattern } from '@moshpit/engine';
import { drawSteps, framesPerBeat, snap, type Project } from '@moshpit/project';
import { useMemo, useRef, useState } from 'react';
import { clipOf, clipsFor, featureSampler, followerBase, followerPush, modulators, reach, targetLabel, targetTrack } from '../automate';
import { setStatus, tryRun } from '../controller';
import { RowGrip } from './Resize';
import { actions, currentComp, store, useApp } from '../store';

const EDGE = 6;

function snapFrame(frame: number, ignore: string | null) {
  const s = store.getState(), comp = currentComp(s);
  const edges = [
    ...comp.tracks.flatMap((t) => t.clips.flatMap((c) => [c.start, c.start + c.length])),
    ...comp.automation.flatMap((t) => t.clips.filter((c) => c.id !== ignore).flatMap((c) => [c.start, c.start + c.length])),
  ];
  return snap(frame, { mode: s.snap, comp, tempo: s.project.tempo, markers: s.project.markers, playhead: s.frame, edges, tolerance: 8 / s.zoom });
}

/** Where the curve sits inside a clip being edited: below the name strip, above the bottom edge. */
const HEAD = 14, FOOT = 4;

/** Automation tracks start taller than media tracks so their curves have room to edit. */
const AUTO_H = 72;
const useAutoTrackH = (id: string) => useApp((s) => s.trackH[id] ?? Math.max(s.rowH, AUTO_H));

type Handle = { kind: 'point' | 'seg'; i: number; rep: number; x: number; v: number };

/** Every visible point and segment handle (each loop repetition gets its own), in clip pixels. */
function handles(clip: AutoClip, pattern: Pattern, zoom: number): Handle[] {
  const len = Math.max(1, pattern.length), off = clip.offset ?? 0, pts = pattern.points, out: Handle[] = [];
  const reps = clip.loop ? [...Array(Math.ceil((clip.length + off) / len) + 1).keys()] : [0];
  for (const r of reps) {
    pts.forEach((q, i) => {
      const lf = r * len + q.t - off;
      if (lf >= 0 && lf <= clip.length) out.push({ kind: 'point', i, rep: r, x: lf * zoom, v: q.v });
      const b = pts[i + 1];
      if (b && b.t > q.t && q.shape !== 'hold') {
        const tm = (q.t + b.t) / 2, lm = r * len + tm - off;
        if (lm >= 0 && lm <= clip.length) out.push({ kind: 'seg', i, rep: r, x: lm * zoom, v: patternValue(pattern, tm) });
      }
    });
  }
  return out;
}

const clamp01 = (v: number) => Math.max(0, Math.min(1, v));

/**
 * The clip's curve over its own width; when it's being edited, with its points and segment handles. With
 * `followers` (audio clips on the same setting), the band they can push the value through, around the curve.
 */
function CurveView({ clip, pattern, width, height, sel, edit, followers }: { clip: AutoClip; pattern: Pattern; width: number; height: number; sel: number | null; edit: boolean; followers: AutoClip[] }) {
  const zoom = useApp((s) => s.zoom);
  const top = edit ? HEAD : 2, bottom = height - (edit ? FOOT : 2);
  const y = (v: number) => top + (1 - v) * (bottom - top);
  const n = Math.max(2, Math.min(600, Math.round(width / 2)));
  const pts: string[] = [], up: string[] = [], down: string[] = [];
  let banded = false;
  for (let i = 0; i <= n; i++) {
    const f = clip.start + (i / n) * clip.length, x = ((i / n) * width).toFixed(1);
    const v = patternValue(pattern, clipPatternFrame(clip, pattern, f));
    pts.push(`${x},${y(v).toFixed(1)}`);
    if (followers.length) {
      const r = reach(followers, f);
      if (r) banded = true;
      up.push(`${x},${y(clamp01(v + (r?.hi ?? 0))).toFixed(1)}`);
      down.push(`${x},${y(clamp01(v + (r?.lo ?? 0))).toFixed(1)}`);
    }
  }
  return (
    <svg className="curve" width={width} height={height}>
      {edit && <rect className="area" x={0} y={top} width={width} height={bottom - top} />}
      {banded && <polygon className="band" points={[...up, ...down.reverse()].join(' ')} />}
      <polyline points={pts.join(' ')} />
      {edit &&
        handles(clip, pattern, zoom).map((h) =>
          h.kind === 'point' ? (
            <circle key={`p${h.rep}:${h.i}`} cx={h.x} cy={y(h.v)} r={h.i === sel ? 4.5 : 3.5} className={'pt' + (h.i === sel ? ' sel' : '')} data-point={h.i} />
          ) : (
            <circle key={`s${h.rep}:${h.i}`} cx={h.x} cy={y(h.v)} r={2.5} className={'seg ' + pattern.points[h.i].shape} data-seg={h.i} />
          ),
        )}
    </svg>
  );
}

/**
 * An audio follower clip as a band: from what it adds to (the curve on the setting, else its animator, else the
 * slider) up or down by its amount, with the envelope it really follows (once the audio is analysed) drawn inside.
 */
function FollowerView({ clip, width, height }: { clip: AutoClip; width: number; height: number }) {
  // The base follows every edit (curves, the slider); the envelope only the follower and the audio under it.
  const project = useApp((s) => s.project);
  const comp = useApp(currentComp);
  const ready = useApp((s) => Object.keys(s.audioReady).length);
  const n = Math.max(2, Math.min(400, Math.round(width / 3)));
  const frames = useMemo(() => Array.from({ length: n + 1 }, (_, i) => clip.start + (i / n) * clip.length), [n, clip.start, clip.length]);
  const audioKey = JSON.stringify([clip.audio, comp.audio.map((t) => t.clips.map((k) => [k.start, k.length, k.media, k.in])), comp.fps]);
  const envelope = useMemo(() => {
    const s = featureSampler(project);
    return frames.map((f) => followerPush(s, comp, clip, f));
  }, [frames, audioKey, ready]); // the audio under the clip is what audioKey names
  const amount = clip.audio?.amount ?? 0;
  const y = (v: number) => 2 + (1 - v) * (height - 4);
  const { animator } = modulators(project, comp, clip.target);
  const up: string[] = [], down: string[] = [], line: string[] = [];
  frames.forEach((f, i) => {
    const x = ((i / n) * width).toFixed(1), base = followerBase(project, comp, clip.target, animator, f);
    up.push(`${x},${y(clamp01(base + Math.max(0, amount))).toFixed(1)}`);
    down.push(`${x},${y(clamp01(base + Math.min(0, amount))).toFixed(1)}`);
    line.push(`${x},${y(clamp01(base + envelope[i])).toFixed(1)}`);
  });
  return (
    <svg className="mod" width={width} height={height}>
      <polygon className="band" points={[...up, ...down.reverse()].join(' ')} />
      <polyline className="env" points={line.join(' ')} />
    </svg>
  );
}

type Drag =
  | { kind: 'move' | 'start' | 'end'; clip: AutoClip; base: Project; x0: number; rows: { id: string; top: number; bottom: number }[] }
  | { kind: 'point'; base: Project; points: CurvePoint[]; index: number; rep: number }
  | { kind: 'tension'; base: Project; points: CurvePoint[]; index: number; y0: number; t0: number; rising: boolean }
  /** The pencil: the points before the stroke, the step size in frames, the steps drawn so far and the last one under the pointer. */
  | { kind: 'draw'; base: Project; points: CurvePoint[]; rep: number; q: number; steps: Map<number, number>; last: number | null };

/** The pencil's step in frames: the grid (snap bars: a beat; beats: a 16th), or single frames (Shift, or snap off / frames). */
function pencilStep(shift: boolean) {
  const s = store.getState();
  if (shift || (s.snap !== 'beats' && s.snap !== 'bars')) return 1;
  const beat = framesPerBeat(s.project.tempo, currentComp(s).fps);
  return s.snap === 'bars' ? beat : beat / 4;
}

function AutoClipView({ clip, track, rowsRef }: { clip: AutoClip; track: AutoTrack; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const zoom = useApp((s) => s.zoom);
  const rowH = useAutoTrackH(track.id);
  const selected = useApp((s) => s.autoClipId === clip.id);
  const pattern = useApp((s) => (clip.pattern ? s.project.patterns[clip.pattern] : undefined));
  const linked = useApp((s) => (clip.pattern ? s.project.comps.reduce((n, c) => n + c.automation.reduce((m, t) => m + t.clips.filter((k) => k.pattern === clip.pattern).length, 0), 0) : 0));
  const label = useApp((s) => targetLabel(s.project, currentComp(s), clip.target));
  const range = useApp((s) => {
    const d = targetDef(currentComp(s), clip.target, s.project.media);
    return d?.kind === 'number' ? `${d.min} – ${d.max}` : d?.kind === 'enum' ? `${d.options[0]} – ${d.options[d.options.length - 1]}` : 'off – on';
  });
  const [sel, setSel] = useState<number | null>(null);
  const drag = useRef<Drag | null>(null);
  const tool = useApp((s) => s.tool);
  // Audio followers on the same setting (a string, so the selector is stable): they band the curve.
  const followerKey = useApp((s) => (clip.kind === 'curve' ? modulators(s.project, currentComp(s), clip.target).followers.map((f) => `${f.id}:${f.start}:${f.length}:${f.audio!.amount}`).join('|') : ''));
  const followers = useMemo(() => (followerKey ? modulators(store.getState().project, currentComp(store.getState()), clip.target).followers : []), [followerKey, clip.target]);
  const w = Math.max(2, clip.length * zoom), h = rowH - 8;
  const edit = selected && clip.kind === 'curve' && !!pattern;
  const pencil = tool === 'draw' && clip.kind === 'curve' && !!pattern;

  /** The pointer as a pattern point: time snapped to the grid (Shift for none, or `raw`), value from the curve area's height. */
  const toPoint = (e: React.PointerEvent, rep: number, el: Element, raw = false) => {
    const s = store.getState(), comp = currentComp(s), r = el.getBoundingClientRect(), len = Math.max(1, pattern!.length);
    let f = clip.start + (e.clientX - r.left) / s.zoom;
    if (!e.shiftKey && !raw) {
      const q = s.snap === 'beats' || s.snap === 'bars' ? framesPerBeat(s.project.tempo, comp.fps) / 4 : 1;
      f = Math.round(f / q) * q;
    }
    const t = f - clip.start + (clip.offset ?? 0) - rep * len;
    const v = 1 - (e.clientY - r.top - HEAD) / (h - FOOT - HEAD);
    return { t: clip.loop ? Math.max(0, Math.min(len, t)) : Math.max(0, t), v: Math.max(0, Math.min(1, v)) };
  };
  /** Replace the points (from `base` during a drag, so the drag is one undo step); a one-shot curve grows to fit. */
  const setPoints = (points: CurvePoint[], base?: Project) => {
    const longest = Math.ceil(Math.max(...points.map((q) => q.t)));
    const args = { clip: clip.id, points, ...(!clip.loop && longest > pattern!.length ? { length: longest } : {}) };
    if (base) actions.runFrom(base, 'auto.setPoints', args);
    else tryRun('auto.setPoints', args);
  };
  /** The pencil at the pointer: every step from the last one to this one takes the pointer's value. */
  const drawAt = (e: React.PointerEvent, d: Extract<Drag, { kind: 'draw' }>, el: Element) => {
    const len = Math.max(1, pattern!.length), { t, v } = toPoint(e, d.rep, el, true);
    let k = Math.floor(t / d.q + 1e-6);
    if (clip.loop) k = Math.max(0, Math.min(Math.ceil(len / d.q) - 1, k));
    const from = d.last ?? k, step = k >= from ? 1 : -1;
    for (let i = from; ; i += step) {
      d.steps.set(i, v);
      if (i === k) break;
    }
    d.last = k;
    setPoints(drawSteps(d.points, d.steps, d.q, len, !!clip.loop), d.base);
  };
  /** The handle under the pointer, if any. */
  const hit = (e: React.MouseEvent, el: Element) => {
    const r = el.getBoundingClientRect(), x = e.clientX - r.left, yy = e.clientY - r.top;
    const y = (v: number) => HEAD + (1 - v) * (h - FOOT - HEAD);
    let best: Handle | null = null, dist = 7;
    for (const hd of handles(clip, pattern!, store.getState().zoom)) {
      const d = Math.hypot(hd.x - x, y(hd.v) - yy) - (hd.kind === 'point' ? 1 : 0);
      if (d < dist) {
        best = hd;
        dist = d;
      }
    }
    return best;
  };

  return (
    <div
      className={'autoclip ' + clip.kind + (selected ? ' sel' : '') + (edit ? ' edit' : '') + ` tool-${tool}`}
      data-autoclip={clip.id}
      style={{ left: clip.start * zoom, width: w }}
      title={`${label} · ${clip.kind === 'audio' ? `follows ${clip.audio?.feature}: the band is how far it can push the setting, the line what the music does` : pencil ? 'pencil: drag to draw steps the size of the grid (Shift: frame by frame); Alt-drag moves the clip' : edit ? 'click to add a point, drag to move it, double-click or right-click to delete; drag a small dot to bend a segment, right-click it to change its shape; Shift: no snap; drag the name strip (or Alt-drag) to move the clip' : 'curve: click to edit it here'}${linked > 1 ? ` · linked ×${linked}` : ''}`}
      onPointerDown={(e) => {
        // Any button: the lane behind would deselect the clip (and a right-click edits it).
        e.stopPropagation();
        if (e.button !== 0) return;
        const el = e.currentTarget, r = el.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
        store.setState({ autoClipId: clip.id, audioClipId: null, selected: [], tab: 'clip' });
        el.setPointerCapture(e.pointerId);
        const base = store.getState().project;
        // The pencil draws steps anywhere on a curve clip (Alt keeps the clip drag).
        if (pencil && !e.altKey) {
          const len = Math.max(1, pattern!.length), rep = clip.loop ? Math.floor((x / zoom + (clip.offset ?? 0)) / len) : 0;
          const d: Extract<Drag, { kind: 'draw' }> = { kind: 'draw', base, points: pattern!.points, rep, q: pencilStep(e.shiftKey), steps: new Map(), last: null };
          drag.current = d;
          setSel(null);
          drawAt(e, d, el);
          return;
        }
        // In a selected curve clip, everything under the name strip edits the curve.
        if (edit && y >= HEAD && x >= EDGE && x <= r.width - EDGE && !e.altKey) {
          const hd = hit(e, el), pts = pattern!.points;
          if (hd?.kind === 'seg') {
            const a = pts[hd.i], b = pts[hd.i + 1];
            drag.current = { kind: 'tension', base, points: pts, index: hd.i, y0: e.clientY, t0: a.shape === 'curve' ? a.tension : 0, rising: b.v >= a.v };
          } else if (hd) {
            setSel(hd.i);
            drag.current = { kind: 'point', base, points: pts, index: hd.i, rep: hd.rep };
          } else {
            // Empty space: add a point there (in the loop repetition under the pointer) and drag it.
            const len = Math.max(1, pattern!.length), rep = clip.loop ? Math.floor((x / zoom + (clip.offset ?? 0)) / len) : 0;
            const added = { ...toPoint(e, rep, el), shape: 'linear' as const, tension: 0 };
            const next = [...pts, added].sort((p1, p2) => p1.t - p2.t), index = next.indexOf(added);
            setPoints(next, base);
            setSel(index);
            drag.current = { kind: 'point', base, points: next, index, rep };
          }
          return;
        }
        const kind = x < EDGE ? 'start' : x > r.width - EDGE ? 'end' : 'move';
        const rows = [...(rowsRef.current?.querySelectorAll<HTMLElement>('[data-autotrack]') ?? [])].map((row) => {
          const b = row.getBoundingClientRect();
          return { id: row.dataset.autotrack!, top: b.top, bottom: b.bottom };
        });
        drag.current = { kind, clip, base, x0: e.clientX, rows };
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d) return;
        try {
          if (d.kind === 'draw') drawAt(e, d, e.currentTarget);
          else if (d.kind === 'point') {
            const q = toPoint(e, d.rep, e.currentTarget);
            setPoints(d.points.map((x, i) => (i === d.index ? { ...x, ...q } : x)), d.base);
          } else if (d.kind === 'tension') {
            // Drag up to bow the segment upwards, down to bow it down.
            const up = (d.y0 - e.clientY) / 50, tension = Math.max(-1, Math.min(1, d.t0 + (d.rising ? -up : up)));
            setPoints(d.points.map((x, i) => (i === d.index ? { ...x, shape: 'curve' as const, tension } : x)), d.base);
          } else {
            const df = (e.clientX - d.x0) / store.getState().zoom, c = d.clip;
            if (d.kind === 'move') {
              const raw = Math.max(0, c.start + df), a = snapFrame(raw, c.id), b = snapFrame(raw + c.length, c.id) - c.length;
              const start = Math.max(0, Math.round(Math.abs(a - raw) <= Math.abs(b - raw) ? a : b));
              const row = d.rows.find((rw) => e.clientY >= rw.top && e.clientY < rw.bottom);
              actions.runFrom(d.base, 'auto.moveClip', { clip: c.id, start, ...(row && row.id !== track.id ? { track: row.id } : {}) });
            } else if (d.kind === 'start') actions.runFrom(d.base, 'auto.trimClip', { clip: c.id, edge: 'start', frame: Math.max(0, snapFrame(c.start + df, c.id)) });
            else actions.runFrom(d.base, 'auto.trimClip', { clip: c.id, edge: 'end', frame: Math.max(c.start + 1, snapFrame(c.start + c.length + df, c.id)) });
          }
        } catch (err) {
          setStatus(err instanceof Error ? err.message : String(err), 'err');
        }
      }}
      onPointerUp={() => {
        drag.current = null;
      }}
      onDoubleClick={(e) => {
        if (!edit || pencil) return;
        const hd = hit(e, e.currentTarget);
        // Double-click a point to delete it, a segment dot to straighten the segment.
        if (hd?.kind === 'point' && pattern!.points.length > 1) {
          setPoints(pattern!.points.filter((_, j) => j !== hd.i));
          setSel(null);
        } else if (hd?.kind === 'seg') setPoints(pattern!.points.map((x, i) => (i === hd.i ? { ...x, shape: 'linear' as const, tension: 0 } : x)));
      }}
      onContextMenu={(e) => {
        if (!edit || pencil) return;
        const hd = hit(e, e.currentTarget);
        if (!hd) return;
        e.preventDefault();
        e.stopPropagation();
        // Right-click a point to delete it; a segment dot steps its shape: linear, curve, hold.
        if (hd.kind === 'point') {
          if (pattern!.points.length > 1) setPoints(pattern!.points.filter((_, j) => j !== hd.i));
          setSel(null);
        } else {
          const order = ['linear', 'curve', 'hold'] as const, cur = pattern!.points[hd.i];
          const shape = order[(order.indexOf(cur.shape) + 1) % 3];
          setPoints(pattern!.points.map((x, i) => (i === hd.i ? { ...x, shape, tension: shape === 'curve' ? x.tension || -0.5 : x.tension } : x)));
          setStatus(`Segment: ${shape}`);
        }
      }}
    >
      {pattern && <CurveView clip={clip} pattern={pattern} width={w} height={h} sel={sel} edit={edit} followers={followers} />}
      {clip.kind === 'audio' && clip.audio && <FollowerView clip={clip} width={w} height={h} />}
      <span>
        {clip.kind === 'audio' ? `♪ ${clip.audio?.feature} → ` : linked > 1 ? `⧉${linked} ` : ''}
        {label}
      </span>
      {edit && <em className="range" title="The setting's range: the bottom of the clip is the low end, the top the high end">{range}</em>}
    </div>
  );
}

/**
 * An automation track as a row. As a `lane` under a picture track it shows only the clips that drive that
 * track (`clips`), indented, with the same mute and delete; the track's other clips show under their own tracks.
 */
export function AutoRow({ track, head, rowsRef, lane, clips }: { track: AutoTrack; head: number; rowsRef: React.RefObject<HTMLDivElement | null>; lane?: boolean; clips?: AutoClip[] }) {
  const zoom = useApp((s) => s.zoom);
  const frames = useApp((s) => currentComp(s).frames);
  const rowH = useAutoTrackH(track.id);
  const shown = clips ?? track.clips;
  return (
    <div className={'trow auto' + (track.mute ? ' muted' : '') + (lane ? ' lane-row' : '')} style={{ height: rowH }}>
      <div className="thead" style={{ width: head }}>
        {lane && <span className="laneglyph" aria-hidden="true">↳</span>}
        <input
          className="tname" aria-label="Automation track name" title="Automation track name" value={track.name}
          onChange={(e) => tryRun('auto.setTrack', { track: track.id, name: e.target.value }, `autoname:${track.id}`)}
          onBlur={() => actions.endGesture()}
        />
        <RowGrip id={track.id} fallback={AUTO_H} />
        <div className="tctl">
          <button type="button" className={'tb' + (track.mute ? ' on' : '')} aria-pressed={track.mute} title="Mute: this track's automation stops applying" onClick={() => tryRun('auto.setTrack', { track: track.id, mute: !track.mute })}>M</button>
          <button type="button" className="tb" title="Delete this automation track" onClick={() => tryRun('auto.removeTrack', { track: track.id })}>✕</button>
        </div>
      </div>
      <div className="lane autolane" data-autotrack={track.id} style={{ width: frames * zoom }} onPointerDown={() => store.setState({ autoClipId: null })}>
        {shown.map((c) => <AutoClipView key={c.id} clip={c} track={track} rowsRef={rowsRef} />)}
      </div>
    </div>
  );
}

/** Modulation rows start low: a band and a wave need less room than points to drag. */
const MOD_H = 40;
const modId = (t: AutoTarget) => 'mod:' + ('effect' in t ? `${t.effect}:${t.param}` : 'base' in t ? `${t.base}:${t.param}` : 'media' in t ? `${t.media}:${t.param}` : 'macro' in t ? t.macro : t.track);

/**
 * An LFO animator as a lane under its track (Ableton 12's modulation display): the sweep it covers as a band,
 * its wave over the clip, and the stretches a curve clip overrides it dimmed. Read-only here: the ∿ on the
 * setting edits it, and the edit button takes you there.
 */
export function ModRow({ animator: a, comp, head }: { animator: Animator; comp: Comp; head: number }) {
  const zoom = useApp((s) => s.zoom);
  const id = modId(a.target);
  const rowH = useApp((s) => s.trackH[id] ?? Math.max(s.rowH, MOD_H));
  const label = useApp((s) => targetLabel(s.project, currentComp(s), a.target));
  const tempo = useApp((s) => s.project.tempo);
  const overs = useApp((s) => clipsFor(currentComp(s), a.target).filter((x) => x.clip.kind === 'curve' && !x.track.mute).map((x) => `${x.clip.start}:${x.clip.length}`).join('|'));
  const w = Math.max(2, a.length * zoom), h = rowH - 8;
  const lo = Math.min(a.lfo.min, a.lfo.max), hi = Math.max(a.lfo.min, a.lfo.max);
  const y = (v: number) => 2 + (1 - v) * (h - 4);
  // The wave, sampled on whole frames (the random shapes change per frame), at most every other pixel.
  const step = Math.max(1, Math.ceil(a.length / Math.max(2, w / 2)));
  let d = '', pen = false;
  for (let f = a.start; f < a.start + a.length; f += step) {
    const v = animatorValue(a, comp, f, tempo);
    if (v === null) {
      pen = false;
      continue;
    }
    d += `${pen ? 'L' : 'M'}${((f - a.start) * zoom).toFixed(1)},${y(v).toFixed(1)}`;
    pen = true;
  }
  const x0 = a.lfo.from * w, x1 = a.lfo.to * w;
  const edit = () => {
    const s = store.getState(), c = currentComp(s), host = clipOf(c, a.target), tr = targetTrack(c, a.target);
    if (host) store.setState({ trackSel: [], trackId: null, clipId: host.id, selected: [host.id], autoClipId: null, audioClipId: null, tab: 'clip' });
    else if (tr) store.setState({ trackSel: [tr], trackId: tr, selected: [], clipId: null, autoClipId: null, audioClipId: null, tab: 'clip' });
    setStatus(`${label}: the ∿ button next to the setting opens the animator (shape, speed, sweep)`);
  };
  return (
    <div className="trow mod lane-row" style={{ height: rowH }} data-mod={id}>
      <div className="thead" style={{ width: head }}>
        <span className="laneglyph" aria-hidden="true">∿</span>
        <span className="tname" title={`${label} is animated by an LFO (${a.lfo.shape}). The band is the sweep it covers; where a curve clip plays, the curve wins and the animator is dimmed.`}>{label}</span>
        <RowGrip id={id} fallback={MOD_H} />
        <div className="tctl">
          <button type="button" className="tb wide" title="Edit the animator: selects what it's on, where the ∿ button opens its shape, speed and sweep" onClick={edit}>{a.lfo.shape} ✎</button>
        </div>
      </div>
      <div className="lane autolane" style={{ width: comp.frames * zoom }}>
        <svg className="mod" style={{ left: a.start * zoom }} width={w} height={h}>
          <rect className="sweep" x={x0} y={y(hi)} width={Math.max(0, x1 - x0)} height={Math.max(1, y(lo) - y(hi))} />
          <path className="wave" d={d} />
          {overs.split('|').filter(Boolean).map((o) => {
            const [start, length] = o.split(':').map(Number), x = Math.max(0, (start - a.start) * zoom), r = Math.min(w, (start + length - a.start) * zoom);
            return r > x ? <rect key={o} className="over" x={x} y={0} width={r - x} height={h}><title>A curve clip sets this here: the animator is overridden</title></rect> : null;
          })}
        </svg>
      </div>
    </div>
  );
}

/**
 * The automation rows at the bottom: every automation track (lanes off), or only the clips no visible picture
 * track claims (the final chain's, another comp's, a missing target's), grouped by their automation track.
 */
export function AutoTracks({ head, rowsRef }: { head: number; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const tracks = useApp((s) => currentComp(s).automation);
  const lanes = useApp((s) => s.autoLanes);
  const comp = useApp(currentComp);
  return (
    <>
      {tracks.map((t) => {
        const clips = lanes ? t.clips.filter((c) => !targetTrack(comp, c.target)) : t.clips;
        if (lanes && !clips.length && t.clips.length) return null;
        return <AutoRow key={t.id} track={t} head={head} rowsRef={rowsRef} clips={clips} />;
      })}
    </>
  );
}
