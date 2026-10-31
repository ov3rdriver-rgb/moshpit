// The machine's installed fonts, for the Text generator: Chromium's Local Font Access API lists their family
// names (the main process grants the `local-fonts` permission). Without it, a few families every machine has.
import { store } from './store';

const FALLBACK = ['Impact', 'Arial Black', 'Arial', 'Georgia', 'Courier New', 'Verdana', 'Times New Roman', 'Trebuchet MS', 'sans-serif', 'serif', 'monospace'];

type LocalFont = { family: string };
type WithFonts = { queryLocalFonts?: () => Promise<LocalFont[]> };

export async function loadFonts() {
  let families: string[] = [];
  try {
    const q = (globalThis as WithFonts).queryLocalFonts;
    if (q) families = [...new Set((await q()).map((f) => f.family))];
  } catch (e) {
    console.warn('Installed fonts unavailable:', e);
  }
  if (!families.length) families = FALLBACK;
  families.sort((a, b) => a.localeCompare(b));
  store.setState({ fonts: families });
  return families;
}
