<script lang="ts">
  import { tick } from "svelte";
  import { core } from "$lib/core";
  import { clones, cancelClone, diagnostic } from "$lib/cloneJobs.svelte";
  import { thisKind } from "$lib/hosting.svelte";
  import { focusPane, terminalVisible, toggleTerminal } from "$lib/layout.svelte";
  import { cloneConnection } from "$lib/reconnect.svelte";
  import { shorten } from "$lib/paths";
  import {
    clone, remote, machineName, changePlace, pathOn, queryClone, matches, pickClone, pickFirst,
    changeRepository, inspectTarget, submitClone, checkClone, existingClone, choose,
    setupClone, setupBack, suspendClone, secondCopy, loadClone, hostOf,
  } from "$lib/remote.svelte";
  import { create, ownerOnScreen } from "$lib/terminals.svelte";
  import { activate, workspace } from "$lib/workspace.svelte";
  import CopyButton from "./CopyButton.svelte";

  function location(host: string) {
    return host ? machineName(host) : `this ${thisKind()}`;
  }
  const machine = $derived(location(remote.target ?? ""));
  const subject = $derived(remote.target ? machine : "This " + thisKind());
  const here = $derived(remote.target ? "there" : "here");
  const project = $derived(workspace.open.find(p => hostOf(p.path) === remote.target));
  const answer = $derived(clone.answer);
  const picked = $derived(clone.pick);
  const rows = $derived(matches());
  const same = $derived(clone.target === "same" && !clone.edited);
  const running = $derived(clones.rows.find(row => clone.jobId ? row.job.id === clone.jobId
    : row.job.path === clone.destination && row.job.state !== "failed"));
  const job = $derived(running?.job);
  const connection = $derived(cloneConnection(clone.destination));
  let field = $state<HTMLInputElement>();
  let back = $state<HTMLButtonElement>();
  let primary = $state<HTMLButtonElement>();
  let progress = $state<HTMLDivElement>();

  $effect(() => {
    if (progress) progress.closest<HTMLElement>('[role="dialog"]')?.focus();
    else (clone.setup ? back : field ?? primary ?? back)?.focus();
  });

  async function suggest() {
    await secondCopy();
    await tick();
    field?.select();
  }

  async function terminal() {
    if (!project) return;
    const target = remote.target;
    const path = project.path;
    suspendClone();
    if (hostOf(workspace.active ?? "") !== target || !ownerOnScreen()) activate(path);
    await tick();
    const owner = ownerOnScreen();
    if (!owner || hostOf(owner.project) !== target) return;
    create(owner);
    if (!terminalVisible()) toggleTerminal();
    focusPane("terminal");
  }

  async function keys() {
    try {
      await core().openUrl("https://github.com/settings/keys");
    } catch (error) {
      if (clone.setup) clone.error = diagnostic(error);
    }
  }

  function search(input: HTMLInputElement) {
    void queryClone(input.value);
    if (input.value !== clone.query) input.value = clone.query;
  }
</script>

