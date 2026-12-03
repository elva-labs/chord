<script lang="ts">
  /**
   * The welcome, a small window of its own. After a beat the mark arrives
   * in the middle, moves up to its place, and the checks come in under it,
   * one piece after another. The core reads the machine while the mark
   * plays, so the list mostly arrives with its answers.
   *
   * Continue shows once an agent is found, or when the checks could not
   * tell, and goes on to the main window. Opened at a later launch that
   * found no agent, the welcome says Chord needs one, for as long as the
   * checks say so, and shows them at once, without the mark's arrival; so
   * does any opening while the system asks for reduced motion.
   *
   * While the Chord account's ask is due, and the machine is signed out,
   * the welcome is the ask instead: the agents found in one line, a row
   * for what is missing, and two buttons that are the way on. Not now
   * opens Chord and is not asked again; Sign in with GitHub waits on the
   * browser here, and once signed in the main window takes over with the
   * account's own setting up. A machine that went through the welcome
   * before is shown the ask alone. With no agent found there is no way
   * on, as without the ask. An account not read within a few seconds
   * leaves the welcome as it is without the ask, with Continue, and the
   * ask stays due. The ask sits in the middle of the window.
   */
  import { onMount } from "svelte";
  import { ACCOUNT_SHOWN, cancelSignIn, chordAccount, followChordAccount, signIn } from "$lib/chordAccount.svelte";
  import AccountGlyph from "$lib/components/AccountGlyph.svelte";
  import { BEAT, DONE, DURATION, arrived, blade, moved, risen, welcomeEnds } from "$lib/blade";
  import BladeMark from "$lib/components/BladeMark.svelte";
  import SetupChecks from "$lib/components/SetupChecks.svelte";
  import { core } from "$lib/core";
  import { reduced } from "$lib/motion";
  import { isMac } from "$lib/platform";
  import { checkSetup, setup } from "$lib/setup.svelte";
  import { agentFound, blocked, needsALook, readyWords, unsure } from "$lib/setupRows";
  import { askNotHere, askShows, welcomeOpening } from "$lib/welcomeAsk";

  const opening = welcomeOpening(location.search, ACCOUNT_SHOWN);
  const again = opening.again;
  const mac = isMac();

  /** The heading, the lede, the two groups and the footer. */
  const PIECES = 5;
  /** Where the mark sits once it has moved: the slot's height and middle. */
  const SLOT = 44;
  const SLOT_MIDDLE = 8 + SLOT / 2;
  /** How long the ask waits for the account to be read before the welcome
      goes on without it. */
  const ASK_WAIT = 3000;

  /** Milliseconds since the window opened; past the motion, it is over. */
  let elapsed = $state(again || reduced() ? Infinity : 0);
  let width = $state(440);
  let height = $state(400);
  /** The page's own height, to set it in the middle of the window. */
  let content = $state(0);

  const after = $derived(elapsed - BEAT - DURATION);
  const frame = $derived(Number.isFinite(elapsed) ? blade(Math.max(0, elapsed - BEAT)) : DONE);
  const mark = $derived.by(() => {
    const p = moved(after);
    const from = Math.min(148, width * 0.36);
    const size = from * Math.pow(SLOT / from, p);
    const y = height * 0.44 + (lift + SLOT_MIDDLE - height * 0.44) * p;
    return `width: ${size}px; height: ${size}px; transform: translate(${width / 2 - size / 2}px, ${y - size / 2}px)`;
  });
  const piece = (index: number) => risen(arrived(after, index));

  const found = $derived(setup.found !== null && agentFound(setup.found));
  const doubt = $derived(unsure(setup.found, setup.error));
  const demand = $derived(setup.found && doubt === null ? blocked(setup.found) : null);
  /** Before the first answer the opening decides; after it, the checks. */
  const missing = $derived(setup.found === null && setup.error === null ? again : demand !== null);

  /** A sign-in from the ask is waiting on the browser. */
  let signingIn = $state(false);
  /** The account was not read in time, so the welcome goes on without the
      ask. */
  let gaveUp = $state(false);
  const overview = $derived(chordAccount.overview);
  /** The ask's layout: while the ask is due, unless the account turns out
      signed in already or unable to sign in, or is not read in time, when
      the welcome is as without it. */
  const asking = $derived(opening.ask && !gaveUp && !(!signingIn && askNotHere(overview)));
  /** How far down the ask's page sits, to be in the middle of the window. */
  const lift = $derived(asking ? Math.max(0, Math.floor((height - 12 - content) / 2)) : 0);
  /** The ask itself, once the account is read and an agent is found, or
      the checks could not tell. */
  const askReady = $derived(askShows(opening, overview) && (opening.news || found || doubt !== null));
  const ready = $derived(setup.found ? readyWords(setup.found) : null);
  /** Something above the ask wants a look, so Check again goes under it. */
  const looking = $derived(setup.found !== null && needsALook(setup.found).length > 0);

  /** What the last sign-in from the ask came to, when it did not sign in. */
  let fault = $state<{ text: string; failed: boolean } | null>(null);

  function go(answered: boolean) {
    void core().welcomeContinue(!reduced(), answered);
  }

  async function signInHere() {
    fault = null;
    signingIn = true;
    await signIn();
    signingIn = false;
    const error = chordAccount.error;
    if (error?.at === "signIn") fault = { text: error.text, failed: true };
    else if (chordAccount.overview.signedIn) go(true);
    else fault = { text: "Sign-in was cancelled. Nothing changed.", failed: false };
  }

  onMount(() => {
    let stopAccount = () => {};
    let gone = false;
    let wait: ReturnType<typeof setTimeout> | undefined;
    if (opening.ask) {
      void followChordAccount().then((stop) => {
        if (gone) stop();
        else stopAccount = stop;
      });
      wait = setTimeout(() => {
        if (chordAccount.overview.loaded) return;
        gaveUp = true;
        if (opening.news) void checkSetup();
      }, ASK_WAIT);
    }
    if (!opening.news) void checkSetup();
    const stop = () => {
      gone = true;
      clearTimeout(wait);
      stopAccount();
    };
    if (!Number.isFinite(elapsed)) return stop;
    const start = performance.now();
    const end = welcomeEnds(PIECES);
    let raf = 0;
    const tick = (now: number) => {
      const t = now - start;
      if (t >= end) {
        elapsed = Infinity;
        return;
      }
      elapsed = t;
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(raf);
      stop();
    };
  });
