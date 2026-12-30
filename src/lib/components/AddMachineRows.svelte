<script lang="ts">
  import { untrack } from "svelte";
  import { fromAction } from "svelte/attachments";
  import { ADD_KINDS, adding, answerInRow, rowsAsking, type AddKind } from "$lib/addingMachine.svelte";
  import { chordAccount } from "$lib/chordAccount.svelte";
  import { core } from "$lib/core";
  import { reveal } from "$lib/keptFocus";
  import { RELEASES } from "$lib/androidFile";
  import { addServer } from "$lib/machines.svelte";
  import AccountAddPhone from "./AccountAddPhone.svelte";
  import AccountAnswerRow from "./AccountAnswerRow.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";
  import AccountPhoneAsks from "./AccountPhoneAsks.svelte";
  import AccountRequestAsk from "./AccountRequestAsk.svelte";
  import UpdateCommand from "./UpdateCommand.svelte";

  /**
   * A row each for a computer, a server and a phone. One is open at a time
   * with its steps, and the question that ends them is asked in its place.
   * A row with a question opens by itself and stays open whichever other
   * is opened, so none hides another. Closed by hand it says that one
   * waits.
   *
   * `off`: machines cannot be opened through the account, which leaves a
   * computer, for its settings. `ready`: the account's key is here, which
   * adding needs; without it only a row that asks is open to use.
   */

  let { now, off, ready }: { now: number; off: boolean; ready: boolean } = $props();

  let overview = $derived(chordAccount.overview);
  let asking = $derived(rowsAsking(overview));

  const ROWS: Record<AddKind, { name: string; line: string; glyph: "laptop" | "server" | "phone" }> = {
    computer: { name: "A computer", line: "Mac, Windows or Linux", glyph: "laptop" },
    server: { name: "A server", line: "A machine without a window, reached from a terminal", glyph: "server" },
    phone: { name: "A phone", line: "Android, to follow and answer your sessions", glyph: "phone" },
  };

  const OFF_LINE = "Keeps your settings on both. Its sessions cannot be opened from here yet.";
  const HOMEBREW = "https://github.com/elva-labs/chord/blob/main/docs/remote.md#setting-up-a-server";

  function isOpen(kind: AddKind): boolean {
    return asking.has(kind) ? !adding.folded.includes(kind) : adding.open === kind && !shut(kind);
  }

  function shut(kind: AddKind): boolean {
    return !asking.has(kind) && (!ready || (off && kind !== "computer"));
  }

  function asks(kind: AddKind): string | null {
    if (!asking.has(kind) || isOpen(kind)) return null;
    if (kind === "phone") return overview.phone?.status === "request" ? "A phone asks to join" : null;
    return overview.requests.some((one) => adding.as[one.pairing] === kind) ? "A machine asks to join" : null;
  }

  function toggle(kind: AddKind) {
    if (asking.has(kind)) {
      adding.folded = isOpen(kind) ? [...adding.folded, kind] : adding.folded.filter((one) => one !== kind);
      return;
    }
    // Rows being read stay when a first machine comes to the list.
    adding.shown = true;
    adding.open = adding.open === kind ? null : kind;
  }

  function openLink(event: MouseEvent, url: string) {
    event.preventDefault();
    void core().openUrl(url).catch(() => {});
  }

  /** Steps opened by hand come into view. */
  function intoView(node: HTMLElement) {
    untrack(() => node.scrollIntoView?.({ block: "nearest" }));
  }
</script>

