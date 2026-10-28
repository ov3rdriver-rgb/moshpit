// Help → Report a bug (the renderer half): keeps the last errors and warnings, and gathers the project, the app
// state and the current frame for main/bugreport.ts to save.
import { toFile } from '@moshpit/project';
import { errMsg, finalFrames, render, setStatus } from './controller';
import { currentComp, store } from './store';

const recent: string[] = [];
const keep = (line: string) => {
  recent.push(`${new Date().toISOString()} ${line}`);
  if (recent.length > 200) recent.shift();
};

/** Start collecting errors and warnings (console, uncaught errors, rejected promises). */
export function collectErrors() {
  for (const level of ['error', 'warn'] as const) {
    const orig = console[level].bind(console);
    console[level] = (...args: unknown[]) => {
      keep(`${level}: ${args.map((a) => (a instanceof Error ? `${a.message}\n${a.stack}` : typeof a === 'string' ? a : JSON.stringify(a))).join(' ')}`);
      orig(...args);
    };
  }
  window.addEventListener('error', (e) => keep(`uncaught: ${e.message} (${e.filename}:${e.lineno})`));
  window.addEventListener('unhandledrejection', (e) => keep(`unhandled rejection: ${errMsg(e.reason)}`));
}

export async function reportBug() {
  const s = store.getState(), comp = currentComp(s);
  setStatus('Saving a bug report…', 'busy');
  const files: { name: string; text?: string; bytes?: Uint8Array }[] = [
    { name: 'project.mosh', text: JSON.stringify(toFile(s.project, (abs) => abs), null, 2) },
    {
      name: 'state.json',
      text: JSON.stringify({
        projectPath: s.projectPath, comp: comp.id, frame: s.frame, playing: s.playing, clip: s.clipId, tab: s.tab, status: s.status,
        preview: s.preview, jobs: s.jobs, live: s.liveStatus, performing: s.performing, undo: s.past.length, notes: s.notes,
      }, null, 2),
    },
    { name: 'errors.log', text: recent.join('\n') || '(no errors or warnings this session)' },
  ];
  try {
    const o = await render(s.project, comp.id, s.frame, comp.longSide, 'batch', true, finalFrames);
    files.push({ name: 'frame.png', bytes: new Uint8Array(o.data) });
  } catch (e) {
    files.push({ name: 'frame-error.txt', text: errMsg(e) });
  }
  try {
    const dir = await window.moshpit.saveBugReport(files);
    setStatus(`Bug report saved to ${dir}: attach the folder (zipped) when you report it`);
    return dir;
  } catch (e) {
    setStatus('Could not save the bug report: ' + errMsg(e), 'err');
    return undefined;
  }
}
