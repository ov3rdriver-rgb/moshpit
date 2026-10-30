// End-to-end audio test: stems on separate audio tracks, waveforms, tempo detection, playback on the audio clock,
// mute/solo, an export with the stems mixed, and save/reopen.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const ffdir = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`);
const exe = process.platform === 'win32' ? '.exe' : '';
const ffmpeg = join(ffdir, 'ffmpeg' + exe), ffprobe = join(ffdir, 'ffprobe' + exe);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-audio-'));
const packaged = process.env.MOSHPIT_EXE;
const shots = process.env.MOSHPIT_SHOTS;

// Two 6 s stems at 128 BPM: a kick-like low thump on every beat (with a soft attack, so it has no high end), and a hat-like click on the off-beats.
const kick = join(dir, 'kick.wav'), hats = join(dir, 'hats.wav');
execFileSync(ffmpeg, ['-v', 'error', '-y', '-f', 'lavfi', '-i', "aevalsrc='0.9*sin(2*PI*60*t)*(1-exp(-300*mod(t,60/128)))*exp(-30*mod(t,60/128))':s=48000:d=6", kick]);
execFileSync(ffmpeg, ['-v', 'error', '-y', '-f', 'lavfi', '-i', "aevalsrc='0.5*sin(2*PI*7000*t)*lt(mod(t+30/128,60/128),0.02)':s=48000:d=6", hats]);

const launch = (args = []) =>
  electron.launch({
    ...(packaged ? { executablePath: packaged } : {}),
    args: packaged ? args : [root, ...args],
    env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: [kick, hats].join('|') },
  });
const menu = (app, cmd) => app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);
const state = (page, fn) => page.evaluate(`(${fn})(window.__moshpitState())`);
const rendered = (page) => page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });

