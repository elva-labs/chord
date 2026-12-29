<script lang="ts">
  import type { Snippet } from "svelte";
  import { tick } from "svelte";
  import { answerSecret, remoteOf, type SecretAsk } from "$lib/secrets.svelte";
  import { SHORTEST_SECRET, longEnough } from "$lib/secretText";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { type AskChoice } from "$lib/components/AskChoices.svelte";
  import SecretPill from "$lib/components/SecretPill.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import Plain from "$lib/components/conversation/Plain.svelte";

  /**
   * An agent's ask for a secret: its name, the agent's reason, a masked
   * field with Show, what Chord does with the value, and Give it or
   * Don't give it. The same card in the asking session's dock and over
   * the window. Giving it hands the value to the core and clears the
   * field at once; the value is kept nowhere in the window. For a session
   * on another machine the card says the value goes there.
   */
  interface Props {
    ask: SecretAsk;
    /** The asking agent, as the card names it. */
    who: string;
    /** Whether the card takes an answer now. */
    armed: boolean;
    /** Names the card's parts apart from any other on screen. */
    id: string;
    /** Called once an answer is on its way. */
    onAnswered?: () => void;
    aside?: Snippet;
    element?: HTMLDivElement | null;
    class?: string;
    role?: "group" | "alertdialog";
    /** Where the card stands: in a dock, or over the window. */
    place: "dock" | "over";
  }

  let {
    ask,
    who,
    armed,
    id,
    onAnswered,
    aside,
    element = $bindable(null),
    class: extra = "",
    role = "group",
    place,
  }: Props = $props();

  let value = $state("");
  let showing = $state(false);
  let field = $state<HTMLInputElement | null>(null);

  let name = $derived(ask.request.name);
  let host = $derived(remoteOf(ask.request.cwd));
  let enough = $derived(longEnough(value));

  function give() {
    if (!armed || ask.answering || !enough) return;
    const given = value;
    value = "";
    if (field !== null) field.value = "";
    showing = false;
    void answerSecret(ask, given);
    onAnswered?.();
  }

  /** Tells the agent it gets nothing, once the card takes an answer. */
  export function decline() {
    if (!armed || ask.answering) return;
    value = "";
    if (field !== null) field.value = "";
    void answerSecret(ask, null);
    onAnswered?.();
  }

  function onKey(e: KeyboardEvent) {
    if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
    e.preventDefault();
    give();
  }

  function toggleShow() {
    showing = !showing;
    void tick().then(() => field?.focus());
  }

  let choices = $derived<AskChoice[]>([
    {
      id: "give",
      label: host === null ? "Give it" : `Give it to ${host}`,
      testid: "secret-give",
      primary: true,
      disabled: !enough || ask.answering,
      title: enough ? undefined : `Type at least ${SHORTEST_SECRET} characters to give it`,
      run: give,
    },
    {
      id: "decline",
      label: "Don't give it",
      testid: "secret-decline",
      quiet: true,
      title: `${who} is told you declined; it gets nothing`,
      run: decline,
    },
  ]);
</script>

<AskCard
  bind:element
  class={extra}
  {role}
  aria-labelledby="{id}-what"
  aria-describedby="{id}-note"
  whatId="{id}-what"
  {aside}
  error={ask.error}
  data-testid="secret-ask"
  data-place={place}
>
  {#snippet mark()}<Icon name="lock" size={13} />{/snippet}
  {#snippet what()}<b><Plain text={who} /></b> asks for a secret{/snippet}
  <div class="body">
    <p class="ask"><SecretPill {name} testid="secret-name" /><span class="why" data-testid="secret-why"><Plain text={ask.request.why} /></span></p>
    <div class={["secret", { filled: value !== "" }]}>
      <input
        bind:this={field}
        bind:value
        type={showing ? "text" : "password"}
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        placeholder="Type {name}; {who} gets only its name"
        aria-label="The value of {name}"
        aria-describedby="{id}-note"
        onkeydown={onKey}
        data-testid="secret-field"
      />
      <button
        type="button"
        class="show"
        tabindex="0"
        aria-pressed={showing}
        title={showing ? "Hide the value again" : "Show the value while you type it"}
        onclick={toggleShow}
        data-testid="secret-show">{showing ? "Hide" : "Show"}</button
      >
    </div>
    <p class="note" id="{id}-note" data-testid="secret-note">
      {#if host !== null}<b class="warn" data-testid="secret-remote">This session runs on {host}.</b> Giving it sends the
        value there end to end encrypted, where Chord holds it in memory until the session ends or you forget it.{:else}Chord holds it
        in memory for this session, until you forget it or the session ends.{/if}
      <Plain text={who} /> can run commands with it through Chord, asking you first if it asks before using Chord's
      tools, and never sees the value.
    </p>
  </div>
  {#snippet actions()}
    <AskChoices {choices} {armed} />
  {/snippet}
</AskCard>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-left: var(--indent);
    min-width: 0;
  }

  .ask {
    margin: 0;
    color: var(--ink);
    font-size: var(--conv-size, 13px);
    overflow-wrap: anywhere;
  }

  .ask :global(.secret-pill) {
    margin-right: 6px;
  }

  .secret {
    position: relative;
    display: flex;
  }

  input {
    flex: 1;
    min-width: 0;
    height: 30px;
    padding: 0 52px 0 10px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font: inherit;
    font-size: var(--conv-small, 12.5px);
    color: var(--ink);
  }

  input:focus {
    outline: none;
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .show {
    position: absolute;
    top: 50%;
    right: 6px;
    transform: translateY(-50%);
    padding: 2px 4px;
    border: 0;
    border-radius: var(--radius-sm, 3px);
    background: none;
    font: inherit;
    font-size: var(--ask-fine, 12px);
    color: var(--ink-3);
    cursor: pointer;
  }

  .show:hover,
  .show:focus-visible {
    color: var(--ink);
  }

  .show:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 0;
  }

  .note {
    margin: 0;
    font-size: var(--ask-fine, 12px);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }

  .warn {
    font-weight: inherit;
    color: var(--ansi-yellow, var(--warn));
  }
</style>
