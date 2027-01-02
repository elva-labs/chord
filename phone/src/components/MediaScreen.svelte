<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { demo, strip } from "../demo/demo.svelte";
  import Strip from "../demo/Strip.svelte";
  import { endDemo } from "../pairing.svelte";
  import { covered } from "../route.svelte";

  let { title, subtitle, close, list = false, children, count, filename, held = false }: {
    title: string; subtitle: string; close: () => void; list?: boolean; children: Snippet; count?: string; filename?: string | null;
    /** The screen under it stays in view until what it opens on is drawn. */
    held?: boolean;
  } = $props();
  const fileId = $props.id();
  let expanded = $state(false);
  let dialog: HTMLDialogElement;
  onMount(() => {
    const uncover = covered(close, !list);
    const previous = strip.inDialog;
    strip.inDialog = demo() !== null;
    const trigger = list ? document.querySelector<HTMLElement>('[data-testid="top-menu"]') : document.activeElement;
    dialog.showModal();
    return () => {
      strip.inDialog = previous;
      dialog.close();
      uncover();
      queueMicrotask(() => { if (trigger instanceof HTMLElement && trigger.isConnected) trigger.focus({ preventScroll: true }); });
    };
  });
</script>

<dialog bind:this={dialog} class={{ held }} aria-label={title} aria-describedby={filename && filename !== title ? fileId : undefined}
  data-testid={list ? "media" : "presentation-viewer"}
  oncancel={event => { event.preventDefault(); close(); }}>
  {#if demo()}<Strip leave={endDemo} />{/if}
  <header>
    <button class={{ back: list }} onclick={close} aria-label={list ? "Back" : "Close"} data-testid="media-close">
      <Icon name={list ? "up" : "x"} size={20} />
    </button>
    <div>{#if list}<b>{title}</b>{:else}<button class="caption" aria-expanded={expanded} onclick={() => expanded = !expanded}><b dir="auto">{title}</b></button>{/if}<small>{subtitle}</small></div>
    {#if count}
      <span aria-live="polite" aria-atomic="true">
        {#if filename}<span id={fileId} class="sr-only">{filename}</span> {/if}{count}
      </span>
    {:else if filename && filename !== title}
      <span id={fileId} class="sr-only">{filename}</span>
    {/if}
  </header>
  {@render children()}
</dialog>

<style>
  dialog[open] { display: flex; flex-direction: column; position: fixed; inset: 0; width: 100%; height: 100%; max-width: none; max-height: none; margin: 0; border: 0; padding: var(--inset-top) var(--inset-right) max(var(--inset-keyboard), var(--inset-bottom)) var(--inset-left); overflow: hidden; background: var(--deep); color: var(--ink); font: inherit; }
  .held, .held::backdrop { opacity: 0; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  header { flex: none; display: flex; align-items: center; gap: 6px; min-height: 60px; padding: 4px 14px 4px 2px; }
  button { flex: none; width: 48px; height: 48px; display: grid; place-items: center; background: transparent; color: inherit; border: none; }
  .caption { display: block; place-items: normal; padding: 0; text-align: start; width: 100%; height: auto; }
  .caption[aria-expanded=true] b { white-space: normal; overflow-wrap: anywhere; max-height: 40dvh; overflow-y: auto; }
  .back :global(svg) { transform: rotate(-90deg); }
  div { flex: 1; min-width: 0; }
  b, small { display: block; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  b { font-size: 16px; font-weight: 600; color: var(--accent); }
  small, span { font-size: 13px; color: var(--ground-quiet); }
</style>