const t0 = Date.now();
let app = await launch();
try {
  const page = await app.firstWindow();
  page.on('console', (m) => m.type() === 'error' && console.log('renderer error:', m.text().slice(0, 300)));
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  await rendered(page);

  // Audio files go to the bin (they don't replace the sample pictures).
  await menu(app, 'addImages');
  await page.waitForFunction(() => window.__moshpitState().project.media.filter((m) => m.audio).length === 2);
  await page.waitForFunction(() => Object.keys(window.__moshpitState().audioReady).length === 2, null, { timeout: 30000 });

  // Two audio tracks; each stem on its own.
  await page.click('button:text-is("+ Audio")');
  await page.click('button:text-is("+ Audio")');
  const lanes = page.locator('.alane');
  assert.equal(await lanes.count(), 2);
  await page.click('[role="tab"] >> text=Media');
  const items = page.locator('.bitem[data-media]');
  const names = await items.allTextContents();
  // Playwright's synthetic HTML5 drag occasionally misses while the bin re-renders, so retry a drop that didn't land.
  const dropOn = async (name, lane, count) => {
    for (let i = 0; i < 3 && (await page.locator('.aclip').count()) < count; i++) {
      await items.nth(names.findIndex((n) => n.includes(name))).dragTo(lanes.nth(lane), { targetPosition: { x: 1, y: 10 } });
      await page.waitForTimeout(300);
    }
    await page.waitForFunction((n) => document.querySelectorAll('.aclip').length === n, count);
  };
  await dropOn('kick', 0, 1);
  await dropOn('hats', 1, 2);
  // A still comp takes the first audio's length (6 s at 30 fps).
  assert.equal(await state(page, (s) => s.project.comps[0].frames), 180);
  // Waveforms are drawn.
  const inked = await page.evaluate(() => [...document.querySelectorAll('.aclip canvas')].map((c) => {
    const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
    let n = 0;
    for (let i = 3; i < d.length; i += 4) if (d[i]) n++;
    return n;
  }));
  assert.ok(inked.every((n) => n > 100), `waveforms drawn: ${inked}`);

  // Detect tempo from the kick stem.
  await page.locator('.aclip').first().click({ position: { x: 4, y: 10 } });
  await page.click('button:text-is("Detect")');
  const tempo = await state(page, (s) => s.project.tempo);
  console.log(`detected ${tempo.bpm} BPM, offset ${tempo.offset}s`);
  assert.ok(Math.abs(tempo.bpm - 128) < 1, `tempo ${tempo.bpm}`);
  assert.ok(tempo.offset < 0.04, `offset ${tempo.offset}`);
  assert.ok((await page.locator('.bitem', { hasText: 'kick.wav' }).textContent()).includes('in 1 clip'), 'bin counts audio clips');
  // Right-click an audio bin item: BPM and key, and a detect item that sets the tempo and names the key.
  assert.match(await page.locator('.bitem', { hasText: 'kick.wav' }).textContent(), /12[78](\.\d)? BPM/, 'bin shows the BPM');
  await page.locator('.bitem', { hasText: 'hats.wav' }).click({ button: 'right' });
  const info = await page.locator('[data-music]').textContent();
  assert.match(info, /BPM/, info);
  await page.click('button:has-text("Detect BPM & key")');
  assert.match(await page.textContent('#status'), /^Tempo [\d.]+ BPM, key [A-G][♯♭]? (major|minor) from hats\.wav/, await page.textContent('#status'));
  // The same menu on an audio clip.
  await page.locator('.aclip').first().click({ button: 'right', position: { x: 20, y: 12 } });
  await page.locator('[data-music]').waitFor();
  await page.keyboard.press('Escape');
  if (shots) await page.screenshot({ path: join(shots, 'audio.png') });

  // Playback runs on the audio clock.
  await page.keyboard.press('Home');
  await page.evaluate(() => document.querySelector('#play').click());
  await page.waitForTimeout(1500);
  const ctx = await page.evaluate(() => ({ frame: window.__moshpitState().frame, audio: window.__moshpitAudio?.(), player: window.__moshpitPlayer?.() }));
  console.log(JSON.stringify(ctx));
  await page.evaluate(() => document.querySelector('#play').click());
  console.log(`played to frame ${ctx.frame} in 1.5 s with audio`);
  assert.ok(ctx.frame > 25, 'playback advanced with audio');

  // Fades: drag the kick's top-right handle left for a fade-out, set a fade-in by command; the waveform follows.
  {
    await page.click('.tlbar >> text=Fit'); // the 6 s clip is wider than the window at the default zoom
    const kick = page.locator('.aclip').first(), fo = kick.locator('.fh.fadeOut');
    await fo.scrollIntoViewIfNeeded();
    const h = await fo.boundingBox();
    await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
    await page.mouse.down();
    await page.mouse.move(h.x + h.width / 2 - 80, h.y + h.height / 2, { steps: 6 });
    await page.mouse.up();
    const clip = () => state(page, (s) => s.project.comps[0].audio[0].clips[0]);
    assert.ok((await clip()).fadeOut > 5, `fade out ${(await clip()).fadeOut} frames`);
    await page.evaluate((id) => window.__moshpitRun('audio.setClip', { clip: id, fadeIn: 30 }), (await clip()).id);
    assert.equal((await clip()).fadeIn, 30);
    // The envelope shapes the waveform: the first columns are quieter than the middle.
    const cols = await page.evaluate(() => {
      const c = document.querySelector('.aclip canvas'), x = c.getContext('2d');
      const ink = (col) => { const d = x.getImageData(col, 0, 1, c.height).data; let n = 0; for (let i = 3; i < d.length; i += 4) if (d[i] > 200) n++; return n; };
      return [ink(1), ink(Math.floor(c.width / 2))];
    });
    assert.ok(cols[0] < cols[1], `faded start ${cols[0]} < middle ${cols[1]}`);
  }

  // Mute the hats; export H.264 with the tracks mixed, and check the soundtrack.
  await page.locator('.trow.audio').nth(1).locator('button[title^="Mute"]').click();
  assert.equal(await state(page, (s) => s.project.comps[0].audio[1].mute), true);
  await page.selectOption('#format', 'h264');
  await page.selectOption('#exportAudio', 'tracks');
  await page.click('#export');
  await page.waitForFunction(() => document.querySelector('.job')?.dataset.state === 'done' || document.querySelector('.job')?.dataset.state === 'failed', null, { timeout: 120000 });
  assert.equal(await page.locator('.job').first().getAttribute('data-state'), 'done', await page.locator('.job').first().textContent());
  const mp4 = join(dir, (await state(page, (s) => s.jobs[0].name)));
  const a = JSON.parse(execFileSync(ffprobe, ['-v', 'error', '-select_streams', 'a:0', '-show_entries', 'stream=codec_name,duration', '-of', 'json', mp4]).toString()).streams[0];
  console.log(`export soundtrack: ${a.codec_name}, ${a.duration}s`);
  assert.equal(a.codec_name, 'aac');
  assert.ok(Math.abs(Number(a.duration) - 6) < 0.2);
  // The kick is in, the hats are out: low end loud, 7 kHz quiet.
  // Peak level (dB) of the soundtrack through a filter; volumedetect reports on stderr.
  const db = (filter) => {
    const r = spawnSync(ffmpeg, ['-hide_banner', '-i', mp4, '-vn', '-af', `${filter},volumedetect`, '-f', 'null', '-'], { encoding: 'utf8' });
    return Number(/max_volume: (-?[\d.]+)/.exec(r.stderr)?.[1] ?? -99);
  };
  const low = db('lowpass=f=200'), high = db('highpass=f=5000');
  console.log(`low end ${low} dB, 7 kHz ${high} dB`);
  assert.ok(low > -12, 'kick present');
  assert.ok(high < low - 25, 'muted hats absent');
  // The fade-in is in the export: the first half second is quieter than the next.
  const head = db('atrim=0:0.4'), body = db('atrim=1.5:3');
  console.log(`faded head ${head} dB, body ${body} dB`);
  assert.ok(head < body - 3, 'fade-in exported');

  await menu(app, 'save');
  await page.waitForFunction(() => /^Saved/.test(document.querySelector('#status')?.textContent ?? ''));
  const file = JSON.parse(await readFile(join(dir, 'Untitled.mosh'), 'utf8'));
  assert.equal(file.version, 6);
  assert.equal(file.comps[0].audio.length, 2);
} finally {
  await app.close();
}

app = await launch([join(dir, 'Untitled.mosh')]);
try {
  const page = await app.firstWindow();
  await page.waitForFunction(() => document.querySelectorAll('.aclip').length === 2, null, { timeout: 30000 });
  await page.waitForFunction(() => Object.keys(window.__moshpitState().audioReady).length === 2, null, { timeout: 30000 });
  assert.deepEqual(await state(page, (s) => s.project.comps[0].audio.map((t) => [t.clips.length, t.mute])), [[1, false], [1, true]]);
} finally {
  await app.close();
}

await rm(dir, { recursive: true, force: true });
console.log(`audio e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
