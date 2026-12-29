<script lang="ts">
  import { beforeLock, placeOf } from "../place.svelte";
  import { untrack, type Snippet } from "svelte";
  import type { Talk } from "../talk.svelte";
  import type { Presentation } from "../presentations";
  import MediaScreen from "./MediaScreen.svelte";
  import Card from "./PresentationCard.svelte";

  let { gone, reason, talk, subtitle, online, close, open }: {
    /** The way on where the session cannot come back. */ gone?: Snippet;
    reason?: string; talk: Talk; subtitle: string; online: boolean; close: () => void; open: (row: Presentation) => void;
  } = $props();
  const page = placeOf();
  let list: HTMLElement;
  let positioned = false;
  $effect(() => {
    if (!positioned && rows.length) {
      list.scrollTop = untrack(() => page.mediaTop);
      positioned = true;
    }
  });
  // The gate can close before the browser delivers the last scroll event.
  $effect(() => beforeLock(() => { if (positioned && list.isConnected) page.mediaTop = list.scrollTop; }));
  let phase = $state("loading");
  let attempt = $state(0);
  const rows = $derived(talk.media ?? (!online ? talk.presentations.slice().reverse() : []));
  $effect(() => {
    void attempt;
    void talk.lastPresentation;
    if (!online) { phase = "offline"; return; }
    let here = true;
    phase = "loading";
    void talk.readMedia().then(() => { if (here) phase = "ready"; }, () => { if (here) phase = "failed"; });
    return () => { here = false; };
  });
</script>

<MediaScreen title="Media" list {subtitle} {close}>
  <section bind:this={list} onscroll={event => page.mediaTop = event.currentTarget.scrollTop}>
    {#if gone}
      <div class="gone"><p role="status">{reason}</p>{@render gone()}</div>
    {:else if phase === "failed"}
      <p role="alert">Couldn’t load Media. <button onclick={() => attempt++}>Try again</button></p>
    {:else if !rows.length}
      <p role="status">{phase === "loading" ? "Loading Media…" : phase === "offline" ? reason ?? "Media opens when the computer is back." : "Nothing presented yet."}</p>
    {/if}
    {#each rows as row (row.id)}
      <Card {row} compact {online} files={talk.files} open={() => open(row)} />
    {/each}
  </section>
</MediaScreen>

<style>
  section { flex: 1; min-height: 0; overflow-y: auto; margin: 0 6px 6px; padding-top: 4px; background: var(--card-bg); border-radius: var(--card-radius); box-shadow: var(--card-cast), inset 0 2px 0 var(--accent); }
  .gone { padding-bottom: 24px; text-align: center; }
  p { text-align: center; padding: 24px; color: var(--quiet-ink); }
  button { min-height: 48px; font: inherit; border: none; color: var(--accent); background: transparent; }
</style>
