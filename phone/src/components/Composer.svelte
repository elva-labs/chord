<script lang="ts">
  import { untrack } from "svelte";
  /** The phone's draft, attachments and session controls inside its card. */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Conversation } from "$lib/conversation.svelte";
  import { effortChoices, effortName, modelChoices, type Choice } from "$lib/runChoices";
  import { modelName as nameOfModel, tokens } from "$lib/thread";
  import { modeChoices, modeName, modeWord, permissionIcon } from "$lib/permissionChoices";
  import ControlSheet from "./ControlSheet.svelte";
  import ChoiceSheet from "./ChoiceSheet.svelte";
  import type { IntegratedImage, IntegratedSettings, HarnessMode } from "../core";
  import { Attachments } from "../attachments.svelte";
  import { screen } from "../screen.svelte";

  import { userRequest } from "$lib/userRequest";

  import { ownSheet, Place } from "../place.svelte";
  interface Props {
    page?: Place;
    conversation: Conversation;
    /** The agent, by the name it speaks under. */
    agent: string;
    answer?: boolean;
    /** A process runs for the session, so its model and effort can change. */
    running: boolean;
    /** Why nothing can be sent now, where nothing can. */
    off?: string | null;
    onCompact?: () => void;
    compactAvailable?: boolean;
    controlsAvailable?: boolean;
    harnessModes?: HarnessMode[];
    onStop?: () => void;
    onSend: (text: string, images: IntegratedImage[], request?: string) => void;
    onConfigure: (change: Partial<Pick<IntegratedSettings, "model" | "effort" | "mode">>) => void;
    /** What is written, bound so a message taken back comes into it. */
    text?: string;
    attachments?: Attachments;
  }

  let { page = new Place(), conversation, agent, answer = false, running, off = null, onCompact, compactAvailable = false, controlsAvailable = false, harnessModes = [], onStop, onSend, onConfigure, text = $bindable(""), attachments = new Attachments() }: Props = $props();

  let field = $state<HTMLTextAreaElement | null>(null);
  let draft = $state<HTMLElement | null>(null);
  untrack(() => ownSheet(page, "sheet"));
  const sheet = $derived(page.sheet);
  const pending = $derived(page.pending);
  let opener = $state<HTMLButtonElement | null>(null);
  function closeSheet() { page.sheet = null; queueMicrotask(() => opener?.focus({ preventScroll: true })); }
  const modes = $derived(modeChoices(conversation, (value) => {
    const mode = harnessModes.find((known) => known.id === value);
    return { about: mode?.description ?? null, standing: mode?.standing ?? -1, icon: permissionIcon(mode?.standing ?? null, value) };
  }));
  const mode = $derived(conversation.settings.mode);
  const commands = $derived((conversation.ready?.commands ?? []).filter((command) => `${command.name} ${command.description ?? ""}`.toLowerCase().includes(page.search.toLowerCase())));
  const images = $derived(attachments.images);
  const reading = $derived(attachments.reading);
  const attachError = $derived(attachments.needsChoice);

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
  const canSend = $derived(off === null && reading === 0 && !attachments.awaitingPicker && !attachError && (text.trim() !== "" || images.length > 0));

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

  // An iPhone's bridge tells the insets anew when the text size changes.
  $effect(() => {
    void text;
    void screen.insets;
    grow();
  });

  // Turning the phone, or the keyboard coming up on a low screen, changes the
  // field's room with no word typed.
  $effect(() => {
    if (field === null) return;
    const sizes = new ResizeObserver(grow);
    sizes.observe(field);
    return () => sizes.disconnect();
  });

  // The words on a failed image stand first in what scrolls on a low screen.
  $effect(() => {
    if (attachError && draft !== null) draft.scrollTop = 0;
  });

  function send() {
    if (!canSend) return;
    if (compactAvailable && /^\/compact(?:\s|$)/.test(text)) {
      onCompact?.();
      text = text.replace(/^\/compact\s*/, "");
      return;
    }
    onSend(text.trim(), images, userRequest(text));
    text = "";
    attachments.images = [];
    field?.focus();
  }

  function choose(kind: "model" | "effort" | "mode", choices: Choice[]) {
    if (!running || choices.length === 0) return;
    page.sheet = kind;
  }
