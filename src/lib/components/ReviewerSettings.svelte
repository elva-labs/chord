<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { core, type ReviewerChoice, type ReviewerPin } from "$lib/core";
  import { Reviewers, accountChange, current, destination, routeReason, type HostedAccount, loginName, modelPin, sameLogin } from "$lib/reviewers.svelte";
  import Icon from "./conversation/Icon.svelte";
  import Switch from "./Switch.svelte";
  import ReviewerServices from "./ReviewerServices.svelte";

  let { project }: { project: string } = $props();
  const page = new Reviewers(untrack(() => project));
  onMount(() => { void page.refresh(); });

  let picker = $state<HTMLSelectElement>();
  let summary = $state<HTMLElement>();
  const status = $derived(page.status?.pending ? null : page.status);
  $effect(() => {
    if (!page.status?.pending || page.busy || page.readError) return;
    const retry = setTimeout(() => void page.refresh(undefined, "poll"), 1000);
    return () => clearTimeout(retry);
  });
  const preview = $derived(!page.status ? page.preview : undefined);
  const routes = $derived(status?.routes ?? page.preview?.routes ?? []);
  const unknown = $derived(!!page.readError);
  const now = $derived(status && current(status, page.services));
  const hosted = $derived(page.rows);
  const choice = $derived(page.status?.choice);
  const kind = $derived(choice?.kind ?? preview?.kind);
  const automatic = $derived(kind === "automatic");
  const pin = $derived(choice?.kind === "pinned" ? choice.pin : preview?.pin);
  const stored = $derived(automatic ? "Automatic" : kind === "rules" ? "Ask me" : now?.name ?? pin?.model);
  const accountsBlocked = $derived(page.busy || unknown);
  let mode = $state<"automatic" | null>(null);
  let manual = $state(false);
  let routeId = $state("");
  let model = $state("");
  let pending = $state.raw<ReviewerPin | null>(null);
  let servicesOpen = $state(false);
  let slow = $state(false);
  $effect(() => {
    if (!page.busy || page.saving) return;
    const timer = setTimeout(() => slow = true, 600);
    return () => { clearTimeout(timer); slow = false; };
  });

  // Drafts remember the menu entry. Only the live catalogue supplies a binding.
  const draft = $derived(manual || !!pending || !!mode);
  const recipient = $derived(status?.routes.find(r => manual ? id(r) === routeId :
    pending && sameLogin(r, pending) && r.models.includes(pending.model) &&
    (pending.binding === undefined || r.binding === pending.binding)));
  const candidate = $derived(recipient && model.trim() ? modelPin(recipient, model.trim()) : null);
  const waitingForModels = $derived(!!page.status?.pending && kind === "rules");
  const previewRules = $derived(preview?.kind === "rules");
  const selected = $derived(mode ?? (manual ? "manual" : pending ? id(pending, pending.model) :
    pin ? id(pin, pin.model) : previewRules ? "preview" : kind ?? ""));
  const shown = $derived(pending ?? pin);
  const missing = $derived(shown && !routes.some(r => sameLogin(r, shown!) && r.models.includes(shown!.model)));
  const problem = $derived(!!(recipient && !recipient.grant) || unknown || !!page.error || !!page.serviceError || !!(now?.pin && !now.active) ||
    (automatic && !!status && hosted.some(r => r.order !== null && !!r.reason)) || !!(automatic && status && !status.automatic.pin &&
      status.automatic.reason && status.automatic.reason !== "No model is recommended yet."));
  const count = $derived(preview?.count ?? page.services.length);

  function id(r: { route: string; account: string | null }, model?: string) {
    return JSON.stringify([r.route, r.account, model]);
  }

  function clearDraft() {
    mode = null;
    pending = null;
    manual = false;
    model = routeId = "";
  }

  function cancel() {
    clearDraft();
    picker?.focus();
  }

  async function choose(choice: ReviewerChoice) {
    const focused = document.activeElement;
    const shown = status;
    await page.refresh(async () => {
      if (choice.kind !== "rules") {
        if (!shown) throw new Error("Check reviewers first.");
        await page.verify(shown, choice);
      }
      return core().reviewerConfigure(page.project, { choice });
    }, choice.kind === "rules" ? "rules" : "page");
    clearDraft();
    await tick();
    if (picker) {
      picker.value = selected ?? "";
      if (document.activeElement === focused || document.activeElement === document.body) picker.focus();
    }
  }

  function pick(value: string) {
    cancel();
    if (value === "rules") void choose({ kind: "rules" });
    else if (value === "automatic") mode = value;
    else if (value === "manual") manual = true;
    else {
      for (const route of routes) {
        const picked = route.models.find(m => id(route, m) === value);
        if (!picked) continue;
        model = picked;
        pending = { route: route.route, account: route.account, model,
          binding: status?.routes.find(r => sameLogin(r, route))?.binding };
        break;
      }
    }
  }

  // The toggle event can arrive after the first expanded frame. Scroll
  // when the open attribute changes so the switches first paint in place.
  function revealAccounts(details: HTMLDetailsElement) {
    const observer = new MutationObserver(() => {
      if (details.open) details.closest(".review")?.scrollIntoView({ block: "nearest" });
    });
    observer.observe(details, { attributeFilter: ["open"] });
    return () => observer.disconnect();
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
    if (focused && document.activeElement === document.body) (button.isConnected ? button : picker)?.focus();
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
    const saved = await page.refresh(() => core().reviewerConfigure(page.project, change),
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
    <div class="s-row main">
      <div class="s-name">
        <label for="auto-reviewer">When the rules can’t tell</label>
        <small role="status" id="reviewer-state" data-testid="reviewer-state" class={{ bad: unknown || !!(now?.pin && !now.active) }}>
          {#if page.saving}Saving…
          {:else if unknown}Unknown. {page.readError}
          {:else if preview}Last checked · {preview.outcome}
          {:else if draft && stored && status}{stored} {now?.pin && !now.active ? "is still selected." : "is still in use."}
          {:else if kind === "rules"}Chord asks you. No model is used.
          {:else if now}{now.detail}
          {:else}Checking reviewers…{/if}
          {#if slow && (preview || now)} Checking…{/if}
        </small>
      </div>
      <div class="s-ctl">
        {#if problem}
          <button class="s-btn" disabled={page.busy} onclick={e => refresh(e.currentTarget)} data-testid="reviewer-refresh">Check again</button>
        {/if}
        <select class="s-sel" id="auto-reviewer" aria-describedby="reviewer-state" data-testid="reviewer-choice" bind:this={picker}
          value={selected} disabled={(!preview && !waitingForModels && (!status || page.busy)) || unknown || page.saving} onchange={e => pick(e.currentTarget.value)}>
          {#if !kind}<option value="">{unknown ? "Unknown" : "Checking…"}</option>{/if}
          <option value="rules">Ask me</option>
          {#if previewRules}<option value="preview" disabled hidden>Ask me</option>{/if}
          <option value="automatic">Automatic</option>
          {#if missing && shown}<option disabled value={id(shown, shown.model)}>{shown.model}</option>{/if}
          {#each routes as route (id(route))}
            {const live = $derived(status?.routes.find(r => sameLogin(r, route)))}
            <optgroup label={loginName(route)}>
              {#each route.models as m}
                <option value={id(route, m)}>{m}{route.account ? " · " + route.account : ""}{live?.recommended.includes(m) ? " ★ Recommended" : ""}</option>
              {:else}
                <option disabled>{live && routeReason(live) || "No models listed."}</option>
              {/each}
            </optgroup>
          {/each}
          <option value="manual">Other model…</option>
        </select>
      </div>
    </div>
    {#if automatic && !draft}
      <details class="s-inset" data-testid="reviewer-accounts"
        {@attach revealAccounts}
        onpointerdowncapture={() => pressed = page.status}
        onkeydowncapture={e => { if (e.key === " " || e.key === "Enter") pressed = page.status; }}
        onclickcapture={guardPress}>
        <summary bind:this={summary}>Hosted accounts for Automatic</summary>
        <p id="hosted-info">When no recommended local model is available, enabled accounts can see the command, its paths and your latest message, and use their quota.
        </p>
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
        {:else}<p>{preview || unknown ? "Accounts not checked." : "No hosted accounts found."}</p>{/each}
        {#if status?.automatic.reason === "No model is recommended yet."}
          <p>Chord hasn’t finished evaluating models. Until then, Chord asks you.</p>
        {/if}
        {#each hosted as route, index (id(route))}
          {const why = $derived(explanation(route))}
          {#if why}
            <p class="reason"><strong>{route.label}</strong> · <span id={"reviewer-reason-" + index}>{why}</span></p>
          {/if}
        {/each}
      </details>
    {/if}
    {#if draft}
      <div class="s-inset">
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
        <p id="reviewer-disclosure">
          {#if unknown}Check reviewers before saving.
          {:else if !status}Checking reviewers…
          {:else if mode}
            Use recommended local models first?
            {#if status.hosted.length}
              {hosted.filter(r => r.order !== null).map(r => r.label).join(", ")} can receive the command, its paths and your latest message and use their quota.
            {:else}Without a local recommendation, Chord asks you.{/if}
          {:else if recipient && !recipient.grant}
            Chord can’t verify this login. Check again before choosing it.
          {:else if recipient && candidate}
            {const who = $derived(recipient.route.startsWith("service:") ? destination(recipient, page.services) : loginName(recipient))}
            {#if recipient.localModels.includes(candidate.model)}Let {who} review commands locally? No account quota is used.
            {:else}Let {who} review commands? It gets the command, its paths and your latest message, and uses that account’s quota.{/if}
          {:else if pending || (routeId && !recipient)}
            The route changed. Choose it again.
          {/if}
        </p>
        <div class="s-line">
          <button class="s-btn pri" aria-describedby="reviewer-state reviewer-disclosure" data-testid="reviewer-confirm"
            disabled={accountsBlocked || !status || (!mode && (!candidate || !recipient?.grant))}
            onclick={() => mode ? choose({ kind: mode }) : candidate && choose({ kind: "pinned", pin: candidate })}>
            {mode ? "Use Automatic" : "Use this model"}
          </button>
          <button class="s-btn" disabled={page.saving} onclick={cancel}>Cancel</button>
        </div>
      </div>
    {/if}
    {#if !manual && !pending && !mode && now?.route && now.pin && choice?.kind === "pinned" && !now.active}
      <button class="s-btn" disabled={page.busy || !!page.readError} data-testid="reviewer-retry"
        onclick={() => { manual = true; pending = null; routeId = id(now!.route!); model = now!.pin!.model; picker?.focus(); }}>
        {now.changed ? "Choose again…" : "Try again…"}
      </button>
    {/if}
    {#if page.error}
      <p role="alert">{unknown ? "Your choice was not saved." : page.error}</p>
    {/if}
    <button class="s-row s-fold" data-setting="endpoints" aria-expanded={servicesOpen} data-testid="reviewer-services-toggle"
      onclick={() => servicesOpen = !servicesOpen}>
      <span class="s-name"><span class={["s-chev", { rot: servicesOpen }]}><Icon name="chev" size={12} /></span>
        Your own endpoints and bridges</span>
      <span class="s-value">{unknown || (!status && !preview) ? "Unknown" : count || "None"}</span>
    </button>
    <div hidden={!servicesOpen} class="services">
      {#if page.status}<ReviewerServices {page} />
      {:else}<p>{unknown ? "Unknown" : "Checking endpoints and bridges…"}</p>{/if}
    </div>
  </div>
{/if}

<style>
  .review { font-size: var(--s-row-label); overflow-wrap: anywhere; container-type: inline-size; scroll-margin-block: 8px; }
  .main .s-ctl { max-width: 53%; flex-wrap: nowrap; }
  .main select { width: 186px; max-width: 100%; min-width: 0; }
  @container (max-width: 450px) {
    .main { flex-direction: column; align-items: stretch; gap: 6px; }
    .main .s-ctl { max-width: 100%; justify-content: flex-start; flex-wrap: wrap; }
  }
  .services { padding: 0 14px 14px; }
  .line, .fields { display: flex; align-items: center; gap: 8px; }
  .line > :first-child { margin-right: auto; }
  .fields { flex-wrap: wrap; }
  .fields label { display: grid; flex: 1; min-width: 130px; gap: 4px; }
  .fields select, .fields input { max-width: 100%; min-width: 0; }
  p { color: var(--ink-2); margin: 6px 0; line-height: 1.45; }
  [role="alert"], small.bad { color: var(--del); }
  [role="alert"], [data-testid="reviewer-retry"] { margin: 6px 14px; }
  summary { cursor: pointer; }
  .account { position: relative; min-height: 32px; }
  .reason { font-size: 12px; }
  .controls { flex: none; min-width: 108px; justify-content: flex-end; display: flex; align-items: center; gap: 8px; }
  .concealed { visibility: hidden; min-width: 64px; }
  .progress { color: var(--ink-2); }
  .progress:has(+ .concealed) { position: absolute; right: 0; }
</style>
