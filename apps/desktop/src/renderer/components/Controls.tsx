// The Controls panel (Comp tab): MIDI and OSC status, the last message seen, learning, and every mapping with its
// sweep. Mappings are made with "Learn MIDI / OSC" on any setting's right-click menu.
import { sourceLabel } from '@moshpit/project';
import { setDrafting, tryRun } from '../controller';
import { targetLabel } from '../automate';
import { actions, currentComp, store, useApp } from '../store';

export function ControlsPanel() {
  const controls = useApp((s) => s.project.controls);
  const project = useApp((s) => s.project);
  const comp = useApp(currentComp);
  const learn = useApp((s) => s.learn);
  const last = useApp((s) => s.lastControl);
  const status = useApp((s) => s.liveStatus);
  const slide = (id: string, k: 'min' | 'max', v: number, tip: string) => (
    <label className="lfo-s" title={tip}>
      <span>{k}</span>
      <input
        type="range" min={0} max={1} step={0.01} value={v}
        onPointerDown={() => setDrafting(true)} onPointerUp={() => setDrafting(false)} onKeyUp={() => actions.endGesture()}
        onChange={(e) => tryRun('control.set', { id, set: { [k]: +e.target.value } }, `ctl-range:${id}`)}
      />
      <output>{v.toFixed(2)}</output>
    </label>
  );
  return (
    <section className="panel controls">
      <div className="ph">
        <h2>MIDI / OSC</h2>
        <span className="aux" title="MIDI inputs found, and the OSC port (send to it on this machine, or from another one on the network)">{status || 'starting…'}</span>
      </div>
      {learn ? (
        <p className="hint learning">
          Move a knob, press a key or send an OSC message to map it to {targetLabel(project, comp, learn)}…{' '}
          <button type="button" className="btn mini" title="Stop learning" onClick={() => store.setState({ learn: null })}>Cancel</button>
        </p>
      ) : (
        <p className="hint">Right-click any slider → Learn MIDI / OSC. {last && <>Last message: <b>{last}</b>.</>}</p>
      )}
      {(controls ?? []).map((m) => (
        <div key={m.id} className="ctlmap" data-control={m.id}>
          <div className="trig-row">
            <span className="src" title="What controls it">{sourceLabel(m.source)}</span>
            <span className="arrow">→</span>
            <span className="tgt" title="What it controls">{targetLabel(project, comp, m.target)}</span>
            <button type="button" className="btn mini" title="Remove this mapping" onClick={() => tryRun('control.remove', { id: m.id })}>✕</button>
          </div>
          {slide(m.id, 'min', m.min, 'Min: where the setting sits at the bottom of the knob (0–1 of its range)')}
          {slide(m.id, 'max', m.max, 'Max: where it sits at the top (below min turns the knob around)')}
        </div>
      ))}
    </section>
  );
}