</script>

<div class={["composer", { answer, dark: screen.dark }]} data-testid="composer">
  <div class="draft" bind:this={draft}>
  {#if images.length > 0 || reading > 0}
    <div class="images" data-testid="composer-images">
      {#each images as image, at (at)}
        <span class="thumb">
          <img src="data:{image.mediaType};base64,{image.data}" alt="Attached image {at + 1}" />
          <button
            class="drop"
            aria-label="Remove image {at + 1}"
            data-testid="remove-image"
            onclick={() => (attachments.images = images.filter((_, other) => other !== at))}><Icon name="x" size={10} /></button
          >
        </span>
      {/each}
      {#if reading > 0}<span class="thumb reading" aria-label="Reading the image"></span>{/if}
    </div>
  {/if}
  {#if attachError}
    <p class="attach-error" role="alert" data-testid="attach-error">{attachments.warning} Pick it again, or <button onclick={() => attachments.continueWithout()}>continue without it</button>.</p>
  {/if}
  <textarea
    bind:this={field}
    bind:value={text}
    rows="1"
    dir="auto"
    placeholder="{answer ? 'Answer' : 'Message'} {agent}"
    aria-label="{answer ? 'Answer' : 'Message'} {agent}"
    enterkeyhint="enter"
    data-testid="composer-field"
  ></textarea>
  </div>
  <div class="ctl">
    <div class="picks">
      <button class="clip tap" aria-label="Attach images" data-testid="attach" disabled={reading > 0} onclick={() => attachments.openPicker()}><Icon name="clip" size={18} /></button>
      {#if mode !== null}
        <button class="pill mode" aria-label="Permission mode: {modeName(conversation, mode)}" data-testid="mode-pill" onclick={() => (page.sheet = "mode")}><Icon name={conversation.readsOnly ? "lock" : (modes.find(choice => choice.value === mode)?.icon ?? "shield")} size={14} /><span class="name">{conversation.readsOnly ? "Reads only" : modeWord(conversation, mode)}</span><Icon name="down" size={12} /></button>
      {/if}
      <button bind:this={opener} class="more" aria-label="Composer controls" data-testid="composer-controls" onclick={() => (page.sheet = "controls")}>···</button>
    </div>
    <div class="end">
      {#if !answer && conversation.turn !== null}
        <button class="round stop tap" aria-label="Stop the turn" data-testid="stop" disabled={conversation.interrupting || off !== null} onclick={onStop}><span class="stop-mark"></span></button>
      {/if}
      {#if answer || conversation.turn === null || text.trim() !== "" || images.length > 0}
      <button class={["round tap", { off: !canSend }]} aria-label="Send" disabled={!canSend} data-testid="send" onclick={send}
        ><Icon name="up" size={16} /></button
      >
      {/if}
    </div>
  </div>
</div>

{#if sheet === "model"}
  <ChoiceSheet title="Model" choices={models} testid="model-sheet" onPick={(model) => onConfigure({ model })} onClose={closeSheet} />
{:else if sheet === "effort"}
  <ChoiceSheet title="Effort" choices={efforts} testid="effort-sheet" onPick={(effort) => onConfigure({ effort })} onClose={closeSheet} />
{:else if sheet !== null}
  <ControlSheet title={sheet === "controls" ? "Composer controls" : sheet === "commands" ? "Commands and skills" : sheet === "mode" ? "Permission mode" : sheet === "confirm" ? `Use ${pending === null ? "" : modeName(conversation, pending)}?` : sheet === "context" ? "Context" : "Compact conversation"} testid={`${sheet}-sheet`} onClose={closeSheet}>
    {#if !running}<p>The session is not running. These are its last settings. Send a message to start it again.</p>{/if}
    {#if sheet === "controls"}
      <button onclick={() => (page.sheet = "mode")} disabled={mode === null}><Icon name="shield" size={18} /><span class="words"><span>Permission mode</span></span><span class="value">{mode === null ? "Not reported" : modeName(conversation, mode)}</span></button>
      <button aria-label="Commands and skills" disabled={!running || (conversation.ready?.commands.length ?? 0) === 0} onclick={() => { page.search = ""; page.sheet = "commands"; }}><Icon name="plan" size={18} /><span class="words"><span>Commands and skills</span><span class="about">Search the agent's list</span></span><Icon name="chev" /></button>
      <button aria-label="Compact" disabled={!running || !compactAvailable || conversation.compacting} onclick={() => (page.sheet = "compact")}><Icon name="sort" size={18} /><span class="words"><span>Compact</span><span class="about">Summarise the conversation</span></span><Icon name="chev" /></button>
      <button disabled={!running || models.length === 0} data-testid="model-pill" onclick={() => choose("model", models)}><Icon name="thought" size={18} /><span class="words"><span>Model</span></span><span class="value">{modelName ?? "Not reported"}</span></button>
      <button disabled={!running || efforts.length === 0} data-testid="effort-pill" onclick={() => choose("effort", efforts)}><Icon name="bolt" size={18} /><span class="words"><span>Effort</span></span><span class="value">{effort === null ? "Not reported" : effortName(effort)}</span></button>
      <button onclick={() => (page.sheet = "context")}><Icon name="circle" size={18} /><span class="words"><span>Context</span><span class="about">{context?.label ?? "Not reported"}</span></span><span class="value" data-testid="context">{context?.text ?? "Not reported"}</span></button>
    {:else if sheet === "mode"}
      {#each modes as choice (choice.value)}
        <button disabled={!running || !controlsAvailable} aria-pressed={choice.on === true} onclick={() => { if (choice.on) { closeSheet(); return; } page.pending = choice.value; if ((harnessModes.find(mode => mode.id === choice.value)?.standing ?? 5) > 1) page.sheet = "confirm"; else { onConfigure({ mode: choice.value }); closeSheet(); } }}><Icon name={choice.icon ?? "shield"} size={18} /><span class="words"><span>{choice.name}{choice.on ? " ✓" : ""}</span><span class="about">{choice.about}</span></span></button>
      {/each}
      {#if mode !== null}<button disabled aria-pressed={conversation.readsOnly}><Icon name="lock" size={18} /><span class="words"><span>Reads only · {conversation.readsOnly ? "On" : "Off"}</span><span class="about">Manage reading only and its role or team hold on the desktop.</span></span></button>{/if}
    {:else if sheet === "confirm" && pending !== null}
      <p>{modes.find((choice) => choice.value === pending)?.about}</p>
      <p>This changes permissions on the machine where {agent} runs.</p>
      <button class="primary" onclick={() => { onConfigure({ mode: pending! }); page.sheet = null; }}>Use {modeName(conversation, pending)}</button>
      <button class="secondary" onclick={() => (page.sheet = "mode")}>Keep {mode === null ? "current mode" : modeName(conversation, mode)}</button>
    {:else if sheet === "commands"}
      <p>Picking inserts a command or skill. Send runs it. Your draft stays in the field.</p>
      <input type="search" aria-label="Search commands and skills" placeholder="Search commands and skills" bind:value={page.search} />
      {#each commands as command (command.name)}
        <button onclick={() => { text = `/${command.name} ${text}`; page.sheet = null; }}><span class="words"><span>/{command.name}</span><span class="about">{command.skill ? "Skill" : "Command"}{command.description === null ? "" : ` · ${command.description}`}</span></span></button>
      {:else}<p>No command or skill matches. Try another name.</p>{/each}
    {:else if sheet === "compact"}
      <p>{conversation.turn !== null ? `Compacts once ${agent} is done with this turn.` : `${agent} will summarise this conversation to free up context.`}</p>
      <p>Your draft stays here. {agent} will keep a summary so you can continue the conversation.</p>
      <button class="primary" disabled={!running || !compactAvailable} onclick={() => { onCompact?.(); page.sheet = null; }}>{conversation.turn !== null ? "Compact after this turn" : "Compact conversation"}</button>
      <button onclick={() => (page.sheet = null)}>Cancel</button>
    {:else if sheet === "context"}
      <div class="metrics"><div><strong>{context?.text ?? "—"}</strong><span>Context used</span></div><div><strong>{conversation.context?.used == null ? "—" : tokens(conversation.context.used)} / {conversation.context?.size == null ? "—" : tokens(conversation.context.size)}</strong><span>Tokens</span></div></div>
      <p>{context?.label ?? "Context counts have not been reported."}</p>
      <p>Counts are the latest reported by {agent}.</p>
      <button disabled={!running || !compactAvailable} onclick={() => (page.sheet = "compact")}>Compact conversation</button>
    {/if}
  </ControlSheet>
{/if}

<style>
  .attach-error { margin: 0 0 10px; color: var(--del); font-size: 0.9rem; }
  .attach-error button { min-height: 48px; color: inherit; background: none; border: 0; text-decoration: underline; font: inherit; }
  .more { flex: none; width: 48px; height: 48px; border: 0; background: none; color: var(--ink-2); font: inherit; font-size: 24px; }
  .pill.mode { min-width: 48px; min-height: 48px; flex: 0 1 auto; }
  .composer {
    flex: none;
    margin: 0 10px 10px;
    padding: 11px 12px 9px;
    border-radius: 14px;
    background: color-mix(in srgb, var(--surface-2) 70%, var(--surface));
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 50%, var(--rule));
  }

  .composer.answer {
    display: flex; flex-direction: row; align-items: center;
    margin: 0; padding: 3px 6px 3px 12px; min-height: 52px;
  }
  .answer .draft { flex: 1; min-width: 0; display: block; margin: 0; }
  .answer textarea { margin: 0; max-height: 4.5em; }
  .answer .picks { display: none; }
  .answer .round { width: 36px; height: 36px; }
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
    font-size: 1rem;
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
    width: 48px;
    height: 48px;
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
    font-size: .875rem;
    white-space: nowrap;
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

  .round {
    flex: none;
    width: 48px;
    height: 48px;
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

  /* On its side a phone leaves little over the keyboard. The controls keep
     their size, and what is written and attached stand beside each other in
     what is left under the agent's line, scrolling past that. One line of
     words always has room. */
  @media (max-height: 500px) {
    .composer {
      box-sizing: border-box;
      flex: 0 1 auto;
      font-size: 1rem;
      min-height: calc(62px + 1.5em);
      max-height: calc(100% - 42px);
      display: flex;
      flex-direction: column;
      margin-bottom: 6px;
      padding-block: 6px 4px;
    }

    .ctl {
      flex: none;
    }

    .draft {
      flex: 0 1 auto;
      min-height: 1.5em;
      margin-bottom: 4px;
      display: grid;
      grid-template: auto minmax(0, 1fr) / auto minmax(0, 1fr);
      overflow-y: auto;
    }

    .attach-error {
      grid-area: 1 / 1 / 2 / 3;
    }

    .images {
      grid-area: 2 / 1;
      align-self: start;
      height: 56px;
      max-width: 40vw;
      max-height: 100%;
      margin: 0 10px 0 0;
    }

    .thumb {
      height: 100%;
    }

    .drop {
      top: 2px;
    }

    textarea {
      grid-area: 2 / 2;
      max-height: 100%;
      margin: 0;
    }
  }
</style>
