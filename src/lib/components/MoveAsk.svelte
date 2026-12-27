<script lang="ts">
  import { onMount, tick } from "svelte";
  import { fromAction } from "svelte/attachments";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { type AskChoice } from "$lib/components/AskChoices.svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { chordAccount } from "$lib/chordAccount.svelte";
  import { answerMove, cancelMove, thereOf } from "$lib/continuing.svelte";
  import { elsewhere, machineName } from "$lib/elsewhere.svelte";
  import { returnFocus } from "$lib/layout.svelte";
  import { fileReason, type Question } from "$lib/moveWords";
  import { lastSegment } from "$lib/paths";
  import { sessions, toldName } from "$lib/sessions.svelte";
  import { openAgentAccounts, openSetup } from "$lib/settings.svelte";
  import { tabWithin } from "$lib/tabStops";

  let { token, question }: { token: string; question: Question } = $props();
  const row = $derived(sessions.all.find(one => one.token === token));
  const remote = $derived(thereOf(token));
  const name = $derived((row && toldName(row)) || remote?.title || "New session");
  const project = $derived(row?.project ?? (elsewhere.listed?.session.token === token ? elsewhere.listed.project : remote?.project));
  const source = $derived(remote ? machineName(remote) : chordAccount.overview.machineName || "this machine");
  const choices = $derived.by(() => {
    const { other, way } = question;
    const buttons: AskChoice[] = [
      { id: "cancel", label: "Cancel", testid: "move-cancel", quiet: true, run: () => cancelMove(token) },
    ];
    if (other) buttons.push({
      id: "other", label: `Move with ${other}`, testid: "move-other", primary: !way,
      run: () => answerMove(token, { account: other }),
    });
    if (way) buttons.push({
      id: "go", label: way.label, testid: "move-go", primary: true,
      run: way.kind === "install" ? openSetup : way.kind === "account" ? openAgentAccounts : () => answerMove(token, "go"),
    });
    return buttons;
  });

  let sheet = $state<HTMLDivElement | null>(null);
  onMount(() => {
    const before = document.activeElement;
    return () => {
      void tick().then(() => {
        if (document.activeElement !== document.body) return;
        if (before instanceof HTMLElement && before.isConnected && before !== document.body) before.focus();
        if (document.activeElement === document.body) returnFocus();
      });
    };
  });

  $effect(() => {
    sheet?.focus();
  });

  function keys(event: KeyboardEvent) {
    if (event.key === "Tab") tabWithin(event, event.currentTarget as HTMLElement);
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      cancelMove(token);
    }
  }
</script>

<div class="veil" aria-hidden="true" onmousedown={event => event.preventDefault()}></div>
<div class="move" data-card {@attach fromAction(coversBrowser)}>
  {#key question}
    <AskCard variant="sheet" role="alertdialog" aria-modal="true" aria-labelledby="move-title" whatId="move-title"
      aria-describedby="move-body" bind:element={sheet} tabindex={-1} onkeydown={keys} data-testid="move-dialog">
      {#snippet what()}<b>{question.title}</b>{/snippet}
      <div id="move-body">
        <p class="which">{name}{#if project}{" · "}{lastSegment(project)}{/if}</p>
        {#if question.left}
          <p>{question.left.files.length + question.left.more === 1 ? "This stays" : "These stay"} on {source}:</p>
          <ul>
            {#each question.left.files as file}
              <li>{file.path}<span>{fileReason(file)}</span></li>
            {/each}
            {#if question.left.more}<li>And {question.left.more} more</li>{/if}
          </ul>
        {:else}
          <p>{question.text}</p>
          {#if question.consequence}<p>{question.consequence}</p>{/if}
        {/if}
        {#if question.clone}<p>{question.clone}</p>{/if}
      </div>
      {#snippet actions()}<AskChoices {choices} />{/snippet}
    </AskCard>
  {/key}
</div>

<style>
  .veil {
    position: fixed;
    inset: 0;
    z-index: 39;
    background: color-mix(in srgb, black 42%, transparent);
  }
  .move {
    position: fixed;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    z-index: 40;
    width: min(420px, calc(100vw - 32px));
    --ask-size: 13px;
    --ask-what-size: 14.5px;
  }
  .move :global(.ask-card.sheet) {
    max-height: calc(100vh - 32px);
    overflow: auto;
    outline: none;
    padding-bottom: 14px;
    border-radius: var(--card-radius);
    box-shadow: 0 18px 48px rgb(0 0 0 / 35%), 0 0 0 1px var(--rule);
    background: var(--paint-surface, var(--surface));
  }
  .move :global(.what) { line-height: 1.35; }
  .move :global(.choices) { justify-content: flex-end; gap: 4px; margin-top: 6px; }
  #move-body { display: grid; gap: 8px; overflow-wrap: anywhere; min-height: 0; overflow: auto; }
  p, ul { margin: 0; }
  .which { color: var(--ink-3); font-size: 12px; }
  ul { padding: 7px 10px; background: var(--surface-2); border-radius: var(--radius); font: 12px/1.6 var(--mono); }
  li { display: flex; justify-content: space-between; gap: 12px; }
  li span { color: var(--ink-3); font-family: var(--chrome); text-align: right; }
</style>
