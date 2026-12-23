// Puts otto's theme color on the page: mica's accents.css has the colors, and
// `data-mica-accent` on <html> names the one to use. The setting comes a
// moment after the page starts, so each browser also remembers the one to
// start in.

import { accents, type Accent } from 'mica';

const KEY = 'otto.themeColor';

export function isAccent(name: unknown): name is Accent {
  return (accents as readonly unknown[]).includes(name);
}

/** The color this browser starts in: mica's own until he picks one. */
export function lastTheme(storage: Pick<Storage, 'getItem'> = localStorage): Accent {
  const saved = storage.getItem(KEY);
  return isAccent(saved) ? saved : 'blue';
}

/** Shows the whole app in a color. */
export function showTheme(color: Accent): void {
  document.documentElement.dataset.micaAccent = color;
  paintBars();
}

/** Remembers the color this browser starts in next time. */
export function keepTheme(color: Accent, storage: Pick<Storage, 'setItem'> = localStorage): void {
  storage.setItem(KEY, color);
}

/** Gives the browser's own bars the color behind the page, for light and for dark. */
function paintBars(): void {
  const probe = document.createElement('i');
  probe.style.color = 'var(--mica-frame)';
  document.documentElement.append(probe);
  for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
    // The built CSS switches on data-theme, not on color-scheme alone.
    probe.dataset.theme = meta.getAttribute('media')?.includes('dark') ? 'dark' : 'light';
    const color = getComputedStyle(probe).color;
    if (color.startsWith('rgb')) meta.content = color;
  }
  probe.remove();
}
