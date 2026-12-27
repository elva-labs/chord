<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { core, type ReviewerChoice, type ReviewerPin } from "$lib/core";
  import { Reviewers, accountChange, current, destination, routeReason, type HostedAccount, loginName, modelPin, sameLogin } from "$lib/reviewers.svelte";
  import Switch from "./Switch.svelte";
  import ReviewerServices from "./ReviewerServices.svelte";

  let { project }: { project: string } = $props();
  const page = new Reviewers(untrack(() => project));
  onMount(() => { void page.refresh(); });

  let picker = $state<HTMLSelectElement>();
  let summary = $state<HTMLElement>();
  let status = $derived(page.status?.pending ? null : page.status);
  $effect(() => {
    if (!page.status?.pending || page.busy || page.readError) return;
    const retry = setTimeout(() => void page.refresh(undefined, "poll"), 1000);
    return () => clearTimeout(retry);
  });
  let routes = $derived(status?.routes ?? []);
  let unknown = $derived(!!page.readError);
  let progress = $derived(unknown && !page.busy ? "Unknown" : page.saving ? "Saving…" : "Checking reviewers…");
  let now = $derived(status && !unknown && !page.saving ? current(status, page.services) : null);
  let hosted = $derived(page.rows);
  let automatic = $derived(page.status?.choice.kind === "automatic" && (!!status || hosted.length > 0));
  let choice = $derived(status?.choice);
  let stored = $derived(automatic ? "Automatic" : choice?.kind === "rules" ? "Rules only" : now?.name);
  let mode = $state<"rules" | "automatic" | null>(null);
  let accountsBlocked = $derived(page.busy || !!page.readError);
  let manual = $state(false);
  let routeId = $state("");
  let model = $state("");
  let pending = $state.raw<ReviewerPin | null>(null);
  let named = $derived(routes.find(r => id(r) === routeId));
  let candidate = $derived(manual && named && model.trim() ? modelPin(named, model.trim()) : pending);
  let recipient = $derived(candidate && routes.find(r => sameLogin(r, candidate!) && r.binding === candidate!.binding));
  let selected = $derived(unknown ? "" : !status ? (automatic ? "automatic" : "") : mode ?? (manual ? "manual" : pending ? id(pending, pending.model) :
    choice?.kind === "pinned" ? id(choice.pin, choice.pin.model) : choice?.kind));
  let missing = $derived(choice?.kind === "pinned" && now?.pin && (!now.route?.models.includes(now.pin.model) || now.changed));

  function id(r: { route: string; account: string | null; binding?: string | null }, model?: string) {
    return JSON.stringify([r.route, r.account, r.binding, model]);
  }

  function cancel() {
    mode = null;
    pending = null;
    manual = false;
    model = routeId = "";
    picker?.focus();
  }

  async function choose(choice: ReviewerChoice) {
    await page.refresh(() => core().reviewerConfigure(project, { choice }));
    cancel();
    await tick();
    if (picker) {
      picker.value = selected ?? "";
      picker.focus();
    }
  }

  function pick(value: string) {
    cancel();
    if (value === "rules" || value === "automatic") mode = value;
    else if (value === "manual") manual = true;
    else {
      for (const route of routes) {
        const model = route.models.find(m => id(route, m) === value);
        if (!model) continue;
        pending = modelPin(route, model);
        break;
      }
    }
  }

  // A refresh may replace the login behind an otherwise identical switch.
  let pressed: typeof status | undefined;
  function guardPress(event: MouseEvent) {
    if (pressed !== undefined && pressed !== page.status) {
      event.preventDefault();
      event.stopPropagation();
    }
    pressed = undefined;
  }

  async function refresh(button: HTMLButtonElement) {
    const focused = document.activeElement === button;
    await page.refresh();
    await tick();
    if (focused && document.activeElement === document.body) button.focus();
  }

  function canWithdraw(route: HostedAccount) {
    return route.order !== null && page.canWithdraw && !unknown;
  }

  function explanation(route: HostedAccount) {
    if (unknown || (page.saving && !canWithdraw(route))) return "";
    return !status && route.order !== null ? "On, but not in use. Checking who is signed in." : route.reason;
  }

  async function account(route: HostedAccount, move: "toggle" | number, button?: HTMLButtonElement) {
    const withdrawing = move === "toggle" && route.order !== null;
    if (!page.status || (accountsBlocked && !(withdrawing && canWithdraw(route)))) return;
    const index = hosted.indexOf(route);
    const insert = hosted.slice(0, index).filter(row => row.order !== null).length;
    const change = accountChange(page.status.hosted, route, move, insert);
    const neighbor = move !== "toggle" && hosted.find(r => r.order === route.order! + move);
    const focused = button ?? document.activeElement;
    const toggle = focused?.closest(".account")?.querySelector<HTMLButtonElement>('[role="switch"]');
    const saved = await page.refresh(() => core().reviewerConfigure(project, change),
      route.order === null ? "enable" : withdrawing ? "withdraw" : "existing");
    if (saved && neighbor) {
      const rows = [...page.rows];
      const a = rows.findIndex(r => sameLogin(r, route));
      const b = rows.findIndex(r => sameLogin(r, neighbor));
      if (a >= 0 && b >= 0) {
        [rows[a], rows[b]] = [rows[b], rows[a]];
        page.rows = rows;
      }
    }
    await tick();
    if (document.activeElement !== document.body && document.activeElement !== focused) return;
    if (focused instanceof HTMLButtonElement && focused.isConnected && !focused.disabled) focused.focus();
    else if (toggle?.isConnected && !toggle.disabled) toggle.focus();
    else if (summary) summary.focus();
    else picker?.focus();
  }
