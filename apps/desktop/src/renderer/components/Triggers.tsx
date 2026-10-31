// Triggers on the Comp tab: on onsets, beats, bars or markers, reseed / toggle / gate an effect, step a clip
// through recipes, or resample a clip into itself.
import { clipChains, EFFECTS, graphChains, RECIPES, TRIGGER_ACTIONS, TRIGGER_SOURCES, type Trigger } from '@moshpit/engine';
import { tryRun } from '../controller';
import { actions, currentComp, useApp } from '../store';

const ACTION_TIP: Record<string, string> = {
  reseed: 'Reseed: the effect re-rolls its randomness on every hit',
  toggle: 'Toggle: each hit switches the effect on or off',
  gate: 'Gate: the effect is on for a few frames after each hit, off otherwise',
  recipe: 'Recipe: each hit loads the next recipe into the clip',
  resample: 'Resample: each hit feeds the clip\'s output back into itself as a source',
  take: 'Take: each hit steps the clip to its next take (its kept seeds, from the Clip tab)',
};
const SOURCE_TIP: Record<string, string> = {
  onset: 'Onsets: hits detected in an audio track (kicks, snares, plucks)',
  'midi note': 'A MIDI note, live (a pad or key): fires as you play it, not in renders',
  osc: 'An OSC message to an address, live: fires as it arrives, not in renders',
  beat: 'Every beat of the comp tempo',
  bar: 'Every bar of the comp tempo',
  marker: 'Every timeline marker',
};

const set = (t: Trigger, o: Partial<Trigger>, gesture = false) => {
  tryRun('trigger.set', { trigger: t.id, set: o }, gesture ? `trigger:${t.id}` : null);
  if (!gesture) actions.endGesture();
};

