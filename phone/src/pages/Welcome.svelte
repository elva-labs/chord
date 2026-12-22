<script lang="ts">
  /**
   * The first screen of a phone in no account: the mark, what the app is
   * for, the three steps of adding the phone from a desktop, and the two
   * ways in at the foot, scanning the desktop's code or typing the short
   * code under it. A phone Chord does not scan on is told of the typed code
   * alone. Why the last pairing ended, or why the phone left its
   * account, is said above them. A build that does not talk to the
   * production account service says so at the foot; one that talks to
   * none cannot pair.
   */
  import BladeMark from "$lib/components/BladeMark.svelte";
  import Page from "./Page.svelte";
  import "../pairing/pairing.css";
  import { phone } from "../phone";
  import { offers, platformWords } from "../platform";
  import { endedWords, pairing, scanCode, typeCode } from "../pairing.svelte";
  import { account, stageWords } from "../stage.svelte";

  const can = offers();
  const [codeStart, codeRest] = platformWords().codeStep;
  const stage = $derived(stageWords(account.stage));
  const view = $derived(pairing.view);
  const said = $derived(pairing.said ?? (view.state === "unpaired" ? endedWords(view.ended) : null));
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
    <li><span class="num">1</span><span>On your desktop open <b>Settings › Chord account › Add a phone</b>.</span></li>
    <li><span class="num">2</span><span><b>{codeStart}</b>{codeRest}</span></li>
    <li><span class="num">3</span><span><b>Check the six digits</b> match, and add the phone on the desktop.</span></li>
  </ol>
  <span class="grow"></span>
  {#if said}
    <p class="pair-said" data-testid="welcome-said" role="status">{said}</p>
  {/if}
  <div class="ways">
    {#if can.scan}
      <button class="pair-btn pri" data-testid="scan" disabled={closed} onclick={() => scanCode(phone())}>
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
          <path d="M4 8h3l2-2.5h6L17 8h3v11H4z" stroke-linejoin="round" />
          <circle cx="12" cy="13" r="3.5" />
        </svg>
        Scan the code
      </button>
    {/if}
    <button class="pair-btn" class:pri={!can.scan} data-testid="type-code" disabled={closed} onclick={typeCode}>Type the pairing code</button>
  </div>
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
