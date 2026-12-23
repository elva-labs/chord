/**
 * What the page says and offers by the system it runs on. Everything that
 * names a system, or a part of one, comes from here, so a screen never asks
 * which phone it is on. The iPhone's bridge names itself; Android's does
 * not, and a page outside the app reads as Android.
 */
export type Platform = "android" | "iphone";

export function platform(): Platform {
  return window.ChordSystem?.system === "iphone" ? "iphone" : "android";
}

/** What the phone can do, so the page offers nothing it cannot. */
export interface Offers {
  /** Chord reads the pairing code with the camera. */
  scan: boolean;
  /** Chord hears of its sessions while it is away. */
  notifications: boolean;
  /** Going back puts the list's view menu away. Elsewhere it does what it
      does on the list without the menu. */
  backClosesView: boolean;
}

const OFFERS: Record<Platform, Offers> = {
  android: { scan: true, notifications: true, backClosesView: false },
  iphone: { scan: false, notifications: false, backClosesView: true },
};

export function offers(): Offers {
  return OFFERS[platform()];
}

/** How the search field takes typing. An iPhone's keyboard starts a sentence
    with a capital and corrects a name it does not know. */
export function searchTyping(): Record<string, string> {
  return platform() === "iphone" ? { autocapitalize: "off", autocorrect: "off", spellcheck: "false" } : {};
}

export interface Words {
  /** Under "Chord is locked". */
  unlockWith: string;
  noLockTitle: string;
  noLockBody: string;
  openSettings: string;
  /** Where the settings are when they do not open. */
  settingsFailed: string;
  /** The body of the stuck screen when the phone's keys do not read. */
  keysUnread: string;
  /** Where this phone's key is, in Settings. */
  keyKept: string;
  /** What the app is made for, after its version. */
  madeFor: string;
  /** The second step of Welcome, its start in bold. */
  codeStep: [strong: string, rest: string];
  /** Where the system's own switch for notifications is. */
  noticesIn: string;
  openNoticeSettings: string;
}

const WORDS: Record<Platform, Words> = {
  android: {
    unlockWith: "Unlock with your fingerprint, face or the phone's PIN.",
    noLockTitle: "Set a screen lock first",
    noLockBody: "Chord keeps its keys only on a phone with a PIN, pattern or password. Set one, then come back.",
    openSettings: "Open settings",
    settingsFailed: "The settings did not open. Open them from the phone's home screen.",
    keysUnread: "The phone's keystore did not answer just now. Nothing was changed. Try again in a moment.",
    keyKept: "Its key is kept in the Android Keystore.",
    madeFor: "for Android",
    codeStep: ["Scan the code", " it shows, or type the short code under it."],
    noticesIn: "Android",
    openNoticeSettings: "Open system settings",
  },
  // The button leads to Chord's own page in Settings, as iOS has no way to
  // the passcode's, so the words say where the passcode is set.
  iphone: {
    unlockWith: "Unlock with Face ID, Touch ID or your passcode.",
    noLockTitle: "Set a passcode first",
    noLockBody:
      "Chord keeps its keys only on an iPhone with a passcode. Set one in Settings, under Face ID & Passcode or Touch ID & Passcode, then come back.",
    openSettings: "Open Settings",
    settingsFailed: "Settings did not open. Open it from the Home Screen.",
    keysUnread: "The iPhone's keychain did not answer just now. Nothing was changed. Try again in a moment.",
    keyKept: "Its key is kept in the iPhone keychain.",
    madeFor: "for iPhone",
    codeStep: ["Type the short code", " it shows under the square one."],
    noticesIn: "Settings",
    openNoticeSettings: "Open Settings",
  },
};

export function platformWords(): Words {
  return WORDS[platform()];
}

/**
 * Stamps the platform on `<html>` for the style sheets, before the page is
 * drawn. An iPhone zooms into a field whose text is smaller than 16 pixels
 * and lets two fingers zoom the page; the app holds its page at one size,
 * as Android's WebView does by itself.
 */
export function stampPlatform() {
  document.documentElement.dataset.platform = platform();
  if (platform() !== "iphone") return;
  const viewport = document.querySelector<HTMLMetaElement>('meta[name="viewport"]');
  if (viewport) viewport.content += ", maximum-scale=1, user-scalable=no";
}
