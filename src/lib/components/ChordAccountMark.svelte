<script lang="ts">
  import { tick, untrack } from "svelte";
  import { fromAction } from "svelte/attachments";
  import {
    answerSaid,
    answersShown,
    approveRequest,
    askSignOut,
    cancelSignIn,
    chordAccount,
    codeDigits,
    codeWords,
    countWords,
    dismissAnswer,
    newKeyAfterNotMe,
    notMe,
    openGitHubSecurity,
    openJoining,
    openSetUp,
    requestLine,
    said,
    signIn,
    typesCode,
    updateChord,
    type AccountAction,
    type AnswerButton,
  } from "$lib/chordAccount.svelte";
  import { chordFor, describe } from "$lib/keys.svelte";
  import { keptFocus } from "$lib/keptFocus";
  import { putAway } from "$lib/popover";
  import { openChordAccount, settings as settingsWindow } from "$lib/settings.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";
  import AccountPicture from "./AccountPicture.svelte";

  /**
   * The Chord account at the right end of the status bar: a person in
   * outline signed out, the GitHub picture signed in. It has words beside
   * it only while sync is not happening or something waits for the user,
   * amber for something to do and the accent for something waiting, and a
   * turning ring while it syncs. A press opens a popover with who is
   * signed in, where the sync stands, and the way to the account's
   * settings and to signing out; signed out, the way to sign in. The count
   * of changes waiting for a yes stays beside the words of any other
   * state. Until the core has read the keychain the mark is a plain disc.
   *
   * A machine asking to join takes the popover over: it opens by itself
   * while the window has focus, or once the window has it again, and asks
   * for the code the machine shows. Opened by itself it leaves the
   * keyboard where it was, and Escape with it while something such as an
   * agent's terminal has it; a press in the popover gives its code field
   * the keyboard. How an answer given here ended is said in it until it is
   * put away. What had the keyboard in it gives it to the popover once
   * it is gone.
   */

  const WIDTH = 300;
  /** A machine asking to join, and how an answer ended, are a little wider. */
  const WIDE = 316;
  const EDGE = 8;

  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  let overview = $derived(chordAccount.overview);
  let told = $derived(said(overview, now));
  let turning = $derived(told.icon === "turning");
  let count = $derived(countWords(overview, told));
  /** A sign-in that failed from the popover, said in it. */
  let signInError = $derived(chordAccount.error?.at === "signIn" ? chordAccount.error.text : null);

  let button = $state<HTMLButtonElement | null>(null);
  let popover = $state<HTMLElement | null>(null);
  let open = $state(false);
  let at = $state({ right: EDGE, bottom: 0 });

  const ACTIONS: Record<Exclude<AccountAction, null>, string> = {
    signInAgain: "Sign in again",
    cancel: "Cancel",
    review: "Review",
    update: "Update Chord",
    choose: "Choose",
    setUp: "Set up",
    saveKey: "Save your key",
    signOut: "Sign out",
  };

  const ANSWER_BUTTONS: Record<AnswerButton, string> = {
    close: "Close",
    openGitHub: "Open GitHub",
    later: "Later",
    makeNewKey: "Make a new key",
  };

  /** The machine asking to join that the popover asks about, and else the
      answer given here it says the end of. */
  let request = $derived(overview.signedIn ? (overview.requests[0] ?? null) : null);
  let answer = $derived(overview.signedIn && request === null ? (answersShown()[0] ?? null) : null);
  let answerTold = $derived(answer === null ? null : answerSaid(answer, now));
  let width = $derived(request !== null || answer !== null ? WIDE : WIDTH);
  /** The code typed for the request, as digits. */
  let code = $state("");
  let codeFor = $state<string | null>(null);
  $effect(() => {
    const pairing = request?.pairing ?? null;
    if (pairing === codeFor) return;
    codeFor = pairing;
    code = "";
  });
  let requestError = $derived(
    chordAccount.requestError !== null &&
      (chordAccount.requestError.pairing === request?.pairing || chordAccount.requestError.pairing === answer?.pairing)
      ? chordAccount.requestError.text
      : null,
  );

  /** The requests already seen, so each new one opens the popover once. */
  let seenRequests = new Set<string>();
  /** A request came while the window did not have focus or the settings
      were over it, and opens the popover once it can be seen. */
  let held = false;
  /** The popover opened by itself, and the keyboard has not been in it. */
  let byItself = false;
  $effect(() => {
    const ids = overview.requests.map((asking) => asking.pairing);
    const fresh = ids.some((id) => !seenRequests.has(id));
    seenRequests = new Set(ids);
    if (!fresh || open || !overview.signedIn) return;
    if (!document.hasFocus() || untrack(() => settingsWindow.open)) {
      held = true;
      return;
    }
    openByItself();
  });

  // The settings lie over the popover: one that opened by itself waits
  // under them, and one held for them opens as they close.
  $effect(() => {
    if (settingsWindow.open)
      untrack(() => {
        if (!open || !byItself || request === null) return;
        close();
        held = true;
      });
    else untrack(tellHeld);
  });

  function tellHeld() {
    if (!held || settingsWindow.open || !document.hasFocus()) return;
    held = false;
    if (request !== null) openByItself();
  }

  $effect(() => {
    window.addEventListener("focus", tellHeld);
    return () => window.removeEventListener("focus", tellHeld);
  });

  /** Opens the popover on a request without taking the keyboard. */
  function openByItself() {
    if (open) return;
    now = Date.now();
    place();
    open = true;
    byItself = true;
  }

  /** A click in the popover on a request, not on one of its controls and
      not one that selected text, gives the code field the keyboard. */
  function onclick(event: MouseEvent) {
    if (request === null) return;
    if ((event.target as Element | null)?.closest("button, input") != null) return;
    if (!(window.getSelection()?.isCollapsed ?? true)) return;
    popover?.querySelector<HTMLElement>("input")?.focus();
  }

  function typed(event: Event) {
    const field = event.currentTarget as HTMLInputElement;
    code = codeDigits(field.value);
    field.value = codeWords(code);
    if (request !== null) typesCode(request.pairing, code);
  }

  function approve() {
    if (request === null || code.length < 6) return;
    void approveRequest(request.pairing, code);
  }

  function press(button: AnswerButton) {
    if (answer === null) return;
    const pairing = answer.pairing;
    if (button === "openGitHub") {
      openGitHubSecurity();
      return;
    }
    close();
    if (button === "makeNewKey") void newKeyAfterNotMe(pairing);
    else void dismissAnswer(pairing);
  }

  function place() {
    if (button === null) return;
    const box = button.getBoundingClientRect();
    const foot = button.closest("footer")?.getBoundingClientRect().top ?? box.top;
    const right = Math.max(EDGE, Math.min(window.innerWidth - box.right - 5, window.innerWidth - EDGE - width));
    at = { right, bottom: window.innerHeight - foot + 6 };
  }

  /** Opens or closes the popover. Opened from the keyboard, its first
      item takes the keyboard, as a menu's does; a click leaves it where it
      was. */
  function toggle(event: MouseEvent) {
    if (open) {
      close();
      return;
    }
    now = Date.now();
    place();
    open = true;
    byItself = false;
    if (event.detail === 0) void tick().then(() => popover?.querySelector<HTMLElement>("button")?.focus());
  }

  function close() {
    open = false;
  }

  /** The keyboard leaving the mark and its popover puts the popover away. */
  function onfocusout(event: FocusEvent) {
    const next = event.relatedTarget as Node | null;
    if (next === null || button?.contains(next) || popover?.contains(next)) return;
    close();
  }

  function settings() {
    close();
    openChordAccount();
  }

  function signOut() {
    close();
    askSignOut();
  }

  function act(action: Exclude<AccountAction, null>) {
    if (action === "signInAgain") {
      // The popover stays to say how the sign-in goes.
      void signIn();
      return;
    }
    if (action === "cancel") {
      void cancelSignIn();
      return;
    }
    if (action === "signOut") {
      signOut();
      return;
    }
    if (action === "update") updateChord();
    else if (action === "choose") openJoining();
    else if (action === "setUp" || action === "saveKey") openSetUp();
    else openChordAccount();
    close();
  }

  // Escape wherever the keyboard is, a press outside the mark and its
  // popover, or the window changing size puts it away.
  $effect(() => {
    if (!open) return;
    return putAway({
      inside: () => [button, popover],
      close,
      control: () => button,
      takesEscape: () => {
        const active = document.activeElement;
        return !byItself || active === null || active === document.body || (popover?.contains(active) ?? false);
      },
    });
  });

  let shownName = $derived(overview.name ?? overview.login ?? "");
  let label = $derived(
    overview.signedIn
      ? `Chord account ${shownName}: ${[told.words ?? told.line, count].filter((part) => part !== null).join(", ")}`
      : `Chord account: ${told.line}`,
  );
