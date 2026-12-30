<script lang="ts">
  /**
   * What stands between a tap on a command the agent offered and its run:
   * the whole command, the computer and the folder it runs in.
   *
   * What runs is what stands here. Where the computer offers something else
   * by now, that is looked at first, on a button that only shows it, and
   * pressed again. Run takes no press until a moment after anything here
   * changed, nor before all of it was seen.
   */
  import { onMount, tick } from "svelte";
  import { SETTLE } from "$lib/components/AskChoices.svelte";
  import { hidden } from "$lib/bang";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Ask } from "../commandRuns";
  import type { Commands } from "../commands.svelte";
  import { covered } from "../route.svelte";

  interface Props {
    ask: Ask;
    store: Commands;
    place: string;
    agent: string;
    /** The computer answers now; else why nothing can run. */
    live: boolean;
    away: string;
    /** What the session holds its agent to, which holds no command. */
    holds: "reads" | "plan" | null;
    /** The same command runs in this session, or waits to. */
    already: "running" | "waiting" | null;
    onClose: () => void;
    onLook: (ask: Ask) => void;
    onRun: (ask: Ask) => void;
    /** Puts the keyboard's place back as the sheet goes. */
    onGone: () => void;
  }

  let { ask, store, place, agent, live, away, holds, already, onClose, onLook, onRun, onGone }: Props = $props();

  let sheet = $state<HTMLElement | null>(null);
  let heading = $state<HTMLElement | null>(null);
  let body = $state<HTMLElement | null>(null);
  let whole = $state<HTMLElement | null>(null);

  const last = $derived(store.last(ask.command));
  const now = $derived(store.look(ask.block, ask.command));
  const known = $derived(live && store.fresh);
  /** What the computer offers here by now, where that is not what is shown. */
  const other = $derived(known && now && (now.offer !== ask.offer || now.folder !== ask.folder) ? now : null);
  const off = $derived(
    last?.phase === "going" ? "The last one is still on its way."
      : last?.phase === "lost" ? `Not known if the last one started. ${live ? `Asking ${place}…` : `Chord asks ${place} when it is back.`}`
      : !live ? away
      : !known ? `Asking ${place}…`
      : now === null ? `${place} no longer offers this.`
      : other ? (other.folder !== ask.folder ? "The session is now in another folder." : `Something changed on ${place} since you opened this.`)
      : null,
  );
  const held = $derived(holds && `${holds === "reads" ? "This session reads only." : "This session only plans."} That holds ${agent}, not what you run, so this can change files.`);
  const note = $derived(last?.phase === "unknown" ? `${place} can’t tell whether the last one ran.` : already && `This is already ${already}.`);
  const looks = $derived(other !== null && last?.phase !== "going" && last?.phase !== "lost");

  let seen = $state(false);
  let armed = $state(false);
  /** The command has more than three lines, of which three always show. */
  let tall = $state(false);
  const atEnd = (node: HTMLElement) => node.scrollTop + node.clientHeight >= node.scrollHeight - 4;
  function look() {
    if (whole) tall = whole.scrollHeight > 3.5 * parseFloat(getComputedStyle(whole).lineHeight) + 20;
    if (whole && body && atEnd(whole) && atEnd(body)) seen = true;
  }
  $effect(() => {
    void ask;
    seen = false;
    if (whole) whole.scrollTop = 0;
    void tick().then(look);
  });
  $effect(() => {
    void ask; void off; void held; void note; void place;
    armed = false;
    const timer = setTimeout(() => { armed = true; }, SETTLE);
    return () => clearTimeout(timer);
  });

  function run() {
    if (looks && other) onLook(other);
    else if (armed && seen && off === null) onRun(ask);
  }

  /** A character that is not drawn, or that changes how others are, as its
      number. */
  const plain = (text: string) => [...text].map((sign) => (sign !== "\t" && hidden.test(sign) ? `\\u{${sign.codePointAt(0)!.toString(16)}}` : sign)).join("");

  onMount(() => {
    const uncover = covered(onClose);
    heading?.focus({ preventScroll: true });
    const sizes = new ResizeObserver(look);
    if (whole) sizes.observe(whole);
    if (body) sizes.observe(body);
    return () => {
      sizes.disconnect();
      uncover();
      onGone();
    };
  });

  function pressed(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      onClose();
    } else if (event.key === "Tab") {
      const among = [...(sheet?.querySelectorAll<HTMLElement>("pre, button:not(:disabled)") ?? [])];
      const at = among.indexOf(document.activeElement as HTMLElement);
      const next = at === -1 ? (event.shiftKey ? among.length - 1 : 0) : at + (event.shiftKey ? -1 : 1);
      event.preventDefault();
      among[(next + among.length) % among.length]?.focus();
    }
  }
