import { theme, paintTheme, isPalette, type ThemeChoice } from '../../src/lib/themePaint.svelte';
import { validThemes } from '../../src/lib/customThemes';
import { validBackgrounds, validCards } from '../../src/lib/background';
import { accountPhone, type AccountAppearance, type Phone } from './phone';

/** Starts from the phone's defaults on every record adoption. */
export function adoptAppearance(value: AccountAppearance) {
  const look = value.look ?? {};
  theme.choice = ['light', 'dark', 'system'].includes(String(look.appearance)) ? look.appearance as ThemeChoice : 'system';
  theme.look = look.look === 'terminal' ? 'terminal' : 'modern';
  theme.themes = validThemes(Object.fromEntries(value.themes.map(t => [t.name, t.fields])));
  theme.palette = isPalette(look.palette) ? look.palette : 'teal';
  theme.backgrounds = validBackgrounds(look.backgrounds);
  theme.cards = validCards(look.cards);
  paintTheme();
}

/** Paints the phone's defaults after leaving an account. */
export function clearAppearance() {
  adoptAppearance({ look: null, themes: [] });
}

/** Reads on unlock and after the follower changes the sealed cache. */
export function followAppearance(source: Phone): () => void {
  const phone = accountPhone(source);
  let stopped = false;
  let stop = () => {};
  let requested = 0;
  async function read() {
    if (stopped) return;
    const request = ++requested;
    try {
      const value = await phone.appearance();
      if (!stopped && request === requested) adoptAppearance(value);
    } catch {
      // Unlock or the next cache change tries again.
    }
  }
  void phone.onAppearance(() => void read()).then((unlisten) => {
    if (stopped) return unlisten();
    stop = unlisten;
    void read();
  });
  return () => {
    stopped = true;
    stop();
  };
}
