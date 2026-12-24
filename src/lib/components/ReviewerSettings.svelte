<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { core, type ReviewerChoice, type ReviewerPin } from "$lib/core";
  import { Reviewers, accountChange, current, hostedAccounts, type HostedAccount, loginName, modelPin, sameLogin } from "$lib/reviewers.svelte";
  import Switch from "./Switch.svelte";
  import ReviewerServices from "./ReviewerServices.svelte";

  let { project }: { project: string } = $props();
  const page = new Reviewers(untrack(() => project));
  onMount(() => { void page.refresh(); });

  let picker = $state<HTMLSelectElement>();
  let status = $derived(page.status?.pending ? null : page.status);
  $effect(() => {
    if (!page.status?.pending || page.busy || page.readError) return;
    const retry = setTimeout(() => void page.refresh(), 1000);
    return () => clearTimeout(retry);
  });
  let routes = $derived(status?.routes ?? []);
  let now = $derived(status && current(status));
  let choice = $derived(status?.choice);
  let hosted = $derived(status && !page.unsupported ? hostedAccounts(status) : []);
  let accountsBlocked = $derived(page.busy || !!page.readError);
  let manual = $state(false);
  let routeId = $state("");
  let model = $state("");
  let pending = $state.raw<ReviewerPin | null>(null);
  let named = $derived(routes.find(r => id(r) === routeId));
  let candidate = $derived(manual && named && model.trim() ? modelPin(named, model.trim()) : pending);
  let recipient = $derived(candidate && routes.find(r => sameLogin(r, candidate!) && r.binding === candidate!.binding));
  let selected = $derived(manual ? "manual" : pending ? id(pending, pending.model) :
    choice?.kind === "pinned" ? id(choice.pin, choice.pin.model) : choice?.kind);
  let missing = $derived(choice?.kind === "pinned" && now?.pin && (!now.route?.models.includes(now.pin.model) || now.changed));

  function id(r: { route: string; account: string | null; binding?: string | null }, model?: string) {
    return JSON.stringify([r.route, r.account, r.binding, model]);
  }

  function cancel() {
    pending = null;
    manual = false;
    model = routeId = "";
    picker?.focus();
  }

  async function choose(choice: ReviewerChoice) {
    const saved = await page.refresh(() => core().reviewerConfigure(project, { choice }));
    await tick();
    if (saved) cancel();
    else picker?.focus();
  }

  function pick(value: string) {
    cancel();
    if (value === "rules" || value === "automatic") void choose({ kind: value });
    else if (value === "manual") manual = true;
    else {
      for (const route of routes) {
        const model = route.models.find(m => id(route, m) === value);
        if (!model) continue;
        const pin = modelPin(route, model);
        if (route.localModels.includes(model)) void choose({ kind: "pinned", pin });
        else pending = pin;
        break;
      }
    }
  }

  async function account(route: HostedAccount, move: "toggle" | number, button?: HTMLButtonElement) {
    if (!status || accountsBlocked) return;
    const change = accountChange(status.hosted, route, move);
    const focused = button ?? document.activeElement;
    const toggle = focused?.closest(".account")?.querySelector<HTMLButtonElement>('[role="switch"]');
    await page.refresh(() => core().reviewerConfigure(project, change));
    await tick();
    if (document.activeElement !== document.body && document.activeElement !== focused) return;
    if (focused instanceof HTMLButtonElement && focused.isConnected && !focused.disabled) focused.focus();
    else if (toggle?.isConnected && !toggle.disabled) toggle.focus();
    else picker?.focus();
  }
</script>

