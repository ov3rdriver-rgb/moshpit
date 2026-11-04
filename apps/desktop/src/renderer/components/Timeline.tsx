// The timeline: comp switcher, tempo, ruler with bars/beats and markers, tracks with clips you move, trim and slip.
import { compAnimators, sourcesOf, TRACK_BLENDS, TRANSITIONS, transitionInto, type Animator, type Clip, type Comp, type Track } from '@moshpit/engine';
import { barBeat, freezeStale, gridLines, groupOf, snap, tapTempo, type Project, type SnapMode } from '@moshpit/project';
import { Fragment, useEffect, useRef, useState } from 'react';
import { addBrowserFiles, placeMedia, setStatus, tryRun } from '../controller';
import { flattenTrack, freezeTrack } from '../exporter';
import { BIN_MIME, sourceName } from '../names';
import { automate, deleteAutoClip, targetTrack, trackTargets } from '../automate';
import { addAudioTrack, AudioTracks, detectTempo } from './AudioTracks';
import { AutoRow, AutoTracks, ModRow } from './AutoTracks';
import { RowGrip, useTrackH } from './Resize';
import { seek } from '../player';
import { actions, currentComp, store, useApp, visibleTracks } from '../store';
import { locateTrack } from '@moshpit/project';

const HEAD = 168; // track header width
/** Second-tick steps on the ruler, finest first. */
const SEC_STEPS = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600];
const EDGE = 8; // px of a clip edge that trims (matches .clip::before/::after)

/** Snap a frame with the current settings, ignoring the dragged clip's own edges. */
function snapFrame(frame: number, ignore: string | null) {
  const s = store.getState(), comp = currentComp(s);
  const edges = comp.tracks.flatMap((t) => t.clips.filter((c) => c.id !== ignore).flatMap((c) => [c.start, c.start + c.length]));
  return snap(frame, { mode: s.snap, comp, tempo: s.project.tempo, markers: s.project.markers, playhead: s.frame, edges, tolerance: 8 / s.zoom });
}

function sourceLabel(p: Project, clip: Clip) {
  const all = sourcesOf(clip), s = all[0];
  const mark = clip.graph ? '⬡ ' : clip.kind === 'mosh' ? '◆ ' : '';
  if (!s) return clip.graph ? '⬡ graph (no sources)' : clip.kind === 'mosh' ? 'mosh (no sources)' : 'empty';
  return mark + sourceName(p, s) + (all.length > 1 ? ` +${all.length - 1}` : '');
}

type DragKind = 'move' | 'start' | 'end' | 'slip' | 'rippleStart' | 'rippleEnd' | 'rollStart' | 'rollEnd' | 'slide' | 'copy' | 'transition';
type Drag = { kind: DragKind; clip: Clip; base: Project; x0: number; rows: { id: string; top: number; bottom: number }[] };

/**
 * What a drag on a clip does, by tool and where you grab it. Selection: edges trim, the body moves, Alt slips.
 * Trim (as in Resolve): edges ripple-trim (Alt rolls the edit point), the top half slips, the bottom half slides.
 */
function dragKind(tool: 'select' | 'trim', x: number, y: number, w: number, h: number, alt: boolean): DragKind {
  // The same zones the ↔ cursor shows (`.clip::before/::after`, EDGE wide inside the 1 px border); a narrow
  // clip keeps a third of its width for moving.
  const zone = Math.min(EDGE, Math.floor(w / 3));
  const edge = x <= zone + 1 ? 'Start' : x >= w - zone - 1 ? 'End' : null;
  if (tool === 'select') return alt ? 'slip' : edge ? (edge === 'Start' ? 'start' : 'end') : 'move';
  if (edge) return `${alt ? 'roll' : 'ripple'}${edge}` as DragKind;
  return y < h / 2 ? 'slip' : 'slide';
}

/** The comp frame under a pointer over a lane or clip. */
function frameAt(e: { clientX: number }, lane: Element) {
  return (e.clientX - lane.getBoundingClientRect().left) / store.getState().zoom;
}

