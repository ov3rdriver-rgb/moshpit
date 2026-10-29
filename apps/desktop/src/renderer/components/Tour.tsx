// Help → Walkthrough: an optional step-by-step tour that points at the real controls. Each step can tick itself off
// when you've done it; you can skip ahead or leave at any time. New users are offered it once (Offer).
import { useEffect, useState } from 'react';
import { placeSamples } from '../controller';
import { currentComp, store, useApp } from '../store';

type Step = { title: string; text: string; target?: string; done?: () => boolean; action?: { label: string; run: () => void } };

const $ = (sel: string) => document.querySelector<HTMLElement>(sel);
const project = () => store.getState().project;
const seed = () => currentComp(store.getState()).seed;
let seed0 = 0, fx0 = 0;
const fxCount = () => project().comps.reduce((n, c) => n + c.tracks.reduce((m, t) => m + t.clips.reduce((k, x) => k + x.chain.length, 0), 0), 0);

const STEPS: Step[] = [
  { title: 'Welcome to Moshpit', text: 'This takes about three minutes. Each step points at a control: try it, and the step ticks itself off. Skip any step with Next, or leave with ✕. Nothing you have is at risk: it only edits this project.' },
  {
    title: 'Bring some pictures', target: '.rack',
    text: 'Drag a few images or a video from Explorer anywhere onto the window, or make a solid, gradient or text from the Media tab. No pictures handy? The button below drops in three generated ones.',
    done: () => project().media.length > 0,
    action: { label: 'Use sample pictures', run: () => void placeSamples() },
  },
  { title: 'Try a recipe', target: '#recipe', text: 'Recipes load a whole look. Pick one from this menu, then try a couple more.' },
  {
    title: 'Reroll it', target: '#seed',
    text: 'Most effects are random. Press R (with the mouse over the app, not a text box) to reseed and get a new take. Press it a few times.',
    done: () => seed() !== seed0,
  },
  {
    title: 'Add an effect', target: 'select[aria-label="Add effect"]',
    text: 'Clip tab: this is the selected clip’s effect chain. Add an effect from this menu at the bottom, then drag its sliders. Point at anything for an explanation in the Info box (bottom left).',
    done: () => fxCount() > fx0,
  },
  {
    title: 'Make it move', target: '.wavebtn',
    text: 'Every slider has a ∿ button: click one to sweep that setting with an LFO. Then press Space to play. A still picture becomes a 4-second loop when you play it.',
    done: () => !!$('.wavebtn.on'),
  },
  {
    title: 'Add music', target: '#bpm',
    text: 'Click + Audio below the timeline and drop a song or stem on it. Detect finds the tempo, so snapping, LFOs and triggers lock to the beat. (Skip if you have no audio handy.)',
    done: () => project().comps.some((c) => c.audio.some((t) => t.clips.length > 0)),
  },
  {
    title: 'Automate a setting', target: '.fx .prm',
    text: 'Right-click any slider → Automate with a curve. A purple clip appears on the timeline: click it, then click inside it to add points and drag them. Or choose Automate from audio to follow the music.',
    done: () => project().comps.some((c) => c.automation.length > 0),
  },
  { title: 'Export', target: '#export', text: 'Pick a size and format here (PNG up to 8K, or MP4, WebM, GIF and ProRes for moving pieces), then Export.' },
  { title: 'That’s the basics', text: 'More in Help → Quick Guide (F1). If anything breaks or confuses you, Help → Report a Bug… saves a folder with what’s needed to fix it: please send it along with a sentence on what you were doing. Thanks for testing!' },
];

/** The walkthrough card and the highlight around its target. */
export function Tour() {
  const step = useApp((s) => s.tour);
  const [, tick] = useState(0);
  useEffect(() => {
    if (step === null) return;
    const id = setInterval(() => tick((n) => n + 1), 300);
    return () => clearInterval(id);
  }, [step]);
  useEffect(() => {
    if (step === 0) {
      seed0 = seed();
      fx0 = fxCount();
    }
  }, [step]);
  if (step === null) return null;
  const s = STEPS[step], el = s.target ? $(s.target) : null, r = el?.getBoundingClientRect();
  const done = s.done?.() ?? false;
  const go = (n: number) => store.setState({ tour: n < 0 || n >= STEPS.length ? null : n });
  return (
    <>
      {r && r.width > 0 && <div className="tour-ring" style={{ left: r.left - 4, top: r.top - 4, width: r.width + 8, height: r.height + 8 }} />}
      <div className="tour" role="dialog" aria-label="Walkthrough">
        <div className="ph">
          <h2>{s.title}</h2>
          <span className="aux">{step + 1}/{STEPS.length}</span>
          <button type="button" className="btn mini" title="Leave the walkthrough (Help → Walkthrough brings it back)" onClick={() => go(-1)}>✕</button>
        </div>
        <p>{s.text}</p>
        {s.done && <p className={'tour-check' + (done ? ' ok' : '')}>{done ? '✓ Done' : 'Waiting for you… (or press Next)'}</p>}
        {s.target && !el && <p className="hint">That control isn’t on screen right now: it may be on another tab.</p>}
        <div className="srcactions">
          {s.action && !done && <button type="button" className="btn mini" onClick={s.action.run}>{s.action.label}</button>}
          {step > 0 && <button type="button" className="btn mini" onClick={() => go(step - 1)}>Back</button>}
          <button type="button" className={'btn mini' + (done || !s.done ? ' primary' : '')} onClick={() => go(step + 1)}>{step === STEPS.length - 1 ? 'Finish' : 'Next'}</button>
        </div>
      </div>
    </>
  );
}

const OFFERED = 'moshpit.tourOffered';

/** First launch only: offer the walkthrough (not in tests or command-line runs). */
export function TourOffer() {
  const [show, setShow] = useState(() => {
    try {
      return !window.moshpit.quiet && !localStorage.getItem(OFFERED);
    } catch {
      return false;
    }
  });
  if (!show) return null;
  const answer = (take: boolean) => {
    try {
      localStorage.setItem(OFFERED, '1');
    } catch {
      /* storage blocked: it just asks again next time */
    }
    setShow(false);
    if (take) store.setState({ tour: 0, tab: 'clip' });
  };
  return (
    <div className="tour" role="dialog" aria-label="Walkthrough offer">
      <div className="ph"><h2>New to Moshpit?</h2></div>
      <p>A 3-minute walkthrough shows the main moves (on your pictures, or three generated ones). You can leave it at any time, and it’s always in Help → Walkthrough.</p>
      <div className="srcactions">
        <button type="button" className="btn mini primary" onClick={() => answer(true)}>Take the walkthrough</button>
        <button type="button" className="btn mini" onClick={() => answer(false)}>No thanks</button>
      </div>
    </div>
  );
}
