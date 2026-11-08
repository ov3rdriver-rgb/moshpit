// The native command layer's parity oracle (native/crates/commands): every runCommand the project tests (and
// oracle/commands.oracle.ts) make is recorded with the project before, the arguments, and the project after,
// the result or the error. Ids are made deterministic: crypto.randomUUID counts up, and each record notes the
// count it started at, so the Rust port replays it with the same ids.
import { mkdirSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { afterAll, expect } from 'vitest';
import { COMMANDS, TRACE } from '../src/commands';

const OUT = join(__dirname, '../../../native/crates/commands/tests/oracle');

let n = 0;
Object.defineProperty(globalThis.crypto, 'randomUUID', {
  configurable: true,
  writable: true,
  value: () => {
    const h = (n++).toString(16).padStart(10, '0');
    return `${h.slice(0, 8)}-${h.slice(8)}00-4000-8000-000000000000`;
  },
});

type Rec = { ids: number; before?: unknown; from?: number; name: string; args: unknown; after?: unknown; result?: unknown; error?: string };
const records: Rec[] = [];
/** Index of the record whose `after` is this JSON, so chained calls don't repeat the project. */
const seen = new Map<string, number>();
let depth = 0;

TRACE.on = (p, name, args, run) => {
  if (depth > 0) return run();
  const before = JSON.stringify(p), rec: Rec = { ids: n, name, args: JSON.parse(JSON.stringify(args)) };
  const from = seen.get(before);
  if (from !== undefined) rec.from = from;
  else rec.before = JSON.parse(before);
  depth++;
  try {
    const r = run();
    const after = JSON.stringify(r.project);
    rec.after = JSON.parse(after);
    if (r.result !== undefined) rec.result = JSON.parse(JSON.stringify(r.result));
    records.push(rec);
    seen.set(after, records.length - 1);
    return r;
  } catch (e) {
    rec.error = (e as Error).message;
    records.push(rec);
    throw e;
  } finally {
    depth--;
  }
};

afterAll(() => {
  const file = basename(expect.getState().testPath ?? 'unknown').replace(/\.(test|oracle)\.ts$/, '');
  mkdirSync(OUT, { recursive: true });
  writeFileSync(join(OUT, `${file}.json`), JSON.stringify(records));
  // The registry itself (names in order, descriptions, argument schemas), which the control API publishes.
  const list = Object.values(COMMANDS).map((d) => ({ name: d.name, description: d.description, args: d.args }));
  writeFileSync(join(OUT, 'registry.json'), JSON.stringify(list, null, 1));
});
