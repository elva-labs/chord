import { NO_INSETS, type Insets, type Phone } from "./phone";

/**
 * The phone's screen as the page draws on it: where the system's bars
 * cover it, and whether the page is dark.
 *
 * The page is drawn edge to edge, under the bars, and pads itself by the
 * insets the phone's bridge reports, the same way on both systems, since
 * `env(safe-area-inset-*)` is 0 in Android's WebView. The insets are stamped
 * on `<html>` as `--inset-top`, `--inset-right`, `--inset-bottom` and
 * `--inset-left`, and where the keyboard covers the bottom while it is up as
 * `--inset-keyboard`. The page follows the system's appearance unless `data-theme` on `<html>` says otherwise,
 * and the bars' icons follow the page.
 */
export const screen = $state<{ insets: Insets; dark: boolean }>({ insets: NO_INSETS, dark: false });

const SIDES = ["top", "right", "bottom", "left"] as const;

let strip = 0;

export function showStrip(shown: boolean) {
  strip = shown ? 40 : 0;
  document.documentElement.style.setProperty("--inset-top", (screen.insets.top + strip) + "px");
}

function stamp(insets: Insets) {
  screen.insets = insets;
  const style = document.documentElement.style;
  for (const side of SIDES) style.setProperty(`--inset-${side}`, `${insets[side] + (side === "top" ? strip : 0)}px`);
  style.setProperty("--inset-keyboard", `${insets.keyboard ?? 0}px`);
}

/** Whether the page is drawn dark: by its stamp, or else by the system. */
export function pageIsDark(stamped: string | null, systemDark: boolean): boolean {
  if (stamped === "dark") return true;
  if (stamped === "light") return false;
  return systemDark;
}

/** Follows the insets and the appearance until the returned function is
    called. */
export function followScreen(phone: Phone): () => void {
  const root = document.documentElement;
  const media = window.matchMedia("(prefers-color-scheme: dark)");
  let told = false;
  const appearance = () => {
    const dark = pageIsDark(root.getAttribute("data-theme"), media.matches);
    if (told && dark === screen.dark) return;
    screen.dark = dark;
    told = true;
    phone.systemBars(dark);
  };

  stamp(phone.insets());
  const stopInsets = phone.onInsets(stamp);
  appearance();
  media.addEventListener("change", appearance);
  const stamps = new MutationObserver(appearance);
  stamps.observe(root, { attributes: true, attributeFilter: ["data-theme"] });

  return () => {
    stopInsets();
    media.removeEventListener("change", appearance);
    stamps.disconnect();
  };
}
