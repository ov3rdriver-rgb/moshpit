// A size-capped LRU cache for render stages: the frame after each step of a chain, keyed by everything upstream
// of it. A host keeps one per render worker, so editing effect #5 doesn't re-run #1–#4, and temporal effects find
// earlier frames already rendered.
import { hashStr } from './rng';

export class StageCache {
  private map = new Map<string, { value: unknown; bytes: number }>();
  private used = 0;
  hits = 0;
  misses = 0;

  constructor(public maxBytes: number) {}

  get<T>(key: string): T | undefined {
    const e = this.map.get(key);
    if (!e) {
      this.misses++;
      return undefined;
    }
    this.hits++;
    this.map.delete(key);
    this.map.set(key, e);
    return e.value as T;
  }

  set(key: string, value: unknown, bytes: number) {
    const old = this.map.get(key);
    if (old) {
      this.used -= old.bytes;
      this.map.delete(key);
    }
    if (bytes > this.maxBytes) return;
    this.map.set(key, { value, bytes });
    this.used += bytes;
    while (this.used > this.maxBytes) {
      const [k, e] = this.map.entries().next().value!;
      this.map.delete(k);
      this.used -= e.bytes;
    }
  }

  get bytes() {
    return this.used;
  }

  clear() {
    this.map.clear();
    this.used = 0;
  }
}

/** Chain a key with more inputs. */
export function stageKey(prev: string, ...parts: unknown[]) {
  const s = prev + '|' + JSON.stringify(parts);
  // Two 32-bit hashes: collisions across a cache's few thousand entries are vanishingly unlikely.
  return hashStr(s).toString(36) + '.' + hashStr('~' + s).toString(36);
}