export function TriggersPanel() {
  const comp = useApp(currentComp);
  const triggers = comp.triggers ?? [];
  const clips = comp.tracks.flatMap((t) => t.clips.map((k, i) => ({ id: k.id, name: `${t.name} · clip ${i + 1}`, chain: clipChains(k).flat() })));
  const effects = [
    ...clips.flatMap((k) => k.chain.map((f) => ({ id: f.id, name: `${k.name} · ${EFFECTS[f.type]?.label ?? f.type}` }))),
    ...comp.tracks.flatMap((t) => (t.chain ?? []).map((f) => ({ id: f.id, name: `${t.name} insert · ${EFFECTS[f.type]?.label ?? f.type}` }))),
    ...[...comp.finalChain, ...(comp.finalGraph ? graphChains(comp.finalGraph).flat() : [])].map((f) => ({ id: f.id, name: `Final · ${EFFECTS[f.type]?.label ?? f.type}` })),
  ];
  return (
    <section className="panel triggers">
      <div className="ph">
        <h2>Triggers</h2>
        <span className="aux">hits that act on the comp</span>
      </div>
      {!triggers.length && <p className="hint">No triggers. Add one to reseed, gate or switch things on the beat or on onsets.</p>}
      {triggers.map((t) => {
        const needsClip = t.action === 'recipe' || t.action === 'resample' || t.action === 'take';
        return (
          <div key={t.id} className={'trig' + (t.on ? '' : ' off')} data-trigger={t.id}>
            <div className="trig-row">
              <input type="checkbox" checked={t.on} title="Trigger on or off" onChange={(e) => set(t, { on: e.target.checked })} />
              <select aria-label="When" title={`When: ${SOURCE_TIP[t.source]}`} value={t.source} onChange={(e) => set(t, { source: e.target.value as Trigger['source'] })}>
                {TRIGGER_SOURCES.map((s) => <option key={s} value={s} title={SOURCE_TIP[s]}>on {s}</option>)}
              </select>
              {t.source === 'midi note' && (
                <>
                  <input type="number" aria-label="MIDI note" title="The note (0–127); empty: any note" min={0} max={127} placeholder="any note" value={t.note ?? ''} onChange={(e) => set(t, { note: e.target.value === '' ? undefined : +e.target.value }, true)} onBlur={() => actions.endGesture()} />
                  <input type="number" aria-label="MIDI channel" title="The channel (1–16); empty: any" min={1} max={16} placeholder="any ch" value={t.channel ?? ''} onChange={(e) => set(t, { channel: e.target.value === '' ? undefined : +e.target.value }, true)} onBlur={() => actions.endGesture()} />
                </>
              )}
              {t.source === 'osc' && (
                <input type="text" aria-label="OSC address" title="The OSC address that fires it" value={t.address ?? ''} onChange={(e) => set(t, { address: e.target.value }, true)} onBlur={() => actions.endGesture()} />
              )}
              {t.source === 'onset' && (
                <select aria-label="Audio track" title="Which audio track's onsets" value={t.track ?? ''} onChange={(e) => set(t, { track: e.target.value || undefined })}>
                  <option value="">first audio track</option>
                  {comp.audio.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
                  <option value="live" title="The live audio input (fires live, not in renders)">Live input</option>
                </select>
              )}
              <button type="button" className="btn mini" title="Remove this trigger" onClick={() => tryRun('trigger.remove', { trigger: t.id })}>✕</button>
            </div>
            <div className="trig-row">
              <select aria-label="Action" title={`Do: ${ACTION_TIP[t.action]}`} value={t.action} onChange={(e) => set(t, { action: e.target.value as Trigger['action'] })}>
                {TRIGGER_ACTIONS.map((a) => <option key={a} value={a} title={ACTION_TIP[a]}>{a}</option>)}
              </select>
              {needsClip ? (
                <select aria-label="Clip" title="The clip it acts on" value={t.clip ?? ''} onChange={(e) => set(t, { clip: e.target.value || undefined })}>
                  <option value="">choose a clip…</option>
                  {clips.map((k) => <option key={k.id} value={k.id}>{k.name}</option>)}
                </select>
              ) : (
                <select aria-label="Effect" title="The effect it acts on" value={t.effect ?? ''} onChange={(e) => set(t, { effect: e.target.value || undefined })}>
                  <option value="">choose an effect…</option>
                  {effects.map((f) => <option key={f.id} value={f.id}>{f.name}</option>)}
                </select>
              )}
            </div>
            <div className="trig-row nums">
              <label title="Fire on every Nth event (2 is every other one)">
                every <input type="number" min={1} max={64} value={t.every} onChange={(e) => set(t, { every: +e.target.value }, true)} onBlur={() => actions.endGesture()} />
              </label>
              <label title="The chance each event fires (seeded, so renders repeat)">
                chance <input type="number" min={0} max={1} step={0.05} value={t.chance} onChange={(e) => set(t, { chance: +e.target.value }, true)} onBlur={() => actions.endGesture()} />
              </label>
              {t.action === 'gate' && (
                <label title="How many frames the effect stays on after each hit">
                  hold <input type="number" min={1} max={240} value={t.hold ?? 4} onChange={(e) => set(t, { hold: +e.target.value }, true)} onBlur={() => actions.endGesture()} />
                </label>
              )}
            </div>
            {t.action === 'recipe' && (
              <div className="trig-recipes" title="The recipes it steps through, one per hit">
                {Object.keys(RECIPES).map((r) => {
                  const on = t.recipes?.includes(r) ?? false;
                  return (
                    <label key={r}>
                      <input type="checkbox" checked={on} onChange={() => set(t, { recipes: on ? t.recipes!.filter((x) => x !== r) : [...(t.recipes ?? []), r] })} /> {r}
                    </label>
                  );
                })}
              </div>
            )}
          </div>
        );
      })}
      <button type="button" className="btn" title="Add a trigger: on beats, bars, onsets or markers, act on an effect or a clip" onClick={() => tryRun('trigger.add', { comp: comp.id, trigger: { effect: effects[0]?.id } })}>
        + Trigger
      </button>
    </section>
  );
}
