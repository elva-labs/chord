<script lang="ts">
  import type { Conversation } from "$lib/conversation.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { cut } from "$lib/requestAsk";
  import { asks } from "$lib/thread";
  import { labelOf, type SentAnswer } from "../answers.svelte";

  /** An answer given to what the agent asks, in the request's place until
      the computer has used it: what was answered, how far it came, and the
      way to answer something else. */
  let { answer, conversation, line, drops, onChange }: {
    answer: SentAnswer;
    conversation: Conversation;
    line: { icon: string; text: string; take: boolean };
    /** When it is dropped, once it waited for a while. */
    drops: string | null;
    onChange: () => void;
  } = $props();

  const { asked } = $derived(answer);
  const label = $derived(labelOf(answer));
  const object = $derived(asked.type === "permissionAsked" ? asks(asked, asked.call === null ? null : conversation.call(asked.call) ?? null).object ?? asked.tool : null);
</script>

<div class="sent" data-testid="answer-sent">
  <p class="what">
    <b dir="auto">{label}</b>
    {#if object !== null}<code>{cut(object.split("\n")[0])}</code>{:else if asked.type === "questionAsked"}<span dir="auto">{cut(asked.questions.map(({ question }) => question).join(" "))}</span>{/if}
  </p>
  <p class="stands" role="status" data-testid="answer-standing">
    <span class="say"><Icon name={line.icon} size={14} /><span class="words">{line.text}</span></span>
    {#if line.take}<button onclick={onChange} aria-label="Change the answer “{label}”" data-testid="answer-change">Change</button>{/if}
  </p>
  {#if drops !== null}<p class="drops" data-testid="answer-drops">{drops}</p>{/if}
</div>

<style>
  .sent {
    flex: none;
    padding: 12px 14px;
    border-radius: 12px;
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--rule);
    color: var(--ink);
    font-size: 15px;
  }

  p { margin: 0; }

  .what {
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
  }

  b { font-weight: 600; }
  code { font-family: var(--mono); font-size: 13px; }
  .what span { color: var(--ink-2); }

  .stands {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-top: 6px;
    font-size: 13px;
    color: var(--ink-2);
  }

  .drops {
    margin-top: 2px;
    font-size: 13px;
    color: var(--ink-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .say { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .words { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  button {
    position: relative;
    flex: none;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
  }

  /* It takes presses over 48 pixels each way. */
  button::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: max(100%, 48px);
    height: 48px;
    translate: -50% -50%;
  }
</style>