</script>

<svelte:head><title>Welcome to Chord</title></svelte:head>

<div class="window no-select" class:mac data-testid="welcome">
  {#if mac}<div class="strip" data-tauri-drag-region></div>{/if}
  {#if signingIn}
    <div class="welcome browser" data-testid="welcome-browser">
      <div class="center">
        <div class="still"><AccountGlyph name="turning" size={30} /></div>
        <h1>Finish in your browser</h1>
        <p class="lede">Chord opened github.com for you to sign in. This window goes on by itself when you are done there.</p>
      </div>
      <div class="footbar">
        <div class="foot">
          <p></p>
          <div class="btns"><button type="button" class="btn" onclick={() => void cancelSignIn()}>Cancel</button></div>
        </div>
      </div>
    </div>
  {:else}
  <div class="welcome" bind:clientWidth={width} bind:clientHeight={height}>
    <div class="scroll">
      <div class="inner">
        <div class="content" style="margin-top: {lift}px" bind:clientHeight={content}>
        <div class="slot"></div>
        {#if asking}
          <h1 style={piece(0)}>
            {opening.news ? "New: a Chord account" : missing ? "Chord needs an agent" : "Welcome to Chord"}
          </h1>
          {#if opening.news}
            <div class="gap"></div>
          {:else}
            <p class="ready" style={piece(1)} data-testid="welcome-ready">
              {#if ready}
                <svg class="ok" viewBox="0 0 16 16" aria-hidden="true">
                  <circle cx="8" cy="8" r="8" />
                  <path d="M4.9 8.3l2.1 2.1 4.1-4.6" />
                </svg>{ready}
              {/if}
            </p>
            <SetupChecks needs arrived={[arrived(after, 2)]} />
            {#if looking}
              <p class="again" style={piece(2)}>
                Installed it?
                <button type="button" class="link" disabled={setup.busy} onclick={() => void checkSetup(true)}
                  >{setup.busy ? "Checking" : "Check again"}</button
                >
              </p>
            {/if}
            {#if doubt}
              <p class="note" style={piece(2)} role="status" data-testid="welcome-unsure">{doubt}</p>
            {/if}
          {/if}
          {#if askReady}
            <div class="ask" style={piece(3)} data-testid="welcome-ask">
              {#if fault}
                <p class="fault" class:failed={fault.failed} role="status" data-testid="welcome-ask-fault">
                  <AccountGlyph name={fault.failed ? "info" : "none"} size={14} /><span>{fault.text}</span>
                </p>
              {:else}
                <p class="said">Sign in to keep your settings and sessions on every machine you use.</p>
              {/if}
              <div class="pair">
                <button type="button" class="btn" onclick={() => go(true)}>Not now</button>
                <button type="button" class="btn" onclick={() => void signInHere()}
                  ><AccountGlyph name="github" size={14} />{fault?.failed ? "Try again" : "Sign in with GitHub"}</button
                >
              </div>
            </div>
          {:else if demand}
            <p class="note must" style={piece(3)} role="status">{demand}</p>
          {/if}
        {:else}
          <h1 style={piece(0)}>{missing ? "Chord needs an agent" : "Welcome to Chord"}</h1>
          <p class="lede" style={piece(1)}>Here is what Chord found on this machine.</p>
          <SetupChecks arrived={[arrived(after, 2), arrived(after, 3)]} />
        {/if}
        </div>
        <div class="mark" style={mark}><BladeMark {frame} /></div>
      </div>
    </div>
    {#if !asking}
    <div class="footbar">
      <div class="foot" style={piece(4)}>
        {#if demand}
          <p class="must" role="status">{demand}</p>
        {:else if doubt}
          <p class="must" role="status" data-testid="welcome-unsure">{doubt}</p>
        {:else if found}
          <p>Kept in Settings, under Setup.</p>
        {:else}
          <p></p>
        {/if}
        <div class="btns">
          <button
            type="button"
            class="btn"
            class:pri={!found && !doubt}
            disabled={setup.busy}
            onclick={() => void checkSetup(true)}
          >
            {#if setup.busy}
              <svg class="spin" viewBox="0 0 16 16" aria-hidden="true">
                <circle cx="8" cy="8" r="5.8" />
                <path d="M8 2.2a5.8 5.8 0 0 1 5.8 5.8" />
              </svg>
              Checking
            {:else}
              Check again
            {/if}
          </button>
          {#if found || doubt}
            <button type="button" class="btn pri" onclick={() => go(opening.ask && overview.signedIn)}
              >Continue</button
            >
          {/if}
        </div>
      </div>
    </div>
    {/if}
  </div>
  {/if}
</div>

<style>
  .window {
    --h1-size: 15px;
    --h1-weight: 500;
    --h1-track: 0;
    position: fixed;
    inset: 0;
    display: flex;
    flex-direction: column;
    background: var(--ground);
    color: var(--ink);
    font-family: var(--chrome);
  }

  :global(:root[data-look="modern"]) .window {
    --h1-size: 21px;
    --h1-weight: 600;
    --h1-track: -0.012em;
  }

  /* The title bar is drawn over the page on macOS: this is where the
     window is held to move it. */
  .strip {
    flex: none;
    height: 30px;
  }

  .welcome {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }

  .inner {
    position: relative;
    min-height: 100%;
    padding: 8px 20px 4px;
  }

  .slot {
    height: 44px;
  }

  .mark {
    position: absolute;
    left: 0;
    top: 0;
    width: 44px;
    height: 44px;
    pointer-events: none;
    will-change: transform, width, height;
  }

  h1 {
    margin: 10px 0 2px;
    text-align: center;
    font-size: var(--h1-size);
    font-weight: var(--h1-weight);
    letter-spacing: var(--h1-track);
    line-height: 1.25;
  }

  .lede {
    margin: 0 0 12px;
    text-align: center;
    color: var(--ink-2);
    font-size: var(--row-size);
  }

  .gap {
    height: 18px;
  }

  .ready {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 6px;
    min-height: 19px;
    margin: 2px 0 18px;
    color: var(--ground-quiet);
    font-size: var(--row-size);
  }

  .ready .ok {
    width: 14px;
    height: 14px;
    flex: none;
  }

  .ready .ok circle {
    fill: color-mix(in srgb, var(--add) 16%, transparent);
  }

  .ready .ok path {
    fill: none;
    stroke: var(--add);
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .again,
  .note {
    margin: -2px 2px 12px;
    color: var(--ground-quiet);
    font-size: var(--meta-size);
  }

  .again {
    text-align: right;
  }

  .note.must {
    color: var(--ink);
    text-align: center;
  }

  .link {
    border: 0;
    padding: 0;
    background: none;
    cursor: pointer;
    font: inherit;
    color: var(--accent);
  }

  .link:hover:not(:disabled) {
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .link:disabled {
    color: var(--ground-quiet);
    cursor: default;
  }

  .ask {
    padding: 12px 14px 14px;
    background: var(--s-card-fill, var(--clear-surface));
    border-radius: var(--card-radius);
    box-shadow: inset 0 0 0 1px var(--rule);
  }

  :global(:root[data-look="modern"]) .ask {
    box-shadow:
      var(--card-shadow),
      inset 0 0 0 1px var(--card-edge);
  }

  .said {
    margin: 0 0 12px;
    color: var(--ink);
    font-size: var(--row-size);
    line-height: 1.45;
  }

  .fault {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 0 0 12px;
    color: var(--ink-2);
    font-size: var(--row-size);
    line-height: 1.4;
  }

  .fault :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--ground-quiet);
  }

  .fault.failed :global(svg) {
    color: var(--dormant);
  }

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }

  .pair .btn {
    justify-content: center;
  }

  .browser .center {
    flex: 1;
    display: flex;
    flex-direction: column;
    justify-content: center;
    padding: 0 20px 30px;
  }

  .still {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    margin: 0 auto;
    color: var(--accent);
  }

  .browser .lede {
    max-width: 340px;
    margin: 0 auto;
    line-height: 1.45;
  }

  .footbar {
    flex: none;
    padding: 8px 20px 16px;
  }

  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px 14px;
    min-height: 30px;
  }

  .foot p {
    margin: 0;
    flex: 1 1 0;
    min-width: 0;
    color: var(--ground-quiet);
    font-size: var(--meta-size);
    line-height: 1.35;
  }

  .foot p.must {
    color: var(--ink);
  }

  .btns {
    display: flex;
    gap: 8px;
    margin-left: auto;
  }

  .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 13px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    cursor: pointer;
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    font-family: var(--chrome);
    color: var(--ink);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    white-space: nowrap;
    text-transform: var(--label-case);
    letter-spacing: var(--label-track);
  }

  .btn:hover {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }

  .btn.pri {
    background: var(--accent);
    color: var(--surface);
    box-shadow: none;
  }

  .btn.pri:hover {
    background: color-mix(in srgb, var(--accent) 90%, var(--ink));
  }

  .btn:focus-visible {
    outline-offset: 2px;
  }

  .btn[disabled] {
    opacity: 0.6;
    cursor: default;
  }

  .spin {
    width: 13px;
    height: 13px;
    fill: none;
    stroke-width: 1.6;
    stroke-linecap: round;
  }

  .spin circle {
    stroke: color-mix(in srgb, currentColor 25%, transparent);
  }

  .spin path {
    stroke: currentColor;
    transform-origin: 8px 8px;
    animation: spin 0.8s linear infinite;
  }

  @media (prefers-reduced-motion: reduce) {
    .spin path {
      animation: none;
    }
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
