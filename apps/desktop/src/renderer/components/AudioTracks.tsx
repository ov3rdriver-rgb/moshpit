// Audio tracks on the timeline: stems, mixes and videos' sound, with waveforms. Drag to move, edges to trim,
// Alt-drag to slip; drop audio (or a video, for its sound) from the bin or your files onto a lane.
import type { AudioClip, AudioTrack } from '@moshpit/engine';
import { audioFades, snap, type Project } from '@moshpit/project';
import { useEffect, useMemo, useRef, useState } from 'react';
import { audioData } from '../audio';
import { addBrowserFiles, placeAudio, setStatus, tryRun } from '../controller';
import { BIN_MIME } from '../names';
import { RowGrip, useTrackH } from './Resize';
import { actions, currentComp, store, useApp } from '../store';

const EDGE = 6;

function snapFrame(frame: number, ignore: string | null) {
  const s = store.getState(), comp = currentComp(s);
  const edges = [
    ...comp.tracks.flatMap((t) => t.clips.flatMap((c) => [c.start, c.start + c.length])),
    ...comp.audio.flatMap((t) => t.clips.filter((c) => c.id !== ignore).flatMap((c) => [c.start, c.start + c.length])),
  ];
  return snap(frame, { mode: s.snap, comp, tempo: s.project.tempo, markers: s.project.markers, playhead: s.frame, edges, tolerance: 8 / s.zoom });
}

/** The fades a clip plays with, in frames: `fi` in, `fo` out, and `tail` frames it plays on past its end (across a transition). */
type Fades = { fi: number; fo: number; tail: number };

/** The fade envelope (0–1) at a clip-local frame. */
function envelope(clip: AudioClip, { fi, fo, tail }: Fades, f: number) {
  return Math.max(0, Math.min(1, fi ? f / fi : 1, fo ? (clip.length + tail - f) / fo : 1));
}

/** The clip's fades as the player uses them (its own, or the crossfade of a transition on its picture). */
function useFades(clip: AudioClip): Fades {
  const key = useApp((s) => {
    const c = currentComp(s), f = audioFades(s.project, c, clip);
    return `${f.fadeIn * c.fps}:${f.fadeOut * c.fps}:${f.tail * c.fps}`;
  });
  return useMemo(() => {
    const [fi, fo, tail] = key.split(':').map(Number);
    return { fi, fo, tail };
  }, [key]);
}

/** The waveform of the part of the audio this clip plays, shaped by its fades (the envelope drawn as a line). */
function Waveform({ clip, width, height, fades }: { clip: AudioClip; width: number; height: number; fades: Fades }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const media = useApp((s) => s.project.media.find((m) => m.id === clip.media));
  const ready = useApp((s) => (media ? !!s.audioReady[media.hash] : false));
  const fps = useApp((s) => currentComp(s).fps);
  const { fi, fo, tail } = fades;
  useEffect(() => {
    const c = ref.current;
    const d = media && audioData(media.hash);
    if (!c || !d) return;
    const w = Math.max(1, Math.min(4096, Math.round(width))), h = Math.max(1, Math.round(height));
    c.width = w;
    c.height = h;
    const x = c.getContext('2d')!;
    x.clearRect(0, 0, w, h);
    x.fillStyle = 'rgba(126, 231, 160, 0.85)';
    const from = clip.in * 100, per = (clip.length / fps) * 100 / w, fpp = clip.length / w;
    for (let i = 0; i < w; i++) {
      let m = 0;
      for (let j = Math.floor(from + i * per); j < Math.floor(from + (i + 1) * per) + 1; j++) m = Math.max(m, d.peaks[j] ?? 0);
      const a = (m / 255) * (h / 2) * clip.gain * envelope(clip, fades, i * fpp);
      x.fillRect(i, h / 2 - a, 1, Math.max(1, a * 2));
    }
    if (fi || fo) {
      x.strokeStyle = 'rgba(255, 255, 255, 0.7)';
      x.lineWidth = 1;
      x.beginPath();
      for (let i = 0; i <= w; i++) x.lineTo(i, 1 + (1 - envelope(clip, fades, i * fpp)) * (h - 2));
      x.stroke();
    }
  }, [media, ready, clip, fades, fi, fo, tail, width, height, fps]);
  return <canvas ref={ref} className="wave" style={{ width, height }} />;
}

type Drag = { kind: 'move' | 'start' | 'end' | 'slip' | 'fadeIn' | 'fadeOut' | 'gain'; clip: AudioClip; base: Project; x0: number; y0?: number; rows: { id: string; top: number; bottom: number }[] };

