// Automation in the rack and menus: the param right-click menu, the selected automation clip's settings,
// and the mod list (every automation routing in the comp).
import { AUDIO_FEATURES, type AudioDrive, type AutoClip } from '@moshpit/engine';
import { useEffect } from 'react';
import { Popup } from './Popup';
import { automate, clipsFor, targetLabel } from '../automate';
import { tryRun, setStatus } from '../controller';
import { timecode } from '../player';
import { actions, currentComp, store, useApp } from '../store';

/** Right-click menu on a param: automate it with a curve or from audio, or jump to its automation. */
export function ParamMenu() {
  const menu = useApp((s) => s.menu);
  const comp = useApp(currentComp);
  // Computed outside the selector: a selector must not return a fresh array on every read.
  const existing = menu ? clipsFor(comp, menu.target) : [];
  useEffect(() => {
    if (!menu) return;
    const close = () => store.setState({ menu: null });
    window.addEventListener('pointerdown', close);
    window.addEventListener('keydown', close);
    return () => {
      window.removeEventListener('pointerdown', close);
      window.removeEventListener('keydown', close);
    };
  }, [menu]);
  if (!menu) return null;
  const item = (label: string, title: string, fn: () => void) => (
    <button type="button" title={title} onPointerDown={(e) => e.stopPropagation()} onClick={() => { store.setState({ menu: null }); fn(); }}>
      {label}
    </button>
  );
  return (
    <Popup x={menu.x} y={menu.y}>
      {item('Automate with a curve', 'New curve automation clip for this setting (over the loop, its clip, or the whole comp)', () => automate(menu.target, 'curve'))}
      {item('Learn MIDI / OSC', 'Map a MIDI knob, key or OSC message to this setting: choose this, then move the knob', () => {
        store.setState({ learn: menu.target });
        setStatus('Learning: move a MIDI knob, press a key or send an OSC message (Esc cancels)', 'busy');
      })}
      {item('Automate from audio', 'New automation clip that follows an audio track (level, bands or onsets)', () => automate(menu.target, 'audio'))}
      {existing.length > 0 &&
        item(`Select its automation (${existing.length})`, 'Select the automation clip driving this setting', () =>
          store.setState({ autoClipId: existing[0].clip.id, tab: 'clip', audioClipId: null }),
        )}
    </Popup>
  );
}

/** Settings for the selected automation clip (shown in the Clip tab). */
export function AutoClipPanel({ clip }: { clip: AutoClip }) {
  const label = useApp((s) => targetLabel(s.project, currentComp(s), clip.target));
  const audioTracks = useApp((s) => currentComp(s).audio);
  const fps = useApp((s) => currentComp(s).fps);
  const set = (audio: Partial<AudioDrive>, key?: string) => tryRun('auto.setClip', { clip: clip.id, audio }, key ?? null);
  return (
    <section className="panel">
      <div className="ph">
        <h2>{clip.kind === 'curve' ? 'Curve automation' : 'Audio automation'}</h2>
        <span className="aux">{timecode(clip.start, fps)} + {clip.length}f</span>
      </div>
      <p className="hint" title="The setting this clip drives">→ {label}</p>
      {clip.kind === 'curve' ? (
        <div className="srcactions">
          <button type="button" className="btn mini" title="Open the curve editor (or double-click the clip)" onClick={() => store.setState({ editingCurve: clip.id })}>Edit curve</button>
          <button type="button" className="btn mini" title="A linked copy after this one: editing either changes both" onClick={() => tryRun('auto.duplicateClip', { clip: clip.id })}>Linked copy</button>
          <button type="button" className="btn mini" title="An independent copy after this one" onClick={() => tryRun('auto.duplicateClip', { clip: clip.id, linked: false })}>Copy</button>
        </div>
      ) : (
        clip.audio && (
          <div className="params">
            <div className="prm wide" title="The audio track this clip listens to">
              <label htmlFor="adtrack">Follow</label>
              <select id="adtrack" title="The audio track this clip listens to" value={clip.audio.track} onChange={(e) => set({ track: e.target.value })}>
                {audioTracks.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
                <option value="live" title="The live audio input (performance mode: a mic or interface)">Live input</option>
              </select>
            </div>
            <div className="prm wide" title="What it listens for: overall level, onsets (hits), spectral change, or a frequency band">
              <label htmlFor="adfeat">Listen to</label>
              <select id="adfeat" title="What it listens for: overall level, onsets (hits), spectral change, or a frequency band" value={clip.audio.feature} onChange={(e) => set({ feature: e.target.value as AudioDrive['feature'] })}>
                {AUDIO_FEATURES.map((f) => <option key={f}>{f}</option>)}
              </select>
            </div>
            {(
              [
                ['amount', 'Amount', -1, 1, 0.01, 'How far the audio moves the setting, as a share of its range (negative pulls it down)'],
                ['attack', 'Attack ms', 0, 500, 1, 'How fast it rises when the audio gets louder'],
                ['release', 'Release ms', 10, 2000, 10, 'How slowly it falls back afterwards'],
              ] as const
            ).map(([k, l, min, max, step, tip]) => (
              <div className="prm" title={`${tip} (${min} to ${max}, now ${clip.audio![k]})`} key={k}>
                <label htmlFor={`ad${k}`}>{l}</label>
                <input
                  type="range" id={`ad${k}`} min={min} max={max} step={step} value={clip.audio![k]}
                  onChange={(e) => set({ [k]: +e.target.value }, `ad:${clip.id}:${k}`)}
                  onPointerUp={() => actions.endGesture()}
                />
                <output>{clip.audio![k]}</output>
              </div>
            ))}
            <div className="prm wide" title="Flip it: loud audio pulls the setting down instead of up">
              <label htmlFor="adinv">Invert</label>
              <input type="checkbox" id="adinv" title="Flip it: loud audio pulls the setting down instead of up" checked={clip.audio.invert} onChange={(e) => set({ invert: e.target.checked })} />
            </div>
          </div>
        )
      )}
      <div className="srcactions">
        <button type="button" className="btn mini" title="Delete this automation clip" onClick={() => { tryRun('auto.removeClip', { clip: clip.id }); store.setState({ autoClipId: null }); }}>Delete</button>
      </div>
    </section>
  );
}

/** Every automation routing in the comp. */
export function ModList() {
  const comp = useApp(currentComp);
  const project = useApp((s) => s.project);
  const rows = comp.automation.flatMap((t) => t.clips.map((c) => ({ c, t })));
  return (
    <section className="panel">
      <div className="ph"><h2>Automation</h2><span className="aux">{rows.length} clip{rows.length === 1 ? '' : 's'}</span></div>
      {!rows.length && <p className="hint">Nothing is automated. Right-click any slider or dropdown to automate it.</p>}
      {rows.map(({ c, t }) => (
        <button
          type="button" key={c.id} className="modrow" title="Select this automation clip"
          onClick={() => store.setState({ autoClipId: c.id, tab: 'clip', audioClipId: null })}
        >
          <span>{c.kind === 'audio' ? `♪ ${c.audio?.feature}` : '∿ curve'}</span>
          <span className="modtarget">{targetLabel(project, comp, c.target)}</span>
          <span className="aux">{timecode(c.start, comp.fps)}{t.mute ? ' · muted' : ''}</span>
        </button>
      ))}
    </section>
  );
}
