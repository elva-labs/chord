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
 * The page's text follows the size chosen in the iPhone's settings, as
 * Android's WebView does by itself. The page is drawn for the standard size
 * and is told the chosen one's share of it, which WebKit applies to every
 * text and to nothing else. The five sizes for accessibility count as the
 * largest of the others.
 *
 * The page also tells whether text is selected, which the swipe back asks.
 */
(() => {
  let keyboard = 0;
  const changed = () => window.dispatchEvent(new Event("chord-insets"));

  // What is measured is clear and a pixel high. WebKit may leave a change
  // unmeasured in an element that is hidden or has no height, as nothing is
  // drawn again for it, and its observer does not hear.
  const sizes = new ResizeObserver(changed);
  const area = Object.fromEntries(
    ["top", "right", "bottom", "left"].map((side) => {
      const strip = document.createElement("div");
      strip.setAttribute("aria-hidden", "true");
      strip.dataset.safeArea = side;
      strip.style.cssText =
        `position:fixed;top:0;left:0;height:1px;pointer-events:none;width:env(safe-area-inset-${side})`;
      document.documentElement.append(strip);
      sizes.observe(strip);
      return [side, strip];
    }),
  );
  const covers = (side) => parseFloat(getComputedStyle(area[side]).width);

  // One em of the system's body text, 17 pixels at the standard size and 23
  // at the largest but for accessibility. WebKit sets it again as the
  // setting changes.
  const body = document.createElement("div");
  body.setAttribute("aria-hidden", "true");
  body.dataset.textSize = "";
  body.style.cssText =
    "position:fixed;top:0;left:0;height:1px;pointer-events:none;" +
    "font:-apple-system-body;-webkit-text-size-adjust:none;width:1em";
  document.documentElement.append(body);
  const sizeText = () => {
    const share = Math.min(parseFloat(getComputedStyle(body).width), 23) / 17;
    document.documentElement.style.setProperty("--text-size", `${Math.round(share * 100)}%`);
  };
  sizeText();
  // What the page measured of its text is measured again.
  new ResizeObserver(() => {
    sizeText();
    changed();
  }).observe(body);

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

  let enabled = false;
  // Whether iOS has asked to allow notifications, null until Swift says.
  let asked = null;
  let pending = "";
  let consumed = "";
  const send = (action) => window.webkit.messageHandlers.chordNotices.postMessage(action);
  window.ChordSystem = {
    noticeState: () => JSON.stringify({ enabled, asked, services: true, blocked: [] }),
    allowNotices: () => send("allow"),
    retryNotices: () => send("retry"),
    noticeSettings: () => send("settings"),
    pendingNotice: () => pending,
    consumedNotice(id) {
      consumed = id;
      if (pending === id) pending = "";
      send(id);
    },
    notices(allowed, id, decided = null) {
      enabled = allowed;
      asked = decided;
      // A permission update queued before Swift heard the acknowledgement
      // can still carry the tap the page just finished opening.
      pending = id === consumed ? "" : id;
      window.dispatchEvent(new Event("chord-notifications"));
    },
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
  send("ready");
})();