{#each ADD_KINDS as kind (kind)}
  {const row = $derived(ROWS[kind])}
  {const opened = $derived(isOpen(kind))}
  {const waits = $derived(asks(kind))}
  <div class="s-wrap" data-testid="add-row" data-kind={kind} data-keeps-focus={kind}>
    <button
      class={["s-row s-fold kind", { on: opened }]}
      onclick={() => toggle(kind)}
      disabled={shut(kind)}
      aria-expanded={opened}
      data-testid="add-{kind}"
    >
      <span class="who">
        <span class="ic"><AccountGlyph name={row.glyph} size={16} /></span>
        <span class="s-name"
          ><span>{row.name}</span><small class={{ waits: waits !== null }} data-testid="add-{kind}-line"
            >{waits ?? (off && kind === "computer" ? OFF_LINE : row.line)}</small
          ></span
        >
      </span>
      {#if !shut(kind)}
        <span class={["s-chev", { rot: opened }]} aria-hidden="true"
          ><svg viewBox="0 0 16 16" width="12" height="12"><path d="M6 3.5 10.5 8 6 12.5" /></svg></span
        >
      {/if}
    </button>
    {#if opened && asking.has(kind)}
      <div class="asks" data-testid="add-{kind}-asks">
        {#if kind === "phone"}
          <div {@attach fromAction(reveal)}><AccountPhoneAsks {now} icon={false} /></div>
        {:else}
          {#each overview.requests.filter((one) => adding.as[one.pairing] === kind) as request (request.pairing)}
            <div class="s-wrap" {@attach fromAction(reveal)}><AccountRequestAsk {request} {now} icon={false} /></div>
          {/each}
          {#each overview.answers.filter((one) => answerInRow(one) && adding.as[one.pairing] === kind) as answer (answer.pairing)}
            <div class="s-wrap"><AccountAnswerRow {answer} {now} icon={false} /></div>
          {/each}
        {/if}
      </div>
    {:else if opened}
      <div class="how" {@attach fromAction(intoView)} data-testid="add-{kind}-steps">
        {#if kind === "computer"}
          <ol>
            <li>
              <b>Install Chord on it</b> from
              <a href={RELEASES} onclick={(event) => openLink(event, RELEASES)} data-testid="add-releases"
                >{RELEASES.replace("https://", "")}</a
              >.
            </li>
            <li>
              <b>Sign in there</b> with the same GitHub account.
              {#if !off}<small>Chord asks on each computer whether your others may use it.</small>{/if}
            </li>
            <li><b>Type the code it shows.</b> Chord asks for it in this row.</li>
          </ol>
        {:else if kind === "server"}
          <ol>
            <li>
              <b>Run this on the server.</b>
              <div class="command"><UpdateCommand commands={addServer()} testid="add-server-command" /></div>
              <small
                >Or <a href={HOMEBREW} onclick={(event) => openLink(event, HOMEBREW)} data-testid="add-homebrew"
                  >install it with Homebrew</a
                >.</small
              >
            </li>
            <li><b>Open the page it prints,</b> and type its first code there.</li>
            <li><b>Type its second code here.</b> Chord asks for it in this row.</li>
          </ol>
        {:else}
          <AccountAddPhone />
        {/if}
      </div>
    {/if}
  </div>
{/each}

<style>
  .kind {
    cursor: pointer;
  }

  .kind:disabled {
    cursor: default;
    opacity: 0.6;
    background: none;
    color: var(--ink);
  }

  .who {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .ic {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
  }

  .kind.on .ic {
    color: var(--accent);
  }

  .waits {
    color: var(--accent);
  }

  .s-chev svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .asks,
  .how {
    border-top: 1px solid var(--divider, var(--rule));
  }

  .asks > .s-wrap + .s-wrap {
    border-top: 1px solid var(--divider, var(--rule));
  }

  /* The steps, under the row's name. */
  .how {
    padding: 14px 16px 16px 42px;
    font-family: var(--chrome);
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .how :global(ol) {
    flex: 1 1 250px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    margin: 0;
    padding: 0;
    list-style: none;
    counter-reset: step;
  }

  .how :global(li) {
    position: relative;
    padding-left: 22px;
    counter-increment: step;
  }

  .how :global(li::before) {
    content: counter(step);
    position: absolute;
    left: 0;
    font-variant-numeric: tabular-nums;
    color: var(--ink-3);
  }

  .how :global(li b) {
    font-weight: 500;
    color: var(--ink);
  }

  .how :global(li small) {
    display: block;
    font-size: 12px;
    color: var(--ink-3);
  }

  .how :global(li .s-btn) {
    margin-top: 6px;
  }

  .how :global(a) {
    color: var(--ink-2);
    text-decoration: underline;
    text-underline-offset: 2px;
    overflow-wrap: anywhere;
  }

  .command {
    max-width: 520px;
    margin: 5px 0 3px;
  }
</style>
