<script lang="ts">
  import { stoppedPage, serveWatchedFrame } from "$lib/pageWatch.svelte";
  import { core, type AnyhowFile } from "$lib/core";
  import { putAway } from "$lib/popover";
  import {
    addressOf,
    anyhowOf,
    anyhowWhy,
    coreName,
    coreNames,
    fileOf,
    loadableAnyhow,
    mayLoadAnyhow,
    openedKind,
    outerDocument,
    plainWhy,
    type Anyhow,
    type Opened,
  } from "$lib/pageFrame";
  import { frameHeight, watchRoom } from "$lib/pageFit";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  /**
   * An HTML page the agent presented, in a frame of its own: scripts may
   * run, but with no origin, no storage, no network, no navigation and no
   * forms. It may load the images, stylesheets, fonts, audio and video in
   * its own folder and the folders under it, and nothing else. What it
   * names and cannot load is listed under it by its address, with why; an
   * image among those says where it stands that it did not load, and no
   * more, since the page can read what is drawn in it. A link to a
   * picture, a film or a sound in its folder opens it over the window when
   * the user clicked it. The frame takes the page's height, which the page
   * reports, up to what the pane can show at once; a taller page scrolls
   * inside it (see `pageFit`).
   *
   * When something on the list is a file the page names above its folder
   * or a script file, and the core says it could be loaded, Load anyhow is
   * offered with the list. It draws the page again, under a base the app
   * gives for that drawing alone, with those files allowed (see
   * `pageFrame`), and says under the page that it was loaded so. Nothing
   * of it is kept: presenting the page again, or a change to it, draws it
   * narrow again, and each drawing is let go once replaced or no longer
   * shown. What the click still cannot load stays on the list with
   * the core's reason.
   */

  interface Props {
    html: string;
    title: string;
    /** The page itself, where it is: its folder is what it may load from. */
    page: string;
    /** Changes each time the page is presented: it is then drawn again
        under a fresh base, whether or not its HTML changed, so nothing the
        webview kept of the last drawing stands in for a file made again. */
    again?: string;
    /** The Chord project the page was presented in, on the same machine:
        files above the page's folder load anyhow only inside its project. */
    root?: string | null;
  }

  let { html, title, page, again = "", root = null }: Props = $props();

  /** How many misses a drawing of the page is answered for; past that
      they are counted. */
  const ANSWERED = 100;
  /** How many are listed under the page. */
  const LISTED = 12;
  /** How long Load anyhow takes no click after what it would load
      changed, so a line the page adds under the pointer is seen first. */
  const SETTLE_MS = 1000;

  interface Missed {
    url: string;
    name: string;
    why: string;
  }

  let frame = $state<HTMLIFrameElement | null>(null);
  /** The page's height as it last reported it. */
  let reported = $state<number | null>(null);
  /** The tallest frame the pane shows whole. */
  let room = $state(360);
  let height = $derived(frameHeight(reported, room));

  $effect(() => {
    if (frame !== null) return watchRoom(frame, (tall) => (room = tall));
  });

  /** One drawing of the page: its HTML and the base address the app gave
      for it, "" when it gave none and the page loads nothing from its
      folder. A drawing has a base of its own, so what the webview keeps of
      one never stands in for a file changed since. */
  let drawing = $state<{
    html: string;
    base: string;
    /** Set when the user asked to load the drawing anyhow: what it may
        run, and why each file the click could not load was refused, by its
        address. */
    anyhow: { allowed: Anyhow; refused: Map<string, string>; files: AnyhowFile[] } | null;
  } | null>(null);
  /** What the core says the narrow drawing could load anyhow, once asked;
      null before. */
  let couldLoad = $state<AnyhowFile[] | null>(null);
  /** Whether the drawing loaded anyhow is being asked for. */
  let loadingAnyhow = $state(false);
  let missed = $state<Missed[]>([]);
  let uncounted = $state(0);
  /** The addresses this drawing has asked about or listed. */
  let asked = new Set<string>();
  let opened = $state<{
    url: string;
    name: string;
    file: string;
    kind: Opened;
    failed: string | null;
  } | null>(null);
  let look = $state<HTMLDialogElement>();
  let played = $state<HTMLMediaElement>();

  $effect(() => {
    const shown = page;
    const markup = html;
    void again;
    let current = true;
    core()
      .pageFilesBase(shown)
      .then(
        (given) => {
          // One that comes once the page moved on is let go at once.
          if (current) drawing = { html: markup, base: given, anyhow: null };
          else void core().forgetPageFiles(given).catch(() => {});
        },
        () => {
          if (current) drawing = { html: markup, base: "", anyhow: null };
        },
      );
    return () => {
      current = false;
    };
  });

  let own = $derived(drawing === null || drawing.base === "" ? null : drawing.base);

  /** Whether the page is no longer shown. */
  let gone = false;
  $effect(() => () => {
    gone = true;
  });

  // A drawing replaced or no longer shown is let go, and its base answers
  // nothing after.
  $effect(() => {
    const given = own;
    if (given === null) return;
    return () => void core().forgetPageFiles(given).catch(() => {});
  });
  let anyhow = $derived(drawing?.anyhow ?? null);
  let outer = $derived(
    drawing === null ? null : outerDocument(drawing.html, own, title, anyhow?.allowed ?? null),
  );
  /** Where the frame loads the drawing from. */
  let address = $state<string | null>(null);
  /** Whether the app could not serve the page to its frame. */
  let unserved = $state(false);
  let retried = $state<string | null>(null);
  let stopped = $derived(retried !== page && stoppedPage(page));

  $effect(() => {
    const drawn = outer;
    address = null;
    if (drawn === null || stopped) return;
    unserved = false;
    return serveWatchedFrame(
      { page },
      drawn,
      (given) => (address = given),
      () => (unserved = true),
      own ?? undefined,
    );
  });

  // A page drawn again misses afresh.
  $effect(() => {
    void outer;
    missed = [];
    uncounted = 0;
    asked = new Set();
    couldLoad = null;
  });

  // Once the narrow drawing lists a file it could load anyhow, the core is
  // asked, once for the drawing, which of what the page names could be.
  $effect(() => {
    if (own === null || anyhow !== null || couldLoad !== null) return;
    const base = own;
    if (!missed.some((one) => mayLoadAnyhow(one.url, base))) return;
    const drawn = outer;
    couldLoad = [];
    core()
      .pageAnyhow(page, root)
      .then(
        (found) => {
          if (drawn === outer) couldLoad = found.files;
        },
        () => {},
      );
  });

  /** What the lines shown on the list name that the page could load
      anyhow, and all the click may load. */
  let loadable = $derived(
    own === null || anyhow !== null || couldLoad === null
      ? []
      : loadableAnyhow(
          couldLoad,
          missed.slice(0, LISTED).map((one) => one.url),
          own,
        ),
  );

  /** Whether what Load anyhow would load changed too lately to click. */
  let settling = $state(false);
  let loadableKey = $derived(loadable.join("\n"));
  $effect(() => {
    if (loadableKey === "") return;
    settling = true;
    const timer = setTimeout(() => (settling = false), SETTLE_MS);
    return () => clearTimeout(timer);
  });

  /** How many files the drawing was allowed to load anyhow. */
  let loadedAnyhow = $derived(anyhow?.files.filter((one) => one.refused === null).length ?? 0);

  /** What the core calls the files it was asked about, by the address
      each is asked for at in this drawing: a path that climbs above the
      files' host reads as the page wrote it, not as where it lands. */
  let coreNamed = $derived(
    own === null
      ? new Map<string, string>()
      : coreNames(anyhow?.files ?? couldLoad ?? [], own),
  );

  /** Draws the page again with what the list showed as loadable anyhow,
      as far as the core still allows it, for this drawing alone. */
  async function loadAnyhow() {
    const now = drawing;
    if (now === null || loadingAnyhow || settling) return;
    loadingAnyhow = true;
    try {
      const given = await core().pageFilesAnyhow(page, root, loadable);
      if (drawing !== now || gone) {
        void core().forgetPageFiles(given.base).catch(() => {});
        return;
      }
      const { anyhow: allowed, refused } = anyhowOf(given.base, given.files);
      drawing = {
        html: now.html,
        base: given.base,
        anyhow: { allowed, refused, files: given.files },
      };
    } catch {
      // The narrow drawing stays, and the list with it.
    } finally {
      loadingAnyhow = false;
    }
  }

  /** The page's own window, inside the frame that holds it. */
  function inner(): Window | null {
    // While the outer frame loads, index 0 is an absent cross-origin
    // property, which WebKit refuses to read.
    const outerWindow = frame?.contentWindow;
    return outerWindow && outerWindow.length > 0 ? outerWindow.frames[0] : null;
  }

  function reasonOf(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  /** Something the page named did not load, or so its script says: listed
      under its address with why. The page is told only what the window
      knows without the disk, at once, whatever the core will say: that it
      is outside the folder or on the network, or that it did not load.
      Why a file did not load, as the core says it, is for the user alone,
      in a drawing loaded anyhow too, since a script in the page can ask
      about any name it likes. */
  async function tell(url: string, how: string) {
    const name = addressOf(url, own, anyhow?.allowed.top ?? null);
    if (name === null || asked.has(url)) return;
    if (asked.size >= ANSWERED) {
      uncounted += 1;
      return;
    }
    asked.add(url);
    const drawn = outer;
    const plain = plainWhy(url, how, own);
    inner()?.postMessage({ workbenchWhy: { url, name, why: plain ?? "did not load" } }, "*");
    const loadedAnyhow =
      anyhow !== null && own !== null ? anyhowWhy(url, how, own, anyhow.refused) : null;
    let why = loadedAnyhow ?? plain ?? "is outside the page's folder";
    if (loadedAnyhow === null && plain === null && own !== null) {
      why = await core()
        .checkPageFile(page, fileOf(url, own))
        .then(
          () => "could not be loaded",
          (error: unknown) => reasonOf(error),
        );
    }
    if (drawn !== outer || listed(name, why)) return;
    missed = [...missed, { url, name, why }];
  }

  /** Whether the list already reads this line: a name and why are listed
      once, however many addresses share them. */
  function listed(name: string, why: string): boolean {
    return missed.some((one) => one.name === name && one.why === why);
  }

  /** Whether the user has just clicked or pressed a key, in the window or
      in a frame of it: a click in the page counts here too. */
  function activated(): boolean {
    const activation = (navigator as Navigator & { userActivation?: { isActive: boolean } })
      .userActivation;
    return activation?.isActive === true;
  }

  /** A link to a file in the page's folder was clicked. Opened over the
      window when it is a picture, a film or a sound, and only when the
      user is in the page and has just clicked or pressed a key: a script
      cannot open one on its own. */
  function open(link: string) {
    if (own === null || link === "" || document.activeElement !== frame || !activated()) return;
    let url: string;
    try {
      url = new URL(link, own).href;
    } catch {
      return;
    }
    const name = addressOf(url, own);
    if (!url.startsWith(own) || name === null) return;
    const file = fileOf(url, own);
    const kind = openedKind(file);
    if (kind === null) {
      if (asked.has(url)) return;
      asked.add(url);
      const why = "is not a picture, a film or a sound, which is all a link from a page opens";
      if (listed(name, why)) return;
      missed = [...missed, { url, name, why }];
      return;
    }
    opened = { url, name, file, kind, failed: null };
  }

  /** The opened file did not load: why, from where the files are. */
  async function failed() {
    const now = opened;
    if (now === null) return;
    const why = await core()
      .checkPageFile(page, now.file)
      .then(
        () => "could not be loaded",
        (error: unknown) => reasonOf(error),
      );
    if (opened === now) opened = { ...now, failed: why };
  }

  $effect(() => {
    const onMessage = (e: MessageEvent) => {
      const from = inner();
      if (from === null || e.source !== from) return;
      const data = e.data as Record<string, unknown> | null;
      if (data === null || typeof data !== "object") return;
      const tall = data.workbenchHeight;
      if (typeof tall === "number" && Number.isFinite(tall)) {
        reported = tall;
        return;
      }
      const miss = data.workbenchMissed as { url?: unknown; how?: unknown } | undefined;
      if (miss !== undefined && typeof miss?.url === "string" && typeof miss.how === "string") {
        void tell(miss.url, miss.how);
        return;
      }
      if (typeof data.workbenchOpen === "string") open(data.workbenchOpen);
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  });

  let showing = $derived(opened !== null);

  function closeOpened() {
    opened = null;
    frame?.focus();
  }

  $effect(() => {
    if (!showing || look === undefined) return;
    const dialog = look;
    if (!dialog.open) dialog.showModal?.();
    dialog.focus();
    return putAway({
      inside: () => [played],
      close: closeOpened,
      control: () => frame,
    });
  });
</script>

{#if stopped}
  <p class="failed" data-testid="media-page-stopped">
    This page stopped answering and was stopped.
    <button class="load" onclick={() => retried = page} data-testid="media-page-retry">Run again</button>
  </p>
{:else if unserved}
  <p class="failed" data-testid="media-page-failed">This page could not be drawn</p>
{:else if address !== null}
  <iframe
    bind:this={frame}
    src={address}
    sandbox="allow-scripts"
    {title}
    style:height="{height}px"
    data-testid="media-page"
  ></iframe>
{/if}

{#if anyhow !== null}
  <p class="anyhow" data-testid="media-page-anyhow">
    Loaded anyhow for this presentation: {loadedAnyhow === 1 ? "1 file" : `${loadedAnyhow} files`}
  </p>
{/if}

{#if missed.length > 0}
  <div class="missed" data-testid="media-page-missed">
    <div class="head">
      <h4>Not loaded</h4>
      {#if loadable.length > 0}
        <button
          type="button"
          class="load"
          disabled={loadingAnyhow || settling}
          title="Draw the page again with {loadable.length === 1
            ? 'this file'
            : `these ${loadable.length} files`} loaded, for this presentation only"
          onclick={loadAnyhow}
          data-testid="media-page-load-anyhow">Load {loadable.length} anyhow</button
        >
      {/if}
    </div>
    <ul>
      {#each missed.slice(0, LISTED) as one (`${one.name} ${one.why}`)}
        <li><code>{coreName(one.url, coreNamed) ?? one.name}</code> {one.why}</li>
      {/each}
    </ul>
    {#if missed.length + uncounted > LISTED}
      <p>and {missed.length + uncounted - LISTED} more</p>
    {/if}
  </div>
{/if}

{#if opened !== null}
  <dialog
    class="opened"
    bind:this={look}
    aria-label={opened.name}
    tabindex="-1"
    {@attach windowDialog(closeOpened)}
    data-testid="media-page-opened"
  >
    {#if opened.failed !== null}
      <p class="failed"><code>{opened.name}</code> {opened.failed}</p>
    {:else if opened.kind === "image"}
      <img src={opened.url} alt={opened.name} onerror={failed} />
    {:else if opened.kind === "video"}
      <!-- svelte-ignore a11y_media_has_caption -->
      <!-- svelte-ignore a11y_autoplay (the press that opened it asked for it) -->
      <video bind:this={played} src={opened.url} controls autoplay onerror={failed}></video>
    {:else}
      <!-- svelte-ignore a11y_autoplay (the press that opened it asked for it) -->
      <audio bind:this={played} src={opened.url} controls autoplay onerror={failed}></audio>
    {/if}
    <p class="caption"><code>{opened.name}</code><kbd>Esc</kbd></p>
  </dialog>
{/if}

<style>
  .failed {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink-3);
  }

  iframe {
    width: 100%;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: white;
    vertical-align: top;
  }

  .missed {
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .anyhow {
    margin: 0;
    font-size: 11.5px;
    color: var(--ink-3);
  }

  .missed .head {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin: 0 0 2px;
  }

  .load {
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    padding: 2px 8px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .load:hover:not(:disabled) {
    color: var(--accent);
    border-color: var(--accent);
  }

  .missed h4 {
    margin: 0;
    font-family: var(--chrome);
    font-size: 10.5px;
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    font-weight: 500;
    color: var(--ink-3);
  }

  .missed ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .missed li {
    overflow-wrap: anywhere;
  }

  .missed code {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--ink);
  }

  .missed p {
    margin: 0;
    color: var(--ink-3);
  }

  .opened {
    max-width: none;
    max-height: none;
    width: 100vw;
    height: 100vh;
    margin: 0;
    padding: 0;
    border: 0;
    background: transparent;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    outline: none;
  }

  .opened::backdrop {
    background: rgb(0 0 0 / 78%);
  }

  .opened img,
  .opened video {
    max-width: 92vw;
    max-height: calc(100vh - 96px);
    object-fit: contain;
    border-radius: var(--radius);
    box-shadow: 0 12px 40px rgb(0 0 0 / 45%);
    background: white;
  }

  .opened audio {
    width: min(480px, 92vw);
  }

  .caption {
    display: flex;
    align-items: baseline;
    gap: 10px;
    margin: 0;
    padding: 4px 6px 4px 12px;
    border-radius: var(--radius);
    background: rgb(0 0 0 / 60%);
    font-family: var(--chrome);
    font-size: 12px;
    color: rgb(255 255 255 / 90%);
  }

  .caption code,
  .failed code {
    font-family: var(--mono);
    font-size: 11.5px;
  }

  .caption kbd {
    font-family: var(--chrome);
    font-size: 10.5px;
    padding: 1px 6px;
    border: 1px solid rgb(255 255 255 / 35%);
    border-radius: var(--radius);
    color: rgb(255 255 255 / 70%);
  }

  .opened .failed {
    margin: 0;
    max-width: 60ch;
    font-size: 13px;
    color: rgb(255 255 255 / 86%);
  }
</style>