function ClipView({ clip, track, rowsRef, compId, group }: { clip: Clip; track: Track; rowsRef: React.RefObject<HTMLDivElement | null>; compId: string; group: boolean }) {
  const zoom = useApp((s) => s.zoom);
  const selected = useApp((s) => s.selected.includes(clip.id));
  const primary = useApp((s) => s.clipId === clip.id);
  const project = useApp((s) => s.project);
  const strips = useApp((s) => s.strips);
  const drag = useRef<Drag | null>(null);
  const tool = useApp((s) => s.tool);
  /** A Ctrl/Cmd-drag in progress: where the copy would land (pixels from the clip, and the track). */
  const [ghost, setGhost] = useState<{ dx: number; row: string } | null>(null);
  const first = sourcesOf(clip)[0];
  const vid = first && 'media' in first ? project.media.find((m) => m.id === first.media) : undefined;
  const strip = vid?.video ? strips[vid.hash] : undefined;
  const fps = useApp((s) => currentComp(s).fps);
  // A transition from the clip before shows on this clip's head, where it plays.
  const into = transitionInto(track, clip);
  // The filmstrip spans the whole video: scale it to the video's length in timeline pixels and slide it by the
  // in-point, so the clip shows the part of the video it plays (and trimming or slipping moves the pictures).
  const showStrips = useApp((s) => s.showStrips);
  const stripStyle = strip && vid?.video && showStrips
    ? {
        backgroundImage: `url(${strip})`, backgroundRepeat: 'no-repeat',
        backgroundSize: `${Math.max(1, vid.video.duration * fps * zoom)}px 100%`,
        backgroundPosition: `${-((first && 'in' in first ? (first.in ?? 0) : 0) * fps * zoom)}px center`,
      }
    : {};
  return (
    <div
      className={
        'clip' + (clip.kind === 'mosh' ? ' mosh' : '') + (group ? ' group' : '') + (selected ? ' sel' : '') + (primary ? ' primary' : '') +
        (clip.disabled ? ' disabled' : '') + (track.locked ? ' locked' : '') + (track.frozen ? ' frozen' : '') + (clip.link ? ' linked' : '') + ` tool-${tool}`
      }
      data-clip={clip.id}
      data-color={clip.color}
      style={{ left: clip.start * zoom, width: Math.max(2, clip.length * zoom), ...stripStyle }}
      title={`${sourceLabel(project, clip)} · ${clip.start}–${clip.start + clip.length}${clip.link ? ' · linked to its sound (Ctrl+L unlinks)' : ''}${clip.disabled ? ' · disabled (D)' : ''}${track.locked ? ' · track locked' : ''}${track.frozen ? ' · track frozen (❄ on the header unfreezes)' : ''}${clip.takes?.length ? ` · ${clip.takes.length} takes` : ''}`}
      onDoubleClick={() => group && store.setState((s) => ({ collapsedGroups: { ...s.collapsedGroups, [track.id]: !s.collapsedGroups[track.id] } }))}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        if (!store.getState().selected.includes(clip.id)) actions.selectClip(clip.id);
        store.setState({ clipMenu: { x: e.clientX, y: e.clientY, clip: clip.id, frame: Math.round(frameAt(e, e.currentTarget.parentElement!)) } });
      }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.stopPropagation();
        store.setState({ trackId: track.id });
        // Blade: cut here (snapped), keep the right-hand part selected.
        if (tool === 'blade') {
          if (track.locked) return setStatus(`${track.name} is locked.`, 'err');
          const f = snapFrame(frameAt(e, e.currentTarget.parentElement!), null);
          const id = tryRun<string>('clip.split', { clip: clip.id, frame: Math.round(f) });
          if (id) actions.selectClip(id);
          return;
        }
        // Shift-click adds to the selection (for Combine); Ctrl/Cmd-click does too, but a Ctrl/Cmd-drag copies the
        // clip and moves the copy (as in Ableton); a plain click selects and starts a drag.
        if (e.shiftKey) {
          actions.selectClip(clip.id, true);
          return;
        }
        if (e.ctrlKey || e.metaKey) {
          if (track.locked || group) { actions.selectClip(clip.id, true); return; }
          const rows = [...(rowsRef.current?.querySelectorAll<HTMLElement>(`[data-track][data-comp="${compId}"]`) ?? [])].map((el) => {
            const b = el.getBoundingClientRect();
            return { id: el.dataset.track!, top: b.top, bottom: b.bottom };
          });
          drag.current = { kind: 'copy', clip, base: store.getState().project, x0: e.clientX, rows };
          e.currentTarget.setPointerCapture(e.pointerId);
          return;
        }
        store.setState({ audioClipId: null, autoClipId: null });
        if (!store.getState().selected.includes(clip.id) || store.getState().selected.length === 1) actions.selectClip(clip.id);
        else store.setState({ clipId: clip.id, tab: 'clip' });
        // A group clip is the track: it spans the comp and doesn't move or trim.
        if (track.locked || group) return;
        const r = e.currentTarget.getBoundingClientRect();
        const kind = dragKind(tool === 'trim' ? 'trim' : 'select', e.clientX - r.left, e.clientY - r.top, r.width, r.height, e.altKey);
        // Drop targets: the tracks of this clip's own comp (a group's tracks are another comp's).
        const rows = [...(rowsRef.current?.querySelectorAll<HTMLElement>(`[data-track][data-comp="${compId}"]`) ?? [])].map((el) => {
          const b = el.getBoundingClientRect();
          return { id: el.dataset.track!, top: b.top, bottom: b.bottom };
        });
        drag.current = { kind, clip, base: store.getState().project, x0: e.clientX, rows };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d) return;
        // A Ctrl/Cmd-drag copies on release (a copy placed over its source while dragging would overwrite it):
        // the ghost follows the pointer until then.
        if (d.kind === 'copy') {
          const dx = e.clientX - d.x0;
          const row = d.rows.find((rw) => e.clientY >= rw.top && e.clientY < rw.bottom);
          setGhost(Math.abs(dx) >= 4 || (row && row.id !== track.id) ? { dx, row: row?.id ?? track.id } : null);
          return;
        }
        const df = (e.clientX - d.x0) / store.getState().zoom, c = d.clip;
        try {
          if (d.kind === 'transition') {
            // The band's edge sets the transition's length (on the clip before: `into.from`).
            const from = into!.from, len = Math.max(1, Math.min(c.length, Math.round(into!.t.length + df)));
            actions.runFrom(d.base, 'clip.transition', { clip: from.id, type: into!.t.type, length: len });
          } else if (d.kind === 'move') {
            // Snap whichever edge lands nearer a target.
            const raw = Math.max(0, c.start + df), a = snapFrame(raw, c.id), b = snapFrame(raw + c.length, c.id) - c.length;
            const start = Math.max(0, Math.abs(a - raw) <= Math.abs(b - raw) ? a : b);
            const row = d.rows.find((rw) => e.clientY >= rw.top && e.clientY < rw.bottom);
            actions.runFrom(d.base, 'clip.move', { clip: c.id, start: Math.round(start), ...(row && row.id !== track.id ? { track: row.id } : {}) });
          } else if (d.kind === 'start') {
            actions.runFrom(d.base, 'clip.trim', { clip: c.id, edge: 'start', frame: Math.max(0, snapFrame(c.start + df, c.id)) });
          } else if (d.kind === 'end') {
            actions.runFrom(d.base, 'clip.trim', { clip: c.id, edge: 'end', frame: Math.max(c.start + 1, snapFrame(c.start + c.length + df, c.id)) });
          } else if (d.kind === 'slip') {
            actions.runFrom(d.base, 'clip.slip', { clip: c.id, delta: -Math.round(df) });
          } else if (d.kind === 'rippleEnd') {
            const to = Math.max(c.start + 1, snapFrame(c.start + c.length + df, c.id));
            actions.runFrom(d.base, 'clip.rippleTrim', { clip: c.id, edge: 'end', frames: c.start + c.length - to });
          } else if (d.kind === 'rippleStart') {
            actions.runFrom(d.base, 'clip.rippleTrim', { clip: c.id, edge: 'start', frames: Math.round(df) });
          } else if (d.kind === 'rollEnd' || d.kind === 'rollStart') {
            const at = d.kind === 'rollEnd' ? c.start + c.length : c.start;
            actions.runFrom(d.base, 'clip.roll', { clip: c.id, edge: d.kind === 'rollEnd' ? 'end' : 'start', frames: Math.round(snapFrame(at + df, c.id) - at) });
          } else {
            actions.runFrom(d.base, 'clip.slide', { clip: c.id, frames: Math.round(snapFrame(c.start + df, c.id) - c.start) });
          }
        } catch (err) {
          setStatus(err instanceof Error ? err.message : String(err), 'err');
        }
      }}
      onPointerUp={(e) => {
        const d = drag.current;
        drag.current = null;
        if (d?.kind === 'transition') return actions.endGesture();
        if (d?.kind !== 'copy') return;
        const g = ghost;
        setGhost(null);
        // A Ctrl/Cmd-click that never moved adds to the selection, as before; a drag drops a copy where it ended.
        if (!g) return actions.selectClip(clip.id, true);
        const raw = Math.max(0, clip.start + (e.clientX - d.x0) / store.getState().zoom);
        const a = snapFrame(raw, null), b = snapFrame(raw + clip.length, null) - clip.length;
        const start = Math.round(Math.max(0, Math.abs(a - raw) <= Math.abs(b - raw) ? a : b));
        const id = tryRun<string>('clip.duplicate', { clip: clip.id, start, track: g.row });
        if (id) actions.selectClip(id);
      }}
    >
      <span>{sourceLabel(project, clip)}</span>
      {clip.takes?.length && primary && clip.length * zoom >= 16 * (clip.takes.length + 1) ? (
        // Resolve's take selector: a strip of the takes along the bottom of the selected clip; click one to switch.
        <div className="takestrip" data-takestrip={clip.id} title="The clip's takes: click one to use it (c is the comp seed), right-click forgets it. Shift+R steps to the next" onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.stopPropagation()}>
          <b className={clip.seed === undefined ? 'on' : ''} data-take="comp" onClick={() => tryRun('clip.take', { clip: clip.id, clear: true })} onContextMenu={(e) => e.preventDefault()}>c</b>
          {clip.takes.map((s, i) => (
            <b key={s} className={s === clip.seed ? 'on' : ''} data-take={s} onClick={() => tryRun('clip.take', { clip: clip.id, seed: s })} onContextMenu={(e) => { e.preventDefault(); tryRun('clip.take', { clip: clip.id, forget: s }); }}>
              {i + 1}
            </b>
          ))}
        </div>
      ) : clip.takes?.length ? (
        <i className="tk" title={`${clip.takes.length} takes; on ${clip.seed === undefined ? 'the comp seed' : `take ${clip.takes.indexOf(clip.seed) + 1}`} (Shift+R cycles; select the clip for the take strip)`}>
          {clip.seed === undefined || !clip.takes.includes(clip.seed) ? '–' : clip.takes.indexOf(clip.seed) + 1}/{clip.takes.length}
        </i>
      ) : null}
      {into && (
        <div className="trans" style={{ width: Math.max(4, Math.min(clip.length, into.t.length) * zoom) }} title={`${TRANSITIONS[into.t.type].label} from the clip before, ${into.t.length} frames`} data-transition={into.t.type}>
          <i>{TRANSITIONS[into.t.type].label}</i>
          <b
            className="th" title="Drag to set the transition's length" data-transition-handle={clip.id}
            onPointerDown={(e) => {
              e.stopPropagation();
              if (track.locked) return;
              drag.current = { kind: 'transition', clip, base: store.getState().project, x0: e.clientX, rows: [] };
              e.currentTarget.setPointerCapture(e.pointerId);
            }}
          />
        </div>
      )}
      {ghost && <div className="ghost" style={{ left: ghost.dx, width: Math.max(2, clip.length * zoom) }} />}
    </div>
  );
}

