// The Perform panel (Comp tab): the output window, live cameras and capture cards, and the live audio input.
import { useEffect, useState } from 'react';
import { addCamera, audioInputs, cameras, closeOutput, openOutput, startAudioInput, startSpout, stopAudioInput, stopSpout } from '../perform';
import { setStatus } from '../controller';
import { store, useApp } from '../store';

export function PerformPanel() {
  const performing = useApp((s) => s.performing);
  const liveAudio = useApp((s) => s.liveAudio);
  const level = useApp((s) => s.liveLevel);
  const recordHits = useApp((s) => s.recordHits);
  const spouting = useApp((s) => s.spouting);
  const [displays, setDisplays] = useState<{ id: number; label: string; primary: boolean }[]>([]);
  const [display, setDisplay] = useState<number | null>(null);
  const [cams, setCams] = useState<MediaDeviceInfo[]>([]);
  const [mics, setMics] = useState<MediaDeviceInfo[]>([]);
  const [cam, setCam] = useState('');
  const [mic, setMic] = useState('');
  const refresh = async () => {
    setDisplays(await window.moshpit.displays());
    const [c, m] = await Promise.all([cameras(), audioInputs()]);
    setCams(c);
    setMics(m);
  };
  useEffect(() => {
    void refresh();
    navigator.mediaDevices.addEventListener('devicechange', refresh);
    return () => navigator.mediaDevices.removeEventListener('devicechange', refresh);
  }, []);
  const label = (d: MediaDeviceInfo, i: number, kind: string) => d.label || `${kind} ${i + 1}`;
  return (
    <section className="panel perform">
      <div className="ph">
        <h2>Perform</h2>
        <span className="aux">{performing ? 'output open · keys 1–6 load recipes' : 'live output and inputs'}</span>
      </div>
      <div className="trig-row" title="Where the output window goes: a second display opens fullscreen">
        <select aria-label="Output display" title="The display the output window opens on (default: a second display if there is one)" value={display ?? ''} onChange={(e) => setDisplay(e.target.value ? Number(e.target.value) : null)}>
          <option value="">auto (second display)</option>
          {displays.map((d) => <option key={d.id} value={d.id}>{d.label}</option>)}
        </select>
        {performing ? (
          <button type="button" className="btn mini on" title="Close the output window (or press Esc in it)" onClick={closeOutput}>Close output</button>
        ) : (
          <button type="button" className="btn mini" title="Open the output window: the monitor's picture, fullscreen, for a projector or second screen" onClick={() => void openOutput(display)}>Open output</button>
        )}
      </div>
      <div className="trig-row" title="Send the picture to VJ software (Resolume, TouchDesigner, OBS…) as a GPU texture named Moshpit">
        <span className="grow">Spout / Syphon</span>
        {spouting ? (
          <button type="button" className="btn mini on" title="Stop sending" onClick={stopSpout}>Stop sending</button>
        ) : (
          <button type="button" className="btn mini" title="Start sending the picture as a Spout (Windows) or Syphon (macOS) source named Moshpit" onClick={() => void startSpout()}>Send</button>
        )}
      </div>
      <div className="trig-row">
        <select aria-label="Camera" title="A camera or capture card to use as a live source" value={cam} onChange={(e) => setCam(e.target.value)}>
          <option value="">camera or capture…</option>
          {cams.map((d, i) => <option key={d.deviceId} value={d.deviceId}>{label(d, i, 'Camera')}</option>)}
        </select>
        <button
          type="button" className="btn mini" disabled={!cams.length} title="Add the camera to the media bin as a live source: place it like any video clip"
          onClick={() => {
            const d = cams.find((c) => c.deviceId === cam) ?? cams[0];
            if (d) void addCamera(d).then(refresh);
          }}
        >
          Add to bin
        </button>
      </div>
      <div className="trig-row">
        <select aria-label="Audio input" title="A mic or interface input: the 'Live input' audio track for automation and onset triggers" value={mic} onChange={(e) => setMic(e.target.value)} disabled={liveAudio}>
          <option value="">default input</option>
          {mics.map((d, i) => <option key={d.deviceId} value={d.deviceId}>{label(d, i, 'Input')}</option>)}
        </select>
        {liveAudio ? (
          <button type="button" className="btn mini on" title="Stop listening to the input" onClick={stopAudioInput}>Stop</button>
        ) : (
          <button
            type="button" className="btn mini" title="Listen to the input: level, bands and onsets drive anything set to follow 'Live input'"
            onClick={() => startAudioInput(mic || undefined).then(refresh).catch((e) => setStatus(`Audio input failed: ${e instanceof Error ? e.message : e}`, 'err'))}
          >
            Listen
          </button>
        )}
      </div>
      <label className="trig-row" title="Every live trigger hit (MIDI note, OSC, live onset) also drops a marker at the playhead. Add a trigger 'on marker' to replay them in renders and exports">
        <input type="checkbox" checked={recordHits} onChange={(e) => store.setState({ recordHits: e.target.checked })} /> Record hits as markers
      </label>
      {liveAudio && (
        <div className="meter" title="Live input level" aria-label="Live input level">
          <span style={{ width: `${Math.round(level * 100)}%` }} />
        </div>
      )}
    </section>
  );
}
