<script lang="ts">
  import type { Snippet } from "svelte";
  import { amountWords, contents, type Copy, type Presented } from "../presentations";
  import type { Zoom } from "../place.svelte";
  import { pageStill } from "../nativePage";
  import Still from "./PresentedStill.svelte";

  let { file, picture, point, stands, amount, slow, place, what, many, waiting, again, gone, begun }: {
    file: Presented;
    /** The preview the card shows, where there is one. */
    picture?: Copy;
    point: Zoom;
    stands: "opening" | "lost" | "failed";
    /** What is here of the file, while the rest is still to come. */
    amount: { received: number; total: number } | null;
    /** The opening has taken long enough to say how far it is. */
    slow: boolean;
    place: string; what: string;
    /** The dots for choosing a file lie along the foot. */
    many: boolean;
    /** What the computer is waited for with, before anything has come. */
    waiting: { head: string; words?: string };
    again: () => void;
    begun: () => void;
    gone?: Snippet;
  } = $props();
  const html = $derived(picture && file.kind === "page" ? pageStill(contents(picture)) : null);
  const pictured = $derived(!!picture && (file.kind === "image" || html !== null));
  let drawn = $state(false);
  $effect(() => { if (drawn || !pictured) begun(); });
  const figures = $derived(amount && amountWords(amount.received, amount.total));
</script>

{#snippet words()}
  {#if stands === "lost"}
    <div role="status">
      {#if amount?.received && !gone}
        <strong>Waiting for {place}</strong>
        <span>{figures!.trimStart()} is here. The rest follows by itself.</span>
      {:else}
        <strong>{waiting.head}</strong>
        {#if waiting.words}<span>{waiting.words}</span>{/if}
      {/if}
      {@render gone?.()}
    </div>
  {:else if stands === "failed"}
    <div role="alert"><strong>Couldn’t open this {what}</strong><button onclick={again}>Try again</button></div>
  {/if}
{/snippet}

<div class={["opening", { many }]} data-testid="presented-opening" data-state={stands}>
  {#if picture && pictured}
    <div class={["still", { drawn, dim: stands !== "opening" }]} aria-hidden="true" data-testid="presented-still">
      <Still copy={picture} {html} {point} drawn={() => drawn = true} />
    </div>
    <div class="foot">
      {#if stands === "opening"}
        <div class={["amount", { shown: slow && amount }]} aria-hidden="true" data-testid="presented-amount">{figures}</div>
      {:else}{@render words()}{/if}
    </div>
  {:else}
    <div class="middle">
      {#if stands === "opening"}
        <div class="name" aria-hidden="true"><bdi>{file.name ?? "Presented file"}</bdi>
          <span class={["amount", { shown: slow && amount }]} data-testid="presented-amount">{figures ?? "\u00a0"}</span></div>
      {:else}{@render words()}{/if}
    </div>
  {/if}
</div>

<style>
  .opening { position: absolute; inset: 0; overflow: hidden; background: var(--surface); font-size: 14px; line-height: 1.45; text-align: center; overflow-wrap: anywhere; }
  .still { position: absolute; inset: 0; opacity: 0; transition: filter .25s; }
  .still.drawn { opacity: 1; }
  .dim { filter: saturate(.55) brightness(.6); }
  /* A page or a tall image reaches behind the words, so they bring the
     ground the picture otherwise lies on. */
  .foot { position: absolute; inset: auto 0 0; max-height: 100%; overflow-y: auto; display: grid; justify-items: center; padding: 14px; }
  .many .foot { padding-bottom: 44px; }
  .foot > div { max-width: 100%; padding: 4px 12px; border-radius: var(--radius); background: var(--surface); }
  .middle { height: 100%; overflow-y: auto; display: flex; flex-direction: column; align-items: center; justify-content: safe center; padding: 14px 30px; }
  strong, span { display: block; }
  strong { font-weight: 600; }
  span, .amount { font-size: 13px; color: var(--quiet-ink); font-variant-numeric: tabular-nums; }
  .amount { opacity: 0; transition: opacity .25s; }
  .amount.shown { opacity: 1; }
  .name span { margin-top: 4px; }
  /* A file that opens at once shows no name first. */
  .name { animation: appear .15s .2s backwards; }
  @keyframes appear { from { opacity: 0; } }
  button { margin: -4px 0 -6px; color: var(--accent); background: transparent; border: 0; min-height: 48px; min-width: 48px; padding: 0 16px; font: inherit; }
  @media (prefers-reduced-motion: reduce) {
    .still, .amount { transition: none; }
    .name { animation-duration: 0s; }
  }
</style>
