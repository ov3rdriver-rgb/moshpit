// Command-line jobs, run in the app's hidden window (main/cli.ts starts it): render, variations and batch, with
// the same engine, workers and encoders as the app.
import { RECIPES, type Comp } from '@moshpit/engine';
import type { ExportFormat } from '@moshpit/media/types';
import { newProject, runCommand, type Project } from '@moshpit/project';
import type { CliJob } from '../shared/api';
import { basename } from '../shared/paths';
import { errMsg, finalFrames, loadProject, MAX_EXPORT, render } from './controller';
import { exportTo } from './exporter';
import { registerMedia } from './media';
import { store } from './store';

const log = (line: string) => window.moshpit.cliLog(line);

/** The export format a file name asks for. A name with %d (e.g. name_%05d.png) is a PNG sequence. */
function formatFor(out: string): ExportFormat | 'png' {
  if (/%\d*d/.test(out)) return 'png-seq';
  const ext = out.split('.').pop()!.toLowerCase();
  const f = ({ png: 'png', mp4: 'h264', mov: 'prores4444', webm: 'vp9', gif: 'gif' } as const)[ext as 'png'];
  if (!f) throw new Error(`Can't tell the format of "${basename(out)}": use .png, .mp4, .mov, .webm, .gif or name_%05d.png.`);
  return f;
}

/** Open a project for a job: every media item must be found, and audio analysis must be ready. */
async function open(path: string, compName?: string): Promise<{ project: Project; comp: Comp }> {
  const r = await loadProject(path, await window.moshpit.readText(path));
  if (!r) throw new Error(`Could not open ${basename(path)}: ${store.getState().status.text}`);
  if (r.missing.length) throw new Error(`Missing media: ${r.missing.join(', ')}. Relink it in the app first.`);
  await r.audio;
  const project = store.getState().project;
  const comp = compName
    ? project.comps.find((c) => c.id === compName || c.name.toLowerCase() === compName.toLowerCase())
    : project.comps.find((c) => c.id === project.mainComp);
  if (!comp) throw new Error(`No comp "${compName}". Comps: ${project.comps.map((c) => c.name).join(', ')}.`);
  return { project, comp };
}

const sizeFor = (comp: Comp, size?: number) => Math.min(MAX_EXPORT, size || comp.longSide);

async function png(project: Project, comp: Comp, frame: number, size: number, out: string) {
  const o = await render(project, comp.id, Math.min(frame, comp.frames - 1), size, 'batch', true, finalFrames);
  await window.moshpit.cliWrite(out, new Uint8Array(o.data));
  log(`wrote ${out} (${o.width}×${o.height})`);
}

async function renderJob(job: Extract<CliJob, { command: 'render' }>) {
  const { project, comp } = await open(job.project, job.comp);
  const format = formatFor(job.out), size = sizeFor(comp, job.size);
  if (format === 'png') return png(project, comp, job.frame ?? 0, size, job.out);
  const range = job.range ?? { in: 0, out: comp.frames };
  if (range.out <= range.in || range.out > comp.frames) throw new Error(`--range must be inside 0-${comp.frames}.`);
  log(`rendering ${comp.name}: frames ${range.in}-${range.out} at ${size}px → ${job.out}`);
  let last = -1;
  const t0 = performance.now();
  await exportTo({ project, compId: comp.id, format, long: size, range, out: job.out }, (done, of) => {
    const pct = Math.floor((done / of) * 10) * 10;
    if (pct > last) log(`  ${pct}% (${done}/${of})`);
    last = Math.max(last, pct);
  });
  log(`wrote ${job.out} in ${((performance.now() - t0) / 1000).toFixed(1)} s`);
}

async function variationsJob(job: Extract<CliJob, { command: 'variations' }>) {
  const { project, comp } = await open(job.project, job.comp);
  const size = sizeFor(comp, job.size);
  for (let i = 0; i < job.count; i++) {
    // Seeds spread from the comp's own, so a run is repeatable.
    const seed = (comp.seed + i * 7919) % 1000000;
    const p = { ...project, comps: project.comps.map((c) => (c.id === comp.id ? { ...c, seed } : c)) };
    await png(p, comp, job.frame ?? 0, size, `${job.out}/variation-${seed}.png`);
  }
}

async function batchJob(job: Extract<CliJob, { command: 'batch' }>) {
  if (!(job.recipe in RECIPES)) throw new Error(`No recipe "${job.recipe}". Recipes: ${Object.keys(RECIPES).join(', ')}.`);
  const files = await window.moshpit.cliImages(job.input);
  if (!files.length) throw new Error(`No images in ${job.input}.`);
  log(`batch: ${files.length} image${files.length === 1 ? '' : 's'} × ${job.count} with "${job.recipe}"`);
  for (const path of files) {
    const bytes = await window.moshpit.readFile(path);
    if (!bytes) throw new Error(`Could not read ${path}.`);
    const ref = await registerMedia(bytes, basename(path), 'file', path);
    let p = newProject([ref]);
    p = runCommand(p, 'recipe.apply', { clip: p.comps[0].tracks[0].clips[0].id, recipe: job.recipe }).project;
    const comp = p.comps[0], stem = basename(path).replace(/\.[^.]+$/, '');
    for (let i = 0; i < job.count; i++) {
      const seed = (comp.seed + i * 7919) % 1000000;
      const pi = { ...p, comps: [{ ...comp, seed }] };
      await png(pi, pi.comps[0], 0, sizeFor(comp, job.size), `${job.out}/${stem}-${i + 1}.png`);
    }
  }
}

/** Run a job, then tell main to exit (0 on success). */
export async function runCliJob(job: CliJob) {
  try {
    if (job.command === 'render') {
      await renderJob(job);
      // Watch mode: re-render whenever the project or its media change, until stopped (Ctrl+C).
      while (job.watch) {
        const media = store.getState().project.media.flatMap((m) => (m.path ? [m.path] : []));
        log('watching for changes (Ctrl+C to stop)…');
        const changed = await window.moshpit.cliWaitChange([job.project, ...media]);
        log(`${basename(changed)} changed`);
        try {
          await renderJob(job);
        } catch (e) {
          log(`render failed: ${errMsg(e)}`);
        }
      }
    } else if (job.command === 'variations') await variationsJob(job);
    else await batchJob(job);
    window.moshpit.cliDone(0);
  } catch (e) {
    window.moshpit.cliDone(1, `moshpit: ${errMsg(e)}`);
  }
}
