/*
 * The page's bridge on an iPhone, `ChordSystem`, with the names Android's
 * activity gives it. It runs before the page's own scripts.
 *
 * WebKit has no call from the page that native code answers at once, so the
 * insets are read where the page can read them itself: the notch and the home
 * indicator from the safe area, each side on an element as wide as it is, and
 * the keyboard from the last height the app's Swift plugin told. Either one
 * moving sends the event the page listens for.
 *
 * The page also tells whether text is selected, which the swipe back asks.
 */
(() => {
  let keyboard = 0;
  const changed = () => window.dispatchEvent(new Event("chord-insets"));

  const sizes = new ResizeObserver(changed);
  const area = Object.fromEntries(
    ["top", "right", "bottom", "left"].map((side) => {
      const strip = document.createElement("div");
      strip.setAttribute("aria-hidden", "true");
      strip.dataset.safeArea = side;
      strip.style.cssText =
        `position:fixed;top:0;left:0;height:0;visibility:hidden;pointer-events:none;width:env(safe-area-inset-${side})`;
      document.documentElement.append(strip);
      sizes.observe(strip);
      return [side, strip];
    }),
  );
  const covers = (side) => parseFloat(getComputedStyle(area[side]).width);

  // The swipe back does not start while text is selected, as a handle of the
  // selection may be what is dragged. Told as the selection changes, and at
  // each touch, since a field that leaves the page takes its selection along
  // unheard.
  const selecting = () => {
    const field = document.activeElement;
    const within = field?.matches("input, textarea") && field.selectionStart !== field.selectionEnd;
    return within || getSelection()?.isCollapsed === false;
  };
  const tellSelecting = () => window.webkit.messageHandlers.chordSelecting.postMessage(selecting());
  document.addEventListener("selectionchange", tellSelecting);
  document.addEventListener("touchstart", tellSelecting, { capture: true, passive: true });

  window.ChordSystem = {
    system: "iphone",
    insets() {
      return JSON.stringify({
        top: covers("top"),
        right: covers("right"),
        bottom: covers("bottom"),
        left: covers("left"),
        keyboard,
      });
    },
    bars(dark) {
      window.webkit.messageHandlers.chordBars.postMessage(dark);
    },
    /** Told by the Swift plugin, once a swipe from the left edge has ended:
        goes back in the page's history, as Android's back does. */
    back() {
      if (!selecting()) history.back();
    },
    /** Told by the Swift plugin: how much of the page the keyboard covers. */
    keyboardCovers(height) {
      if (height === keyboard) return;
      keyboard = height;
      changed();
    },
  };
})();
