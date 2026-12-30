<script lang="ts">
  import type { AccountDirs, HarnessId } from "$lib/core";
  import {
    accounts,
    accountHarnesses,
    ownLoginHarnesses,
    names,
    nameProblem,
    suggest,
    addAccount,
    editAccount,
    removeAccount,
  } from "$lib/accounts.svelte";
  import { harnessDescriptor, harnessLabel, harnessTag } from "$lib/harness.svelte";
  import {
    loginLabel,
    resolveChoices,
    captureLogin,
    captureMachineLogins,
    loginForChoice,
    loginForDirectory,
    resolveDirectory,
  } from "$lib/logins.svelte";
  import { sessions, groupByHost, flushSessionStore } from "$lib/sessions.svelte";
  import { workspace } from "$lib/workspace.svelte";
  import { flush } from "$lib/persist";

  let { formOpen = $bindable(false), changed = () => {} }: {
    formOpen?: boolean;
    changed?: () => void;
  } = $props();
  let original = $state<string | null>(null);
  let name = $state("");
  let choices = $state<Record<string, string>>({});
  let own = $state<AccountDirs>({});
  let untouched = $state<AccountDirs>({});
  let initial = $state("");
  let problem = $state<string | null>(null);
  let removing = $state(false);
  let discarding = $state(false);
  let saving = $state(false);

  const dirs = $derived.by(() => {
    const result = { ...untouched };
    for (const harness of accountHarnesses()) {
      const choice = choices[harness];
      if (choice === "missing") continue;
      result[harness] = choice === "separate"
        ? own[harness] ?? suggest(name)[harness] ?? ""
        : (choice ?? "use:").slice(4);
    }
    return result;
  });
  const emptySeparate = $derived(accountHarnesses().some(harness =>
    choices[harness] === "separate" && !(own[harness] ?? suggest(name)[harness] ?? "").trim(),
  ));
  const needsSeparate = $derived(!Object.entries(dirs).some(([harness, directory]) => {
    if (!directory?.trim()) return false;
    if (!accountHarnesses().includes(harness as HarnessId)) return true;
    const login = loginForDirectory("", harness as HarnessId, directory);
    return login !== undefined && login.folder !== login.defaultFolder;
  }));
  const dirty = $derived(JSON.stringify([name, dirs]) !== initial);

  $effect(() => {
    for (const [harness, directory] of Object.entries(dirs)) {
      if (directory?.trim()) void resolveDirectory("", harness as HarnessId, directory);
    }
  });
  $effect(() => {
    for (const harness of accountHarnesses()) void resolveChoices("", harness);
  });

  function options(harness: HarnessId) {
    const defaultFolder = loginForChoice("", harness, null)?.folder ?? "";
    const groups = new Map<string, { directory: string; accounts: string[] }>([
      [defaultFolder, { directory: "", accounts: ["Default"] }],
    ]);
    for (const account of names()) {
      if (account === original || !Object.hasOwn(accounts.list[account], harness)) continue;
      const directory = accounts.list[account][harness] ?? "";
      const folder = loginForChoice("", harness, account)?.folder ?? directory;
      const group = groups.get(folder) ?? { directory, accounts: [] };
      group.accounts.push(account);
      groups.set(folder, group);
    }
    return [...groups.values()].map(({ directory, accounts: [first, ...others] }) => {
      const owner = first.endsWith("s") ? `${first}’` : `${first}’s`;
      const sharing = others.length === 0
        ? ""
        : `, as ${new Intl.ListFormat("en").format(others)} ${others.length === 1 ? "does" : "do"}`;
      return { value: `use:${directory}`, label: `Use ${owner} login${sharing}` };
    });
  }

  function open(account: string | null) {
    original = account;
    name = account ?? "";
    own = {};
    choices = {};
    untouched = account === null ? {} : { ...accounts.list[account] };
    for (const harness of accountHarnesses()) {
      if (account !== null && !Object.hasOwn(untouched, harness)) {
        choices[harness] = "missing";
        continue;
      }
      const directory = untouched[harness] ?? "";
      const shared = options(harness).some(option => option.value === `use:${directory}`);
      choices[harness] = shared ? `use:${directory}` : "separate";
      if (!shared) own[harness] = directory;
    }
    initial = JSON.stringify([
      name,
      account === null ? Object.fromEntries(accountHarnesses().map(harness => [harness, ""])) : { ...untouched },
    ]);
    formOpen = true;
    removing = false;
    discarding = false;
    problem = null;
  }

  function cancel() {
    if (dirty) discarding = true;
    else formOpen = false;
  }

  async function capture() {
    await flushSessionStore();
    await Promise.all(sessions.all.map(session => captureLogin(session)));
    const bundles = Object.fromEntries(names().map(name => [name, { ...accounts.list[name] }]));
    const groups = groupByHost([
      ...workspace.open.map(project => project.path),
      ...sessions.all.map(session => session.project),
      "",
    ]);
    await Promise.all([...groups.values()].map(projects => captureMachineLogins(projects[0], bundles)));
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    problem = nameProblem(name, original ?? undefined);
    if (problem) return;
    saving = true;
    try {
      if (original !== null) await capture();
      problem = original === null ? addAccount(name, dirs) : await editAccount(original, name, dirs);
      if (problem === null) problem = await flush();
      if (problem === null) {
        formOpen = false;
        changed();
      }
    } catch (error) {
      problem = String(error);
    } finally {
      saving = false;
    }
  }

  async function remove() {
    if (original === null) return;
    saving = true;
    try {
      await capture();
      removeAccount(original);
      problem = await flush();
      if (problem === null) {
        formOpen = false;
        changed();
      }
    } catch (error) {
      problem = String(error);
    } finally {
      saving = false;
    }
  }

  export function escape() {
    if (!formOpen) return false;
    if (removing) removing = false;
    else cancel();
    return true;
  }
