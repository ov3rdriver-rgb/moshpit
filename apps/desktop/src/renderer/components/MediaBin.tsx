// The media bin: every imported media item and comp, ready to drag onto the timeline.
import { compDependsOn, GENERATOR_LIST } from '@moshpit/engine';
import { useState } from 'react';
import { addBrowserFiles, addGenerator, addImagesDialog, addSourceToClip, placeMedia, relink, setStatus, targetClip } from '../controller';
import { isAvailable, thumbUrl } from '../media';
import { BIN_MIME } from '../names';
import { currentComp, store, useApp } from '../store';
import { musicLabel } from './AudioTracks';

/** Put a bin item on the timeline: the selected track (or the top one) at the playhead. */
function placeAtPlayhead(source: { media: string } | { comp: string }) {
  const s = store.getState(), comp = currentComp(s);
  const track = (s.trackId && comp.tracks.find((t) => t.id === s.trackId)?.id) ?? comp.tracks[0].id;
  placeMedia([source], track, s.frame, false);
}

export function MediaBin() {
  const project = useApp((s) => s.project);
  const compId = useApp((s) => currentComp(s).id);
  const strips = useApp((s) => s.strips);
  const [over, setOver] = useState(false);
  const sel = useApp((s) => (s.binSel ? ('media' in s.binSel ? s.binSel.media : s.binSel.comp) : null));
  // "128 BPM · F minor" per analysed audio item (audioReady changes when an analysis lands).
  const musicList = useApp((s) => Object.keys(s.audioReady).map((h) => `${h}\u0000${musicLabel(h) ?? ''}`).join('\n'));
  const music = Object.fromEntries(musicList.split('\n').filter(Boolean).map((l) => l.split('\u0000')));
  // Clips using an item: picture clips (as a source) and audio clips.
  const uses = (id: string) =>
    project.comps.reduce(
      (n, c) =>
        n +
        c.tracks.reduce((m, t) => m + t.clips.filter((k) => k.sources.some((x) => ('media' in x && x.media === id) || ('comp' in x && x.comp === id))).length, 0) +
        c.audio.reduce((m, t) => m + t.clips.filter((k) => k.media === id).length, 0),
      0,
    );
  const comps = project.comps.filter((c) => c.id !== compId);
  return (
    <section className="panel bin">
      <div className="ph"><h2>Media bin</h2><span className="aux">drag onto a track, or onto the Clip tab to add as a source</span></div>
      <button
        type="button" className={'drop' + (over ? ' over' : '')} title="Import images, video and audio into the bin" onClick={() => addImagesDialog({ to: 'bin' })}
        onDragOver={(e) => { e.preventDefault(); setOver(true); }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => { e.preventDefault(); e.stopPropagation(); setOver(false); addBrowserFiles(e.dataTransfer.files, { to: 'bin' }); }}
      >
        Drop images, video or audio here, or click to import
      </button>
      <div className="srcactions gens" aria-label="New generator">
        <span className="aux">New:</span>
        {GENERATOR_LIST.map((g) => (
          <button key={g.type} type="button" className="btn mini" data-gen={g.type} title={`Make a ${g.label.toLowerCase()} at the comp's size: it goes in the bin and onto the timeline at the playhead, and you edit it on the Clip tab`} onClick={() => addGenerator(g.type)}>
            + {g.label}
          </button>
        ))}
      </div>
      <div className="binlist">
        {project.media.filter((m) => m.origin !== 'freeze').map((m) => {
          const ok = isAvailable(m);
          return (
            <div
              key={m.id} className={'bitem' + (ok ? '' : ' missing') + (sel === m.id ? ' sel' : '')} data-media={m.id} draggable={ok}
              title={`${m.name} · drag onto a track, or onto the Clip tab to add it as a source of the selected clip; double-click places it at the playhead; click selects it for F9–F12 edits`}
              onClick={() => store.setState({ binSel: { media: m.id } })}
              onContextMenu={(e) => {
                // Audio, and videos with sound: BPM and key.
                if (!m.audio && !m.video?.hasAudio) return;
                e.preventDefault();
                store.setState({ binSel: { media: m.id }, audioMenu: { x: e.clientX, y: e.clientY, media: m.id } });
              }}
              onDragStart={(e) => { e.dataTransfer.setData(BIN_MIME, JSON.stringify({ media: m.id })); e.dataTransfer.effectAllowed = 'copy'; }}
              onDoubleClick={() => ok && placeAtPlayhead({ media: m.id })}
            >
              <div className={'bthumb' + (m.audio ? ' audio' : '')} style={m.video && strips[m.hash] ? { backgroundImage: `url(${strips[m.hash]})` } : undefined}>
                {m.audio ? '♪' : !m.video && ok && <img src={thumbUrl(m)} alt="" draggable={false} />}
              </div>
              <div className="bmeta">
                <span className="bname">{m.name}</span>
                <span className="aux">
                  {m.audio
                    ? `audio · ${Math.floor(m.audio.duration / 60)}:${String(Math.floor(m.audio.duration % 60)).padStart(2, '0')}${music[m.hash] ? ` · ${music[m.hash]}` : ''}`
                    : m.video
                      ? `${m.video.duration.toFixed(1)}s · ${Math.round(m.video.fps)} fps${m.video.hasAudio ? ' · sound' : ''}`
                      : `${m.width}×${m.height}`}
                  {m.origin !== 'file' ? ` · ${m.origin}` : ''} · {uses(m.id) ? `in ${uses(m.id)} clip${uses(m.id) === 1 ? '' : 's'}` : 'unused'}
                </span>
              </div>
              {!ok && <button type="button" className="btn mini" title="This file wasn't found: choose where it is now" onClick={() => relink(m)}>Relink</button>}
              {ok && (
                <button
                  type="button" className="btn mini toclip" title="Add as a source of the selected clip (or drag it onto the Clip tab)"
                  onClick={(e) => {
                    e.stopPropagation();
                    const clip = targetClip();
                    if (clip) addSourceToClip(clip, { media: m.id });
                    else setStatus('Select a clip on the timeline first.', 'err');
                  }}
                >
                  → clip
                </button>
              )}
            </div>
          );
        })}
        {comps.map((c) => {
          const loops = compDependsOn(project, c.id, compId);
          return (
            <div
              key={c.id} className={'bitem comp' + (loops ? ' missing' : '') + (sel === c.id ? ' sel' : '')} data-comp={c.id} draggable={!loops}
              onClick={() => !loops && store.setState({ binSel: { comp: c.id } })}
              title={loops ? `${c.name} contains this comp` : `${c.name} · double-click to place at the playhead`}
              onDragStart={(e) => { e.dataTransfer.setData(BIN_MIME, JSON.stringify({ comp: c.id })); e.dataTransfer.effectAllowed = 'copy'; }}
              onDoubleClick={() => (loops ? setStatus(`${c.name} contains this comp.`, 'err') : placeAtPlayhead({ comp: c.id }))}
            >
              <div className="bthumb comp">▣</div>
              <div className="bmeta">
                <span className="bname">{c.name}</span>
                <span className="aux">comp · {c.frames} frames</span>
              </div>
            </div>
          );
        })}
        {!project.media.length && comps.length === 0 && <p className="hint">The bin is empty. Import media to start.</p>}
      </div>
    </section>
  );
}
