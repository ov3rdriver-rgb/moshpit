import { useRef } from 'react';
import { pause, play, seek, setLoop, step, timecode } from '../player';
import { actions, store, useApp } from '../store';

const PROXIES = [1, 2, 4];

/** Comp length when there's no video: a still is one frame; anything longer animates its seed modes. */
function CompTiming() {
  const timing = useApp((s) => s.doc.timing);
  return (
    <div className="ctl">
      <label htmlFor="fps">fps</label>
      <select id="fps" value={timing.fps} onChange={(e) => actions.setTiming({ fps: +e.target.value })}>
        {[12, 15, 24, 25, 30, 48, 50, 60].map((f) => <option key={f}>{f}</option>)}
        {![12, 15, 24, 25, 30, 48, 50, 60].includes(timing.fps) && <option value={timing.fps}>{timing.fps.toFixed(3)}</option>}
      </select>
      <label htmlFor="frames">frames</label>
      <input
        id="frames" type="number" min={1} max={100000} key={timing.frames} defaultValue={timing.frames}
        onBlur={(e) => {
          const v = Math.max(1, Math.min(100000, Math.floor(+e.target.value) || 1));
          if (v !== timing.frames) actions.setTiming({ frames: v });
        }}
        onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }}
      />
    </div>
  );
}

function Scrubber() {
  const frames = useApp((s) => s.doc.timing.frames);
  const frame = useApp((s) => s.frame);
  const loop = useApp((s) => s.loop);
  const video = useApp((s) => s.doc.sources.find((x) => x.video));
  const strip = useApp((s) => (video ? s.strips[video.hash] : undefined));
  const ref = useRef<HTMLDivElement>(null);
  const at = (clientX: number) => {
    const r = ref.current!.getBoundingClientRect();
    return Math.floor(((clientX - r.left) / r.width) * frames);
  };
  const pct = (f: number) => `${(f / frames) * 100}%`;
  return (
    <div
      className="scrub" ref={ref} role="slider" aria-label="Playhead" aria-valuemin={0} aria-valuemax={frames - 1} aria-valuenow={frame} tabIndex={0}
      style={strip ? { backgroundImage: `url(${strip})` } : undefined}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        seek(at(e.clientX));
      }}
      onPointerMove={(e) => { if (e.buttons & 1) seek(at(e.clientX)); }}
    >
      {loop && <div className="loop" style={{ left: pct(loop.in), width: pct(loop.out - loop.in) }} />}
      <div className="head" style={{ left: pct(frame + 0.5) }} />
    </div>
  );
}

export function Transport() {
  const frames = useApp((s) => s.doc.timing.frames);
  const fps = useApp((s) => s.doc.timing.fps);
  const frame = useApp((s) => s.frame);
  const playing = useApp((s) => s.playing);
  const dropped = useApp((s) => s.dropped);
  const proxy = useApp((s) => s.proxy);
  const loop = useApp((s) => s.loop);
  const hasVideo = useApp((s) => s.doc.sources.some((x) => x.video));
  const proxyProgress = useApp((s) => {
    const v = s.doc.sources.find((x) => x.video);
    return v ? (s.proxyProgress[v.hash] ?? 0) : 1;
  });
  const anim = frames > 1;
  return (
    <div className="transport">
      {anim && (
        <>
          <div className="ctl">
            <button type="button" className="btn" id="play" onClick={playing ? pause : play} title="Play / pause (Space)">{playing ? 'Pause' : 'Play'}</button>
            <button type="button" className="btn mini" aria-label="Previous frame" onClick={() => step(-1)}>◀</button>
            <button type="button" className="btn mini" aria-label="Next frame" onClick={() => step(1)}>▶</button>
            <span className="tc" id="timecode">{timecode(frame, fps)} <small>/ {timecode(frames - 1, fps)} · {frame + 1}/{frames}</small></span>
          </div>
          <Scrubber />
          <div className="ctl">
            <button type="button" className="btn mini" onClick={() => setLoop('in')} title="Loop start at playhead (I)">In</button>
            <button type="button" className="btn mini" onClick={() => setLoop('out')} title="Loop end at playhead (O)">Out</button>
            {loop && <button type="button" className="btn mini" onClick={() => setLoop('clear')}>Clear loop</button>}
            <label htmlFor="proxy">preview</label>
            <select id="proxy" value={proxy} onChange={(e) => { store.setState({ proxy: +e.target.value }); seek(store.getState().frame); }}>
              {PROXIES.map((p) => <option key={p} value={p}>{p === 1 ? 'full' : `1/${p}`}</option>)}
            </select>
            {hasVideo && proxyProgress < 1 && <span className="tag">making proxy…</span>}
            {dropped > 0 && <span className="drops" id="dropped">{dropped} dropped</span>}
          </div>
        </>
      )}
      {!hasVideo && <CompTiming />}
    </div>
  );
}