function TrackRow({ track, index, count, rowsRef, depth = 0, compId, group }: { track: Track; index: number; count: number; rowsRef: React.RefObject<HTMLDivElement | null>; depth?: number; compId: string; group: Comp | null }) {
  const zoom = useApp((s) => s.zoom);
  const frames = useApp((s) => currentComp(s).frames);
  const current = useApp((s) => s.trackId === track.id);
  const picked = useApp((s) => s.trackSel.includes(track.id));
  const collapsed = useApp((s) => !!s.collapsedGroups[track.id]);
  const stale = useApp((s) => !!track.frozen && freezeStale(s.project, track.id));
  const rowH = useTrackH(track.id);
  const [over, setOver] = useState(false);
  return (
    <div className={'trow' + (track.mute ? ' muted' : '') + (current ? ' current' : '') + (picked ? ' sel' : '') + (depth ? ' child' : '') + (group ? ' grp' : '') + (track.return ? ' return' : '')} style={{ height: rowH, ['--depth' as string]: depth }} data-depth={depth}>
      <div
        className="thead" style={{ width: HEAD }}
        title="Click to select the track; Shift-click extends, Ctrl/Cmd-click adds. Ctrl/Cmd+G groups the selected tracks"
        onPointerDown={(e) => {
          // The header's background selects the track; so does Shift/Ctrl-clicking its name (a plain click edits it).
          const el = e.target as HTMLElement, mod = e.shiftKey || e.ctrlKey || e.metaKey;
          if (el.closest('select, button, .rowgrip, input[type=range]')) return;
          if (el.closest('.tname') && !mod) return;
          if (el.closest('.tname')) e.preventDefault();
          selectTrack(track.id, e.shiftKey, e.ctrlKey || e.metaKey);
        }}
      >
        <div className="trow-name">
        {group && (
          <button
            type="button" className="tb fold" aria-label={collapsed ? 'Show the group’s tracks' : 'Hide the group’s tracks'} title={collapsed ? 'Show the tracks in this group' : 'Hide the tracks in this group (they still render)'}
            onClick={() => store.setState((s) => ({ collapsedGroups: { ...s.collapsedGroups, [track.id]: !collapsed } }))}
          >
            {collapsed ? '▸' : '▾'}
          </button>
        )}
        {track.return && <span className="retmark" title="A return track: it shows what the other tracks send to it (Mixer, or the Clip tab's Sends), through its insert">↩</span>}
        <input
          className="tname" aria-label="Track name" title={group ? 'Group track: its effects run on top of the tracks beneath it' : track.return ? 'Return track: its picture is the sends it receives (from tracks above or below it), through its insert' : 'Track name'} value={track.name}
          onChange={(e) => tryRun('track.set', { track: track.id, name: e.target.value }, `tname:${track.id}`)}
          onBlur={() => actions.endGesture()}
        />
        {/* Auto-select and the insert button sit by the name: the controls row is full, and spilling over the lane would catch clicks meant for it. */}
        {!track.return && (
          <button
            type="button" className={'tb asel' + (track.autoSelect ? ' on' : '')} aria-pressed={!!track.autoSelect} data-autoselect={track.id}
            title="Auto-select: ripple edits, inserts and the cut at the playhead (Ctrl+K) made on other tracks act on this track too, so it stays in sync with them. Off: edits elsewhere leave it alone"
            onClick={() => tryRun('track.set', { track: track.id, autoSelect: !track.autoSelect })}
          >
            ⇅
          </button>
        )}
        <button
          type="button" className={'tb fxb' + (track.chain?.some((f) => f.on) ? ' on' : '')} data-insert={track.id}
          title={`Track insert: effects every clip on this track passes through (${track.chain?.length ?? 0}). Click to edit it on the Clip tab`}
          onClick={() => store.setState({ trackId: track.id, trackSel: [track.id], clipId: null, selected: [], audioClipId: null, autoClipId: null, tab: 'clip' })}
        >
          fx{track.chain?.length ? track.chain.length : ''}
        </button>
        </div>
        <RowGrip id={track.id} />
        <div className="tctl">
          <button type="button" className={'tb' + (track.mute ? ' on' : '')} aria-pressed={track.mute} title="Mute" onClick={() => tryRun('track.set', { track: track.id, mute: !track.mute })}>M</button>
          <button type="button" className={'tb' + (track.solo ? ' on' : '')} aria-pressed={track.solo} title="Solo" onClick={() => tryRun('track.set', { track: track.id, solo: !track.solo })}>S</button>
          <select aria-label="Track blend" title="How this track blends onto the tracks below" value={track.blend} onChange={(e) => tryRun('track.set', { track: track.id, blend: e.target.value })}>
            {TRACK_BLENDS.map((b) => <option key={b}>{b}</option>)}
          </select>
          <input
            type="range" aria-label="Track opacity" title={`Track opacity (${Math.round(track.opacity * 100)}%)`} min={0} max={1} step={0.01} value={track.opacity}
            onChange={(e) => tryRun('track.set', { track: track.id, opacity: +e.target.value }, `topac:${track.id}`)}
            onPointerUp={() => actions.endGesture()}
          />
          <button type="button" className={'tb' + (track.locked ? ' on' : '')} aria-pressed={!!track.locked} title="Lock: no edits on this track (it still renders)" onClick={() => tryRun('track.set', { track: track.id, locked: !track.locked })}>{track.locked ? '🔒' : '🔓'}</button>
          {!group && (
            <button
              type="button" className={'tb frz' + (track.frozen ? ' on' : '') + (stale ? ' stale' : '')} aria-pressed={!!track.frozen} data-freeze={track.id} data-stale={stale || undefined}
              title={stale ? 'Frozen, but stale: something it depended on changed since (the comp, a generator, automation, or the tracks it mixes from below), so the video no longer matches. Click to refreeze (render it again); right-click to flatten the old video as it is' : track.frozen ? 'Frozen: a rendered video of this track plays instead of its clips, so it costs nothing while you work on the others. Click to unfreeze (an edit asks too). Right-click to flatten: the video becomes the track\'s one clip' : 'Freeze: render this track to a video and play that instead of its clips, to save time while you work on the others. Mute, solo, blend and opacity stay live'}
              onClick={() => void freezeTrack(track.id)}
              onContextMenu={(e) => { e.preventDefault(); flattenTrack(track.id); }}
            >
              ❄
            </button>
          )}
          <button type="button" className="tb" title="Move up" disabled={index === 0} onClick={() => tryRun('track.move', { track: track.id, delta: -1 })}>↑</button>
          <button type="button" className="tb" title="Move down" disabled={index === count - 1} onClick={() => tryRun('track.move', { track: track.id, delta: 1 })}>↓</button>
          <button type="button" className="tb" title="Delete track" disabled={count <= 1} onClick={() => tryRun('track.remove', { track: track.id })}>✕</button>
        </div>
      </div>
      <div
        className={'lane' + (over ? ' over' : '') + (track.locked ? ' locked' : '') + (track.frozen ? ' frozen' : '') + (track.return ? ' return' : '')} data-track={track.id} data-comp={compId} style={{ width: frames * zoom }}
        title={track.return ? 'A return track has no clips: it shows what is sent to it' : undefined}
        onPointerDown={(e) => {
          // Clicking empty lane: deselect, make this the current track and move the playhead.
          actions.selectClip(null);
          store.setState({ trackId: track.id });
          const r = e.currentTarget.getBoundingClientRect();
          seek((e.clientX - r.left) / store.getState().zoom);
        }}
        onDragOver={(e) => {
          e.preventDefault();
          e.dataTransfer.dropEffect = track.return ? 'none' : 'copy';
          setOver(!track.return);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          // Drop from the bin or your files: media clips at the pointer (snapped). Alt inserts instead of overwriting.
          e.preventDefault();
          e.stopPropagation();
          setOver(false);
          if (track.return) return setStatus(`${track.name} is a return track: it has no clips of its own, it shows what is sent to it.`, 'err');
          const r = e.currentTarget.getBoundingClientRect();
          const start = Math.max(0, snapFrame((e.clientX - r.left) / store.getState().zoom, null));
          const insert = e.altKey;
          const bin = e.dataTransfer.getData(BIN_MIME);
          if (bin) placeMedia([JSON.parse(bin)], track.id, start, insert);
          else if (e.dataTransfer.files.length) addBrowserFiles(e.dataTransfer.files, { to: 'track', track: track.id, start, insert });
        }}
      >
        {track.return && <span className="retlane">return · receives what the other tracks send to it</span>}
        {track.clips.map((c) => <ClipView key={c.id} clip={c} track={track} rowsRef={rowsRef} compId={compId} group={!!group} />)}
      </div>
    </div>
  );
}

