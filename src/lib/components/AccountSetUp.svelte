<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import {
    MASKED_KEY,
    askSetUp,
    blockedWords,
    chordAccount,
    codeWords,
    copyKey,
    declinedNotNow,
    declinedTryAgain,
    joinWithKey,
    keyKept,
    leaveSetUp,
    pairingBlocked,
    refusedWords,
    saveKey,
    setUpPage,
    showKey,
    startAgain,
    startPairing,
  } from "$lib/chordAccount.svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { tabWithin } from "$lib/tabStops";
  import AccountGlyph from "./AccountGlyph.svelte";
  import AccountPicture from "./AccountPicture.svelte";

  /**
   * Setting the account up on this machine, over the main window. The
   * first machine is given its account key to save: hidden until the
   * operating system has asked who is there, then shown with Copy and
   * Save as a file. A machine joining shows a code to type on a machine
   * that is signed in, started as the page opens, or takes the account
   * key typed; without the key the account can be started again from
   * here. The page follows the overview: a pairing that joins closes the
   * dialog. Escape leaves it, but for a key that waits to be saved.
   */

  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 15_000);
    return () => clearInterval(timer);
  });

  let overview = $derived(chordAccount.overview);
  let page = $derived(setUpPage(overview, chordAccount.setUpAsk, chordAccount.declined, now));
  let joining = $derived(overview.joining);
  let blocked = $derived(pairingBlocked(overview, now));
  let busy = $derived(chordAccount.setUpBusy);
  /** Who is signed in, as last seen signed in: a decline may sign out. */
  let who = $state({ login: null as string | null, name: null as string | null, picture: null as string | null });
  $effect(() => {
    if (overview.signedIn) who = { login: overview.login, name: overview.name, picture: overview.picture };
  });
  let shownName = $derived(who.name ?? who.login ?? "");

  let typed = $state("");
  let copied = $state(false);
  let saved = $state(false);
  let dialog = $state<HTMLElement | null>(null);

  /** Minutes left on the code, as the line says them. */
  let minutesLeft = $derived(joining === null ? 10 : Math.max(1, Math.ceil((joining.expires * 1000 - now) / 60_000)));

  /** A pairing was started by itself since the page to approve this
      machine last opened. */
  let started = false;
  // A pairing starts by itself, once, when the page to approve this
  // machine opens with none under way.
  $effect(() => {
    if (page !== "approve") {
      started = false;
      return;
    }
    if (joining !== null || blocked || started) return;
    started = true;
    void startPairing();
  });

  // Each page takes the keyboard on its first control as it opens.
  $effect(() => {
    if (page !== null) void focusFirst();
  });

  /** Where the keyboard was before the dialog took it. */
  let before: HTMLElement | null = null;

  onMount(() => {
    before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  });

  onDestroy(() => {
    if (before?.isConnected) before.focus();
  });

  async function focusFirst() {
    await tick();
    const field = dialog?.querySelector<HTMLElement>("input");
    (field ?? dialog?.querySelector<HTMLElement>(".pri, button"))?.focus();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Tab") {
      tabWithin(event, event.currentTarget as HTMLElement);
      return;
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    // The key made here waits to be saved.
    if (page === "saveKey") return;
    if (page === "declined") void declinedNotNow();
    else if (page === "reset") askSetUp("key");
    else void leaveSetUp();
  }

  async function copy() {
    await copyKey();
    copied = chordAccount.keyError === null;
  }

  async function save() {
    saved = await saveKey();
  }

  function cont() {
    if (typed.trim() === "" || busy) return;
    void joinWithKey(typed);
  }

  function edited() {
    chordAccount.keyRefused = null;
  }

  let refusedHere = $derived(chordAccount.keyRefused === "shape" || chordAccount.keyRefused === "checksum");
</script>

