<script lang="ts">
  /**
   * What stands in the composer's place when the lead asks for a round past
   * those its team allows: which approval it is of, which opens what was
   * asked for where the run has it, the first of what the lead tells the approver, and the
   * answers. They go the way of every answer to a request.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Request } from "$lib/conversation.svelte";
  import type { ConductQuestion, PermissionChoice } from "../core";
  import type { WaitingApproval } from "../phone";
  import { asked, nextRound } from "../teamRun";

  let { request, conduct, who, approval, armed, answer, look }: {
    request: Request;
    conduct: ConductQuestion;
    who: string;
    /** How often it asked, once the run says that it waits. */
    approval: WaitingApproval | null;
    armed: boolean;
    answer: (choice: PermissionChoice) => void;
    /** Opens the approval; null where the run does not have it. */
    look: (() => void) | null;
  } = $props();

  /** The account the round runs under, where it is not the project's. */
  const account = $derived(/Under the .+ account, not the project's own\./.exec(conduct.fact)?.[0]);
  const wants = $derived(approval ? asked(approval.asks) : "wants another round");
  const off = $derived(!armed || request.answering);
  const press = (choice: PermissionChoice) => { if (!off) answer(choice); };
</script>

<div class="ask-card ask" role="group" aria-label="{who} {wants}" tabindex="-1" data-testid="approval-card">
  {#if look}
    <button class="way" aria-haspopup="dialog" data-testid="approval-open" onclick={look}>
      <i class="hole"></i><span><b>{who}</b> {wants}</span><Icon name="chev" size={14} />
    </button>
  {:else}
    <p class="way"><i class="hole"></i><span><b>{who}</b> {wants}</span></p>
  {/if}
  {#if conduct.prompt.trim()}<p class="tells" dir="auto">The lead tells it: {conduct.prompt}</p>{/if}
  {#if account}<p class="under">{account}</p>{/if}
  <button class="act primary" aria-disabled={off} data-testid="choice-allow" onclick={() => press("allow")}>{approval ? `Allow round ${nextRound(approval)}` : "Allow another round"}</button>
  <button class="act" aria-disabled={off} data-testid="choice-deny" onclick={() => press("deny")}>Stop here</button>
  {#if request.error}<p class="error" role="alert" data-testid="dock-error">{request.error}</p>{/if}
</div>

<style>
  .ask-card { display: flex; flex-direction: column; gap: 6px; min-width: 0; padding: 0 14px 12px; border-radius: 14px; background: var(--surface); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, var(--rule)); color: var(--ink); overflow-y: auto; }
  .ask-card:focus { outline: none; }
  .ask-card .way { flex: none; display: flex; align-items: center; gap: 9px; min-height: 48px; margin: 0 -14px -4px; padding: 0 12px 0 14px; border: 0; background: none; color: inherit; font: inherit; font-size: 15px; text-align: left; }
  .way span { flex: 1; min-width: 0; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; }
  .way b { font-weight: 600; }
  .way :global(svg) { color: var(--ink-3); }
  .hole { flex: none; width: 9px; height: 9px; border-radius: 50%; box-shadow: inset 0 0 0 1.75px var(--accent); }
  p { margin: 0; }
  .tells { flex: none; margin-bottom: 4px; font-size: 14px; line-height: 20px; color: var(--ink-2); overflow-wrap: anywhere; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; }
  .under { flex: none; font-size: 13px; color: var(--ink-2); }
  .error { font-size: 13.5px; line-height: 1.4; color: var(--del); }
  .act { flex: none; position: relative; min-height: 40px; padding: 4px 11px; border: 0; border-radius: var(--radius); background: none; box-shadow: inset 0 0 0 1px var(--rule-strong); color: var(--ink); font: inherit; font-size: 14.5px; font-weight: 500; text-align: left; }
  /* Each takes presses over 46 pixels, up to where the other's begin. */
  .act::after { content: ""; position: absolute; inset: -3px 0; }
  .act.primary { background: var(--accent); box-shadow: none; color: var(--surface); }
  .act:active:not([aria-disabled="true"]) { background: var(--surface-2); }
  .act.primary:active:not([aria-disabled="true"]) { background: color-mix(in srgb, var(--accent) 78%, var(--ink)); }
  .act[aria-disabled="true"] { opacity: .5; }
</style>
