<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import Plain from "$lib/components/conversation/Plain.svelte";

  /**
   * One ask, drawn the one way every ask is: who wants what on a line of
   * its own, one line of fact under it, the thing itself in a block, and
   * the answers. An ask an agent makes carries the accent ring; an offer
   * the app makes, such as turning something on, has none; a sheet is an
   * ask the whole window waits on, centred over it.
   *
   * A click on an ask an agent makes, on one of its answers too, gives the
   * keyboard to the card itself, so its digits count and Space and Enter
   * answer nothing. Its other controls take the keyboard as anywhere.
   */
  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** The thing, the body and what the answers mean scroll as one, between
        who asks and the answers. */
    scroll?: boolean;
    variant?: "ask" | "offer" | "sheet";
    /** Who wants what. */
    what: Snippet;
    /** Drawn before who wants what in place of an ask's ring. */
    mark?: Snippet;
    whatId?: string;
    /** Beside who wants what: how many more wait, the way to the asker. */
    aside?: Snippet;
    /** One line of fact. */
    fact?: Snippet;
    factId?: string;
    /** The thing itself: a prompt, a change, a command. */
    thing?: Snippet;
    /** The thing is code, drawn in the code font. */
    code?: boolean;
    thingTestid?: string;
    /** More of the ask, between the thing and the answers. */
    children?: Snippet;
    /** The answers. */
    actions?: Snippet;
    /** What the pointed answer does, under the answers. */
    means?: Snippet;
    meansId?: string;
    error?: string | null;
    element?: HTMLDivElement | null;
  }

  let {
    scroll = false,
    variant = "ask",
    what,
    mark,
    whatId,
    aside,
    fact,
    factId,
    thing,
    code = false,
    thingTestid,
    children,
    actions,
    means,
    meansId,
    error = null,
    element = $bindable(null),
    class: extra = "",
    ...rest
  }: Props = $props();

  /** Keeps a press of the pointer from leaving the keyboard on the answer
      pressed, where Space or Enter would press it again. */
  function onPress(e: MouseEvent) {
    if (variant !== "ask" || !(e.target instanceof Element)) return;
    if (e.target.closest("[data-choice]:not([data-choice='more']), [data-option]") === null) return;
    e.preventDefault();
    element?.focus({ preventScroll: true });
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_static_element_interactions -->
<div class="ask-card {variant} {extra}" tabindex={variant === "ask" ? -1 : undefined} bind:this={element} onmousedown={onPress} {...rest}>
  <div class="what">
    {#if mark}<span class="mark">{@render mark()}</span>{:else if variant === "ask"}<span class="ring"></span>{/if}
    <p id={whatId}>{@render what()}</p>
    {@render aside?.()}
  </div>
  {#snippet content()}
    {#if fact}<p class="fact" id={factId}>{@render fact()}</p>{/if}
    {#if thing}<div class={["thing", { code }]} data-testid={thingTestid}>{@render thing()}</div>{/if}
    {@render children?.()}
  {/snippet}
  {#snippet explanation()}{#if means}<p class="means" id={meansId} data-testid="choice-means">{@render means()}</p>{/if}{/snippet}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  {#if scroll}<div class="reading" data-testid="permission-reading" tabindex="0" role="region" aria-label="Request and permission scope">{@render content()}{@render explanation()}</div>{:else}{@render content()}{/if}
  {#if actions}<div class="actions">{@render actions()}</div>{/if}
  {#if !scroll}{@render explanation()}{/if}
  {#if error !== null}<p class="error" data-testid="dock-error"><Plain text={error} /></p>{/if}
</div>

<style>
  .reading { flex: 1 1 auto; min-height: min(6lh, 120px); overflow: auto; }
  .reading :global(.body) { flex: none; overflow: visible; }
  .reading .thing { max-height: none; overflow: visible; }
  .reading > :global(*) + :global(*) { margin-top: 8px; }

  .ask-card {
    --indent: calc(var(--ask-dot) + 9px);
    --ask-dot: 8px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 14px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--ask-surface, var(--surface));
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, var(--rule));
    font-family: var(--chrome);
    font-size: var(--ask-size, 12.5px);
    line-height: 1.5;
    color: var(--ink-2);
    text-align: left;
  }

  /* The ring says the digits count. A tap needs none, having no keys to
     follow it. */
  .ask-card.ask:focus {
    outline: none;
  }

  @media (hover: hover) {
    .ask-card.ask:focus {
      outline: 2px solid var(--accent);
      outline-offset: 2px;
    }
  }

  .ask-card.offer {
    --indent: 0px;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
  }

  .ask-card.sheet {
    --indent: 0px;
    padding: 18px 18px 16px;
    box-shadow:
      0 0 0 1px var(--rule),
      0 22px 50px -24px rgb(0 0 0 / 0.55);
  }

  .what,
  .fact,
  .thing,
  .actions,
  .means,
  .error {
    flex: none;
  }

  p {
    margin: 0;
  }

  .what {
    display: flex;
    align-items: baseline;
    gap: 9px;
    min-width: 0;
    font-size: var(--ask-what-size, 13px);
    color: var(--ink);
  }

  .what p {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .what :global(b) {
    color: var(--ink);
    font-weight: 600;
  }

  .ring {
    flex: none;
    align-self: flex-start;
    margin-top: calc((1lh - var(--ask-dot)) / 2);
    width: var(--ask-dot);
    height: var(--ask-dot);
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.75px var(--accent);
  }

  .mark {
    flex: none;
    align-self: flex-start;
    display: inline-flex;
    justify-content: center;
    width: var(--ask-dot);
    height: 1lh;
    align-items: center;
    color: var(--accent);
  }

  .fact {
    margin: -4px 0 0 var(--indent);
    overflow-wrap: anywhere;
  }

  /* The thing asked about is never cut: a long one scrolls inside its
     block, so all of it can be read before it is answered. */
  .thing {
    margin-left: var(--indent);
    max-height: 9lh;
    overflow: auto;
    padding: 7px 10px;
    border-radius: var(--radius);
    background: var(--surface-2);
    color: var(--ink);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .thing.code {
    font-family: var(--mono);
    font-size: var(--ask-fine, 12px);
  }

  .actions,
  .means,
  .error {
    margin-left: var(--indent);
  }

  .means {
    margin-top: -2px;
    font-size: var(--ask-fine, 12px);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }

  .error {
    font-size: var(--ask-fine, 12px);
    color: var(--del);
  }
</style>