function Ruler({ comp }: { comp: Comp }) {
  const zoom = useApp((s) => s.zoom);
  const tempo = useApp((s) => s.project.tempo);
  const markers = useApp((s) => s.project.markers);
  const loop = useApp((s) => s.loop);
  const unit = framesPerBeatPx(tempo.bpm, comp.fps, zoom) >= 14 ? 'beat' : 'bar';
  const lines = gridLines(tempo, comp.fps, 0, comp.frames, unit);
  const at = (el: HTMLElement, x: number) => (x - el.getBoundingClientRect().left) / store.getState().zoom;
  // Seconds along the bottom of the ruler, at a step that keeps labels at least 56 px apart.
  const pps = comp.fps * zoom, secStep = SEC_STEPS.find((s) => s * pps >= 56) ?? SEC_STEPS[SEC_STEPS.length - 1];
  const secs: number[] = [];
  for (let t = 0; t * comp.fps < comp.frames; t += secStep) secs.push(Math.round(t * 1000) / 1000);
  const secLabel = (t: number) => (t >= 60 ? `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, '0')}` : `${t}s`);
  return (
    <div className="trow ruler-row">
      <div className="thead" style={{ width: HEAD }}>
        <span className="aux">{unit === 'beat' ? 'beats' : 'bars'} · seconds</span>
      </div>
      <div
        className="ruler" role="slider" aria-label="Playhead" aria-valuemin={0} aria-valuemax={comp.frames - 1} tabIndex={0}
        style={{ width: comp.frames * zoom }}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          seek(at(e.currentTarget, e.clientX));
        }}
        onPointerMove={(e) => { if (e.buttons & 1) seek(at(e.currentTarget, e.clientX)); }}
      >
        {loop && <LoopRegion loop={loop} zoom={zoom} frames={comp.frames} />}
        {secs.map((t) => (
          <div key={`s${t}`} className="tick sec" style={{ left: Math.round(t * comp.fps) * zoom }}>
            <span>{secLabel(t)}</span>
          </div>
        ))}
        {lines.map((l) => {
          const bar = l.beat % tempo.beatsPerBar === 0;
          return (
            <div key={l.frame} className={'tick' + (bar ? ' bar' : '')} style={{ left: l.frame * zoom }}>
              {bar && <span>{barBeat(tempo, comp.fps, l.frame).split('.')[0]}</span>}
            </div>
          );
        })}
        {markers.filter((m) => m.length).map((m) => (
          // A section: a band along the ruler. Click loops and jumps to it, double-click renames, right-click removes.
          <div
            key={m.id} className="section" data-color={m.color} data-section={m.id} style={{ left: m.frame * zoom, width: Math.max(2, (m.length ?? 0) * zoom) }}
            title={`${m.name}: click to loop it, double-click to rename, right-click to remove`}
            onPointerDown={(e) => { e.stopPropagation(); store.setState({ loop: { in: m.frame, out: m.frame + (m.length ?? 1) } }); seek(m.frame); }}
            onDoubleClick={() => { const name = window.prompt('Section name', m.name); if (name !== null) tryRun('marker.set', { marker: m.id, name }); }}
            onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); tryRun('marker.remove', { marker: m.id }); }}
          >
            <span>{m.name}</span>
          </div>
        ))}
        {markers.filter((m) => !m.length).map((m) => (
          <div
            key={m.id} className="marker" style={{ left: m.frame * zoom }} title={`${m.name} (double-click to remove)`}
            onPointerDown={(e) => { e.stopPropagation(); seek(m.frame); }}
            onDoubleClick={() => tryRun('marker.remove', { marker: m.id })}
          >
            <span>{m.name}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

/**
 * The loop region on the ruler: drag either edge to set in/out, or the middle to move it. Edges snap like clips do.
 */
function LoopRegion({ loop, zoom, frames }: { loop: { in: number; out: number }; zoom: number; frames: number }) {
  const start = (e: React.PointerEvent, part: 'in' | 'out' | 'move') => {
    e.stopPropagation();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const x0 = e.clientX, l0 = { ...loop }, len = l0.out - l0.in;
    const move = (m: PointerEvent) => {
      const df = (m.clientX - x0) / store.getState().zoom;
      if (part === 'in') store.setState({ loop: { in: Math.max(0, Math.min(l0.out - 1, snapFrame(l0.in + df, null))), out: l0.out } });
      else if (part === 'out') store.setState({ loop: { in: l0.in, out: Math.min(frames, Math.max(l0.in + 1, snapFrame(l0.out + df, null))) } });
      else {
        const a = Math.max(0, Math.min(frames - len, snapFrame(l0.in + df, null)));
        store.setState({ loop: { in: a, out: a + len } });
      }
    };
    const up = () => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
  };
  return (
    <div className="loop" style={{ left: loop.in * zoom, width: (loop.out - loop.in) * zoom }} onPointerDown={(e) => start(e, 'move')} title="Drag to move the loop">
      <div className="lh in" aria-label="Loop start" onPointerDown={(e) => start(e, 'in')} title="Drag the loop start" />
      <div className="lh out" aria-label="Loop end" onPointerDown={(e) => start(e, 'out')} title="Drag the loop end" />
    </div>
  );
}

const framesPerBeatPx = (bpm: number, fps: number, zoom: number) => ((fps * 60) / bpm) * zoom;

/**
 * Split at the playhead (Ctrl+K): the selected clip, plus every clip under the playhead on an auto-selected track
 * (picture and sound), in one undo step. With nothing selected and no auto-select, the top clip.
 */
export function splitAtPlayhead() {
  const s = store.getState(), comp = currentComp(s), f = s.frame;
  const inside = (c: { start: number; length: number }) => f > c.start && f < c.start + c.length;
  // A selected automation or audio clip splits first.
  const au = s.autoClipId && comp.automation.flatMap((t) => t.clips).find((c) => c.id === s.autoClipId && inside(c));
  if (au) {
    const id = tryRun<string>('auto.splitClip', { clip: au.id, frame: f });
    if (id) store.setState({ autoClipId: id });
    return;
  }
  const a = s.audioClipId && comp.audio.flatMap((t) => t.clips).find((c) => c.id === s.audioClipId && inside(c));
  if (a) {
    const id = tryRun<string>('audio.splitClip', { clip: a.id, frame: f });
    if (id) store.setState({ audioClipId: id });
    return;
  }
  const selected = comp.tracks.flatMap((t) => t.clips).find((c) => c.id === s.clipId && inside(c));
  const pics = comp.tracks.filter((t) => t.autoSelect && !t.locked && !t.frozen).flatMap((t) => t.clips.filter(inside));
  const snds = comp.audio.filter((t) => t.autoSelect).flatMap((t) => t.clips.filter(inside));
  const ids = [...new Set([...(selected ? [selected.id] : []), ...pics.map((c) => c.id)])];
  if (!ids.length && !snds.length) {
    const top = comp.tracks.map((t) => t.clips.find(inside)).find(Boolean);
    if (!top) return setStatus('Put the playhead inside a clip to split it.', 'err');
    ids.push(top.id);
  }
  const key = `split:${f}:${Date.now()}`;
  let first: string | undefined;
  for (const id of ids) {
    // A linked partner may already have been split along with its picture or sound: skip what the playhead no longer cuts.
    const cur = currentComp(store.getState()).tracks.flatMap((t) => t.clips).find((c) => c.id === id);
    if (!cur || !inside(cur)) continue;
    const r = tryRun<string>('clip.split', { clip: id, frame: f }, key);
    first ??= r;
  }
  for (const c of snds) {
    const cur = currentComp(store.getState()).audio.flatMap((t) => t.clips).find((k) => k.id === c.id);
    if (cur && inside(cur)) tryRun('audio.splitClip', { clip: c.id, frame: f }, key);
  }
  actions.endGesture();
  if (first) actions.selectClip(first);
}

export function addMarker() {
  const s = store.getState();
  tryRun('marker.add', { frame: s.frame });
}

/** A section over the loop region (intro, verse, drop…), coloured in turn. */
export function addSection() {
  const s = store.getState();
  if (!s.loop) return setStatus('Set a loop first (In and Out, or drag on the ruler): the section covers it.', 'err');
  const n = s.project.markers.filter((m) => m.length).length;
  const palette = ['teal', 'purple', 'orange', 'green', 'pink', 'blue', 'yellow', 'violet'];
  tryRun('marker.add', { frame: s.loop.in, length: s.loop.out - s.loop.in, color: palette[n % palette.length] });
}

/** Keep the playhead in view while playing: when it leaves the lane, page the view along. */
function FollowToggle() {
  const follow = useApp((s) => s.follow);
  return (
    <button type="button" id="follow" className={'btn mini' + (follow ? ' on' : '')} aria-pressed={follow} title="Follow: keep the playhead in view while playing" onClick={() => store.setState({ follow: !follow })}>
      Follow
    </button>
  );
}

store.subscribe((s, prev) => {
  if (!s.playing || !s.follow || s.frame === prev.frame || !scroller) return;
  const el = scroller, x = HEAD + s.frame * s.zoom, left = el.scrollLeft + HEAD, right = el.scrollLeft + el.clientWidth;
  if (x < left || x > right - 16) el.scrollLeft = Math.max(0, s.frame * s.zoom - 40);
});

/** Delete the selected clips; with `ripple`, later clips on their tracks close up. One undo step. */
export function deleteSelectedClip(ripple = false) {
  if (deleteAutoClip()) return;
  const aid = store.getState().audioClipId;
  if (aid) {
    tryRun('audio.removeClip', { clip: aid });
    store.setState({ audioClipId: null });
    return;
  }
  const ids = store.getState().selected;
  if (!ids.length) return;
  const key = `del:${ids.join(',')}`;
  for (const clip of ids) tryRun(ripple ? 'clip.rippleDelete' : 'clip.remove', { clip }, key);
  actions.endGesture();
  actions.selectClip(null);
}

/** Combine the selected clips (or the one selected clip) into a mosh clip. */
export function combineSelected() {
  const ids = store.getState().selected;
  if (!ids.length) return setStatus('Select clips to combine (Ctrl/Cmd-click to select several).', 'err');
  const id = tryRun<string>('clip.combine', { clips: ids });
  if (id) actions.selectClip(id);
}

export function breakApartSelected() {
  const id = store.getState().clipId;
  if (!id) return;
  const ids = tryRun<string[]>('clip.breakApart', { clip: id });
  if (ids?.length) store.setState({ selected: ids, clipId: ids[0] });
}

export function duplicateSelected() {
  const id = store.getState().clipId;
  if (!id) return;
  const copy = tryRun<string>('clip.duplicate', { clip: id });
  if (copy) actions.selectClip(copy);
}

export function copySelected() {
  const s = store.getState(), id = s.clipId;
  const clip = id && currentComp(s).tracks.flatMap((t) => t.clips).find((c) => c.id === id);
  if (!clip) return false;
  store.setState({ clipboard: structuredClone(clip) });
  setStatus('Copied clip');
  return true;
}

/** Paste the copied clip at the playhead on the current track (or the top track). */
export function pasteClip() {
  const s = store.getState(), comp = currentComp(s);
  if (!s.clipboard) return false;
  const track = (s.trackId && comp.tracks.find((t) => t.id === s.trackId)?.id) ?? comp.tracks[0].id;
  const id = tryRun<string>('clip.paste', { track, start: s.frame, clip: s.clipboard });
  if (id) actions.selectClip(id);
  return true;
}

/** Close the gap under the playhead on the current track. */
export function closeGap() {
  const s = store.getState(), comp = currentComp(s);
  const track = (s.trackId && comp.tracks.find((t) => t.id === s.trackId)?.id) ?? comp.tracks[0].id;
  tryRun('gap.close', { track, frame: s.frame });
}

/** A mosh clip over the tracks below: an adjustment layer that moshes. Placed on a new track above the current one. */
export function addMoshClip() {
  const s = store.getState(), comp = currentComp(s), key = `mosh:${Date.now()}`;
  const idx = Math.max(0, comp.tracks.findIndex((t) => t.id === s.trackId));
  const track = actions.run<string>('track.add', { comp: comp.id, index: idx, name: 'Mosh' }, key);
  const start = s.loop ? s.loop.in : s.frame;
  const length = s.loop ? s.loop.out - s.loop.in : Math.max(1, comp.frames - start);
  const id = actions.run<string>('clip.add', { track, start, length, sources: [{ below: true }], recipe: 'Classic mosh' }, key);
  actions.endGesture();
  store.setState({ trackId: track });
  actions.selectClip(id);
}

/** Add a track above the current one (or on top). */
export function addTrack() {
  const s = store.getState(), comp = currentComp(s);
  const idx = Math.max(0, comp.tracks.findIndex((t) => t.id === s.trackId));
  const id = tryRun<string>('track.add', { comp: comp.id, index: idx });
  if (id) store.setState({ trackId: id });
}

function TempoControls() {
  const tempo = useApp((s) => s.project.tempo);
  const [taps, setTaps] = useState<number[]>([]);
  return (
    <div className="ctl">
      <label htmlFor="bpm">bpm</label>
      <input
        id="bpm" type="number" title="Tempo in beats per minute, for the beat grid and snapping" min={20} max={400} step={0.1} key={`b${tempo.bpm}`} defaultValue={tempo.bpm}
        onBlur={(e) => { const v = +e.target.value; if (v >= 20 && v <= 400 && v !== tempo.bpm) tryRun('tempo.set', { bpm: v }); }}
        onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }}
      />
      <button
        type="button" className="btn mini" title="Tap the beat"
        onClick={() => {
          const now = performance.now(), t = [...taps.filter((x) => now - x < 3000), now];
          setTaps(t);
          const bpm = tapTempo(t);
          if (bpm) tryRun('tempo.set', { bpm: Math.min(400, Math.max(20, bpm)) }, 'tap');
        }}
      >
        Tap
      </button>
      <button type="button" className="btn mini" title="Set BPM and offset from the selected audio clip (or the first one); right-click audio for its key too" onClick={() => detectTempo()}>
        Detect
      </button>
      <label htmlFor="offset">offset</label>
      <input
        id="offset" type="number" title="Seconds from the start to the first downbeat" min={0} step={0.01} key={`o${tempo.offset}`} defaultValue={tempo.offset}
        onBlur={(e) => { const v = +e.target.value; if (v >= 0 && v !== tempo.offset) tryRun('tempo.set', { offset: v }); }}
        onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }}
      />
      <select aria-label="Beats per bar" title="Time signature: beats per bar" value={tempo.beatsPerBar} onChange={(e) => tryRun('tempo.set', { beatsPerBar: +e.target.value })}>
        {[2, 3, 4, 5, 6, 7, 8].map((b) => <option key={b} value={b}>{b}/4</option>)}
      </select>
    </div>
  );
}

