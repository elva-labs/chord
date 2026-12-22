/*
 * The page's bridge on an iPhone, `ChordSystem`, with the names Android's
 * activity gives it. It runs before the page's own scripts.
 *
 * WebKit has no call from the page that native code answers at once, so the
 * insets are read where the page can read them itself: the notch and the home
 * indicator from the safe area, on an element that carries it as padding, and
 * the keyboard from the last height the app's Swift plugin told. Either one
 * moving sends the event the page listens for.
 */
(() => {
  let keyboard = 0;
  const changed = () => window.dispatchEvent(new Event("chord-insets"));

  const area = document.createElement("div");
  area.setAttribute("aria-hidden", "true");
  area.style.cssText =
    "position:fixed;top:0;left:0;width:0;height:0;box-sizing:content-box;visibility:hidden;pointer-events:none;" +
    ["top", "right", "bottom", "left"].map((side) => `padding-${side}:env(safe-area-inset-${side})`).join(";");
  document.documentElement.append(area);
  new ResizeObserver(changed).observe(area, { box: "border-box" });

  window.ChordSystem = {
    system: "iphone",
    insets() {
      const padding = getComputedStyle(area);
      return JSON.stringify({
        top: parseFloat(padding.paddingTop),
        right: parseFloat(padding.paddingRight),
        bottom: parseFloat(padding.paddingBottom),
        left: parseFloat(padding.paddingLeft),
        keyboard,
      });
    },
    bars(dark) {
      window.webkit.messageHandlers.chordBars.postMessage(dark);
    },
    /** Told by the Swift plugin: how much of the page the keyboard covers. */
    keyboardCovers(height) {
      if (height === keyboard) return;
      keyboard = height;
      changed();
    },
  };
})();
