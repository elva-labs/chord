import { windowStorage } from "$lib/windowStorage";
import type { Settings } from "$lib/core";
import { rounded, roundedCards, validBackgrounds, validCards, type Background } from "$lib/background";
import { validThemes, type CustomTheme } from "$lib/customThemes";
import { persist } from "$lib/persist";
import {
  followContrast,
  isLook,
  isMono,
  isPalette,
  isSans,
  paintTheme,
  shownBackground,
  theme,
  type LookName,
  type MonoName,
  type SansName,
  type ThemeChoice,
} from "$lib/themePaint.svelte";

export * from "$lib/themePaint.svelte";

/**
 * The desktop's theme: the choice the window paints (see themePaint), kept
 * by the core for the machine and changed from the settings. The window
 * keeps a copy of its own as well, read before the core has answered, so
 * the first frame is painted in the colours the last one was.
 */

const KEY = "chord.theme";
const PALETTE_KEY = "chord.palette";
const LOOK_KEY = "chord.look";
const MONO_KEY = "chord.mono";
const SANS_KEY = "chord.sans";
const THEMES_KEY = "chord.themes";
const BACKGROUNDS_KEY = "chord.backgrounds";
const CARDS_KEY = "chord.cards";

export function loadTheme() {
  let stored: string | null = null;
  let palette: string | null = null;
  let look: string | null = null;
  let mono: string | null = null;
  let sans: string | null = null;
  try {
    stored = windowStorage.getItem(KEY);
    palette = windowStorage.getItem(PALETTE_KEY);
    look = windowStorage.getItem(LOOK_KEY);
    mono = windowStorage.getItem(MONO_KEY);
    sans = windowStorage.getItem(SANS_KEY);
    theme.themes = validThemes(JSON.parse(windowStorage.getItem(THEMES_KEY) ?? "{}"));
    theme.backgrounds = validBackgrounds(JSON.parse(windowStorage.getItem(BACKGROUNDS_KEY) ?? "{}"));
    theme.cards = validCards(JSON.parse(windowStorage.getItem(CARDS_KEY) ?? "{}"));
  } catch {
    // Storage can throw in a locked-down webview. The defaults hold.
  }
  if (stored === "light" || stored === "dark" || stored === "system") {
    theme.choice = stored;
  }
  if (isPalette(palette)) theme.palette = palette;
  if (isLook(look)) theme.look = look;
  if (isMono(mono)) theme.mono = mono;
  if (isSans(sans)) theme.sans = sans;
  followContrast();
  paintTheme();
}

/** Keeps the window's copy of a choice, for the first frame of the next
    start. A storage that refuses is not fatal: the core still has it. */
function remember(key: string, value: string) {
  try {
    windowStorage.setItem(key, value);
  } catch {
    // Non-fatal: the next start paints the defaults until the core answers.
  }
}

function rememberAll() {
  remember(THEMES_KEY, JSON.stringify(theme.themes));
  remember(BACKGROUNDS_KEY, JSON.stringify(theme.backgrounds));
  remember(CARDS_KEY, JSON.stringify(theme.cards));
  remember(KEY, theme.choice);
  remember(PALETTE_KEY, theme.palette);
  remember(LOOK_KEY, theme.look);
  remember(MONO_KEY, theme.mono);
  remember(SANS_KEY, theme.sans);
}

export function setPalette(palette: string) {
  if (!isPalette(palette)) return;
  theme.palette = palette;
  remember(PALETTE_KEY, palette);
  paintTheme();
  persist({ palette });
}

export function setLook(look: LookName) {
  theme.look = look;
  remember(LOOK_KEY, look);
  paintTheme();
  persist({ look });
}

export function setMono(mono: MonoName) {
  theme.mono = mono;
  remember(MONO_KEY, mono);
  paintTheme();
  persist({ terminalFont: mono });
}

export function setSans(sans: SansName) {
  theme.sans = sans;
  remember(SANS_KEY, sans);
  paintTheme();
  persist({ interfaceFont: sans });
}

export function setTheme(choice: ThemeChoice) {
  theme.choice = choice;
  remember(KEY, choice);
  paintTheme();
  persist({ appearance: choice });
}

/** Keeps a new set of the user's own themes, and the palette and the
    backgrounds with them when they move: one change, so a theme, its
    background and the choice of it arrive together. A palette naming a
    theme the set no longer has goes back to the default, and a theme taken
    away takes its background and its cards' share with it. */
