<script lang="ts">
  import { browser } from "$lib/browser.svelte";
  import { agentVisible } from "$lib/layout.svelte";
  import { chordAccount, loadMachines } from "$lib/chordAccount.svelte";
  import { hosting, readHosting, setOpen } from "$lib/hosting.svelte";
  import { hostingOffer } from "$lib/hostingOffer";
  import { machineLists } from "$lib/machineLists.svelte";
  import { relay } from "$lib/relay.svelte";
  import AskCard from "./AskCard.svelte";
  import AskChoices from "./AskChoices.svelte";

  let account = $derived(chordAccount.overview);
  let another = $derived(machineLists.machines.length > 0 || relay.machines.length > 0 ||
    relay.phones.length > 0 || !!chordAccount.machines?.some(one => !one.current));
  let due = $derived(hostingOffer(account, hosting.open, another, hosting.answered) === "ask");
  let shown = $state(false);
  let choices = $derived([
    { id: "open", label: "Turn on", testid: "hosting-yes", primary: true, disabled: hosting.changing, run: () => void setOpen(true) },
    { id: "later", label: "Not now", testid: "hosting-later", quiet: true, disabled: hosting.changing, run: () => void setOpen(null) },
  ]);

  $effect(() => {
    if (account.signedIn && account.keys === "held" && !account.signedOutEverywhere && chordAccount.machines === null) void loadMachines();
  });

  // A window holds the lock only while it can show the question. On handoff
  // read the answer again, since another window may have just recorded it.
  $effect(() => {
    const owner = hosting.owner;
    if (!owner || !due || !agentVisible() || browser.covered) return;
    let timer: ReturnType<typeof setTimeout>;
    let claim: AbortController | undefined;
    const events = ["keydown", "keyup", "input", "pointerdown", "pointerup", "pointercancel"];
    // In-pane prompts and completion menus need not cover the native browser.
    const blockers = [
      'dialog[open]', '[role="dialog"]', '[role="alertdialog"]', '[aria-modal="true"]',
      '[role="menu"]', '[aria-haspopup][aria-expanded="true"]', '.menu', '.picker [role="listbox"]',
      '.wpop', '.ask-card:not([data-testid="hosting-offer"])',
    ].join(",");
    function blocked() {
      return document.hidden || !document.hasFocus() ||
        Array.from(document.querySelectorAll(blockers)).some(el => el.getClientRects().length && !el.closest("[inert]"));
    }
    function release() {
      clearTimeout(timer);
      claim?.abort();
      claim = undefined;
      shown = false;
    }
    function wait(event: Event) {
      if (shown) return;
      observer.disconnect();
      release();
      if (event.type !== "pointerdown" && event.type !== "keydown") timer = setTimeout(ask, 3000);
    }
    function check() {
      if (blocked()) release();
      else if (!claim) {
        observer.disconnect();
        clearTimeout(timer);
        timer = setTimeout(ask, 3000);
      }
    }
    function ask() {
      observer.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["hidden", "open", "aria-expanded", "inert"] });
      if (blocked()) return;
      claim = new AbortController();
      const { signal } = claim;
      async function display() {
        await readHosting();
        if (signal.aborted || hosting.owner !== owner || !due || blocked()) return;
        shown = true;
        await new Promise<void>(resolve => signal.addEventListener("abort", () => resolve(), { once: true }));
      }
      if (navigator.locks) {
        void navigator.locks.request("chord.hostingOffer", { signal }, display).catch(error => {
          if (!signal.aborted) console.error(error);
        });
      } else void display();
    }
    const observer = new MutationObserver(check);
    for (const event of events) window.addEventListener(event, wait, true);
    window.addEventListener("focus", check);
    window.addEventListener("blur", release);
    document.addEventListener("visibilitychange", check);
    timer = setTimeout(ask, 3000);
    return () => {
      observer.disconnect();
      release();
      for (const event of events) window.removeEventListener(event, wait, true);
      window.removeEventListener("focus", check);
      window.removeEventListener("blur", release);
      document.removeEventListener("visibilitychange", check);
    };
  });
</script>

{#if shown}
  <div class="offer" data-card>
    <AskCard variant="offer" role="status" data-testid="hosting-offer" error={hosting.error}>
      {#snippet what()}<b>Use this machine from my others?</b>{/snippet}
      {#snippet fact()}Your other machines and phones can see sessions, start work, run commands and change files here.{/snippet}
      {#snippet actions()}<AskChoices {choices} />{/snippet}
    </AskCard>
  </div>
{/if}

<style>
  .offer {
    flex: none;
    margin: 8px;
  }
  .offer > :global(.ask-card) {
    border-radius: var(--card-radius, 0px);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
  }
</style>
