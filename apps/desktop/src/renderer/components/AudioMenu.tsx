// The right-click menu on audio: a bin item with sound, or an audio clip. Shows the detected BPM and key, and
// sets the project tempo from them.
import { useEffect } from 'react';
import { Popup } from './Popup';
import { audioData } from '../audio';
import { placeAudio, setStatus } from '../controller';
import { addAudioTrack, detectTempo } from './AudioTracks';
import { currentComp, store, useApp } from '../store';

export function AudioMenu() {
  const menu = useApp((s) => s.audioMenu);
  const media = useApp((s) => (menu ? s.project.media.find((m) => m.id === menu.media) : undefined));
  const ready = useApp((s) => (media ? !!s.audioReady[media.hash] : false));
  useEffect(() => {
    if (!menu) return;
    const close = () => store.setState({ audioMenu: null });
    window.addEventListener('pointerdown', close);
    window.addEventListener('keydown', close);
    return () => {
      window.removeEventListener('pointerdown', close);
      window.removeEventListener('keydown', close);
    };
  }, [menu]);
  if (!menu || !media) return null;
  const d = ready ? audioData(media.hash) : undefined;
  const key = d?.analysis.key;
  const item = (label: string, title: string, fn: () => void, disabled = false) => (
    <button
      type="button" title={title} disabled={disabled}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={() => {
        store.setState({ audioMenu: null });
        fn();
      }}
    >
      {label}
    </button>
  );
  const pct = (v: number) => `${Math.round(v * 100)} %`;
  return (
    <Popup x={menu.x} y={menu.y}>
      <div className="menuinfo" data-music>
        {d
          ? (
            <>
              <b>{d.analysis.tempo.bpm} BPM</b> <span className="aux">({pct(d.analysis.tempo.confidence)} sure)</span>
              <br />
              <b>{key ? key.name : 'key unknown'}</b> {key && <span className="aux">({pct(key.confidence)} sure)</span>}
            </>
          )
          : 'Analysing…'}
      </div>
      {item('Detect BPM & key → set project tempo', 'Set the project tempo (and beat offset) from this audio, and show its key', () => detectTempo(menu.clip ? undefined : media.id), !d)}
      {!menu.clip &&
        item('Place on an audio track at the playhead', 'Put this audio on the selected audio track (a new one if there is none) at the playhead', () => {
          const s = store.getState(), comp = currentComp(s);
          const track = (s.audioClipId && comp.audio.find((t) => t.clips.some((c) => c.id === s.audioClipId))?.id) ?? comp.audio[0]?.id ?? addAudioTrack();
          if (!track) return setStatus('Could not add an audio track.', 'err');
          placeAudio([media.id], track, s.frame);
        })}
    </Popup>
  );
}