function CompBar() {
  const comps = useApp((s) => s.project.comps);
  const comp = useApp(currentComp);
  const snapMode = useApp((s) => s.snap);
  const zoom = useApp((s) => s.zoom);
  const rowH = useApp((s) => s.rowH);
  const tool = useApp((s) => s.tool);
  return (
    <div className="tlbar">
      <div className="ctl">
        <label htmlFor="comp">comp</label>
        <select id="comp" title="The comp you're viewing and editing" value={comp.id} onChange={(e) => actions.selectComp(e.target.value)}>
          {comps.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
        </select>
        <button type="button" className="btn mini" title="New empty comp (use it as a source in other comps)" onClick={() => { const id = tryRun<string>('comp.add', {}); if (id) actions.selectComp(id); }}>New</button>
        <button type="button" className="btn mini" title="Copy this comp, tracks and all" onClick={() => { const id = tryRun<string>('comp.duplicate', { comp: comp.id }); if (id) actions.selectComp(id); }}>Duplicate</button>
      </div>
      <div className="ctl">
        <label htmlFor="fps">fps</label>
        <select id="fps" title="Comp frame rate" value={comp.fps} onChange={(e) => tryRun('comp.set', { comp: comp.id, fps: +e.target.value })}>
          {[12, 15, 24, 25, 30, 48, 50, 60].map((f) => <option key={f}>{f}</option>)}
          {![12, 15, 24, 25, 30, 48, 50, 60].includes(comp.fps) && <option value={comp.fps}>{comp.fps.toFixed(3)}</option>}
        </select>
        <label htmlFor="frames">length</label>
        <input
          id="frames" type="number" title="Comp length in frames (1 is a still)" min={1} max={100000} key={comp.frames} defaultValue={comp.frames}
          onBlur={(e) => { const v = Math.max(1, Math.min(100000, Math.floor(+e.target.value) || 1)); if (v !== comp.frames) tryRun('comp.set', { comp: comp.id, frames: v }); }}
          onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }}
        />
        <span className="aux">f</span>
        <input
          id="seconds" type="number" title="Comp length in seconds (rounded to whole frames)" min={0} max={100000} step={0.1} key={`${comp.frames}/${comp.fps}`} defaultValue={+(comp.frames / comp.fps).toFixed(2)}
          onBlur={(e) => { const v = Math.max(1, Math.min(100000, Math.round((+e.target.value || 0) * comp.fps) || 1)); if (v !== comp.frames) tryRun('comp.set', { comp: comp.id, frames: v }); else e.target.value = String(+(comp.frames / comp.fps).toFixed(2)); }}
          onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }}
        />
        <span className="aux">s</span>
      </div>
      <TempoControls />
      <div className="ctl tools" role="radiogroup" aria-label="Timeline tool">
        {(
          [
            ['select', '↖', 'Selection (A): drag clips to move, edges to trim, Alt-drag to slip'],
            ['trim', '⇹', 'Trim (T): edges ripple-trim (Alt rolls the edit point), top half slips, bottom half slides'],
            ['blade', '✂', 'Blade (B): click a clip to cut it'],
            ['draw', '✎', 'Pencil (P): drag across a curve clip to draw steps the size of the grid (snap beats: 16ths, bars: beats, otherwise frames); Shift draws frame by frame'],
          ] as const
        ).map(([t, icon, tip]) => (
          <button key={t} type="button" role="radio" aria-checked={tool === t} className={'btn mini tool' + (tool === t ? ' on' : '')} title={tip} onClick={() => store.setState({ tool: t })}>
            {icon}
          </button>
        ))}
      </div>
      <div className="ctl">
        <label htmlFor="snap">snap</label>
        <select id="snap" title="What clip edges, the loop and drops snap to (N cycles)" value={snapMode} onChange={(e) => store.setState({ snap: e.target.value as SnapMode })}>
          {(['off', 'frames', 'beats', 'bars'] as const).map((m) => <option key={m}>{m}</option>)}
        </select>
        <button type="button" className="btn mini" title="Split at playhead (Ctrl/Cmd+K)" onClick={splitAtPlayhead}>Split</button>
        <button type="button" className="btn mini" title="Marker at playhead (M)" onClick={addMarker}>Marker</button>
        <button type="button" className="btn mini" id="section" title="A section over the loop region (set In and Out first): a named, coloured band on the ruler you can click to loop" onClick={addSection}>Section</button>
        <FollowToggle />
        <button type="button" className="btn mini" title="New track above the current one" onClick={addTrack}>+ Track</button>
        <button type="button" className="btn mini" title="New audio track (for a song, stems, or a video's sound)" onClick={addAudioTrack}>+ Audio</button>
        <button type="button" className="btn mini" title="A mosh clip over the tracks below (at the loop, or from the playhead)" onClick={addMoshClip}>+ Mosh</button>
        <MixerToggle />
        <button type="button" className="btn mini" title="Combine selected clips into a mosh clip (Ctrl/Cmd+G)" onClick={combineSelected}>Combine</button>
        <GroupButtons />
        <LanesToggle />
        <ViewToggles />
        <button type="button" className="btn mini" title="Close the gap at the playhead" onClick={closeGap}>Close gap</button>
        <select aria-label="Track height" title="Track height" value={rowH} onChange={(e) => store.setState({ rowH: +e.target.value })}>
          <option value={32}>small</option>
          <option value={44}>medium</option>
          <option value={72}>large</option>
        </select>
        <input
          type="range" aria-label="Zoom" title="Zoom (Ctrl+scroll over the timeline)" min={-6} max={5} step={0.05} value={Math.log2(zoom)}
          onChange={(e) => setZoom(2 ** +e.target.value)}
        />
        <button type="button" className="btn mini" title="Fit the comp in view" onClick={fitZoom}>Fit</button>
      </div>
    </div>
  );
}