{#snippet retry()}
  <button class="s-btn pri" bind:this={primary} onclick={() => checkClone()} data-testid="clone-retry">Try again</button>
{/snippet}
{#snippet shell()}
  {#if project}<button class="s-btn ground" onclick={terminal} data-testid="clone-terminal">Open a terminal {here}</button>{/if}
{/snippet}

{#if clone.loading}
  <p class="s-say" role="status">Looking for projects…</p>
{:else if !picked}
  <input class="s-field wide" bind:this={field} aria-label="Repository" placeholder="A project, an address or owner/repo"
    value={clone.query} oninput={e => search(e.currentTarget)} autocomplete="off" spellcheck="false"
    onkeydown={e => {
      if (e.key === "Enter" && !e.isComposing) {
        e.preventDefault();
        void pickFirst();
      }
      if (e.key === "ArrowDown") document.querySelector<HTMLElement>('[data-testid="clone-option"]:enabled')?.focus();
    }} data-testid="clone-query" />
  {const custom = $derived(clone.parsed && rows[0]?.identity.remote !== clone.parsed.remote)}
  {#if clone.parsed && custom}
    <div class="s-card s-opts">
      <button class="s-opt lit" onclick={() => pickClone()} data-testid="clone-option">
        <span class="s-opt-name">{clone.parsed.path.split("/").pop()?.replace(/\.git$/, "")}<span class="s-opt-sub">{diagnostic(clone.parsed.remote)}</span></span>
        <span class="s-opt-aside">Clone this one</span>
      </button>
    </div>
  {/if}
  {#if rows.length}
    <div class="choices">
      <p class="sub">Your projects that are not on {machine}</p>
      <div class="s-card s-opts" role="listbox" aria-label="Repositories">
        {#each rows as row}
          <!-- svelte-ignore a11y_role_has_required_aria_props -->
          <button class={["s-opt", { lit: !custom && row === rows.find(r => r.address) }]} role="option" disabled={!row.address} onclick={() => pickClone(row)} data-testid="clone-option">
            <span class="s-opt-name">{row.name}<span class="s-opt-sub">{row.address ? diagnostic(row.address.remote) : "Give the repository address"}</span></span>
            {#if row.machine !== null}<span class="s-opt-aside">On {location(row.machine)}</span>{/if}
          </button>
        {/each}
      </div>
    </div>
  {:else if !custom && !clone.error && !clone.parsing}
    <p class="s-say quiet">None of your projects has that name. Give its address, or owner/repo for one on GitHub.</p>
  {:else if clone.error && !clone.invalid}
    <div class="s-sheet-foot"><button class="s-btn" onclick={() => { clone.query = ""; void loadClone(); }}>Try again</button></div>
  {/if}
{:else if clone.setup}
  <p class="s-say">To clone <b>{picked.name}</b>, {machine} needs its own way in to {picked.address.host}. Agents {here} use the same one to pull and push.</p>
  <div class="s-card">
    <div class="way" data-testid="clone-key">
      <b>With an SSH key</b>
      {#if clone.waiting}
        <p>Checking the key…</p>
      {:else if clone.key === null}
        <p>{subject} has no key yet. Chord can make one without a passphrase. Its private half stays {here}.</p>
        <button class="s-btn" onclick={() => setupClone(true)} data-testid="clone-make">Make a key</button>
      {:else if typeof clone.key === "string"}
        <p>Add this public key to your account on {picked.address.host}.</p>
        <div class="key">{clone.key}<CopyButton text={clone.key} label="Copy the key" /></div>
        {#if picked.address.host === "github.com"}
          <button class="s-btn" onclick={keys} data-testid="clone-github">Open GitHub’s page for keys</button>
        {/if}
      {:else if clone.key?.state === "locked"}
        <p>The key is locked. Unlock it in the SSH agent on {machine}, then try again.</p>
      {:else if clone.key?.state === "permissions"}
        <p>The permissions on <code>{clone.key.path}</code> are too open. Let only its owner read and write it, then try again.</p>
      {/if}
      {#if clone.key && typeof clone.key === "object"}
        <button class="s-btn" onclick={() => setupClone()} data-testid="clone-check-key">Check again</button>
      {/if}
    </div>
    <div class="way"><b>Another way</b><p>Sign in in a terminal on {machine}, then try again.</p>{@render shell()}</div>
  </div>
  <div class="s-sheet-foot">
    <button class="s-btn ground left" bind:this={back} onclick={setupBack} data-testid="clone-back">Back</button>
    {@render retry()}
  </div>
{:else if answer?.state === "noGit" && !same}
  <p class="s-say">Git is not installed on {machine}, and cloning needs it. Install Git, then try again.</p>
  <div class="s-sheet-foot">
    <button class="s-quiet left" bind:this={back} onclick={changeRepository}>Back</button>
    {@render shell()}{@render retry()}
  </div>
{:else}
  {const blocked = $derived(answer?.state === "changedKey" || (answer?.state === "unknownKey" && answer.published === false))}
  <div class="s-card">
    <div class="picked">
      <span class="s-opt-name">{picked.name}<span class="s-opt-sub">{diagnostic(picked.address.remote)}</span></span>
      {#if !clone.destination && !blocked}
        <button class="s-quiet" onclick={changeRepository} data-testid="clone-change">Change</button>
      {/if}
    </div>
    {#if clone.destination && !clone.openFailed}
      <div bind:this={progress} class="progress" data-testid="clone-progress">
        <div><span>Cloning into {shorten(pathOn(clone.destination))}</span><span>{job?.percent ?? 0}%</span></div>
        <progress value={job?.percent ?? 0} max="100" aria-label="Cloning"></progress>
      </div>
    {:else if !clone.openFailed}
      <div class="line" role="status" data-testid="clone-status">
        {#if clone.checking}
          <span class="spin"></span>Checking that {machine} can read it
        {:else}
          {const ok = $derived(answer?.state === "readable" && !same)}
          <svg width="14" height="14" viewBox="0 0 16 16" class={{ ok }} aria-hidden="true">
            {#if ok}<path d="M3 8.5l3 3L13 5"/>{:else}<circle cx="8" cy="8" r="6"/><path d="M8 5v3.6M8 11v.1"/>{/if}
          </svg>
          <span>
            {#if same}
              <b>It is already on {machine}</b>, in {shorten(pathOn(existingClone()))}.
            {:else if ok}
              {subject} can read it
            {:else if answer?.state === "refused"}
              <b>{subject} can't read it.</b> It may lack access, or the address may be wrong.
            {:else if answer?.state === "unreachable"}
              <b>{subject} got no answer from {picked.address.host}.</b> The server or the network may be down.
            {:else if answer?.state === "changedKey"}
              <b>The SSH key for {answer.host} has changed.</b> Check the entry in known_hosts by hand on {machine}.
            {:else if answer?.state === "unknownKey"}
              <b>{subject} has never connected to {answer.host}{answer.port !== 22 ? `:${answer.port}` : ""} over SSH.</b>
              {#if answer.published === false}
                The key does not match the one {answer.host} publishes. Someone may be in between.
              {:else if answer.published}
                The key matches one {answer.host} publishes.
              {:else}
                Check that this is the server’s key before you trust it.
              {/if}
            {:else}
              {clone.retry ? "Could not clone this repository." : "Could not check access."}
            {/if}
          </span>
        {/if}
      </div>
    {/if}
  </div>
  {#if clone.openFailed}
    <div class="s-sheet-foot">
      <button class="s-btn pri" bind:this={primary} onclick={() => choose(clone.openFailed)}>Open it</button>
    </div>
  {:else if clone.destination}
    {#if connection}<p class="s-say">{connection}</p>{/if}
    {#if running?.error}<p class="error">{running.error}</p>{/if}
    <div class="s-sheet-foot">
      <button class="s-btn ground" disabled={!!connection || !job || job.state !== "running"} onclick={() => job && cancelClone(job)} data-testid="clone-cancel">
        {job?.state === "cancelling" ? "Cancelling…" : "Cancel"}
      </button>
    </div>
  {:else if blocked}
    {#if answer?.state === "unknownKey"}<div class="key">{answer.fingerprint}</div>{/if}
    <div class="s-sheet-foot"><button class="s-btn ground" bind:this={back} onclick={changeRepository} data-testid="clone-back">Back</button></div>
  {:else if answer?.state === "unknownKey"}
    <div class="key">{answer.fingerprint}</div>
    <div class="s-sheet-foot">
      <button class="s-btn ground" bind:this={primary} onclick={changeRepository} data-testid="clone-decline">Cancel</button>
      <button class="s-btn pri" onclick={() => checkClone(true)} data-testid="clone-trust">Trust and go on</button>
    </div>
  {:else if same}
    <div class="s-sheet-foot">
      <button class="s-btn ground" disabled={clone.waiting} onclick={suggest} data-testid="clone-second">Clone a second copy…</button>
      <button class="s-btn pri" bind:this={primary} onclick={() => choose(existingClone())} data-testid="clone-open">Open it</button>
    </div>
  {:else if answer?.state === "refused"}
    {#if clone.why}<pre data-testid="clone-diagnostics">{diagnostic(answer.message)}</pre>{/if}
    <div class="s-sheet-foot">
      <button class="s-quiet left" onclick={() => clone.why = !clone.why} data-testid="clone-why">{clone.why ? "Hide what Git said" : "What Git said"}</button>
      <button class="s-btn ground" onclick={() => checkClone()} data-testid="clone-retry">Try again</button>
      <button class="s-btn pri" bind:this={primary} onclick={() => setupClone()} data-testid="clone-setup">Set up access…</button>
    </div>
  {:else if clone.checking || answer?.state === "readable"}
    <form onsubmit={e => { e.preventDefault(); void submitClone(); }}>
      <div class="s-card">
        <div class="s-row">
          <span class="s-name">Into</span>
          <span class="s-ctl place">
            <span title={pathOn(remote.place)} data-testid="clone-place">{shorten(pathOn(remote.place))}</span>
            <button type="button" class="s-btn" disabled={remote.busy} onclick={changePlace} data-testid="clone-where">Change…</button>
          </span>
        </div>
        <label class="s-row">
          <span class="s-name">Folder name</span>
          <span class="s-ctl">
            <input class="s-field" bind:this={field} value={clone.name} oninput={e => { clone.edited = true; void inspectTarget(e.currentTarget.value); }}
              autocomplete="off" spellcheck="false" data-testid="clone-name" />
          </span>
        </label>
      </div>
      {#if clone.targetError || clone.target === "other" || clone.target === "same"}
        <div class="taken">
          <p class="error">{clone.targetError || "That name is taken. Choose another name or place."}</p>
          {#if clone.target === "same"}
            <button type="button" class="s-btn ground" onclick={() => choose(existingClone())} data-testid="clone-open">Open it</button>
          {/if}
        </div>
      {/if}
      <div class="s-sheet-foot">
        <button class="s-btn pri" disabled={remote.busy || clone.target !== "absent"} data-testid="clone-start">Clone and open</button>
      </div>
    </form>
  {:else}
    <div class="s-sheet-foot">
      <button class="s-btn ground" onclick={changePlace} data-testid="clone-where">Change folder…</button>{@render retry()}
    </div>
  {/if}
{/if}
{#if clone.error}<p role="alert" class="error" data-testid="clone-error">{clone.error}</p>{/if}

<style>
  form, .choices, .way { display: flex; flex-direction: column; gap: 14px; flex: none; }
  .choices { gap: 6px; }
  .sub { margin: 0 2px; font-size: 12px; font-weight: 600; }
  .s-card { flex: none; }
  .s-opts { max-height: 38vh; overflow-y: auto; }
  .s-opt { flex: none; }
  .s-opt-aside { max-width: 40%; overflow: hidden; text-overflow: ellipsis; }
  .wide { width: 100%; }
  .s-field { max-width: 100%; }
  .s-ctl input { width: 190px; }
  .place { flex-wrap: nowrap; }
  .place span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; font: 12px var(--mono); }
  .picked, .line, .way, .progress { padding: 12px 15px; font-size: 12.5px; line-height: 1.5; }
  .picked, .line, .progress div { display: flex; align-items: center; gap: 8px; }
  .line, .way + .way, .progress { border-top: 1px solid var(--rule); }
  .line, .progress, p, .way { overflow-wrap: anywhere; }
  .line { align-items: flex-start; }
  .line svg, .spin { flex: none; margin-top: 2px; color: var(--del); stroke: currentColor; fill: none; stroke-width: 1.5; stroke-linecap: round; }
  .line .ok { color: var(--add); }
  .spin { width: 12px; height: 12px; border: 2px solid var(--rule-strong); border-top-color: var(--accent); border-radius: 50%; animation: spin 1s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
  @media (prefers-reduced-motion: reduce) { .spin { animation: none; } }
  .way { align-items: flex-start; gap: 8px; }
  .way p, .progress { margin: 0; color: var(--ink-2); }
  pre, .key { margin: 0; font: 11px/1.5 var(--mono); padding: 8px 10px; white-space: pre-wrap; overflow-wrap: anywhere; background: var(--field-bg); border-radius: var(--radius-sm); user-select: text; }
  pre { max-height: 28vh; overflow-y: auto; flex: none; }
  .key { display: flex; align-items: flex-start; width: 100%; }
  .key :global(.copy) { margin-left: auto; }
  .taken { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .left { margin-right: auto; }
  .s-sheet-foot { flex-wrap: wrap; align-items: center; }
  .error { margin: 0; font-size: 12.5px; color: var(--del); }
  .progress div { justify-content: space-between; }
  .progress span:last-child { flex: none; white-space: nowrap; }
  progress { display: block; width: 100%; height: 5px; margin-top: 8px; accent-color: var(--accent); }
</style>
