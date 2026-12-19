<script lang="ts">
  /**
   * The phone's composer at the foot of the conversation: what is written,
   * the images picked with the paperclip, the model and the effort as two
   * pills, how much of the context is taken, and the round send. Return
   * starts a new line; only the round button sends. A message written while
   * a turn runs waits for it under the thread, as on the desktop.
   *
   * The pills shrink before anything else in their row does, down to the
   * start of the model's name; where not even that has room beside the rest
   * of it, as on a narrow phone or with large text, the context and the
   * send stand in a row of their own. Every button takes presses over 48
   * pixels each way, however small it is drawn.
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
    onStop?: () => void;
    onSend: (text: string, images: IntegratedImage[]) => void;
    onConfigure: (change: Partial<Pick<IntegratedSettings, "model" | "effort">>) => void;
    /** What is written, bound so a message taken back comes into it. */
    text?: string;
    images?: IntegratedImage[];
  }

  let { conversation, agent, running, off = null, onStop, onSend, onConfigure, text = $bindable(""), images = $bindable([]) }: Props = $props();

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
  /** The least of the model's name that its pill shows beside the rest. */
  const shortest = $derived(modelName === null || modelName.length <= 9 ? modelName : `${modelName.slice(0, 8)}…`);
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
    // Measure outside the flex layout so the thread never gains temporary
    // room that would clamp its scroll position.
    const measure = field.cloneNode() as HTMLTextAreaElement;
    measure.removeAttribute("id");
    measure.removeAttribute("data-testid");
    measure.setAttribute("aria-hidden", "true");
    measure.tabIndex = -1;
    Object.assign(measure.style, {
      position: "absolute", visibility: "hidden", pointerEvents: "none",
      width: `${field.clientWidth}px`, height: "0", minHeight: "0",
    });
    measure.value = field.value;
    field.parentElement!.append(measure);
    const line = parseFloat(getComputedStyle(field).lineHeight);
    field.style.height = `${Math.min(7, Math.max(1, Math.round(measure.scrollHeight / line))) * line}px`;
    const caret = field.selectionDirection === "backward" ? field.selectionStart : field.selectionEnd;
    measure.value = field.value.slice(0, caret) + "\u200b";
    const caretTop = (Math.max(1, Math.round(measure.scrollHeight / line)) - 1) * line;
    measure.remove();
    if (document.activeElement === field) {
      if (caretTop < field.scrollTop) field.scrollTop = caretTop;
      else if (caretTop + line > field.scrollTop + field.clientHeight)
        field.scrollTop = caretTop + line - field.clientHeight;
    }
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
    dir="auto"
    placeholder="Message {agent}"
    aria-label="Message {agent}"
    enterkeyhint="enter"
    data-testid="composer-field"
  ></textarea>
  <div class="ctl">
    <div class="picks">
      <button class="clip tap" aria-label="Attach images" data-testid="attach" onclick={() => picker?.click()}><Icon name="clip" size={18} /></button>
      <input bind:this={picker} type="file" accept="image/*" multiple hidden data-testid="attach-input" onchange={picked} />
      <div class="pills">
        <div class="least" aria-hidden="true">
          {#if shortest !== null}<span class="pill" data-words={shortest}>{#if running && models.length > 0}<i></i>{/if}</span>{/if}
          {#if effort !== null}<span class="pill" data-words={effortName(effort)}>{#if running && efforts.length > 0}<i></i>{/if}</span>{/if}
        </div>
        <div class="fit">
          {#if modelName !== null}
            <button class="pill model tap" disabled={!running || models.length === 0} data-testid="model-pill" onclick={() => choose("model", models)}
              ><span class="name">{modelName}</span>{#if running && models.length > 0}<Icon name="down" size={12} />{/if}</button
            >
          {/if}
          {#if effort !== null}
            <button class="pill tap" disabled={!running || efforts.length === 0} data-testid="effort-pill" onclick={() => choose("effort", efforts)}
              ><span class="name">{effortName(effort)}</span>{#if running && efforts.length > 0}<Icon name="down" size={12} />{/if}</button
            >
          {/if}
        </div>
      </div>
    </div>
    <div class="end">
      {#if context !== null}<span class="pct" aria-label={context.label} data-testid="context">{context.text}</span>{/if}
      {#if conversation.turn !== null}
        <button class="round stop tap" aria-label="Stop" data-testid="stop" disabled={conversation.interrupting || off !== null} onclick={onStop}><span class="stop-mark"></span></button>
      {/if}
      {#if conversation.turn === null || text.trim() !== "" || images.length > 0}
      <button class="round tap" class:off={!canSend} aria-label="Send" disabled={!canSend} data-testid="send" onclick={send}
        ><Icon name="up" size={16} /></button
      >
      {/if}
    </div>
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
    line-height: 1.5 !important;
  }

  textarea::placeholder {
    color: var(--quiet-ink);
    opacity: 1;
  }

  .ctl {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px 6px;
  }

  .picks {
    flex: 1 1 min-content;
    min-width: 0;
    display: flex;
    align-items: center;
    /* Room for the paperclip's presses beside the pill's. */
    gap: 8px;
  }

  .pills {
    flex: 1 1 min-content;
    min-width: 0;
  }

  /* How wide the pills are at their least, which says whether they share
     the row; the pills themselves take what they are given. */
  .least {
    height: 0;
    display: flex;
    gap: 6px;
    overflow: hidden;
    visibility: hidden;
  }

  .least .pill::before {
    content: attr(data-words);
  }

  .least i {
    flex: none;
    width: 12px;
  }

  .fit {
    contain: inline-size;
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .end {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    margin-left: auto;
  }

  .tap {
    position: relative;
  }

  .tap::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: max(100%, 48px);
    height: max(100%, 48px);
    translate: -50% -50%;
  }

  .clip {
    flex: none;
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
    flex: none;
    max-width: 58%;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-height: 32px;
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

  /* The model gives way, and the effort only to leave it some room. */
  .pill.model {
    flex: 0 1 auto;
    min-width: 0;
    max-width: none;
  }

  .least .pill {
    max-width: none;
  }

  .pill .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .pill :global(svg) {
    flex: none;
  }

  .pill:disabled {
    color: var(--ink-3);
  }

  .pct {
    margin-right: 4px;
    font-size: 13px;
    color: var(--quiet-ink);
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

  .round.stop { background: var(--stop-bg, var(--ink)); color: var(--stop-ink, var(--surface)); }
  .stop-mark { width: 12px; height: 12px; border-radius: 2px; background: currentColor; }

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

  /* As far as the image it stands on lets it. */
  .drop::after {
    content: "";
    position: absolute;
    inset: -3px -3px -25px -25px;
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