const MIN_ZOOM = 2 ** -6, MAX_ZOOM = 32;
let scroller: HTMLDivElement | null = null;

/** Set the zoom (pixels per frame), keeping the frame under `anchorX` (px from the lane start in view) in place. */
function setZoom(z: number, anchorX?: number) {
  const old = store.getState().zoom, zoom = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));
  const el = scroller;
  const ax = anchorX ?? (el ? el.clientWidth - HEAD : 0) / 2;
  const frameAt = el ? (el.scrollLeft + ax) / old : 0;
  store.setState({ zoom });
  if (el) requestAnimationFrame(() => { el.scrollLeft = Math.max(0, frameAt * zoom - ax); });
}

/** Ctrl/Cmd+scroll zooms around the pointer (and must not zoom the whole page, so it can't be passive). */
function onWheel(e: WheelEvent) {
  if (!(e.ctrlKey || e.metaKey)) return;
  e.preventDefault();
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  setZoom(store.getState().zoom * Math.pow(1.0015, -e.deltaY), e.clientX - r.left - HEAD);
}

/** Zoom so the whole comp fits the visible lane width. */
export function fitZoom() {
  const el = scroller, comp = currentComp(store.getState());
  if (!el) return;
  setZoom((el.clientWidth - HEAD - 48) / Math.max(1, comp.frames));
  requestAnimationFrame(() => { el.scrollLeft = 0; });
}