export function setThemes(
  themes: Record<string, CustomTheme>,
  palette = theme.palette,
  backgrounds = theme.backgrounds,
) {
  const was = {
    palette: theme.palette,
    backgrounds: JSON.stringify(theme.backgrounds),
    cards: JSON.stringify(theme.cards),
  };
  const gone = Object.keys(theme.themes).filter((name) => !Object.hasOwn(themes, name));
  theme.themes = validThemes(themes);
  theme.palette = isPalette(palette) ? palette : "teal";
  theme.backgrounds = Object.fromEntries(
    Object.entries(validBackgrounds(backgrounds)).filter(([name]) => !gone.includes(name)),
  );
  theme.cards = Object.fromEntries(
    Object.entries(theme.cards).filter(([name]) => !gone.includes(name) && Object.hasOwn(theme.backgrounds, name)),
  );
  rememberAll();
  paintTheme();
  persist({
    themes: { ...theme.themes },
    ...(theme.palette === was.palette ? {} : { palette: theme.palette }),
    ...(JSON.stringify(theme.backgrounds) === was.backgrounds
      ? {}
      : { backgrounds: { ...theme.backgrounds } }),
    ...(JSON.stringify(theme.cards) === was.cards ? {} : { cards: { ...theme.cards } }),
  });
}

/** Takes one of the user's own themes away. */
export function deleteTheme(name: string) {
  const { [name]: _gone, ...kept } = theme.themes;
  setThemes(kept);
}

/** Keeps a new set of backgrounds, by palette and theme, and paints the
    one the palette in use keeps. A share of the cards whose background is
    gone goes with it. */
export function setBackgrounds(backgrounds: Record<string, Background>) {
  theme.backgrounds = validBackgrounds(backgrounds);
  theme.preview = null;
  remember(BACKGROUNDS_KEY, JSON.stringify(theme.backgrounds));
  const cards = Object.fromEntries(
    Object.entries(theme.cards).filter(([name]) => Object.hasOwn(theme.backgrounds, name)),
  );
  const cardsMoved = Object.keys(cards).length !== Object.keys(theme.cards).length;
  if (cardsMoved) {
    theme.cards = cards;
    remember(CARDS_KEY, JSON.stringify(theme.cards));
  }
  paintTheme();
  persist({ backgrounds: { ...theme.backgrounds }, ...(cardsMoved ? { cards: { ...theme.cards } } : {}) });
}

/** Keeps a background with the palette in use, or takes it away. */
export function setBackground(background: Background | null) {
  const { [theme.palette]: _was, ...others } = theme.backgrounds;
  setBackgrounds(background === null ? others : { ...others, [theme.palette]: rounded(background) });
}

/** Keeps how much of its background the palette in use lets through the
    cards; none is kept as no entry. */
export function setCards(share: number) {
  const { [theme.palette]: _was, ...others } = theme.cards;
  const kept = roundedCards(share);
  theme.cards = kept > 0 ? { ...others, [theme.palette]: kept } : others;
  theme.preview = null;
  remember(CARDS_KEY, JSON.stringify(theme.cards));
  paintTheme();
  persist({ cards: { ...theme.cards } });
}

/** Paints a background being picked in place of the one kept, without
    keeping it, and a share of the cards with it where one is given: the
    window follows the pad as a dot moves. Keeping one, or letting go with
    endPreview, ends it. */
export function previewBackground(background: Background | null, cards?: number) {
  theme.preview = { background, cards: cards === undefined ? theme.preview?.cards : roundedCards(cards) };
  paintTheme();
}

/** Paints a share of the cards being picked, without keeping it. */
export function previewCards(share: number) {
  theme.preview = { background: shownBackground(), cards: roundedCards(share) };
  paintTheme();
}

export function endPreview() {
  if (theme.preview === null) return;
  theme.preview = null;
  paintTheme();
}

type ThemeFields =
  | "appearance"
  | "look"
  | "palette"
  | "terminalFont"
  | "interfaceFont"
  | "themes"
  | "backgrounds"
  | "cards";

/** The theme's part of the settings. */
export function themeSettings(): Pick<Settings, ThemeFields> {
  return {
    appearance: theme.choice,
    look: theme.look,
    palette: theme.palette,
    terminalFont: theme.mono,
    interfaceFont: theme.sans,
    themes: { ...theme.themes },
    backgrounds: { ...theme.backgrounds },
    cards: { ...theme.cards },
  };
}

/** Takes the theme the core has for the machine: each part it knows, the
    rest left as it is. Nothing is sent back, since this is the core's word. */
export function adoptTheme(settings: Partial<Pick<Settings, ThemeFields>>) {
  const choice: unknown = settings.appearance;
  if (choice === "light" || choice === "dark" || choice === "system") {
    theme.choice = choice;
  }
  if (settings.themes !== undefined) theme.themes = validThemes(settings.themes);
  if (settings.backgrounds !== undefined) theme.backgrounds = validBackgrounds(settings.backgrounds);
  if (settings.cards !== undefined) theme.cards = validCards(settings.cards);
  if (isPalette(settings.palette)) theme.palette = settings.palette;
  else if (!isPalette(theme.palette)) theme.palette = "teal";
  if (isLook(settings.look)) theme.look = settings.look;
  if (isMono(settings.terminalFont)) theme.mono = settings.terminalFont;
  if (isSans(settings.interfaceFont)) theme.sans = settings.interfaceFont;
  rememberAll();
  paintTheme();
}

/** Cycles light → dark → system. */
export function cycleTheme() {
  setTheme(theme.choice === "light" ? "dark" : theme.choice === "dark" ? "system" : "light");
}
