// Comp tab → Macros: the comp's macro knobs (Ableton's rack macros). Each turns the settings mapped to it, over a
// range per setting; a macro is a target itself (right-click: curve, audio, MIDI). Map a setting from its own
// right-click menu ("Map to macro…").
import { MAX_MACROS } from '@moshpit/project';
import { targetLabel } from '../automate';
import { tryRun } from '../controller';
import { actions, currentComp, store, useApp } from '../store';

export function MacrosPanel() {
  const comp = useApp(currentComp);
  const project = useApp((s) => s.project);
  const macros = comp.macros ?? [];
  return (
    <section className="panel macros">
      <div className="ph">
        <h2>Macros</h2>
        <span className="aux">one knob, many settings</span>
        <button
          type="button" className="btn mini" id="macro-add" disabled={macros.length >= MAX_MACROS}
          title={`A new macro (${macros.length}/${MAX_MACROS}). Map settings to it from their right-click menu`}
          onClick={() => { const id = tryRun<string>('macro.add', { comp: comp.id }); if (id) actions.endGesture(); }}
        >
          + Macro
        </button>
      </div>
      {!macros.length && <p className="hint">No macros. Right-click any slider → "Map to a new macro", or add one here and map settings to it. A macro turns them all at once, and can be automated or played from MIDI like a slider.</p>}
      {macros.map((m) => {
        return (
          <div key={m.id} className="macro" data-macro={m.id}>
            <div className="macro-row">
              <input
                className="txt mname" aria-label="Macro name" title="The macro's name" value={m.name}
                onChange={(e) => tryRun('macro.set', { macro: m.id, name: e.target.value }, `mname:${m.id}`)} onBlur={() => actions.endGesture()}
              />
              <input
                type="range" className="mval" aria-label={`${m.name} value`} min={0} max={1} step={0.01} value={m.value}
                title={`${m.name}: ${Math.round(m.value * 100)}%. Turns ${m.maps.length} setting${m.maps.length === 1 ? '' : 's'}. Right-click to automate it or learn MIDI`}
                onChange={(e) => tryRun('macro.set', { macro: m.id, value: +e.target.value }, `mval:${m.id}`)} onPointerUp={() => actions.endGesture()}
                onContextMenu={(e) => { e.preventDefault(); store.setState({ menu: { x: e.clientX, y: e.clientY, target: { macro: m.id } } }); }}
              />
              <output>{Math.round(m.value * 100)}%</output>
              <button type="button" className="tb" title="Remove this macro (its settings stay where it left them)" onClick={() => tryRun('macro.remove', { macro: m.id })}>✕</button>
            </div>
            {m.maps.map((map, i) => (
              <div key={i} className="macro-map" title="A setting this macro turns: from lo (at 0) to hi (at 1), as a share of the setting's range">
                <span className="mtarget">{targetLabel(project, comp, map.target)}</span>
                <input
                  type="number" aria-label="Low end" title="Where the setting sits when the macro is at 0 (% of its range)" min={0} max={100} step={1} value={Math.round(map.lo * 100)}
                  onChange={(e) => tryRun('macro.map', { macro: m.id, target: map.target, lo: Math.max(0, Math.min(1, +e.target.value / 100)) }, `mlo:${m.id}:${i}`)} onBlur={() => actions.endGesture()}
                />
                <span className="arrow">→</span>
                <input
                  type="number" aria-label="High end" title="Where the setting sits when the macro is at 1 (% of its range)" min={0} max={100} step={1} value={Math.round(map.hi * 100)}
                  onChange={(e) => tryRun('macro.map', { macro: m.id, target: map.target, hi: Math.max(0, Math.min(1, +e.target.value / 100)) }, `mhi:${m.id}:${i}`)} onBlur={() => actions.endGesture()}
                />
                <button type="button" className="tb" title="Unmap this setting (it stays where the macro left it)" onClick={() => tryRun('macro.unmap', { macro: m.id, target: map.target })}>✕</button>
              </div>
            ))}
            {!m.maps.length && <p className="hint small">Nothing mapped yet: right-click a slider → "Map to macro".</p>}
          </div>
        );
      })}
    </section>
  );
}
