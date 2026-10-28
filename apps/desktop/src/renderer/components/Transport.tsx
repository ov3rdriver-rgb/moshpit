import { barBeat } from '@moshpit/project';
import { resampleRange } from '../exporter';
import { pause, play, seek, setLoop, step, timecode } from '../player';
import { currentComp, store, useApp } from '../store';

/** Preview sizes: the long side in pixels (0: the comp's full size), named by their 16:9 height. */
const PREVIEWS: [number, string][] = [[0, 'full'], [1920, '1080p'], [1280, '720p'], [960, '540p'], [640, '360p']];

export function Transport() {
  const comp = useApp(currentComp);
  const tempo = useApp((s) => s.project.tempo);
  const frame = useApp((s) => s.frame);
  const playing = useApp((s) => s.playing);
  const dropped = useApp((s) => s.dropped);
  const preview = useApp((s) => s.preview);
  const loop = useApp((s) => s.loop);
  const making = useApp((s) => s.project.media.some((m) => m.video && (s.proxyProgress[m.hash] ?? 0) < 1));
  return (
    <div className="transport">
      <div className="ctl">
        <button type="button" className="btn" id="play" onClick={() => (playing ? pause() : play())} title={comp.frames <= 1 ? 'Play (Space): this comp is a single frame, so Play makes it 4 seconds long first, to show animators and feedback' : 'Play / pause (Space). J, K, L shuttle: backwards, stop, forwards (press again for faster)'}>{playing ? 'Pause' : 'Play'}</button>
        <button type="button" className="btn mini" aria-label="Previous frame" title="Previous frame (←, Shift for 10)" onClick={() => step(-1)}>◀</button>
        <button type="button" className="btn mini" aria-label="Next frame" title="Next frame (→, Shift for 10)" onClick={() => step(1)}>▶</button>
        <span className="tc" id="timecode">
          {timecode(frame, comp.fps)} <small>/ {timecode(comp.frames - 1, comp.fps)} · {frame + 1}/{comp.frames} · bar {barBeat(tempo, comp.fps, frame)}</small>
        </span>
      </div>
      <div className="ctl">
        <button type="button" className="btn mini" onClick={() => setLoop('in')} title="Loop start at playhead (I)">In</button>
        <button type="button" className="btn mini" onClick={() => setLoop('out')} title="Loop end at playhead (O)">Out</button>
        {loop && <button type="button" className="btn mini" title="Remove the loop region (play and export the whole comp)" onClick={() => setLoop('clear')}>Clear loop</button>}
        <button type="button" className="btn mini" id="resampleRange" onClick={resampleRange} title="Render the loop (or comp) into a new video source">Resample range</button>
        <label htmlFor="proxy">preview</label>
        <select id="preview" title="Preview size while playing and scrubbing (the export size is separate): smaller is faster" value={preview} onChange={(e) => { store.setState({ preview: +e.target.value }); seek(store.getState().frame); }}>
          {PREVIEWS.map(([px, name]) => <option key={px} value={px}>{name}</option>)}
        </select>
        {making && <span className="tag">making proxy…</span>}
        {dropped > 0 && <span className="drops" id="dropped">{dropped} dropped</span>}
      </div>
    </div>
  );
}
