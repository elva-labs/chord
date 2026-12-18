<script lang="ts">
  /**
   * The phone's composer at the foot of the conversation: what is written,
   * the images picked with the paperclip, the model and the effort as two
   * pills, how much of the context is taken, and the round send. Return
   * starts a new line; only the round button sends. A message written while
   * a turn runs waits for it under the thread, as on the desktop.
   *
   * The pills open a sheet of the models or efforts the agent offered. A
   * session that runs no process shows what it last ran on and offers no
   * change until it runs again.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Conversation } from "$lib/conversation.svelte";
  import { effortChoices, effortName, modelChoices, type Choice } from "$lib/runChoices";
  import { modelName as nameOfModel, tokens } from "$lib/thread";
  import ChoiceSheet from "./ChoiceSheet.svelte";
  import type { IntegratedImage, IntegratedSettings } from "../core";
  import { readyImage } from "../images";
  import { screen } from "../screen.svelte";

  interface Props {
    conversation: Conversation;
    /** The agent, by the name it speaks under. */
    agent: string;
    /** A process runs for the session, so its model and effort can change. */
    running: boolean;
    /** Why nothing can be sent now, where nothing can. */
    off?: string | null;
    onSend: (text: string, images: IntegratedImage[]) => void;
    onConfigure: (change: Partial<Pick<IntegratedSettings, "model" | "effort">>) => void;
    /** What is written, bound so a message taken back comes into it. */
    text?: string;
    images?: IntegratedImage[];
  }

  let { conversation, agent, running, off = null, onSend, onConfigure, text = $bindable(""), images = $bindable([]) }: Props = $props();

  let field = $state<HTMLTextAreaElement | null>(null);
  let picker = $state<HTMLInputElement | null>(null);
  let sheet = $state<"model" | "effort" | null>(null);
  let reading = $state(0);

  const models = $derived(modelChoices(conversation));
  const efforts = $derived(effortChoices(conversation));
  /** The model it runs on, or for a session at rest the one its last turn
      ran on. */
  const lastModel = $derived.by(() => {
    const turns = Object.values(conversation.turns);
    return turns.length === 0 ? null : turns.reduce((last, turn) => (turn.id > last.id ? turn : last)).model;
  });
  const modelName = $derived(
    models.find((choice) => choice.on)?.name ?? nameOfModel(conversation, conversation.settings.model ?? lastModel),
  );
  const effort = $derived(conversation.settings.effort);
  const canSend = $derived(off === null && reading === 0 && (text.trim() !== "" || images.length > 0));

  const context = $derived.by(() => {
    const used = conversation.context?.used ?? null;
    const size = conversation.context?.size ?? null;
    if (used === null) return null;
    if (size === null || size === 0) return { text: `${tokens(used)} tokens`, label: `${tokens(used)} tokens of context` };
    const share = `${Math.round((used / size) * 100)}%`;
    return { text: share, label: `${share} of context, ${tokens(used)} of ${tokens(size)} tokens` };
  });

  /** The field grows with what is written, up to a few lines. */
  function grow() {
    if (field === null) return;
    field.style.height = "auto";
    field.style.height = `${Math.min(field.scrollHeight, 168)}px`;
  }

  $effect(() => {
    void text;
    grow();
  });

  function send() {
    if (!canSend) return;
    onSend(text.trim(), images);
    text = "";
    images = [];
    field?.focus();
  }

  async function picked(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const files = [...(input.files ?? [])];
    input.value = "";
    for (const file of files) {
      reading += 1;
      try {
        const image = await readyImage(file);
        if (image !== null) images = [...images, image];
      } finally {
        reading -= 1;
      }
    }
  }

  function choose(kind: "model" | "effort", choices: Choice[]) {
    if (!running || choices.length === 0) return;
    sheet = kind;
  }
</script>

