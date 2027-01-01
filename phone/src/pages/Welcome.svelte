<script lang="ts">
  /**
   * The first screen of a phone in no account: the mark, what the app is
   * for, the three steps of adding the phone from a desktop, and buttons
   * to scan, type the pairing code or try the demo. The reason a pairing
   * ended or the phone left its account appears above the buttons.
   * Development builds say so at the foot. A build without
   * an account service cannot pair.
   */
  import BladeMark from "$lib/components/BladeMark.svelte";
  import Page from "./Page.svelte";
  import "../pairing/pairing.css";
  import { phone } from "../phone";
  import { endedWords, pairing, removeOldPhone, resetPhone, scanCode, startDemo, typeCode } from "../pairing.svelte";
  import { account, stageWords } from "../stage.svelte";

  const stage = $derived(stageWords(account.stage));
  const view = $derived(pairing.view);
  const said = $derived(pairing.said ?? (view.state === "unpaired" ? endedWords(view.ended, view.paused) : null));
  let confirming = $state(false);
  const paused = $derived(view.state === "unpaired" && view.paused === true);
  const restarted = $derived(view.state === "unpaired" && view.ended === "account-restarted");
  const needsReset = $derived(paused && view.state === "unpaired" && (restarted || view.ended === "reset-required"));
  const closed = $derived(view.state !== "unpaired");
</script>

<Page testid="welcome">
  <div class="hero">
    <div class="mark" data-testid="welcome-mark"><BladeMark /></div>
    <h1>Your sessions, on your phone</h1>
    <p>
      Follow and answer the sessions on your machines. A desktop already in your Chord account lets this phone in, and
      what it reads is decrypted only here.
    </p>
  </div>
  <ol class="steps" data-testid="welcome-steps">
    <li><span class="num">1</span><span>On your desktop open <b>Settings › Your machines</b> and add a phone.</span></li>
    <li><span class="num">2</span><span><b>Scan the code</b> it shows, or type the short code under it.</span></li>
    <li><span class="num">3</span><span>On your computer, <b>type the six digits</b> this phone shows.</span></li>
  </ol>
  <span class="grow"></span>
  {#if paused && confirming}
    <p class="pair-said" data-testid="reset-words" role="status">
      Resetting deletes this phone’s account keys, saved data and unsent messages. Your other devices and their sessions stay as they are.
      {#if !restarted}{removeOldPhone}{/if}
    </p>
    {#if pairing.said}<p class="pair-said" role="alert">{pairing.said}</p>{/if}
    <div class="ways">
      <button class="pair-btn pri" data-testid="reset-confirm" disabled={pairing.busy} onclick={() => resetPhone(phone())}>Reset this phone</button>
      <button class="pair-btn quiet" data-testid="reset-keep" disabled={pairing.busy} onclick={() => (confirming = false)}>Keep it</button>
    </div>
  {:else}
    {#if said}
      <p class="pair-said" data-testid="welcome-said" role="status">{said}</p>
    {/if}
    <div class="ways">
      {#if needsReset}
        <button class="pair-btn pri" data-testid="reset" disabled={pairing.entering || pairing.scanning} onclick={() => (confirming = true)}>Reset this phone</button>
      {/if}
      <button class={["pair-btn", { pri: !needsReset }]} data-testid="scan" disabled={closed} onclick={() => scanCode(phone())}>
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
          <path d="M4 8h3l2-2.5h6L17 8h3v11H4z" stroke-linejoin="round" />
          <circle cx="12" cy="13" r="3.5" />
        </svg>
        Scan the code
      </button>
      <button class="pair-btn" data-testid="type-code" disabled={closed || pairing.entering} onclick={typeCode}>{paused && !needsReset ? "Add this phone again" : "Type the pairing code"}</button>
      {#if paused && !needsReset}
        <button class="pair-btn quiet" data-testid="reset" disabled={pairing.entering || pairing.scanning} onclick={() => (confirming = true)}>Reset this phone</button>
      {/if}
      <button class="pair-btn quiet" data-testid="try-demo" disabled={pairing.entering || pairing.scanning} onclick={startDemo}>Try the demo, no computer needed</button>
    </div>
  {/if}
  {#if stage}
    <p class="stage" data-testid="welcome-stage">{stage}</p>
  {/if}
</Page>

<style>
  .hero {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 12px;
    margin-top: 20px;
  }

  .mark {
    width: 52px;
    height: 52px;
  }

  .mark :global(svg) {
    display: block;
    width: 100%;
    height: 100%;
  }

  h1 {
    margin: 0;
    font-size: 27px;
    font-weight: 600;
    letter-spacing: -0.01em;
    line-height: 1.2;
  }

  .hero p {
    margin: 0;
    color: var(--ink-2);
    font-size: 15.5px;
  }

  .steps {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin: 26px 0 0;
    padding: 0;
    list-style: none;
  }

  .steps li {
    display: flex;
    gap: 12px;
    color: var(--ink-2);
    font-size: 15px;
  }

  .steps b {
    color: var(--ink);
    font-weight: 500;
  }

  .num {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 13px;
    font-weight: 600;
  }

  .grow {
    flex: 1;
    min-height: 24px;
  }

  .pair-said {
    margin-bottom: 14px;
  }

  .ways {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .stage {
    margin: 14px 0 0;
    align-self: center;
    padding: 4px 10px;
    border-radius: 999px;
    background: var(--surface-2);
    color: var(--ink-3);
    font-size: 12.5px;
  }
</style>
