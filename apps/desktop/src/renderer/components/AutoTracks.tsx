// Automation tracks on the timeline: curve clips (drawn as their curve) and audio clips (follow an audio track).
// Drag to move, edges to trim, double-click a curve clip to edit it.
import { patternValue, clipPatternFrame, type AutoClip, type AutoTrack, type Pattern } from '@moshpit/engine';
import { snap, type Project } from '@moshpit/project';
import { useRef } from 'react';
import { targetLabel } from '../automate';
import { setStatus, tryRun } from '../controller';
import { RowGrip, useTrackH } from './Resize';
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

/** The clip's curve as an SVG polyline over its own width. */
function CurvePreview({ clip, pattern, width, height }: { clip: AutoClip; pattern: Pattern; width: number; height: number }) {
  const n = Math.max(2, Math.min(400, Math.round(width / 2)));
  const pts: string[] = [];
  for (let i = 0; i <= n; i++) {
    const f = clip.start + (i / n) * clip.length;
    const v = patternValue(pattern, clipPatternFrame(clip, pattern, f));
    pts.push(`${((i / n) * width).toFixed(1)},${((1 - v) * (height - 4) + 2).toFixed(1)}`);
  }
  return (
    <svg className="curve" width={width} height={height}>
      <polyline points={pts.join(' ')} />
    </svg>
  );
}

type Drag = { kind: 'move' | 'start' | 'end'; clip: AutoClip; base: Project; x0: number; rows: { id: string; top: number; bottom: number }[] };

function AutoClipView({ clip, track, rowsRef }: { clip: AutoClip; track: AutoTrack; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const zoom = useApp((s) => s.zoom);
  const rowH = useTrackH(track.id);
  const selected = useApp((s) => s.autoClipId === clip.id);
  const pattern = useApp((s) => (clip.pattern ? s.project.patterns[clip.pattern] : undefined));
  const linked = useApp((s) => (clip.pattern ? s.project.comps.reduce((n, c) => n + c.automation.reduce((m, t) => m + t.clips.filter((k) => k.pattern === clip.pattern).length, 0), 0) : 0));
  const label = useApp((s) => targetLabel(s.project, currentComp(s), clip.target));
  const drag = useRef<Drag | null>(null);
  const w = Math.max(2, clip.length * zoom);
  return (
    <div
      className={'autoclip ' + clip.kind + (selected ? ' sel' : '')}
      data-autoclip={clip.id}
      style={{ left: clip.start * zoom, width: w }}
      title={`${label} · ${clip.kind === 'audio' ? `follows ${clip.audio?.feature}` : 'curve: double-click to edit'}${linked > 1 ? ` · linked ×${linked}` : ''}`}
      onPointerDown={(e) => {
        e.stopPropagation();
        store.setState({ autoClipId: clip.id, audioClipId: null, selected: [], tab: 'clip' });
        const r = e.currentTarget.getBoundingClientRect(), x = e.clientX - r.left;
        const kind = x < EDGE ? 'start' : x > r.width - EDGE ? 'end' : 'move';
        const rows = [...(rowsRef.current?.querySelectorAll<HTMLElement>('[data-autotrack]') ?? [])].map((el) => {
          const b = el.getBoundingClientRect();
          return { id: el.dataset.autotrack!, top: b.top, bottom: b.bottom };
        });
        drag.current = { kind, clip, base: store.getState().project, x0: e.clientX, rows };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d) return;
        const df = (e.clientX - d.x0) / store.getState().zoom, c = d.clip;
        try {
          if (d.kind === 'move') {
            const raw = Math.max(0, c.start + df), a = snapFrame(raw, c.id), b = snapFrame(raw + c.length, c.id) - c.length;
            const start = Math.max(0, Math.round(Math.abs(a - raw) <= Math.abs(b - raw) ? a : b));
            const row = d.rows.find((rw) => e.clientY >= rw.top && e.clientY < rw.bottom);
            actions.runFrom(d.base, 'auto.moveClip', { clip: c.id, start, ...(row && row.id !== track.id ? { track: row.id } : {}) });
          } else if (d.kind === 'start') actions.runFrom(d.base, 'auto.trimClip', { clip: c.id, edge: 'start', frame: Math.max(0, snapFrame(c.start + df, c.id)) });
          else actions.runFrom(d.base, 'auto.trimClip', { clip: c.id, edge: 'end', frame: Math.max(c.start + 1, snapFrame(c.start + c.length + df, c.id)) });
        } catch (err) {
          setStatus(err instanceof Error ? err.message : String(err), 'err');
        }
      }}
      onPointerUp={() => {
        drag.current = null;
      }}
      onDoubleClick={() => clip.kind === 'curve' && store.setState({ editingCurve: clip.id })}
    >
      {pattern && <CurvePreview clip={clip} pattern={pattern} width={w} height={rowH - 10} />}
      {clip.kind === 'audio' && <div className="autobars" />}
      <span>
        {clip.kind === 'audio' ? `♪ ${clip.audio?.feature} → ` : linked > 1 ? `⧉${linked} ` : ''}
        {label}
      </span>
    </div>
  );
}

function AutoRow({ track, head, rowsRef }: { track: AutoTrack; head: number; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const zoom = useApp((s) => s.zoom);
  const frames = useApp((s) => currentComp(s).frames);
  const rowH = useTrackH(track.id);
  return (
    <div className={'trow auto' + (track.mute ? ' muted' : '')} style={{ height: rowH }}>
      <div className="thead" style={{ width: head }}>
        <input
          className="tname" aria-label="Automation track name" title="Automation track name" value={track.name}
          onChange={(e) => tryRun('auto.setTrack', { track: track.id, name: e.target.value }, `autoname:${track.id}`)}
          onBlur={() => actions.endGesture()}
        />
        <RowGrip id={track.id} />
        <div className="tctl">
          <button type="button" className={'tb' + (track.mute ? ' on' : '')} aria-pressed={track.mute} title="Mute: this track's automation stops applying" onClick={() => tryRun('auto.setTrack', { track: track.id, mute: !track.mute })}>M</button>
          <button type="button" className="tb" title="Delete this automation track" onClick={() => tryRun('auto.removeTrack', { track: track.id })}>✕</button>
        </div>
      </div>
      <div className="lane autolane" data-autotrack={track.id} style={{ width: frames * zoom }} onPointerDown={() => store.setState({ autoClipId: null })}>
        {track.clips.map((c) => <AutoClipView key={c.id} clip={c} track={track} rowsRef={rowsRef} />)}
      </div>
    </div>
  );
}

export function AutoTracks({ head, rowsRef }: { head: number; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const tracks = useApp((s) => currentComp(s).automation);
  return (
    <>
      {tracks.map((t) => <AutoRow key={t.id} track={t} head={head} rowsRef={rowsRef} />)}
    </>
  );
}
