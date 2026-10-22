// Path helpers that work on both Windows and POSIX paths without Node (the renderer has no `path` module).

const isWin = (p: string) => /^[a-zA-Z]:[\\/]/.test(p) || p.startsWith('\\\\');
const parts = (p: string) => p.split(/[\\/]+/).filter((s, i) => s !== '' || i === 0);
const lastSep = (p: string) => Math.max(p.lastIndexOf('/'), p.lastIndexOf('\\'));

export function dirname(p: string): string {
  const i = lastSep(p);
  return i <= 0 ? p.slice(0, i + 1) : p.slice(0, i);
}

export function basename(p: string): string {
  return p.slice(lastSep(p) + 1);
}

/** Relative path from directory `from` to file `to`, with forward slashes. Absolute `to` if they are on different drives. */
export function relative(from: string, to: string): string {
  const win = isWin(from) || isWin(to);
  const norm = (s: string) => (win ? s.toLowerCase() : s);
  const a = parts(from),
    b = parts(to);
  if (win && norm(a[0]) !== norm(b[0])) return to.replace(/\\/g, '/');
  let i = 0;
  while (i < a.length && i < b.length && norm(a[i]) === norm(b[i])) i++;
  return [...a.slice(i).map(() => '..'), ...b.slice(i)].join('/');
}

/** Resolve a project-relative path against the project's directory, using the directory's separator. */
export function resolve(dir: string, rel: string): string {
  if (isWin(rel) || rel.startsWith('/')) return rel;
  const out = parts(dir);
  for (const seg of rel.split(/[\\/]+/)) {
    if (seg === '..') out.pop();
    else if (seg !== '.' && seg !== '') out.push(seg);
  }
  return out.join(isWin(dir) ? '\\' : '/');
}