{#if page !== null}
  <div class="scrim" aria-hidden="true" data-testid="set-up-scrim"></div>
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    bind:this={dialog}
    class="setup s-dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby="set-up-title"
    tabindex="-1"
    {onkeydown}
    use:coversBrowser
    data-card
    data-page={page}
    data-testid="account-set-up"
  >
    <div class="top">
      <AccountPicture login={who.login} name={who.name} picture={who.picture} size={44} />
      <h2 id="set-up-title" class="big">
        {#if page === "saveKey"}Save your account key{:else if page === "blocked"}Use your account key{:else if page === "enterKey"}Enter
          your account key{:else if page === "reset"}Start your account again?{:else}Approve this machine{/if}
      </h2>
      {#if page === "saveKey"}
        <p class="lede">
          You are signed in as {shownName}. This key opens what you sync. It was made on this machine and nobody else
          has it.
        </p>
      {:else if page === "approve"}
        <p class="lede">Open Chord on a machine that is signed in, and type this code there.</p>
      {:else if page === "mismatch" || page === "expired"}
        <p class="lede">Open Chord on a machine that is signed in, and type the code there.</p>
      {:else if page === "blocked"}
        <p class="lede">Three tries to approve this machine did not finish in the last hour.</p>
      {:else if page === "enterKey"}
        <p class="lede">You saved it when you first signed in. It starts with CHORD.</p>
      {:else if page === "reset"}
        <p class="lede">
          Without the key, what you synced cannot be opened, by you or by us. Chord can start your account again from
          this machine.
        </p>
      {/if}
    </div>

    {#if page === "saveKey"}
      <div class="card pad">
        <div class="keybox" class:masked={chordAccount.shownKey === null} data-testid="set-up-key">
          {chordAccount.shownKey ?? MASKED_KEY}
        </div>
        <div class="pair">
          {#if chordAccount.shownKey === null}
            <button class="btn" onclick={() => void showKey()} data-testid="set-up-key-show"
              ><AccountGlyph name="key" size={14} />Show</button
            >
          {:else}
            <button class="btn" onclick={() => void copy()} data-testid="set-up-key-copy"
              ><AccountGlyph name={copied ? "check" : "copy"} size={14} />{copied ? "Copied" : "Copy"}</button
            >
          {/if}
          <button class="btn" onclick={() => void save()} data-testid="set-up-key-save"
            ><AccountGlyph name={saved ? "check" : "save"} size={14} />{saved ? "Saved" : "Save as a file"}</button
          >
        </div>
      </div>
      <div class="warn">
        <span class="need"><AccountGlyph name="caution" size={16} /></span><span
          >Keep it somewhere safe, such as a password manager. If you lose the key and every machine you signed in on,
          what you synced cannot be opened again, by you or by us.</span
        >
      </div>
      <p class="under">
        You need it only to add a machine when none of yours is at hand. Any signed-in machine can show it again in
        Settings.
      </p>
      {#if chordAccount.keyError !== null}
        <p class="err" role="alert" data-testid="set-up-key-error">{chordAccount.keyError}</p>
      {/if}
    {:else if page === "approve"}
      <div class="card codecard">
        <div class="code" class:waiting={joining?.code == null} data-testid="set-up-code">
          {joining?.code == null ? "··· ···" : codeWords(joining.code)}
        </div>
      </div>
      <div class="label">
        <span class="wait"
          ><span class="spin"><AccountGlyph name="turning" size={12} /></span>{joining === null
            ? "Asking for a code"
            : "Waiting for the code"}</span
        >
        {#if joining !== null}<span data-testid="set-up-expires"
            >It works for {minutesLeft === 1 ? "1 minute" : `${minutesLeft} minutes`}</span
          >{/if}
      </div>
      <p class="under">
        No other machine at hand? <button class="link" onclick={() => askSetUp("key")} data-testid="set-up-use-key"
          >Use your account key instead</button
        >
      </p>
    {:else if page === "mismatch" || page === "expired"}
      <div class="card pad">
        <div class="fault">
          <span class="need"><AccountGlyph name="info" size={16} /></span><span data-testid="set-up-fault"
            >{page === "mismatch" ? "The code did not match" : "The code ran out"}, so nothing was shared. Try again to
            get a new code.</span
          >
        </div>
        <button class="btn pri wide" onclick={() => void startPairing()} disabled={busy} data-testid="set-up-try-again"
          >Try again</button
        >
      </div>
      <p class="under">
        No other machine at hand? <button class="link" onclick={() => askSetUp("key")} data-testid="set-up-use-key"
          >Use your account key instead</button
        >
      </p>
    {:else if page === "blocked"}
      <div class="card pad">
        <p class="said" data-testid="set-up-blocked">{blockedWords(overview.pairingBlockedUntil ?? 0)}</p>
        <button class="btn pri wide" onclick={() => askSetUp("key")} data-testid="set-up-enter-key"
          >Enter your account key</button
        >
      </div>
    {:else if page === "enterKey"}
      <input
        class="field"
        class:bad={chordAccount.keyRefused !== null}
        bind:value={typed}
        oninput={edited}
        onkeydown={(event) => {
          if (event.key === "Enter") cont();
        }}
        placeholder="CHORD-"
        autocomplete="off"
        autocapitalize="characters"
        spellcheck="false"
        aria-label="Account key"
        aria-invalid={chordAccount.keyRefused !== null}
        data-testid="set-up-key-field"
      />
      {#if chordAccount.keyRefused !== null}
        <p class="err" role="alert" data-testid="set-up-refused" data-why={chordAccount.keyRefused}>
          {refusedWords(chordAccount.keyRefused)}
        </p>
      {/if}
      {#if !blocked}
        <p class="under">
          A machine of yours is at hand after all? <button
            class="link"
            onclick={() => askSetUp(null)}
            data-testid="set-up-use-machine">Use it instead</button
          >
        </p>
      {/if}
      <p class="under lost">
        <button class="more" onclick={() => askSetUp("reset")} data-testid="set-up-lost">I have lost my key</button>
      </p>
    {:else if page === "reset"}
      <div class="card pad">
        <ul class="lose">
          <li>
            <span class="need"><AccountGlyph name="caution" size={16} /></span><span
              ><b>Deleted from your account</b>The account key, every machine on it, and everything synced: settings,
              sessions, notes and transcripts.</span
            >
          </li>
          <li>
            <span class="ok"><AccountGlyph name="check" size={16} /></span><span
              ><b>Kept</b>Your account and its GitHub link, and everything on this machine. Your other machines keep
              what they have, and say the account was reset the next time they sign in.</span
            >
          </li>
        </ul>
      </div>
      <p class="under">This machine becomes the first one and is given a new key.</p>
    {:else if page === "declined"}
      <div class="card pad">
        <div class="fault">
          <span class="need"><AccountGlyph name="info" size={16} /></span><span data-testid="set-up-declined"
            >The request was declined on another machine.{overview.signedIn ? "" : " You are not signed in here."}</span
          >
        </div>
        <div class="pair">
          <button class="btn" onclick={() => void declinedNotNow()} data-testid="set-up-not-now">Not now</button>
          <button class="btn" onclick={() => void declinedTryAgain()} data-testid="set-up-try-again"
            >{#if !overview.signedIn}<AccountGlyph name="github" size={13} />{/if}Try again</button
          >
        </div>
      </div>
    {/if}

    {#if chordAccount.setUpError !== null}
      <p class="err" role="alert" data-testid="set-up-error">{chordAccount.setUpError}</p>
    {/if}

    {#if page !== "declined"}
      <div class="ft">
        {#if page === "saveKey"}
          <button class="btn pri" onclick={() => void keyKept()} disabled={busy} data-testid="set-up-saved"
            >I have saved it</button
          >
        {:else if page === "enterKey"}
          <button class="btn" onclick={() => void leaveSetUp()} data-testid="set-up-cancel">Cancel</button>
          <button
            class="btn pri"
            onclick={cont}
            disabled={typed.trim() === "" || refusedHere || busy}
            data-testid="set-up-continue">Continue</button
          >
        {:else if page === "reset"}
          <button class="btn" onclick={() => askSetUp("key")} data-testid="set-up-cancel">Cancel</button>
          <button class="btn del" onclick={() => void startAgain()} disabled={busy} data-testid="set-up-start-again"
            >Start again</button
          >
        {:else}
          <button class="btn" onclick={() => void leaveSetUp()} data-testid="set-up-cancel">Cancel</button>
        {/if}
      </div>
    {/if}
  </div>
{/if}

<style>
  /* Over everything, the settings among it, as the joining dialog is. */
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 30;
    background: color-mix(in srgb, var(--bg) 70%, transparent);
  }

  .setup {
    position: fixed;
    top: 50%;
    left: 50%;
    z-index: 31;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    width: min(440px, calc(100vw - 48px));
    min-height: min(460px, calc(100vh - 48px));
    max-height: calc(100vh - 48px);
    overflow-y: auto;
    transform: translate(-50%, -50%);
    padding: 24px 22px 20px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--s-ground);
    box-shadow:
      0 0 0 1px var(--rule),
      0 24px 60px -24px rgb(0 0 0 / 0.55);
    font-family: var(--chrome);
    font-size: 13px;
    color: var(--ink);
    outline: none;
  }

  :global(:root[data-cards]) .setup {
    background: var(--paint-surface);
  }

  .top {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
  }

  .big {
    margin: 14px 0 6px;
    font-size: 19px;
    font-weight: 600;
  }

  .lede {
    max-width: 36ch;
    margin: 0 0 16px;
    font-size: 13px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .card {
    border: 1px solid var(--s-card-edge);
    border-radius: var(--card-radius);
    background: var(--s-card-fill);
  }

  .pad {
    padding: 12px 14px 14px;
  }

  .codecard {
    padding: 16px 14px;
  }

  .keybox {
    padding: 13px 10px;
    border-radius: var(--radius-sm);
    background: var(--field-bg);
    text-align: center;
    font: 500 13.5px var(--mono);
    letter-spacing: 0.03em;
    overflow-wrap: anywhere;
    color: var(--ink);
    user-select: all;
  }

  .keybox.masked {
    color: var(--ink-3);
    user-select: none;
  }

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin-top: 10px;
  }

  .fault + .pair {
    margin-top: 0;
  }

  .btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    height: 30px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    white-space: nowrap;
    color: var(--ink);
    cursor: pointer;
  }

  .btn:hover:not(:disabled) {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }

  .btn.pri {
    box-shadow: none;
    background: var(--accent);
    color: var(--on-accent, var(--surface));
  }

  .btn.del {
    box-shadow: none;
    background: var(--del);
    color: var(--on-accent, var(--surface));
  }

  .btn.pri:hover:not(:disabled),
  .btn.del:hover:not(:disabled) {
    background: var(--accent);
    filter: brightness(1.06);
  }

  .btn.del:hover:not(:disabled) {
    background: var(--del);
  }

  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .btn.wide {
    width: 100%;
  }

  .btn:focus-visible,
  .link:focus-visible,
  .more:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .warn,
  .fault {
    display: flex;
    gap: 9px;
    align-items: flex-start;
    line-height: 1.45;
    color: var(--ink-2);
  }

  .warn {
    margin: 14px 2px 0;
    font-size: 12.5px;
  }

  .fault {
    margin: 0 0 12px;
  }

  .need,
  .ok {
    display: inline-flex;
    flex: none;
    margin-top: 1px;
  }

  .need {
    color: var(--dormant);
  }

  .ok {
    color: var(--add);
  }

  .under {
    margin: 12px 2px 0;
    font-size: 12px;
    line-height: 1.45;
    color: var(--ink-3);
  }

  .under.lost {
    margin-top: auto;
    padding-top: 18px;
  }

  .link,
  .more {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    cursor: pointer;
  }

  .link {
    color: var(--accent);
  }

  .more {
    color: var(--ink-3);
    text-decoration: underline;
    text-decoration-color: color-mix(in srgb, currentColor 45%, transparent);
    text-underline-offset: 2px;
  }

  .code {
    font: 600 26px var(--mono);
    letter-spacing: 0.08em;
    text-align: center;
    color: var(--ink);
  }

  .code.waiting {
    color: var(--ink-3);
  }

  .label {
    display: flex;
    justify-content: space-between;
    margin: 12px 2px 0;
    font-size: 11.5px;
    color: var(--ink-3);
  }

  .wait {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }

  .spin {
    display: inline-flex;
    color: var(--accent);
  }

  .said {
    margin: 0 0 12px;
    line-height: 1.45;
    color: var(--ink-2);
  }

  .field {
    box-sizing: border-box;
    width: 100%;
    height: 34px;
    padding: 0 11px;
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--field-bg);
    font: 13px var(--mono);
    color: var(--ink);
    outline: none;
  }

  .field::placeholder {
    color: var(--ink-3);
  }

  .field:focus {
    box-shadow: 0 0 0 1.5px var(--accent);
  }

  .field.bad {
    box-shadow: 0 0 0 1.5px var(--del);
  }

  .err {
    margin: 8px 2px 0;
    font-size: 12px;
    line-height: 1.45;
    color: var(--del);
  }

  .lose {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .lose li {
    display: grid;
    grid-template-columns: 16px 1fr;
    gap: 9px;
    align-items: start;
    line-height: 1.4;
    color: var(--ink-2);
  }

  .lose li + li {
    margin-top: 9px;
  }

  .lose b {
    display: block;
    font-weight: 600;
    color: var(--ink);
  }

  .lost ~ .ft {
    margin-top: 0;
  }

  .ft {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    margin-top: auto;
    padding-top: 18px;
  }
</style>