</script>

<button
  bind:this={button}
  class={["mark", { open }]}
  data-tone={told.tone}
  data-state={told.state}
  onclick={toggle}
  {onfocusout}
  aria-haspopup="dialog"
  aria-expanded={open}
  aria-label={label}
  title={told.words === null ? "Chord account" : undefined}
  data-testid="account-mark"
>
  {#if told.words !== null}<span class="words" data-testid="account-mark-words">{told.words}</span>{/if}
  {#if count !== null}<span class="count" data-testid="account-mark-count">{count}</span>{/if}
  {#if turning}<span class="ring" data-testid="account-mark-ring"><AccountGlyph name="turning" size={12} /></span>{/if}
  {#if told.state === "loading"}
    <span class="blank" data-testid="account-mark-blank"></span>
  {:else if overview.signedIn}
    <span
      class={["badge", {
        dot: told.tone === "warn" || told.tone === "accent" || count !== null,
        offline: told.state === "offline",
      }]}
    >
      <AccountPicture
        login={overview.login}
        name={overview.name}
        picture={overview.picture}
        size={16}
        testid="account-mark-picture"
      />
    </span>
  {:else}
    <span class="person" data-testid="account-mark-person"><AccountGlyph name="person" size={15} /></span>
  {/if}
</button>

{#if open}
  <!-- A press inside takes the keyboard to the popover itself, so the
       keyboard leaving it on a press is not read as leaving the popover. -->
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_interactive_supports_focus, a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <div
    bind:this={popover}
    class="pop"
    data-card
    role="dialog"
    aria-label="Chord account"
    tabindex="-1"
    data-keeps-focus="popover"
    {@attach fromAction(keptFocus, () => () => popover)}
    {onfocusout}
    {onclick}
    style:right="{at.right}px"
    style:bottom="{at.bottom}px"
    style:width="{width}px"
    data-testid="account-popover"
  >
    {#if !overview.signedIn}
      <div class="hd">
        <span class="person big"><AccountGlyph name="person" size={30} /></span>
        <div class="who">
          <b data-testid="account-popover-name"
            >{overview.signingIn ? "Signing in" : told.state === "loading" ? "Chord account" : "Not signed in"}</b
          >
          <span>Chord account, optional</span>
        </div>
      </div>
      {#if told.state === "noKeychain"}
        <p class="bd" data-testid="account-popover-body"><b>{told.line}.</b> {told.body}</p>
      {:else if told.state === "loading"}
        <p class="bd" data-testid="account-popover-body">Reading the account on this machine.</p>
      {:else}
        <p class="bd" data-testid="account-popover-body">
          {overview.signingIn
            ? "Finish signing in with GitHub in your browser."
            : "Sign in to keep your look, your agents and your preferences on every machine you use."}
        </p>
        {#if signInError !== null}
          <p class="bd bad" role="alert" data-testid="account-popover-error">{signInError}</p>
        {/if}
        <div class="ft">
          {#if overview.signingIn}
            <button class="btn" onclick={() => void cancelSignIn()} data-testid="account-popover-cancel">Cancel</button>
          {:else}
            <button class="btn" onclick={() => void signIn()} data-testid="account-popover-sign-in"
              ><AccountGlyph name="github" size={13} />Sign in with GitHub</button
            >
          {/if}
        </div>
      {/if}
    {:else if request !== null}
      {#key request.pairing}
        <div class="hd" data-testid="account-request">
          <span class="ic big accent"><AccountGlyph name="laptop" size={22} /></span>
          <div class="who wrap said">
            <b>A machine wants to join your account</b>
            <span data-testid="account-request-line">{requestLine(request, now)}</span>
          </div>
        </div>
        <div class="bd">
          Type the code it shows. Do this only if you are signing in there now.
          <input
            class="codefield"
            value={codeWords(code)}
            oninput={typed}
            onkeydown={(event) => {
              if (event.key !== "Enter") return;
              event.preventDefault();
              approve();
            }}
            inputmode="numeric"
            autocomplete="off"
            spellcheck="false"
            placeholder="000 000"
            aria-label="The code the machine shows"
            data-testid="account-request-code"
          />
        </div>
        {#if requestError !== null}
          <p class="bd bad" role="alert" data-testid="account-request-error">{requestError}</p>
        {/if}
        <div class="ft">
          <button
            class="btn"
            onclick={() => request !== null && void notMe(request.pairing)}
            aria-disabled={chordAccount.answeringRequest !== null}
            data-testid="account-request-not-me">Not me</button
          >
          <button
            class="btn pri"
            onclick={approve}
            disabled={code.length < 6}
            aria-disabled={chordAccount.answeringRequest !== null}
            data-testid="account-request-approve">Approve</button
          >
        </div>
      {/key}
    {:else if answer !== null && answerTold !== null}
      <div class="hd" data-testid="account-answer" data-state={answer.state}>
        <span class="ic big {answerTold.icon}"
          ><AccountGlyph
            name={answerTold.icon === "warn" ? "caution" : answerTold.icon}
            size={22}
          /></span
        >
        <div class="who wrap">
          <b data-testid="account-answer-title">{answerTold.title}</b>
          <span>{answerTold.sub}</span>
        </div>
      </div>
      {#if answerTold.body !== null}
        <p class="bd" data-testid="account-answer-body">{answerTold.body}</p>
      {/if}
      {#if requestError !== null}
        <p class="bd bad" role="alert" data-testid="account-request-error">{requestError}</p>
      {/if}
      {#if answerTold.buttons.length > 0}
        <div class="ft">
          {#each answerTold.buttons as button (button)}
            <button
              class={["btn", { pri: button === "makeNewKey" }]}
              onclick={() => press(button)}
              data-testid="account-answer-button"
              data-button={button}>{ANSWER_BUTTONS[button]}</button
            >
          {/each}
        </div>
      {/if}
    {:else}
      <div class="hd">
        <AccountPicture login={overview.login} name={overview.name} picture={overview.picture} size={32} />
        <div class="who">
          <b data-testid="account-popover-name">{shownName}</b>
          <span data-testid="account-popover-login">{overview.login} on GitHub</span>
        </div>
      </div>
      <div class="st" data-tone={told.tone} data-testid="account-popover-state">
        {#if told.icon !== "none"}<span class="ic {told.icon}"><AccountGlyph name={told.icon} size={14} /></span>{/if}
        <span class="line">{told.line}</span>
        {#if told.meta !== null}<em>{told.meta}</em>{/if}
      </div>
      {#if told.body !== null}
        <p class="bd" data-testid="account-popover-body">{told.body}</p>
      {/if}
      {#if signInError !== null}
        <p class="bd bad" role="alert" data-testid="account-popover-error">{signInError}</p>
      {/if}
      {#if told.action !== null && told.action !== "signOut"}
        {const action = $derived(told.action)}
        <div class="ft">
          <button
            class={["btn", { pri: action !== "cancel" }]}
            onclick={() => act(action)}
            data-testid="account-popover-action"
            >{#if action === "signInAgain"}<AccountGlyph name="github" size={13} />{/if}{ACTIONS[action]}</button
          >
        </div>
      {:else}
        <div class="menu">
          <button class="mi" onclick={settings} data-testid="account-popover-settings"
            >Account settings<kbd>{describe(chordFor("settings"))}</kbd></button
          >
          <button class="mi" onclick={signOut} data-testid="account-popover-sign-out">Sign out</button>
        </div>
      {/if}
    {/if}
  </div>
{/if}

<style>
  /* Like the bar's other readouts, the mark has no fill of its own: its
     padding is its hover, bled into the gap before it. */
  .mark {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 22px;
    padding: 0 5px;
    margin: 0 -5px 0 -5px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    color: var(--status-quiet, var(--ink-3));
    cursor: pointer;
  }

  .mark:hover,
  .mark.open {
    background: var(--hover, color-mix(in srgb, var(--ink) 10%, transparent));
    color: var(--ink-2);
  }

  .mark:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .mark[data-tone="warn"] .words {
    color: var(--dormant);
  }

  .mark[data-tone="accent"] .words,
  .count {
    color: var(--accent);
  }

  .blank {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--ink-3) 35%, transparent);
  }

  /* Offline, the picture is greyed, as nothing reaches the account. */
  .badge.offline :global(.picture) {
    filter: grayscale(1);
    opacity: 0.7;
  }

  .ring {
    display: inline-flex;
    color: var(--accent);
  }

  .person {
    display: inline-flex;
  }

  .badge {
    position: relative;
    display: inline-flex;
  }

  .badge.dot::after {
    content: "";
    position: absolute;
    top: -2px;
    right: -2px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 2px var(--status-bg);
  }

  .mark[data-tone="warn"] .badge.dot::after {
    background: var(--dormant);
  }

  /* ---- the popover ---- */

  .pop {
    position: fixed;
    z-index: 30;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    border-radius: calc(var(--radius) + 3px);
    background: var(--paint-surface);
    box-shadow:
      0 0 0 1px var(--divider, var(--rule-strong)),
      0 12px 32px color-mix(in srgb, black 24%, transparent);
    color: var(--ink);
    font-family: var(--chrome);
    font-size: var(--row-size);
    white-space: normal;
    cursor: default;
  }

  .pop:focus {
    outline: none;
  }

  /* The request can be selected to copy, unlike the chrome around it. */
  .said {
    user-select: text;
    -webkit-user-select: text;
  }

  .hd {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 14px;
  }

  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .who b {
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .who span {
    color: var(--ink-3);
    font-size: calc(var(--row-size) - 0.5px);
  }

  .person.big {
    color: var(--ink-3);
  }

  .who.wrap b {
    white-space: normal;
  }

  .ic.big {
    flex: none;
    align-self: flex-start;
    margin-top: 1px;
  }

  .ic.accent,
  .ic.big.turning {
    color: var(--accent);
  }

  .ic.big.warn,
  .ic.big.info {
    color: var(--dormant);
  }

  .codefield {
    box-sizing: border-box;
    display: block;
    width: 100%;
    height: 40px;
    margin-top: 10px;
    padding: 0 11px;
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--field-bg);
    font: 600 19px var(--mono);
    letter-spacing: 0.1em;
    text-align: center;
    color: var(--ink);
    outline: none;
  }

  .codefield::placeholder {
    color: var(--ink-3);
    opacity: 0.6;
  }

  .codefield:focus {
    box-shadow: 0 0 0 1.5px var(--accent);
  }

  .st {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 14px;
    border-top: 1px solid var(--divider, var(--rule));
    color: var(--ink-2);
  }

  .st em {
    margin-left: auto;
    font-style: normal;
    color: var(--ink-3);
    font-size: calc(var(--row-size) - 0.5px);
    white-space: nowrap;
  }

  .ic {
    display: inline-flex;
    color: var(--ink-3);
  }

  .ic.check {
    color: var(--add);
  }

  .ic.turning,
  .st[data-tone="accent"] .ic {
    color: var(--accent);
  }

  .st[data-tone="warn"] .ic {
    color: var(--dormant);
  }

  .bd {
    margin: 0;
    padding: 11px 14px 12px;
    border-top: 1px solid var(--divider, var(--rule));
    color: var(--ink-2);
    line-height: 1.45;
  }

  .bd b {
    font-weight: 600;
    color: var(--ink);
  }

  .bd.bad {
    color: var(--del);
  }

  .ft {
    display: flex;
    gap: 8px;
    padding: 10px 14px 12px;
    border-top: 1px solid var(--divider, var(--rule));
  }

  .btn {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    height: 30px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    color: var(--ink);
    cursor: pointer;
  }

  .btn:hover:not(:disabled, [aria-disabled="true"]) {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }

  .btn:disabled,
  .btn[aria-disabled="true"] {
    opacity: 0.45;
    cursor: default;
  }

  .btn.pri {
    box-shadow: none;
    background: var(--accent);
    color: var(--on-accent, var(--surface));
  }

  .btn.pri:hover:not(:disabled, [aria-disabled="true"]) {
    background: var(--accent);
    filter: brightness(1.06);
  }

  .menu {
    display: flex;
    flex-direction: column;
    padding: 4px 0;
    border-top: 1px solid var(--divider, var(--rule));
  }

  .mi {
    display: flex;
    align-items: center;
    height: 30px;
    padding: 0 14px;
    border: 0;
    background: none;
    font: inherit;
    text-align: left;
    color: var(--ink);
    cursor: pointer;
  }

  .mi:hover {
    background: color-mix(in srgb, var(--paint-surface) 90%, var(--ink) 10%);
  }

  .mi kbd {
    margin-left: auto;
    font: calc(var(--row-size) - 1px) var(--chrome);
    color: var(--ink-3);
  }

  .btn:focus-visible,
  .mi:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
</style>
