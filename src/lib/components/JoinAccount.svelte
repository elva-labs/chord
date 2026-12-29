<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { onDestroy, onMount, tick } from "svelte";
  import { KIND_NAMES, bothName, clashLede, clashLines, singleWords } from "$lib/accountChanges";
  import {
    chooseJoining,
    chordAccount,
    closeJoining,
    joiningPages,
    loadMachines,
    otherMachinesName,
    thisMachineName,
  } from "$lib/chordAccount.svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import type { AccountKept } from "$lib/core";
  import { tabWithin } from "$lib/tabStops";
  import AccountGlyph from "./AccountGlyph.svelte";
  import AccountPicture from "./AccountPicture.svelte";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  /**
   * The choice syncing waits on when this machine and the account both
   * have settings: which settings go on, the account's picked, and for
   * each name both sides use for different things, which to keep, both
   * picked for each. Only the pages that apply are shown. Continue on the
   * last answers the core; until then nothing changes, and Escape or Not
   * now leaves the choice for later. The keyboard goes back where it was
   * once the dialog is gone.
   */

  type Keep = AccountKept["keep"];

  let overview = $derived(chordAccount.overview);
  let sync = $derived(overview.sync.state === "choosing" ? overview.sync : null);
  let pages = $derived(joiningPages(overview));
  let page = $state(0);
  let current = $derived(pages[Math.min(page, pages.length - 1)] ?? "settings");
  let last = $derived(page >= pages.length - 1);
  let side = $state<"account" | "thisMachine">("account");
  let keeps = $state<Record<string, Keep>>({});
  let machine = $derived(thisMachineName());
  let others = $derived(otherMachinesName());

  let dialog = $state<HTMLElement | null>(null);

  const KEEPS: { keep: Keep; label: string }[] = [
    { keep: "both", label: "Keep both" },
    { keep: "thisMachine", label: "This machine's" },
    { keep: "account", label: "The account's" },
  ];

  function keyOf(clash: { kind: string; id: string }): string {
    return `${clash.kind}:${clash.id}`;
  }

  function keepOf(clash: { kind: string; id: string }): Keep {
    return keeps[keyOf(clash)] ?? "both";
  }

  function hint(clash: NonNullable<typeof sync>["clashes"][number]): string {
    const keep = keepOf(clash);
    if (clash.kind === "style" && keep === "both") return "One style sheet per machine: the account's, with this machine's set aside";
    if (keep === "both") return `This machine's becomes "${bothName(clash, machine)}"`;
    if (keep === "thisMachine") return "The account's is replaced, on your other machines too";
    return "This machine's is set aside";
  }

  /** Where the keyboard was before the dialog took it. */
  let before: HTMLElement | null = null;

  onMount(() => {
    before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (chordAccount.machines === null) void loadMachines();
    void focusFirst();
  });

  onDestroy(() => {
    if (before?.isConnected) before.focus();
  });

  async function focusFirst() {
    await tick();
    dialog?.querySelector<HTMLElement>("[aria-checked='true'], button")?.focus();
  }

  function next() {
    if (!last) {
      page += 1;
      void focusFirst();
      return;
    }
    const kept: AccountKept[] = (sync?.clashes ?? []).map((clash) => ({
      kind: clash.kind,
      id: clash.id,
      keep: keepOf(clash),
      account: clash.account,
    }));
    void chooseJoining(side, kept);
  }

  function back() {
    page = Math.max(0, page - 1);
    void focusFirst();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Tab") {
      tabWithin(event, event.currentTarget as HTMLElement);
      return;
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    closeJoining();
  }

  /** The arrows move a clash's keep along its three, as a radio group's do. */
  function keepKeys(event: KeyboardEvent, clash: { kind: string; id: string }) {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (step === undefined) return;
    event.preventDefault();
    const at = KEEPS.findIndex((option) => option.keep === keepOf(clash));
    keeps[keyOf(clash)] = KEEPS[(at + step + KEEPS.length) % KEEPS.length].keep;
    const group = (event.currentTarget as HTMLElement).parentElement;
    void tick().then(() => group?.querySelector<HTMLElement>("[aria-checked='true']")?.focus());
  }

  /** The arrows move the pick between the two sides, as a radio group's do. */
  function sideKeys(event: KeyboardEvent) {
    if (!["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(event.key)) return;
    event.preventDefault();
    side = side === "account" ? "thisMachine" : "account";
    void tick().then(() => dialog?.querySelector<HTMLElement>("[role='radio'][aria-checked='true']")?.focus());
  }
</script>

{#if sync !== null && pages.length > 0}
  <div class="scrim" aria-hidden="true" data-testid="join-scrim"></div>
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    bind:this={dialog}
    class={["join s-dialog", { wide: current === "names" }]}
    role="dialog"
    aria-modal="true"
    aria-labelledby="join-title"
    tabindex="-1"
    {onkeydown}
    {@attach windowDialog(closeJoining)}
    {@attach fromAction(coversBrowser)}
    data-card
    data-page={current}
    data-testid="join-account"
  >
    {#if current === "settings"}
      <div class="top">
        <AccountPicture login={overview.login} name={overview.name} picture={overview.picture} size={44} />
        <h2 id="join-title" class="big">Which settings go on?</h2>
        <p class="lede">This machine has its own {singleWords(sync.kinds)}, and so does your account.</p>
      </div>
      <div class="opts" role="radiogroup" aria-labelledby="join-title" data-testid="join-sides">
        {#each [{ value: "account", name: "Use the account's", line: `As on ${others}. This machine's are kept aside here, unused.` }, { value: "thisMachine", name: "Keep this machine's", line: `They become the account's, on ${others} too.` }] as option (option.value)}
          {const on = $derived(side === option.value)}
          <button
            type="button"
            class={["opt", { on }]}
            role="radio"
            aria-checked={on}
            tabindex={on ? 0 : -1}
            onclick={() => (side = option.value as typeof side)}
            onkeydown={sideKeys}
            data-testid="join-side"
            data-side={option.value}
          >
            <span class="dot" aria-hidden="true"></span>
            <span class="txt"><b>{option.name}</b><small>{option.line}</small></span>
          </button>
        {/each}
      </div>
      <p class="kept" data-testid="join-kept">
        <span class="ok"><AccountGlyph name="check" size={14} /></span>Agents, teams, workflows and themes are kept from
        both, whichever you pick.
      </p>
    {:else}
      {const lede = $derived(clashLede(sync.clashes))}
      <p class="eyebrow">Joining your account</p>
      <h2 id="join-title" class="title">{lede.title}</h2>
      <p class="line">{lede.line}</p>
      <div class="clashes">
        {#each sync.clashes as clash (keyOf(clash))}
          <div class="clash" data-testid="join-clash" data-key={keyOf(clash)}>
            <div class="ch">
              <b>{clash.name}</b><span class="kind">{KIND_NAMES[clash.kind] ?? clash.kind}</span>
            </div>
            <div class="sides">
              <div class="side" data-testid="join-clash-here">
                <span class="where">On this machine</span>
                <pre>{clashLines(clash, "here").join("\n")}</pre>
              </div>
              <div class="side" data-testid="join-clash-account">
                <span class="where">In your account</span>
                <pre>{clashLines(clash, "account").join("\n")}</pre>
              </div>
            </div>
            <div class="cf">
              <div class="keeps" role="radiogroup" aria-label="Which {clash.name} to keep">
                {#each KEEPS as option (option.keep)}
                  {const on = $derived(keepOf(clash) === option.keep)}
                  <button
                    type="button"
                    class={["keep", { on }]}
                    role="radio"
                    aria-checked={on}
                    tabindex={on ? 0 : -1}
                    onclick={() => (keeps[keyOf(clash)] = option.keep)}
                    onkeydown={(event) => keepKeys(event, clash)}
                    data-testid="join-keep"
                    data-keep={option.keep}>{option.label}</button
                  >
                {/each}
              </div>
              <span class="hint" data-testid="join-hint">{hint(clash)}</span>
            </div>
          </div>
        {/each}
      </div>
    {/if}
    {#if chordAccount.joinError !== null}
      <p class="error" role="alert" data-testid="join-error">{chordAccount.joinError}</p>
    {/if}
    <div class="ft">
      {#if page > 0}
        <button class="s-quiet" onclick={back} data-testid="join-back">Back</button>
      {:else}
        <button class="s-quiet" onclick={closeJoining} data-testid="join-later">Not now</button>
      {/if}
      <button class="s-btn pri" onclick={next} disabled={chordAccount.choosing} data-testid="join-continue"
        >Continue</button
      >
    </div>
  </div>
{/if}

<style>
  /* Over everything, the settings among it, since syncing waits on it. */
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 30;
    background: color-mix(in srgb, var(--bg) 70%, transparent);
  }

  .join {
    position: fixed;
    top: 50%;
    left: 50%;
    z-index: 31;
    box-sizing: border-box;
    width: min(440px, calc(100vw - 48px));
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
    color: var(--ink);
    outline: none;
  }

  .join.wide {
    width: min(720px, calc(100vw - 48px));
  }

  :global(:root[data-cards]) .join {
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
    max-width: 34ch;
    margin: 0 0 18px;
    font-size: 13px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .opts {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .opt {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    width: 100%;
    padding: 12px 14px;
    border: 1px solid var(--s-card-edge);
    border-radius: var(--card-radius);
    background: var(--s-card-fill);
    font-family: var(--chrome);
    text-align: left;
    color: var(--ink);
    cursor: pointer;
  }

  .opt.on {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent-soft) 70%, var(--s-card-fill));
  }

  .opt:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .dot {
    flex: none;
    box-sizing: border-box;
    width: 16px;
    height: 16px;
    margin-top: 1px;
    border: 1.5px solid var(--ink-3);
    border-radius: 50%;
  }

  .opt.on .dot {
    border: 4.5px solid var(--accent);
  }

  .txt {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .txt b {
    font-size: 13px;
    font-weight: 600;
  }

  .txt small {
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--ink-2);
  }

  .kept {
    display: flex;
    gap: 9px;
    margin: 16px 2px 0;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--ink-2);
  }

  .ok {
    display: inline-flex;
    flex: none;
    margin-top: 1px;
    color: var(--add);
  }

  .eyebrow {
    margin: 0 0 4px;
    font-size: 12px;
    color: var(--ink-3);
  }

  .title {
    margin: 0 0 6px;
    font-size: 16px;
    font-weight: 600;
  }

  .line {
    margin: 0 0 16px;
    font-size: 13px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .clashes {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .clash {
    border: 1px solid var(--s-card-edge);
    border-radius: var(--card-radius);
    background: var(--s-card-fill);
    overflow: hidden;
  }

  .ch {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 14px;
    font-size: 13px;
  }

  .kind {
    display: inline-flex;
    align-items: center;
    height: 17px;
    padding: 0 5px;
    border: 1px solid var(--rule-strong, var(--rule));
    border-radius: var(--radius-tag, 4px);
    font-size: 10.5px;
    color: var(--ink-3);
  }

  .sides {
    display: grid;
    grid-template-columns: 1fr 1fr;
    border-top: 1px solid var(--rule);
  }

  .side {
    min-width: 0;
    padding: 10px 14px 12px;
  }

  .side + .side {
    border-left: 1px solid var(--rule);
  }

  .where {
    display: block;
    margin-bottom: 4px;
    font-size: 11.5px;
    color: var(--ink-3);
  }

  pre {
    margin: 0;
    font: 12px/1.55 var(--mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    color: var(--ink);
  }

  .cf {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    padding: 10px 14px;
    border-top: 1px solid var(--rule);
  }

  .keeps {
    display: flex;
    gap: 6px;
  }

  .keep {
    height: 24px;
    padding: 0 9px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: 12.5px var(--chrome);
    color: var(--ink-2);
    cursor: pointer;
  }

  .keep:hover {
    color: var(--ink);
  }

  .keep.on {
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, transparent);
    color: var(--accent);
  }

  .keep:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .hint {
    margin-left: auto;
    font-size: 12px;
    color: var(--ink-3);
  }

  .error {
    margin: 12px 0 0;
    font-size: 12.5px;
    color: var(--del);
  }

  .ft {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
</style>