</script>

{#if formOpen}
  <div class="s-grp">
    <div class="s-head">
      <h3 class="s-title">
        {discarding ? "Discard changes?" : removing ? `Remove ${original}?` : original === null ? "Add account" : `Edit ${original}`}
      </h3>
    </div>
    <div class="s-card">
      {#if discarding}
        <div class="s-inset">
          <p>Your changes have not been saved.</p>
          <div class="s-line">
            <button class="s-btn" onclick={() => formOpen = false}>Discard</button>
            <button class="s-quiet" onclick={() => discarding = false}>Keep editing</button>
          </div>
        </div>
      {:else if removing}
        <div class="s-inset" data-testid="account-remove-confirm">
          <p>Projects using {original} will follow the account for every project.<br />No login or conversation is deleted.</p>
          <div class="s-line">
            <button class="s-btn" disabled={saving} onclick={remove} data-testid="account-remove-confirm-button">Remove account</button>
            <button class="s-quiet" onclick={() => removing = false}>Cancel</button>
          </div>
        </div>
      {:else}
        <form class="s-inset form" onsubmit={save} data-testid="account-form">
          <div class="s-fgrid">
            <label for="account-name">Name</label>
            <input id="account-name" class="s-field" bind:value={name} data-testid="account-name" />
            {#each accountHarnesses() as harness (harness)}
              {const tag = $derived(harnessTag(harness))}
              {const isHome = $derived(harnessDescriptor(harness)?.dirVar === "HOME")}
              <label for="login-{tag}">{harnessLabel(harness)}</label>
              <select id="login-{tag}" class="s-field" bind:value={choices[harness]} data-testid="account-{tag}-login">
                {#if choices[harness] === "missing"}
                  <option value="missing" disabled>No login chosen</option>
                {/if}
                {#each options(harness) as option (option.value)}
                  <option value={option.value}>{option.label}</option>
                {/each}
                <option value="separate">Separate login</option>
              </select>
              {#if choices[harness] === "separate"}
                <label for="directory-{tag}">{isHome ? "Home" : "Directory"}</label>
                <input
                  id="directory-{tag}"
                  class="s-field s-mono"
                  value={own[harness] ?? suggest(name)[harness] ?? ""}
                  oninput={event => own[harness] = event.currentTarget.value}
                  data-testid="account-{tag}-dir"
                />
                {#if isHome}
                  <span></span><small>.gemini is inside this home.</small>
                {/if}
              {/if}
            {/each}
            {#each ownLoginHarnesses() as harness (harness)}
              <span>{harnessLabel(harness)}</span>
              <span data-testid="account-own-login">Default login only</span>
            {/each}
          </div>
          <p class="s-after">
            {original === null ? "Run the harness in its directory once to sign in." : "New sessions use this. Running and past sessions keep their login."}
          </p>
          <p class="s-after">Sharing includes configuration and history. It does not sign in or copy files.</p>
          {#if emptySeparate}
            <p class="s-after">Enter a directory for each separate login.</p>
          {/if}
          {#if needsSeparate}
            <p class="s-after" data-testid="account-needs-separate">Choose at least one login that is not Default’s.</p>
          {/if}
          <div class="s-line">
            <button type="submit" class="s-btn pri" disabled={saving || name.trim() === "" || needsSeparate || emptySeparate} data-testid="account-add">
              {original === null ? "Add" : "Save"}
            </button>
            <button type="button" class="s-quiet" onclick={cancel} data-testid="account-cancel">Cancel</button>
            {#if original !== null}
              <button type="button" class="s-quiet remove" onclick={() => removing = true} data-testid="account-remove">Remove account…</button>
            {/if}
          </div>
        </form>
      {/if}
      {#if problem !== null}
        <p class="s-inset bad" role="alert" data-testid="account-problem">{problem}</p>
      {/if}
    </div>
  </div>
{:else}
  <div class="s-grp">
    <div class="s-head"><h3 class="s-title" data-setting="accounts">Accounts</h3></div>
    <p class="s-lede">Choose a login for each harness. Accounts can share one.</p>
    <div class="s-card">
      <div class="s-row" data-testid="account-row" data-account="">
        <span class="s-name">Default<small>The harnesses’ own logins</small></span>
      </div>
      {#each names() as account (account)}
        <div class="s-row" data-testid="account-row" data-account={account}>
          <span class="s-name">
            {account}
            <small>
              {#each accountHarnesses() as agent, index (agent)}
                {const owner = $derived(loginLabel({ project: "", agent, account }))}
                {const login = $derived(owner === account ? "separate login" : owner + (owner.endsWith("s") ? "’ login" : "’s login"))}
                {index ? ", " : ""}{harnessLabel(agent)} · {Object.hasOwn(accounts.list[account], agent) ? login : "No login chosen"}
              {/each}
            </small>
          </span>
          <div class="s-ctl">
            <button class="s-quiet" onclick={() => open(account)} data-testid="account-edit">Edit</button>
          </div>
        </div>
      {/each}
      <button class="s-row s-add" onclick={() => open(null)} data-testid="account-add-open">
        <span class="s-name">+ Add account</span>
      </button>
    </div>
  </div>
{/if}

<style>
  .remove {
    margin-left: auto;
    color: var(--error);
  }
</style>