</script>

{#if page.unsupported}
  <p class="s-after" role="status">Update Chord on this machine to choose a reviewer.</p>
{:else}
  <div class="s-card review" data-testid="reviewer" aria-busy={page.busy || (!unknown && !!page.status?.pending)}>
    <div class="line">
      <label for="auto-reviewer"><strong>Auto reviewer</strong></label>
      <select class="s-sel" id="auto-reviewer" data-testid="reviewer-choice" bind:this={picker}
        value={selected} disabled={!status || page.busy || !!page.readError} onchange={e => pick(e.currentTarget.value)}>
        {#if (!status && !automatic) || unknown}<option value="">{progress}</option>{/if}
        <option value="automatic">Automatic · Local first</option>
        <option value="rules">Rules only</option>
        {#if missing && now?.pin}<option disabled value={id(now.pin, now.pin.model)}>{now.name}</option>{/if}
        {#each routes as route}
          <optgroup label={loginName(route)}>
            {#each route.models as m}
              <option value={id(route, m)}>{loginName(route)} · {m}{route.recommended.includes(m) ? " ★ Recommended" : ""}</option>
            {:else}
              <option disabled>{loginName(route)} · {routeReason(route) || "No models listed."}</option>
            {/each}
          </optgroup>
        {/each}
        <option value="manual">Enter a route and model…</option>
      </select>
    </div>
    {#if automatic && !manual && !pending && !mode}
      <details data-testid="reviewer-accounts"
        onpointerdowncapture={() => pressed = page.status}
        onkeydowncapture={e => { if (e.key === " " || e.key === "Enter") pressed = page.status; }}
        onclickcapture={guardPress}>
        <summary bind:this={summary}>Hosted accounts for Automatic</summary>
        <p id="hosted-info">Enabled accounts can receive commands, paths and your latest request when no recommended local model is available.</p>
        {#each hosted as route, index (id(route))}
          {const why = $derived(explanation(route))}
          {const saving = $derived(page.saving && !canWithdraw(route))}
          <div class="line account">
            <span class="s-name">{route.label}</span>
            {#if route.removed}<span class="progress">No longer listed</span>
            {:else if unknown}<span class="progress">{page.busy ? "Checking…" : "Unknown"}</span>
            {:else}
              {#if saving}<span class="progress">Saving…</span>{/if}
              <div class={["controls", { concealed: saving }]}>
                {#if route.order !== null}
                  {#each [-1, 1] as step}
                    <button class="s-btn" aria-label="Move {route.label} {step < 0 ? 'up' : 'down'}"
                      disabled={accountsBlocked || !hosted.some(r => r.order === route.order! + step)}
                      onclick={e => account(route, step, e.currentTarget)}>{step < 0 ? "↑" : "↓"}</button>
                  {/each}
                {/if}
                <Switch label={route.label} describedby={why ? "reviewer-reason-" + index + " hosted-info" : "hosted-info"} on={route.order !== null}
                  disabled={!route.grant || (accountsBlocked && !canWithdraw(route)) || (!status && route.order === null)} onchange={() => account(route, "toggle")} />
              </div>
            {/if}
          </div>
        {:else}<p>No hosted accounts found.</p>{/each}
        {#each hosted as route, index (id(route))}
          {const why = $derived(explanation(route))}
          {#if why}
            <p class="reason"><strong>{route.label}</strong> · <span id={"reviewer-reason-" + index}>{why}</span></p>
          {/if}
        {/each}
      </details>
    {/if}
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
    {#if (mode || manual || pending) && stored && !unknown && !page.saving}
      <p id="reviewer-unsaved">Not saved yet. {stored} is still selected.</p>
    {/if}
    {#if mode}
      <button class="s-btn" aria-describedby="reviewer-unsaved" data-testid="reviewer-confirm" disabled={accountsBlocked}
        onclick={() => mode && choose({ kind: mode })}>{mode === "rules" ? "Use rules only" : "Use Automatic"}</button>
      <button class="s-btn" disabled={page.busy} onclick={cancel}>Cancel</button>
    {:else if manual || pending}
      {#if recipient && candidate}
        <p id="reviewer-disclosure">{loginName(recipient)} · {candidate.model}.
          {#if recipient.localModels.includes(candidate.model)}{recipient.route.startsWith("service:") ? destination(recipient, page.services) : "This local model"} reviews unresolved commands.
          {:else}{destination(recipient, page.services)} can receive commands, paths and your latest request. Reviews may use quota. This choice is separate from Automatic.{/if}
        </p>
      {:else if pending}
        <p>The route changed. Choose it again.</p>
      {/if}
      <button class="s-btn" aria-describedby={recipient ? "reviewer-unsaved reviewer-disclosure" : "reviewer-unsaved"} disabled={!candidate || !recipient || page.busy || !!page.readError}
        onclick={() => candidate && choose({ kind: "pinned", pin: candidate })} data-testid="reviewer-confirm">Use this model</button>
      <button class="s-btn" disabled={page.busy} onclick={cancel}>Cancel</button>
    {:else if !unknown && automatic}
      <p>{page.status?.automatic.reason === "No model is recommended yet."
        ? "Chord hasn’t finished evaluating models. Until then, Automatic uses rules alone."
        : "Automatic uses recommended models, starting with local ones."}</p>
    {/if}
    <div class="state" role="status" data-testid="reviewer-state">
      <div class="line">
        <strong><i class={{ active: now?.active }}></i>{now ? now.active && automatic ? "Automatic · " + now.name : stored : progress}</strong>
        {#if now}<span>{now.active ? now.local ? "Local · No account usage" : "Uses quota" : "No model calls"}</span>{/if}
      </div>
      <p class={{ reserve: automatic && !unknown }}>{now?.detail ?? ""}</p>
    </div>
    {#if !manual && !pending && !mode && now?.route && now.pin && choice?.kind === "pinned" && !now.active}
      <button class="s-btn" disabled={page.busy || !!page.readError} data-testid="reviewer-retry"
        onclick={() => { manual = true; pending = null; routeId = id(now!.route!); model = now!.pin!.model; picker?.focus(); }}>
        {now.changed ? "Choose again…" : "Try again…"}
      </button>
    {/if}
    {#if page.error && !unknown}<p role="alert">{page.error}</p>{/if}
    {#if page.readError && !page.busy}<p role="alert">{page.readError}</p>{/if}
  </div>
  <div class="refresh">
    <button class="s-btn ground" disabled={page.busy} onclick={e => refresh(e.currentTarget)} data-testid="reviewer-refresh">Refresh</button>
  </div>
  {#if page.status}<ReviewerServices {page} />{/if}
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
  .state p.reserve { min-height: 1.45em; }
  .state i { display: inline-block; width: 7px; height: 7px; border-radius: 50%; background: var(--ink-3); margin-right: 9px; }
  .state i.active { background: var(--accent); }
  details { margin-top: 12px; padding-left: 12px; border-left: 2px solid var(--rule); }
  summary { cursor: pointer; }
  .account { position: relative; min-height: 32px; }
  .reason { font-size: 12px; }
  .controls { flex: none; min-width: 108px; justify-content: flex-end; display: flex; align-items: center; gap: 8px; }
  .concealed { visibility: hidden; min-width: 64px; }
  .progress { color: var(--ink-2); }
  .progress:has(+ .concealed) { position: absolute; right: 0; }
  .refresh { margin: 8px 0 16px; justify-content: flex-end; }
</style>