/** Where the gain line sits in a clip of height `h`: 1× at the middle, 2× at the top, silence at the bottom. */
const gainY = (gain: number, h: number) => Math.round((1 - Math.max(0, Math.min(2, gain)) / 2) * (h - 2)) + 1;

function AudioClipView({ clip, track, rowsRef }: { clip: AudioClip; track: AudioTrack; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const zoom = useApp((s) => s.zoom);
  const rowH = useTrackH(track.id);
  const selected = useApp((s) => s.audioClipId === clip.id);
  const name = useApp((s) => s.project.media.find((m) => m.id === clip.media)?.name ?? 'missing');
  const drag = useRef<Drag | null>(null);
  const fps = useApp((s) => currentComp(s).fps);
  const showWaves = useApp((s) => s.showWaves);
  const fades = useFades(clip);
  const w = Math.max(2, clip.length * zoom);
  return (
    <div
      className={'aclip' + (selected ? ' sel' : '') + (clip.link ? ' linked' : '') + (fades.tail ? ' xf' : '')}
      data-aclip={clip.id}
      style={{ left: clip.start * zoom, width: w }}
      title={`${name}${clip.speed && clip.speed !== 1 ? ` · ${clip.speed}×` : ''}${clip.reverse ? ' · reversed' : ''} · drag to move, edges to trim, Alt-drag to slip, the top corners to fade; right-click for BPM and key${clip.link ? ' · linked to its picture (Ctrl+L unlinks)' : ''}`}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        store.setState({ audioClipId: clip.id, selected: [], clipId: null, audioMenu: { x: e.clientX, y: e.clientY, media: clip.media, clip: clip.id } });
      }}
      onPointerDown={(e) => {
        e.stopPropagation();
        store.setState({ audioClipId: clip.id, selected: [], clipId: null });
        const r = e.currentTarget.getBoundingClientRect(), x = e.clientX - r.left;
        const kind = e.altKey ? 'slip' : x < EDGE ? 'start' : x > r.width - EDGE ? 'end' : 'move';
        const rows = [...(rowsRef.current?.querySelectorAll<HTMLElement>('[data-atrack]') ?? [])].map((el) => {
          const b = el.getBoundingClientRect();
          return { id: el.dataset.atrack!, top: b.top, bottom: b.bottom };
        });
        drag.current = { kind, clip, base: store.getState().project, x0: e.clientX, rows };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d) return;
        const df = (e.clientX - d.x0) / store.getState().zoom, c = d.clip, fps = currentComp(store.getState()).fps;
        try {
          if (d.kind === 'move') {
            const raw = Math.max(0, c.start + df), a = snapFrame(raw, c.id), b = snapFrame(raw + c.length, c.id) - c.length;
            const start = Math.max(0, Math.round(Math.abs(a - raw) <= Math.abs(b - raw) ? a : b));
            const row = d.rows.find((rw) => e.clientY >= rw.top && e.clientY < rw.bottom);
            actions.runFrom(d.base, 'audio.moveClip', { clip: c.id, start, ...(row && row.id !== track.id ? { track: row.id } : {}) });
          } else if (d.kind === 'start') actions.runFrom(d.base, 'audio.trimClip', { clip: c.id, edge: 'start', frame: Math.max(0, snapFrame(c.start + df, c.id)) });
          else if (d.kind === 'end') actions.runFrom(d.base, 'audio.trimClip', { clip: c.id, edge: 'end', frame: Math.max(c.start + 1, snapFrame(c.start + c.length + df, c.id)) });
          else if (d.kind === 'fadeIn') actions.runFrom(d.base, 'audio.setClip', { clip: c.id, fadeIn: Math.max(0, Math.min(c.length, Math.round((c.fadeIn ?? 0) + df))) });
          else if (d.kind === 'fadeOut') actions.runFrom(d.base, 'audio.setClip', { clip: c.id, fadeOut: Math.max(0, Math.min(c.length, Math.round((c.fadeOut ?? 0) - df))) });
          else if (d.kind === 'gain') {
            // The gain line: the clip's height spans silence to 2×, so dragging up by half the clip adds 1×.
            const g = Math.max(0, Math.min(2, c.gain - ((e.clientY - (d.y0 ?? e.clientY)) / Math.max(1, rowH - 10)) * 2));
            actions.runFrom(d.base, 'audio.setClip', { clip: c.id, gain: Math.round(g * 100) / 100 });
          } else actions.runFrom(d.base, 'audio.setClip', { clip: c.id, in: Math.max(0, c.in - Math.round(df) / fps) });
        } catch (err) {
          setStatus(err instanceof Error ? err.message : String(err), 'err');
        }
      }}
      onPointerUp={() => {
        if (drag.current?.kind === 'fadeIn' || drag.current?.kind === 'fadeOut' || drag.current?.kind === 'gain') actions.endGesture();
        drag.current = null;
      }}
    >
      {showWaves && <Waveform clip={clip} width={w} height={rowH - 10} fades={fades} />}
      <span>{name}</span>
      {fades.tail ? <i className="xf" data-crossfade={clip.id} title={`Crossfade: the sound plays on ${(fades.tail / fps).toFixed(2)} s past the end under the transition on its picture, fading out as the next clip's sound fades in`}>⤳</i> : null}
      {(clip.speed && clip.speed !== 1) || clip.reverse ? <i className="tm">{`${clip.reverse ? '◀ ' : ''}${clip.speed && clip.speed !== 1 ? `${clip.speed}×` : ''}`.trim()}</i> : null}
      <div
        className="gl" data-gain={clip.id} style={{ top: gainY(clip.gain, rowH - 10) }}
        title={`Gain line (${dB(clip.gain)}): drag up or down; double-click resets`}
        onPointerDown={(e) => {
          e.stopPropagation();
          store.setState({ audioClipId: clip.id, selected: [], clipId: null });
          drag.current = { kind: 'gain', clip, base: store.getState().project, x0: e.clientX, y0: e.clientY, rows: [] };
          // Captured here (the moves bubble to the clip's handler), so the double-click reaches this line too.
          e.currentTarget.setPointerCapture(e.pointerId);
        }}
        onDoubleClick={(e) => { e.stopPropagation(); tryRun('audio.setClip', { clip: clip.id, gain: 1 }); }}
      />
      {(['fadeIn', 'fadeOut'] as const).map((k) => (
        <div
          key={k} className={'fh ' + k} data-fade={k}
          style={k === 'fadeIn' ? { left: Math.min(w - 8, (clip.fadeIn ?? 0) * zoom) } : { right: Math.min(w - 8, (clip.fadeOut ?? 0) * zoom) }}
          title={k === 'fadeIn' ? `Fade in: drag right (${((clip.fadeIn ?? 0) / fps).toFixed(2)} s)` : `Fade out: drag left (${((clip.fadeOut ?? 0) / fps).toFixed(2)} s)`}
          onPointerDown={(e) => {
            e.stopPropagation();
            store.setState({ audioClipId: clip.id, selected: [], clipId: null });
            drag.current = { kind: k, clip, base: store.getState().project, x0: e.clientX, rows: [] };
            e.currentTarget.setPointerCapture(e.pointerId);
          }}
        />
      ))}
    </div>
  );
}

