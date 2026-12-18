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

/** Reads the sealed cache while the account reader follows its feed. */
export function followAppearance(source: Phone): () => void {
  const phone = accountPhone(source);
  let stopped = false;
  let pending = false;
  async function read() {
    if (pending || stopped) return;
    pending = true;
    try {
      const value = await phone.appearance();
      if (!stopped) adoptAppearance(value);
    } catch { /* The next unlocked read retries the account cache. */ }
    finally { pending = false; }
  }
  void read();
  const timer = setInterval(() => void read(), 2000);
  return () => { stopped = true; clearInterval(timer); adoptAppearance({ look: null, themes: [] }); };
}