/** Select a track header: plain click picks it alone, Shift extends from the current one, Ctrl/Cmd toggles it. */
function selectTrack(id: string, extend: boolean, toggle: boolean) {
  const s = store.getState(), tracks = visibleTracks(s).map((r) => r.track.id);
  let sel: string[];
  if (toggle) sel = s.trackSel.includes(id) ? s.trackSel.filter((x) => x !== id) : [...s.trackSel, id];
  else if (extend && s.trackSel.length) {
    const a = tracks.indexOf(s.trackSel[0]), b = tracks.indexOf(id);
    sel = tracks.slice(Math.min(a, b), Math.max(a, b) + 1);
    if (a > b) sel.reverse();
  } else sel = [id];
  store.setState({ trackSel: sel, trackId: id, selected: [], clipId: null, audioClipId: null, autoClipId: null });
}

/** Group the selected tracks into a comp behind one clip (Ctrl/Cmd+G with tracks selected). */
export function groupSelectedTracks() {
  const s = store.getState();
  if (!s.trackSel.length) return false;
  // Tracks of one comp (the first selected track's): grouping inside a group makes a group in it.
  const comp = locateTrack(s.project, s.trackSel[0]).comp;
  const tracks = comp.tracks.map((t) => t.id).filter((id) => s.trackSel.includes(id));
  if (!tracks.length) return false;
  const clip = tryRun<string>('track.group', { comp: comp.id, tracks });
  if (clip) {
    store.setState({ trackSel: [], trackId: null, clipId: clip, selected: [clip], tab: 'clip' });
    setStatus(`Grouped ${tracks.length} track${tracks.length === 1 ? '' : 's'}: effects on the group run on top of them; ▾ on the group folds them away`);
  }
  return true;
}

/** Open a group clip's comp (double-click), remembering where to come back to. */
export function openGroup(clipId: string) {
  const s = store.getState(), g = groupOf(s.project, clipId);
  if (!g) return;
  store.setState({ compStack: [...s.compStack, { comp: s.compId, frame: s.frame, loop: s.loop }] });
  actions.selectComp(g.inner);
  store.setState({ frame: Math.max(0, Math.min(s.frame - g.clip.start + (('in' in g.clip.sources[0] && g.clip.sources[0].in) || 0), currentComp(store.getState()).frames - 1)) });
}

/**
 * A picture track's automation lanes (Ableton's "show automation"): under the track, one row per automation
 * track that drives it, showing only those clips, plus a thin bar to fold them or automate another setting.
 */
function TrackLanes({ track, comp, rowsRef }: { track: Track; comp: Comp; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const lanes = useApp((s) => s.autoLanes);
  const folded = useApp((s) => !!s.autoFold[track.id]);
  // Automation tracks with clips driving this track (a string, so the selector is stable).
  const owned = useApp((s) => {
    const c = s.project.comps.find((x) => x.id === comp.id);
    if (!c || !s.autoLanes) return '';
    return c.automation.map((t) => `${t.id}:${t.clips.filter((k) => targetTrack(c, k.target) === track.id).map((k) => k.id).join(',')}`).filter((l) => !l.endsWith(':')).join('|');
  });
  const choices = useApp((s) => {
    const c = s.project.comps.find((x) => x.id === comp.id);
    return c ? trackTargets(c, track.id).map((t) => `${t.label}\u0000${JSON.stringify(t.target)}`).join('\n') : '';
  });
  // LFO animators on this track's settings: modulation rows under the curves (a string, so the selector is stable).
  const mods = useApp((s) => {
    const c = s.project.comps.find((x) => x.id === comp.id);
    return c && s.autoLanes ? compAnimators(c, s.project.media).filter((a) => targetTrack(c, a.target) === track.id).map((a) => JSON.stringify(a)).join('|') : '';
  });
  if (!lanes || (!owned && !mods)) return null;
  const live = comp.automation;
  const rowsOf = owned ? owned.split('|').map((l) => {
    const [id, ids] = l.split(':'), t = live.find((x) => x.id === id)!;
    const set = new Set(ids.split(','));
    return { track: t, clips: t.clips.filter((k) => set.has(k.id)) };
  }) : [];
  const animators: Animator[] = mods ? mods.split('|').map((j) => JSON.parse(j)) : [];
  return (
    <div className="lanes" data-lanes={track.id}>
      <div className="trow lanebar">
        <div className="thead" style={{ width: HEAD }}>
          <button type="button" className="tb fold" title={folded ? 'Show this track’s automation' : 'Hide this track’s automation (it still applies)'} onClick={() => store.setState((s) => ({ autoFold: { ...s.autoFold, [track.id]: !folded } }))}>
            {folded ? '▸' : '▾'}
          </button>
          <span className="aux">automation · {rowsOf.length + animators.length}</span>
          <select
            aria-label="Automate a setting" title="Add a curve for one of this track’s settings" value=""
            onChange={(e) => {
              const found = choices.split('\n').find((l) => l.startsWith(e.target.value + '\u0000'));
              if (found) automate(JSON.parse(found.split('\u0000')[1]), 'curve');
            }}
          >
            <option value="">+ setting…</option>
            {choices.split('\n').filter(Boolean).map((l) => { const label = l.split('\u0000')[0]; return <option key={label} value={label}>{label}</option>; })}
          </select>
        </div>
        <div className="lane lanebar-lane" />
      </div>
      {!folded && rowsOf.map((r) => <AutoRow key={r.track.id} track={r.track} head={HEAD} rowsRef={rowsRef} lane clips={r.clips} />)}
      {!folded && animators.map((a) => <ModRow key={JSON.stringify(a.target)} animator={a} comp={comp} head={HEAD} />)}
    </div>
  );
}

/**
 * The overview strip (Ableton's arrangement overview): the whole comp as clip blocks, with the window the
 * timeline currently shows. Drag the window to scroll; click elsewhere to centre it there.
 */
function Overview({ comp }: { comp: Comp }) {
  const zoom = useApp((s) => s.zoom);
  const [win, setWin] = useState({ left: 0, width: 0 });
  const laneRef = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x0: number; left0: number } | null>(null);
  // Follow the scroller: its scroll position and width give the window.
  useEffect(() => {
    const el = scroller;
    if (!el) return;
    const read = () => setWin({ left: el.scrollLeft, width: Math.max(0, el.clientWidth - HEAD) });
    read();
    el.addEventListener('scroll', read);
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => { el.removeEventListener('scroll', read); ro.disconnect(); };
  }, [zoom]);
  const total = Math.max(1, comp.frames * zoom);
  const pct = (px: number) => `${(100 * px) / total}%`;
  const clips = comp.tracks.flatMap((t, i) => t.clips.map((c) => ({ id: c.id, start: c.start, length: c.length, mosh: c.kind === 'mosh', row: i })));
  const rows = Math.max(1, comp.tracks.length);
  const toScroll = (clientX: number, centre: boolean) => {
    const el = scroller, lane = laneRef.current;
    if (!el || !lane) return;
    const r = lane.getBoundingClientRect(), f = ((clientX - r.left) / r.width) * total;
    el.scrollLeft = Math.max(0, f - (centre ? win.width / 2 : 0));
  };
  return (
    <div className="overview" data-overview>
      <div className="ovhead" style={{ width: HEAD }}>overview</div>
      <div
        className="ovlane" ref={laneRef} title="The whole comp: drag the window to scroll, click to jump there"
        onPointerDown={(e) => {
          const target = e.target as HTMLElement;
          if (target.classList.contains('ovwin')) {
            drag.current = { x0: e.clientX, left0: scroller?.scrollLeft ?? 0 };
            target.setPointerCapture(e.pointerId);
          } else toScroll(e.clientX, true);
        }}
        onPointerMove={(e) => {
          const d = drag.current, lane = laneRef.current;
          if (!d || !lane || !scroller) return;
          scroller.scrollLeft = Math.max(0, d.left0 + ((e.clientX - d.x0) / lane.getBoundingClientRect().width) * total);
        }}
        onPointerUp={() => { drag.current = null; }}
      >
        {clips.map((c) => (
          <div key={c.id} className={'ovclip' + (c.mosh ? ' mosh' : '')} style={{ left: pct(c.start * zoom), width: pct(Math.max(1, c.length * zoom)), top: 2 + (c.row * 10) / rows, height: Math.max(2, 10 / rows) }} />
        ))}
        <div className="ovwin" style={{ left: pct(win.left), width: pct(Math.min(total - win.left, win.width)) }} />
      </div>
    </div>
  );
}