<div class="composer" class:dark={screen.dark} data-testid="composer">
  {#if images.length > 0 || reading > 0}
    <div class="images" data-testid="composer-images">
      {#each images as image, at (at)}
        <span class="thumb">
          <img src="data:{image.mediaType};base64,{image.data}" alt="Attached image {at + 1}" />
          <button
            class="drop"
            aria-label="Remove image {at + 1}"
            data-testid="remove-image"
            onclick={() => (images = images.filter((_, other) => other !== at))}><Icon name="x" size={10} /></button
          >
        </span>
      {/each}
      {#if reading > 0}<span class="thumb reading" aria-label="Reading the image"></span>{/if}
    </div>
  {/if}
  <textarea
    bind:this={field}
    bind:value={text}
    rows="1"
    placeholder="Message {agent}"
    aria-label="Message {agent}"
    enterkeyhint="enter"
    data-testid="composer-field"
  ></textarea>
  <div class="ctl">
    <button class="clip" aria-label="Attach images" data-testid="attach" onclick={() => picker?.click()}><Icon name="clip" size={18} /></button>
    <input bind:this={picker} type="file" accept="image/*" multiple hidden data-testid="attach-input" onchange={picked} />
    {#if modelName !== null}
      <button class="pill" disabled={!running || models.length === 0} data-testid="model-pill" onclick={() => choose("model", models)}
        >{modelName}{#if running && models.length > 0}<Icon name="down" size={12} />{/if}</button
      >
    {/if}
    {#if effort !== null}
      <button class="pill" disabled={!running || efforts.length === 0} data-testid="effort-pill" onclick={() => choose("effort", efforts)}
        >{effortName(effort)}{#if running && efforts.length > 0}<Icon name="down" size={12} />{/if}</button
      >
    {/if}
    <span class="grow"></span>
    {#if context !== null}<span class="pct" aria-label={context.label} data-testid="context">{context.text}</span>{/if}
    <button class="round" class:off={!canSend} aria-label="Send" disabled={!canSend} data-testid="send" onclick={send}
      ><Icon name="up" size={16} /></button
    >
  </div>
</div>

{#if sheet === "model"}
  <ChoiceSheet title="Model" choices={models} testid="model-sheet" onPick={(model) => onConfigure({ model })} onClose={() => (sheet = null)} />
{:else if sheet === "effort"}
  <ChoiceSheet title="Effort" choices={efforts} testid="effort-sheet" onPick={(effort) => onConfigure({ effort })} onClose={() => (sheet = null)} />
{/if}

<style>
  .composer {
    flex: none;
    margin: 0 10px 10px;
    padding: 11px 12px 9px;
    border-radius: 14px;
    background: color-mix(in srgb, var(--surface-2) 70%, var(--surface));
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 50%, var(--rule));
  }

  .composer.dark {
    background: rgb(255 255 255 / 0.06);
  }

  textarea {
    display: block;
    width: 100%;
    min-height: 24px;
    margin: 0 0 10px;
    padding: 0 2px;
    border: 0;
    outline: none;
    resize: none;
    background: none;
    color: var(--ink);
    font: inherit;
    font-size: 15.5px;
    line-height: 1.45;
  }

  textarea::placeholder {
    color: var(--ink-3);
  }

  .ctl {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .clip {
    width: 32px;
    height: 32px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--ink-3);
  }

  .pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 32px;
    padding: 0 11px;
    border: 0;
    border-radius: 99px;
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--ink-2);
    font: inherit;
    font-size: 13.5px;
    white-space: nowrap;
  }

  .pill:disabled {
    color: var(--ink-3);
  }

  .grow {
    flex: 1;
  }

  .pct {
    margin-right: 4px;
    font-size: 13px;
    color: var(--ink-3);
  }

  .round {
    flex: none;
    width: 38px;
    height: 38px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 50%;
    background: var(--accent);
    color: var(--on-accent);
  }

  .round.off {
    background: var(--surface-2);
    color: var(--ink-3);
  }

  .images {
    display: flex;
    gap: 8px;
    margin: 0 0 10px;
    overflow-x: auto;
  }

  .thumb {
    position: relative;
    flex: none;
    width: 56px;
    height: 56px;
    border-radius: 8px;
    overflow: hidden;
    background: var(--surface-2);
  }

  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .thumb.reading {
    animation: breathe 1.2s ease-in-out infinite;
  }

  .drop {
    position: absolute;
    top: 3px;
    right: 3px;
    width: 20px;
    height: 20px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 50%;
    background: rgb(0 0 0 / 0.6);
    color: #fff;
  }

  @keyframes breathe {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.4;
    }
  }
</style>