{#if page.unsupported}
  <p class="s-after" role="status">Update Chord on this machine to choose a reviewer.</p>
{:else}
  <div class="s-card review" data-testid="reviewer" aria-busy={page.busy}>
    <div class="line">
      <label for="auto-reviewer"><strong>Auto reviewer</strong></label>
      <select class="s-sel" id="auto-reviewer" data-testid="reviewer-choice" bind:this={picker}
        value={selected} disabled={!status || page.busy || !!page.readError} onchange={e => pick(e.currentTarget.value)}>
        {#if !status}<option>Checking reviewers…</option>{/if}
        <option value="automatic">Automatic · Local first</option>
        <option value="rules">Rules only</option>
        {#if missing && now?.pin}<option disabled value={id(now.pin, now.pin.model)}>{now.name}</option>{/if}
        {#each routes as route}
          <optgroup label={loginName(route)}>
            {#each route.models as m}
              <option value={id(route, m)}>{route.name} · {m}{route.recommended.includes(m) ? " ★ Recommended" : ""}</option>
            {/each}
          </optgroup>
        {/each}
        <option value="manual">Enter a route and model…</option>
      </select>
    </div>
    {#if manual}
      <div class="fields">
        <label>Route and account
          <select class="s-sel" bind:value={routeId} data-testid="reviewer-route">
            <option value="">Choose a route</option>
            {#each routes as r}<option value={id(r)}>{loginName(r)}</option>{/each}
          </select>
        </label>
        <label>Model <input class="s-field" placeholder="Model ID" bind:value={model} data-testid="reviewer-model" /></label>
      </div>
      <p>Add a missing endpoint or bridge below.</p>
    {/if}
    {#if manual || pending}
      {#if recipient && candidate}
        <p role="status">{loginName(recipient)} · {candidate.model}.
          {#if recipient.localModels.includes(candidate.model)}Only this local model reviews unresolved commands.
          {:else}This account can receive commands, paths and your latest request. Reviews may use quota. This choice is separate from Automatic.{/if}
        </p>
      {:else if pending}
        <p>The route changed. Choose it again.</p>
      {/if}
      <button class="s-btn" disabled={!candidate || !recipient || page.busy || !!page.readError}
        onclick={() => candidate && choose({ kind: "pinned", pin: candidate })} data-testid="reviewer-confirm">Use this model</button>
      <button class="s-btn" disabled={page.busy} onclick={cancel}>Cancel</button>
    {:else if choice?.kind === "automatic"}
      <p>{status?.automatic.reason === "No model is recommended yet."
        ? "Chord hasn’t finished evaluating models. Until then, Automatic uses rules alone."
        : "Automatic uses recommended models, starting with local ones."}</p>
    {/if}
    <div class="state" role="status" data-testid="reviewer-state">
      <div class="line">
        <strong><i class:active={now?.active}></i>{now ? now.active ? now.name : "Rules only" : "Checking reviewers…"}</strong>
        {#if now}<span>{now.active ? now.local ? "Local · No account usage" : "Uses quota" : "No model calls"}</span>{/if}
      </div>
      <p>{now?.detail ?? ""}</p>
    </div>
    {#if now?.route && now.pin && choice?.kind === "pinned" && !now.active}
      <button class="s-btn" disabled={page.busy || !!page.readError} data-testid="reviewer-retry"
        onclick={() => { manual = true; pending = null; routeId = id(now!.route!); model = now!.pin!.model; picker?.focus(); }}>
        {now.changed ? "Choose again…" : "Try again…"}
      </button>
    {/if}
    {#if page.error}<p role="alert">{page.error}</p>{/if}
    {#if page.readError}<p role="alert">{page.readError}</p>{/if}
    {#if choice?.kind === "automatic" && !manual && !pending}
      <details data-testid="reviewer-accounts">
        <summary>Hosted accounts for Automatic</summary>
        <p id="hosted-info">Enabled accounts can receive commands, paths and your latest request when no recommended local model is available.</p>
        {#each hosted as route, index (id(route))}
          {@const why = route.reason}
          {@const description = "reviewer-reason-" + index}
          <div class="line account">
            <span class="s-name">{route.label}
              {#if why}<small id={description}>{why}</small>{/if}
            </span>
            {#if route.order !== null}
              {#each [-1, 1] as step}
                <button class="s-btn" aria-label="Move {route.label} {step < 0 ? 'up' : 'down'}"
                  disabled={accountsBlocked || hosted[index + step]?.order == null}
                  onclick={e => account(route, step, e.currentTarget)}>{step < 0 ? "↑" : "↓"}</button>
              {/each}
            {/if}
            <Switch label={route.label} describedby={why ? description + " hosted-info" : "hosted-info"} on={route.order !== null}
              disabled={!route.grant || accountsBlocked} onchange={() => account(route, "toggle")} />
          </div>
        {:else}<p>No hosted accounts found.</p>{/each}
      </details>
    {/if}
  </div>
  <div class="refresh">
    <button class="s-btn ground" disabled={page.busy} onclick={() => page.refresh()} data-testid="reviewer-refresh">Refresh</button>
  </div>
  {#if status}<ReviewerServices {page} />{/if}
{/if}

<style>
  .review { padding: 14px; font-size: var(--s-row-label); overflow-wrap: anywhere; min-height: 156px; }
  .line, .fields, .refresh { display: flex; align-items: center; gap: 8px; }
  .line > :first-child { margin-right: auto; }
  .line select { width: min(292px, 62%); }
  .fields { margin-top: 12px; flex-wrap: wrap; }
  .fields label { display: grid; flex: 1; min-width: 130px; gap: 4px; }
  .fields select { max-width: 100%; min-width: 0; }
  p { color: var(--ink-2); margin: 6px 0; line-height: 1.45; }
  [role="alert"] { color: var(--del); }
  .state { border-top: 1px solid var(--rule); padding-top: 12px; margin-top: 12px; }
  .state span, .state p { color: var(--ink-2); font-size: 12px; }
  .state i { display: inline-block; width: 7px; height: 7px; border-radius: 50%; background: var(--ink-3); margin-right: 9px; }
  .state i.active { background: var(--accent); }
  details { margin-top: 12px; padding-left: 12px; border-left: 2px solid var(--rule); }
  summary { cursor: pointer; }
  .account { min-height: 32px; }
  .refresh { margin: 8px 0 16px; justify-content: flex-end; }
</style>
