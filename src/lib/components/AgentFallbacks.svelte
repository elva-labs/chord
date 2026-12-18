<script lang="ts">
  import type { AgentFallback, OwnAgent } from "$lib/core";
  import { agentEfforts, fallbackProblem } from "$lib/agents.svelte";
  import { accounts, names } from "$lib/accounts.svelte";
  import { capsOf, harnessName, installed } from "$lib/harness.svelte";
  import { modelFromKey, modelKey, modelLabel, offeredModels } from "$lib/models";
  import { effortName } from "$lib/settingChoices";
  import { setup } from "$lib/setup.svelte";

  let { draft = $bindable() }: { draft: OwnAgent } = $props();
  const choices = $derived(draft.fallbacks ?? []);
  const options = $derived(installed().filter((id) => capsOf(id).integrated).flatMap(offeredModels));
  let adding = $state("");
  let announcement = $state("");
  let grabbed = -1;

  function move(from: number, to: number) {
    if (from < 0 || to < 0 || to >= choices.length) return;
    const next = [...choices];
    const [choice] = next.splice(from, 1);
    next.splice(to, 0, choice);
    draft.fallbacks = next;
    announcement = `${modelLabel(choice.harness, choice.model)} moved to ${to + 1}.`;
  }
  function add() {
    const model = modelFromKey(adding);
    if (model === null) return;
    draft.fallbacks = [...choices, { harness: model.agent, model: model.model, effort: null, account: null }];
    announcement = `${modelLabel(model.agent, model.model)} added.`;
  }
  function efforts(choice: AgentFallback) {
    return [...new Set([...agentEfforts(choice.harness, choice.model), ...(choice.effort ? [choice.effort] : [])])];
  }
  function unavailable(choice: AgentFallback): string | null {
    if (!installed().includes(choice.harness)) return "Not installed on this machine. Skipped.";
    if (choice.account && choice.account !== "Default") {
      if (!(choice.account in accounts.list)) return "Account not on this machine. Skipped.";
      if (!(choice.harness in accounts.list[choice.account])) return "No account entry for this harness. Skipped.";
    } else if (choice.account === "Default" && setup.found?.checks.find((c) => c.id === choice.harness)?.signedIn === false) {
      return "Not signed in for this account. Skipped.";
    }
    return null;
  }
</script>

<details open={choices.length > 0} data-testid="agent-fallbacks">
  <summary>When at its limit{#if choices.length > 0} · {choices.length} choices{/if}</summary>
  <p>Try these in order, only when a usage limit stops work.</p>
  {#if choices.length === 0}<p>No other choices. Wait for this model to be available.</p>{/if}
  <ol>
    {#each choices as choice, i (choice)}
      <li draggable="true" ondragstart={(event) => { grabbed=i; event.dataTransfer?.setData("text/plain",String(i)); if(event.dataTransfer) event.dataTransfer.effectAllowed="move"; }} ondragover={(event) => event.preventDefault()} ondrop={(event) => { event.preventDefault(); move(grabbed, i); grabbed = -1; }} data-testid="agent-fallback-row">
        <button type="button" class="grip" draggable="true" aria-label={`Move choice ${i + 1}. Use Up or Down`} onkeydown={(event) => { if (event.key === "ArrowUp" || event.key === "ArrowDown") { event.preventDefault(); move(i, i + (event.key === "ArrowUp" ? -1 : 1)); } }}>⠿</button>
        <span class="position">{i + 1}</span>
        <div class="choice">
          <span>{harnessName(choice.harness)} · {modelLabel(choice.harness, choice.model)}</span>
          <div class="fields">
            <label>Effort <select bind:value={choice.effort} aria-label={`Effort for choice ${i + 1}`}><option value={null}>Harness's effort</option>{#each efforts(choice) as effort}<option value={effort}>{effortName(effort)}</option>{/each}</select></label>
            <label>Account <select bind:value={choice.account} aria-label={`Account for choice ${i + 1}`}><option value={null}>Session's account</option><option value="Default">Default</option>{#each [...new Set([...names(), ...(choice.account && choice.account !== "Default" ? [choice.account] : [])])] as name}<option value={name}>{name}</option>{/each}</select></label>
          </div>
          {#if choice.account && choice.account !== "Default" && choice.account in accounts.list}<small>Login: {accounts.list[choice.account][choice.harness] || "Harness's own"}</small>{:else if choice.account === "Default"}<small>Login: Harness's own</small>{/if}
          {#if unavailable(choice)}<small>{unavailable(choice)}</small>{/if}
        </div>
        <span class="arrows"><button type="button" aria-label={`Move choice ${i + 1} up`} disabled={i === 0} onclick={() => move(i, i - 1)}>↑</button><button type="button" aria-label={`Move choice ${i + 1} down`} disabled={i === choices.length - 1} onclick={() => move(i, i + 1)}>↓</button></span>
        <button type="button" aria-label={`Remove choice ${i + 1}`} onclick={() => { draft.fallbacks = choices.filter((_, at) => at !== i); announcement = "Choice removed."; }}>×</button>
      </li>
    {/each}
  </ol>
  <div class="add"><select bind:value={adding} aria-label="Fallback to add"><option value="">Choose a model</option>{#each options as option (modelKey(option))}<option value={modelKey(option)}>{harnessName(option.agent)} · {option.label}</option>{/each}</select><button type="button" onclick={add} disabled={!adding}>+ Add choice</button><span class="hint">Drag the grip or use its ↑ ↓ keys.</span></div>
  {#if fallbackProblem(draft)}<p class="error" role="alert" data-testid="agent-fallback-problem">{fallbackProblem(draft)}</p>{/if}
  <p>Account: follows the session unless a choice names one. Each harness uses that account's login.</p>
  <p>Saving allows these choices for this role and these accounts in the lead's project. Ask before every start still applies.</p>
  <span aria-live="polite" class="live">{announcement}</span>
</details>

<style>
  details { margin: 0 0 8px 18px; font-size: 12.5px; }
  summary { cursor: pointer; color: var(--ink-2); }
  p, small, .position { color: var(--ink-2); font-size: 11.5px; }
  p { margin: 10px 0; }
  ol { list-style: none; padding: 0; margin: 12px 0; }
  li { display: grid; grid-template-columns: 25px 20px minmax(0, 1fr) 44px 24px; gap: 6px; align-items: center; padding: 9px 0; border-bottom: 1px solid var(--rule); }
  .choice { min-width: 0; }
  small { display: block; margin-top: 4px; }
  .fields { display: flex; gap: 10px; flex-wrap: wrap; margin-top: 4px; }
  label { font-size: 11.5px; color: var(--ink-2); }
  select { border: 0; background: var(--surface-2); border-radius: var(--control-radius, 6px); padding: 4px 6px; color: var(--ink); font: inherit; max-width: 180px; }
  button { border: 0; background: transparent; padding: 2px 5px; color: var(--ink-2); cursor: pointer; font: inherit; }
  button:disabled { opacity: .4; cursor: default; }
  .arrows, .add { display: flex; gap: 4px; align-items: center; }
  .add { gap: 8px; }
  .add button { border: 1px solid var(--rule-strong); border-radius: var(--control-radius, 6px); padding: 4px 10px; }
  .error { color: var(--del); }
  .hint { color: var(--ink-2); font-size: 11.5px; }
  .add { flex-wrap: wrap; }
  .live:empty { min-height: 0; }
  .live { display: block; min-height: 16px; color: var(--ink-2); font-size: 11.5px; }
</style>