/** View options: filmstrips on video clips and waveforms on audio clips (off is lighter on a long timeline). */
function ViewToggles() {
  const strips = useApp((s) => s.showStrips), waves = useApp((s) => s.showWaves);
  return (
    <>
      <button type="button" id="showStrips" className={'btn mini icon' + (strips ? ' on' : '')} aria-pressed={strips} aria-label="Filmstrips" title="Filmstrips: draw video clips as a strip of their frames (off is lighter on a long timeline)" onClick={() => store.setState({ showStrips: !strips })}>🎞</button>
      <button type="button" id="showWaves" className={'btn mini icon' + (waves ? ' on' : '')} aria-pressed={waves} aria-label="Waveforms" title="Waveforms: draw audio clips as their waveform (off is lighter on a long timeline)" onClick={() => store.setState({ showWaves: !waves })}>〰</button>
    </>
  );
}

/** The mixer view: every track as a channel strip with blend, opacity, sends, mute and solo. */
function MixerToggle() {
  const on = useApp((s) => s.mixer);
  return (
    <button type="button" id="mixer" className={'btn mini' + (on ? ' on' : '')} aria-pressed={on} title="Mixer: every track as a channel strip (blend, opacity, sends to the returns, mute, solo), above the timeline; + Return there adds a return track" onClick={() => store.setState({ mixer: !on })}>
      Mixer
    </button>
  );
}

/** Automation as lanes under the tracks they drive (Ableton), or as rows of their own at the bottom. */
function LanesToggle() {
  const lanes = useApp((s) => s.autoLanes);
  const any = useApp((s) => currentComp(s).automation.some((t) => t.clips.length > 0));
  if (!any) return null;
  return (
    <button type="button" id="autoLanes" className={'btn mini' + (lanes ? ' on' : '')} aria-pressed={lanes} title={lanes ? 'Automation shows under the tracks it drives; click for separate rows at the bottom' : 'Automation shows as rows at the bottom; click to show it under the tracks it drives'} onClick={() => store.setState({ autoLanes: !lanes })}>
      {lanes ? 'Lanes' : 'Auto rows'}
    </button>
  );
}

function GroupButtons() {
  const picked = useApp((s) => s.trackSel.length);
  const inside = useApp((s) => s.compStack.length > 0);
  const compName = useApp((s) => { const back = s.compStack.at(-1); return s.project.comps.find((c) => c.id === back?.comp)?.name ?? ''; });
  return (
    <>
      {picked > 0 && (
        <button type="button" className="btn mini" title="Group the selected tracks into one clip you can put effects on (Ctrl/Cmd+G)" onClick={groupSelectedTracks}>
          Group {picked}
        </button>
      )}
      {inside && (
        <button
          type="button" className="btn mini" title={`Back to ${compName}`}
          onClick={() => {
            const st = store.getState(), back = st.compStack.at(-1);
            store.setState({ compStack: st.compStack.slice(0, -1) });
            if (back) {
              actions.selectComp(back.comp);
              store.setState({ frame: back.frame, loop: back.loop });
            }
          }}
        >
          ↑ {compName}
        </button>
      )}
    </>
  );
}

export function Timeline() {
  const panelH = useApp((s) => s.panelH);
  const comp = useApp(currentComp);
  const frame = useApp((s) => s.frame);
  const zoom = useApp((s) => s.zoom);
  const rowsRef = useRef<HTMLDivElement>(null);
  // Visible rows: the comp's tracks and their open groups' tracks (computed here: a selector must not return a fresh array).
  const rows = visibleTracks(useApp((st) => st));
  return (
    <div className="timeline">
      <CompBar />
      <div
        className="tlscroll"
        style={{ height: panelH }}
        ref={(el) => {
          rowsRef.current = el;
          if (el && el !== scroller) el.addEventListener('wheel', onWheel, { passive: false });
          scroller = el;
        }}
      >
        <Overview comp={comp} />
        <div className="tlinner" style={{ width: HEAD + comp.frames * zoom + 40 }}>
          <Ruler comp={comp} />
          {rows.map(({ track: t, comp: c, depth, group }) => (
            <Fragment key={t.id}>
              <TrackRow track={t} index={c.tracks.indexOf(t)} count={c.tracks.length} rowsRef={rowsRef} depth={depth} compId={c.id} group={group} />
              <TrackLanes track={t} comp={c} rowsRef={rowsRef} />
            </Fragment>
          ))}
          <AutoTracks head={HEAD} rowsRef={rowsRef} />
          <AudioTracks head={HEAD} rowsRef={rowsRef} />
          <div className="playhead" style={{ left: HEAD + (frame + 0.5) * zoom }} />
        </div>
      </div>
    </div>
  );
}