const dB = (g: number) => (g <= 0 ? '-∞' : `${(20 * Math.log10(g)).toFixed(1)} dB`);

function AudioRow({ track, head, rowsRef }: { track: AudioTrack; head: number; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const zoom = useApp((s) => s.zoom);
  const frames = useApp((s) => currentComp(s).frames);
  const rowH = useTrackH(track.id);
  const [over, setOver] = useState(false);
  return (
    <div className={'trow audio' + (track.mute ? ' muted' : '')} style={{ height: rowH }}>
      <div className="thead" style={{ width: head }}>
        <div className="trow-name">
          <input
            className="tname" aria-label="Audio track name" title="Audio track name" value={track.name}
            onChange={(e) => tryRun('audio.setTrack', { track: track.id, name: e.target.value }, `aname:${track.id}`)}
            onBlur={() => actions.endGesture()}
          />
          <button
            type="button" className={'tb asel' + (track.autoSelect ? ' on' : '')} aria-pressed={!!track.autoSelect} data-autoselect={track.id}
            title="Auto-select: ripple edits, inserts and the cut at the playhead (Ctrl+K) made on other tracks act on this track too, so the sound stays in sync with the picture. Off (the usual choice for a song): edits elsewhere leave it alone"
            onClick={() => tryRun('audio.setTrack', { track: track.id, autoSelect: !track.autoSelect })}
          >
            ⇅
          </button>
        </div>
        <RowGrip id={track.id} />
        <div className="tctl">
          <button type="button" className={'tb' + (track.mute ? ' on' : '')} aria-pressed={track.mute} title="Mute this audio track" onClick={() => tryRun('audio.setTrack', { track: track.id, mute: !track.mute })}>M</button>
          <button type="button" className={'tb' + (track.solo ? ' on' : '')} aria-pressed={track.solo} title="Solo: hear only soloed audio tracks" onClick={() => tryRun('audio.setTrack', { track: track.id, solo: !track.solo })}>S</button>
          <input
            type="range" aria-label="Audio track volume" title={`Volume (${dB(track.gain)})`} min={0} max={2} step={0.01} value={track.gain}
            onChange={(e) => tryRun('audio.setTrack', { track: track.id, gain: +e.target.value }, `again:${track.id}`)}
            onPointerUp={() => actions.endGesture()}
            onDoubleClick={() => tryRun('audio.setTrack', { track: track.id, gain: 1 })}
          />
          <button type="button" className="tb" title="Delete this audio track" onClick={() => tryRun('audio.removeTrack', { track: track.id })}>✕</button>
        </div>
      </div>
      <div
        className={'lane alane' + (over ? ' over' : '')} data-atrack={track.id} style={{ width: frames * zoom }}
        onPointerDown={() => store.setState({ audioClipId: null })}
        onDragOver={(e) => {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'copy';
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setOver(false);
          const r = e.currentTarget.getBoundingClientRect();
          const start = Math.max(0, snapFrame((e.clientX - r.left) / store.getState().zoom, null));
          const bin = e.dataTransfer.getData(BIN_MIME);
          if (bin) {
            const src = JSON.parse(bin) as { media?: string };
            if (src.media) placeAudio([src.media], track.id, start);
            else setStatus('Comps have no audio of their own. Drop audio or a video with sound.', 'err');
          } else if (e.dataTransfer.files.length) addBrowserFiles(e.dataTransfer.files, { to: 'audio', track: track.id, start });
        }}
      >
        {track.clips.map((c) => <AudioClipView key={c.id} clip={c} track={track} rowsRef={rowsRef} />)}
      </div>
    </div>
  );
}

export function AudioTracks({ head, rowsRef }: { head: number; rowsRef: React.RefObject<HTMLDivElement | null> }) {
  const tracks = useApp((s) => currentComp(s).audio);
  return (
    <>
      {tracks.map((t) => <AudioRow key={t.id} track={t} head={head} rowsRef={rowsRef} />)}
    </>
  );
}

/** Add an audio track to the current comp. */
export function addAudioTrack() {
  return tryRun<string>('audio.addTrack', { comp: currentComp(store.getState()).id });
}

/** "128 BPM · F minor" for an analysed media item (the key only when it's reasonably sure). */
export function musicLabel(hash: string): string | null {
  const d = audioData(hash);
  if (!d) return null;
  const key = d.analysis.key;
  return `${d.analysis.tempo.bpm} BPM${key && key.confidence >= 0.05 ? ` · ${key.name}` : ''}`;
}

/**
 * Set BPM and offset from an audio clip's analysis (the selected one, or the first audible one), or from a bin
 * item with sound (`mediaId`, offset as if it started at 0), and report the key alongside.
 */
export function detectTempo(mediaId?: string) {
  const s = store.getState(), comp = currentComp(s);
  const clips = comp.audio.flatMap((t) => (t.mute ? [] : t.clips));
  const clip = mediaId ? clips.find((c) => c.media === mediaId && c.id === s.audioClipId) ?? clips.find((c) => c.media === mediaId) : clips.find((c) => c.id === s.audioClipId) ?? clips[0];
  if (!clip && !mediaId) return setStatus('Add some audio first: tempo is detected from an audio clip.', 'err');
  const m = s.project.media.find((x) => x.id === (clip?.media ?? mediaId));
  const d = m && audioData(m.hash);
  if (!d) return setStatus('Still analysing the audio. Try again in a moment.', 'busy');
  const { bpm, offset, confidence } = d.analysis.tempo;
  // The clip's first beat in comp time, folded into the first beat period (a bin item counts from 0).
  const period = 60 / bpm, first = clip ? clip.start / comp.fps + (offset - clip.in) : offset;
  let compOffset = ((first % period) + period) % period;
  // A beat landing just before zero (analysis jitter) belongs at zero, not a whole beat later.
  if (period - compOffset < 0.05) compOffset = 0;
  tryRun('tempo.set', { bpm, offset: Math.round(compOffset * 1000) / 1000 });
  const key = d.analysis.key;
  setStatus(
    `Tempo ${bpm} BPM${key ? `, key ${key.name}` : ''} from ${m!.name}` +
      (confidence < 0.3 ? ' (tempo low confidence: check it by ear, or tap)' : '') +
      (key && key.confidence < 0.05 ? ' (key uncertain)' : ''),
  );
}