</script>

<svelte:window onkeydown={pressed} />

<button class="shade" tabindex="-1" aria-label="Close" data-testid="command-sheet-shade" onclick={onClose}></button>
<div bind:this={sheet} class="sheet" role="dialog" aria-modal="true" aria-labelledby="command-sheet-title" data-testid="command-sheet" data-armed={armed ? "" : undefined}>
  <div class="grip"></div>
  <div class="body" bind:this={body} onscroll={look}>
    <h2 id="command-sheet-title" bind:this={heading} tabindex="-1">Run this on {place}?</h2>
    <!-- The keyboard scrolls it too. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <pre dir="ltr" tabindex="0" role="group" aria-label="The command" bind:this={whole} onscroll={look} class={{ more: !seen, tall }} data-testid="command-whole">{plain(ask.command)}</pre>
    <p class="where"><Icon name="folder" size={14} /><span class="sr-only">In the folder </span><bdo dir="ltr" data-testid="command-folder">{plain(ask.folder)}</bdo></p>
    {#if off}
      <p class="off" role="status" data-testid="command-off">{off}</p>
    {:else}
      {#if held}<p data-testid="command-holds">{held}</p>{/if}
      {#if note}<p class="off" data-testid="command-note">{note}</p>{/if}
      <p>If it asks for something, answer on {place}.</p>
    {/if}
  </div>
  <div class="acts">
    <button data-testid="command-cancel" onclick={onClose}>Cancel</button>
    <button class="accept" disabled={looks ? false : off !== null || !seen || !armed} data-testid="command-accept" onclick={run}>{looks ? "Look again" : seen || off !== null ? "Run" : "Scroll to the end"}</button>
  </div>
</div>

<style>
  .shade { position: fixed; inset: 0; z-index: 5; border: 0; background: rgb(0 0 0 / 0.32); }

  .sheet {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 6;
    max-height: min(85dvh, calc(100dvh - var(--inset-top) - 8px));
    display: flex;
    flex-direction: column;
    padding: 6px var(--inset-right) calc(max(var(--inset-bottom), var(--inset-keyboard)) + 10px) var(--inset-left);
    border-radius: 18px 18px 0 0;
    background: var(--surface);
    color: var(--ink);
    box-shadow: 0 -8px 28px -12px rgb(0 0 0 / 0.4);
  }

  .grip { align-self: center; flex: none; width: 36px; height: 4px; margin: 4px 0 8px; border-radius: 2px; background: var(--rule-strong); }
  /* The command scrolls in its box, and all of it where the letters are so
     large that the rest leaves the box no room. */
  .body { display: flex; flex-direction: column; min-height: 0; overflow-y: auto; overscroll-behavior: contain; padding: 6px 20px 0; overflow-wrap: anywhere; }
  h2 { flex: none; margin: 0; font-size: 1rem; font-weight: 600; }
  h2:focus { outline: none; }

  pre {
    flex: 0 1 auto;
    min-height: calc(1lh + 22px);
    margin: 12px 0 10px;
    padding: 10px 12px;
    overflow-y: auto;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--surface-2);
    font: .84375rem / 1.5 var(--mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    unicode-bidi: bidi-override;
    user-select: text;
    -webkit-user-select: text;
  }

  pre.tall { min-height: calc(3lh + 22px); }
  pre.more { mask-image: linear-gradient(#000 calc(100% - 40px), transparent); }
  p { flex: none; margin: 0 0 8px; color: var(--ink-2); font-size: .875rem; line-height: 1.4; }
  .where { display: flex; align-items: center; gap: 6px; color: var(--ink); }
  .where bdo { min-width: 0; white-space: pre-wrap; }
  .where :global(svg) { flex: none; color: var(--ink-2); }
  .off { color: var(--ink); }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }

  .acts { flex: none; display: flex; gap: 8px; padding: 8px 20px 8px; }
  .acts button { flex: 1 1 0; min-width: min-content; min-height: 48px; padding: 4px 8px; border: 1px solid var(--rule-strong); border-radius: var(--radius); background: none; color: inherit; font: inherit; font-weight: 600; }
  .acts button:active:not(:disabled) { background: var(--surface-2); }
  .acts .accept { border: 0; background: var(--accent); color: var(--surface); }
  .acts .accept:active:not(:disabled) { background: color-mix(in srgb, var(--accent) 78%, var(--ink)); }
  .acts .accept:disabled { background: var(--surface-2); color: var(--ink-2); }
</style>
