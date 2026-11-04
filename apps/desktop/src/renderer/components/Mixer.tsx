// The mixer view (Ableton's session mixer, FL's mixer): every picture track of the comp as a channel strip, left to
// right in stack order (top track first): name, blend, opacity fader, sends to the return tracks, mute, solo, the
// insert's effect count and freeze. Everything here edits the same track settings the headers do.
import { TRACK_BLENDS, type Track } from '@moshpit/engine';
import { freezeStale } from '@moshpit/project';
import { tryRun } from '../controller';
import { flattenTrack, freezeTrack } from '../exporter';
import { actions, currentComp, store, useApp } from '../store';

function Strip({ track, returns }: { track: Track; returns: Track[] }) {
  const current = useApp((s) => s.trackId === track.id);
  const stale = useApp((s) => !!track.frozen && freezeStale(s.project, track.id));
  const set = (o: Record<string, unknown>, gesture?: string) => tryRun('track.set', { track: track.id, ...o }, gesture);
  return (
    <div className={'strip' + (track.return ? ' return' : '') + (current ? ' current' : '') + (track.mute ? ' muted' : '')} data-strip={track.id}>
      <button
        type="button" className="sname" title={track.return ? 'A return track: shows what the other tracks send to it. Click to edit its insert on the Clip tab' : 'Click to select the track and edit its insert on the Clip tab'}
        onClick={() => store.setState({ trackId: track.id, trackSel: [track.id], clipId: null, selected: [], audioClipId: null, autoClipId: null, tab: 'clip' })}
      >
        {track.return ? '↩ ' : ''}{track.name}
      </button>
      <button
        type="button" className={'tb fxb' + (track.chain?.some((f) => f.on) ? ' on' : '')} title={`Track insert: ${track.chain?.length ?? 0} effects. Click to edit it on the Clip tab`}
        onClick={() => store.setState({ trackId: track.id, trackSel: [track.id], clipId: null, selected: [], audioClipId: null, autoClipId: null, tab: 'clip' })}
      >
        fx{track.chain?.length ? track.chain.length : ''}
      </button>
      <select aria-label="Blend" title="How this track blends onto the tracks below" value={track.blend} onChange={(e) => set({ blend: e.target.value })}>
        {TRACK_BLENDS.map((b) => <option key={b}>{b}</option>)}
      </select>
      <div className="sends">
        {returns.filter((r) => r.id !== track.id).map((r) => {
          const level = track.sends?.[r.id] ?? 0;
          return (
            <label
              key={r.id} className="send" title={`Send to ${r.name}: how much of this track's picture (after its insert) the return shows (${Math.round(level * 100)}%). A return above this track hears it; one below hears it too unless this track mixes from the tracks below. Right-click to automate it`}
              onContextMenu={(e) => { e.preventDefault(); store.setState({ menu: { x: e.clientX, y: e.clientY, target: { track: track.id, prop: 'send', to: r.id } } }); }}
            >
              <span>{r.name.replace(/^Return /, '')}</span>
              <input
                type="range" id={`send-${track.id}-${r.id}`} min={0} max={1} step={0.01} value={level}
                onChange={(e) => tryRun('track.send', { track: track.id, to: r.id, level: +e.target.value }, `send:${track.id}:${r.id}`)}
                onPointerUp={() => actions.endGesture()} onDoubleClick={() => tryRun('track.send', { track: track.id, to: r.id, level: 0 })}
              />
            </label>
          );
        })}
      </div>
      <input
        type="range" className="fader" aria-label="Opacity" title={`Opacity (${Math.round(track.opacity * 100)}%)`} min={0} max={1} step={0.01} value={track.opacity}
        onChange={(e) => set({ opacity: +e.target.value }, `topac:${track.id}`)} onPointerUp={() => actions.endGesture()}
      />
      <div className="tctl">
        <button type="button" className={'tb' + (track.mute ? ' on' : '')} aria-pressed={track.mute} title="Mute" onClick={() => set({ mute: !track.mute })}>M</button>
        <button type="button" className={'tb' + (track.solo ? ' on' : '')} aria-pressed={track.solo} title="Solo" onClick={() => set({ solo: !track.solo })}>S</button>
        <button type="button" className={'tb frz' + (track.frozen ? ' on' : '') + (stale ? ' stale' : '')} aria-pressed={!!track.frozen} title={stale ? 'Frozen, but stale: what it depended on changed. Click to refreeze' : track.frozen ? 'Frozen: click to unfreeze, right-click to flatten (the video becomes the track\'s one clip)' : 'Freeze: render this track to a video and play that instead of its clips'} onClick={() => void freezeTrack(track.id)} onContextMenu={(e) => { e.preventDefault(); flattenTrack(track.id); }}>❄</button>
      </div>
    </div>
  );
}

/** The mixer: strips for the comp's picture tracks (the "Mixer" button on the timeline bar shows it). */
export function Mixer() {
  const comp = useApp(currentComp);
  const returns = comp.tracks.filter((t) => t.return);
  return (
    <div className="mixer" role="region" aria-label="Mixer">
      {comp.tracks.map((t) => <Strip key={t.id} track={t} returns={returns} />)}
      <button
        type="button" id="addReturn" className="btn mini addret" title="A return track on top of the comp: send tracks to it with the send sliders, and put effects on its insert (a shared effect for several tracks, like a reverb send)"
        onClick={() => { const id = tryRun<string>('track.addReturn', { comp: comp.id }); if (id) store.setState({ trackId: id, trackSel: [id] }); }}
      >
        + Return
      </button>
    </div>
  );
}
