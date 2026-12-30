<script lang="ts">
  /**
   * The core's checks in their two groups, the harnesses and source control,
   * as the welcome and the Setup tab show them. Before the first answer
   * every row says it is checking; while a later read runs, the last
   * answers stay in place, dimmed. With `needs`, as above the account's
   * ask in the welcome, they are one card of only what is missing or
   * wants something done, and nothing before the first answer. With
   * `lost`, as in a pane whose words already say that no harness was
   * found, they are one card of the harnesses, each with its command. With
   * `added`, as in the Setup tab, a third group lists the harness files in
   * `~/.chord/harnesses`, each with its switch and a Remove that asks in
   * the row first, and a harness one of them adds is listed there rather
   * than among the built-in ones.
   */
  import { SvelteSet } from "svelte/reactivity";
  import { risen } from "$lib/blade";
  import { core } from "$lib/core";
  import { HARNESSES, harnessDescriptor, harnessLabel } from "$lib/harness.svelte";
  import { setup } from "$lib/setup.svelte";
  import { groups, needsALook, type Icon, type SetupRow } from "$lib/setupRows";
  import { addedIds, codeSpans, manifestRow, type ManifestRow, type RemoveAsk } from "$lib/manifestRows";
  import { manifests, readManifests, removeManifest, showManifestFolder, turnManifest } from "$lib/manifests.svelte";
  import CopyButton from "./CopyButton.svelte";
  import Switch from "./Switch.svelte";

  /** How far each group has come in, from 0 to 1. */
  let {
    arrived = [1, 1],
    needs = false,
    lost = false,
    added = false,
  }: { arrived?: number[]; needs?: boolean; lost?: boolean; added?: boolean } = $props();

  $effect(() => {
    if (added) void readManifests();
  });

  /** Whether the harness files sync through the Chord account. */
  const synced = $derived(added && (manifests.list ?? []).some((harness) => harness.others != null));
  /** The harnesses an added file gives, which the agents leave out. */
  const fromFiles = $derived(added ? addedIds(manifests.list) : new Set<string>());
  const files = $derived(
    added && manifests.list ? manifests.list.map((harness) => manifestRow(harness, setup.found)) : null,
  );

  const PATHS: Record<Icon, string> = {
    ok: "M4.9 8.3l2.1 2.1 4.1-4.6",
    need: "M8 4.6v4.1M8 11.2v.2",
    none: "M5.6 8h4.8",
    busy: "M8 2.2a5.8 5.8 0 0 1 5.8 5.8",
  };
  const RADII: Record<Icon, number> = { ok: 8, need: 8, none: 7.2, busy: 5.8 };

  /** The rows before the first answer. */
  const pending = (id: string, name: string, binary: string | null): SetupRow => ({
    id,
    name,
    binary,
    icon: "busy",
    version: null,
    status: "Checking",
    extra: null,
    command: null,
    say: null,
    guide: null,
    open: false,
  });
  const PENDING = {
    agents: HARNESSES.map((id) => pending(id, harnessLabel(id), harnessDescriptor(id)?.binary ?? id)),
    tools: [pending("git", "git", null)],
  };

  const shown = $derived.by(() => {
    const all = (() => {
      if (setup.found) return groups(setup.found);
      if (setup.busy) return PENDING;
      const failed = (row: SetupRow): SetupRow => ({ ...row, icon: "need", status: "Could not check" });
      return { agents: PENDING.agents.map(failed), tools: PENDING.tools.map(failed) };
    })();
    return { ...all, agents: all.agents.filter((row) => !fromFiles.has(row.id)) };
  });
  const stale = $derived(setup.found !== null && setup.busy);
  const looks = $derived(setup.found ? needsALook(setup.found) : []);

  /** In a pane of the main window Tab stops at each control in WebKit too. */
  const stop = $derived(lost ? 0 : undefined);

  /** The rows whose steps were asked for. */
  const opened = new SvelteSet<string>();

  function open(event: MouseEvent, url: string) {
    event.preventDefault();
    void core().openUrl(url);
  }
</script>

{#snippet icon(kind: Icon)}
  <svg class="ic {kind}" viewBox="0 0 16 16" aria-hidden="true">
    <circle class="bg" cx="8" cy="8" r={RADII[kind]} />
    <path class="st" d={PATHS[kind]} />
  </svg>
{/snippet}

{#snippet line(row: SetupRow)}
  {const steps = $derived(row.open || opened.has(row.id))}
  <div class={["row", { stale }]} data-check={row.id} data-setting="setup:{row.id}">
    {@render icon(stale ? "busy" : row.icon)}
    <span class="name">{row.name}{#if row.binary}<code>{row.binary}</code>{/if}</span>
    <span class="meta">
      {#if row.version}<span class="v">{row.version}</span>{/if}
      {#if row.status}
        {#if row.version}<i class="dotsep"></i>{/if}
        <span class="q">{row.status}</span>
      {/if}
      {#if row.extra}
        {#if row.version || row.status}<i class="dotsep"></i>{/if}
        <span class={{ w: row.extra.tone === "warn" }}>{row.extra.text}</span>
      {/if}
      {#if row.command && !steps}
        <button type="button" class="more" onclick={() => opened.add(row.id)}>Install</button>
      {/if}
      {#if row.guide && (steps || !row.command)}
        <a class="link" href={row.guide} tabindex={stop} onclick={(event) => open(event, row.guide!)}>
          Install guide<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M4.5 2.5h5v5M9.5 2.5l-6 6" /></svg>
        </a>
      {/if}
    </span>
    {#if steps && (row.command || row.say)}
      <div class="do">
        {#if row.say}<p>{row.say}</p>{/if}
        {#if row.command}
          <div class="cmd">
            <code>{row.command}</code>
            <CopyButton text={row.command} label="Copy the command" tabindex={stop} />
          </div>
        {/if}
      </div>
    {/if}
  </div>
{/snippet}

{#snippet command(text: string)}
  {#each text.split(/(\{\w+\})/) as part, at (at)}{#if at % 2 === 1}<span class="ph">{part}</span
      >{:else}{part}{/if}{/each}
{/snippet}

{#snippet spans(text: string)}
  {#each codeSpans(text) as part, at (at)}{#if part.code}<code>{part.text}</code>{:else}{part.text}{/if}{/each}
{/snippet}

{#snippet removeButton(file: string)}
  <button
    type="button"
    class={["more remove", { asking: manifests.asking === file }]}
    aria-expanded={manifests.asking === file}
    disabled={manifests.removing !== null}
    onclick={() => (manifests.asking = manifests.asking === file ? null : file)}
    data-testid="manifest-remove">Remove</button
  >
{/snippet}

{#snippet removeAsk(file: string, hash: string, ask: RemoveAsk)}
  <div class="s-inset ask" data-testid="manifest-remove-ask">
    <p><b>{@render spans(ask.question)}</b> {@render spans(ask.body)}</p>
    <div class="s-line end">
      <button
        type="button"
        class="s-btn"
        onclick={() => (manifests.asking = null)}
        data-testid="manifest-remove-cancel">Cancel</button
      >
      <button
        type="button"
        class="s-btn danger"
        disabled={manifests.removing !== null}
        onclick={() => void removeManifest(file, hash)}
        data-testid="manifest-remove-confirm">{ask.confirm}</button
      >
    </div>
  </div>
{/snippet}

{#snippet file(row: ManifestRow)}
  {const asking = $derived(row.remove !== null && row.hash !== null && manifests.asking === row.file)}
  {#if row.kind === "error"}
    <div class="row added" data-manifest={row.file} data-testid="manifest-row">
      {@render icon(row.icon)}
      <span class="name file-name">{row.file}</span>
      <span class="meta"
        ><span class={row.still ? "w" : "q"} data-testid="manifest-status">{row.status}</span></span
      >
      <div class="do under">
        {#snippet problem()}<p class="bad" data-testid="manifest-problem">{@render spans(row.problem)}</p>{/snippet}
        {#if row.still}
          {@render problem()}
          <div class="foot">
            <p class="still" data-testid="manifest-still">{row.still}</p>
            {#if row.remove}{@render removeButton(row.file)}{/if}
          </div>
        {:else}
          <div class="foot">
            {@render problem()}
            {#if row.remove}{@render removeButton(row.file)}{/if}
          </div>
        {/if}
        {#if asking}{@render removeAsk(row.file, row.hash!, row.remove!)}{/if}
      </div>
    </div>
  {:else}
    <div class="row added" data-manifest={row.file} data-setting="setup:{row.id}" data-testid="manifest-row">
      {@render icon(row.icon)}
      <span class="name"><span id="manifest-{row.id}-name">{row.name}</span><code>{row.binary}</code></span>
      <span class="meta">
        <span class="file">{row.file}</span>
        {#if row.origin}<i class="dotsep"></i><span class="q origin" title={row.origin} data-testid="manifest-origin"
            >{row.origin}</span
          >{/if}
        {#if row.version}<i class="dotsep"></i><span class="v">{row.version}</span>{/if}
        {#if row.status}
          <i class="dotsep"></i><span class={row.status.tone === "warn" ? "w" : "q"} data-testid="manifest-status"
            >{row.status.text}</span
          >
        {/if}
        {#if row.switchable}
          <span class="turn">
            <Switch
              on={row.on}
              labelledby="manifest-{row.id}-name"
              busy={manifests.turning === row.file}
              disabled={manifests.turning !== null}
              onchange={(next) => void turnManifest(row.file, next, row.hash)}
              testid="manifest-switch"
            />
          </span>
        {/if}
      </span>
      <div class="do under">
        {#if row.say}
          <p class="say">
            {row.say.before}{#if row.say.code}<code>{row.say.code}</code>{/if}{row.say.after ?? ""}
          </p>
        {/if}
        {#if row.code}
          <p class="say" data-testid="manifest-code">{@render spans(row.code)}</p>
        {/if}
        <!-- The ask stands in for the commands while it is open. -->
        {#if !asking && row.commands.length > 0}
          <div class="cmds">
            {#each row.commands as item (item.label)}
              <span class="k">{item.label}</span>
              <div class="cmd {item.kind}"><code data-testid="manifest-command">{@render command(item.text)}</code></div>
            {/each}
          </div>
        {/if}
        {#if row.can || row.remove}
          <div class="foot">
            {#if row.can}<p class="can">{row.can}</p>{/if}
            {#if row.remove}{@render removeButton(row.file)}{/if}
          </div>
        {/if}
        {#if asking}{@render removeAsk(row.file, row.hash!, row.remove!)}{/if}
      </div>
    </div>
  {/if}
{/snippet}

{#if lost}
  <div class="group" data-testid="setup-lost">
    <div class="card">
      {#each shown.agents as row (row.id)}{@render line({ ...row, status: null })}{/each}
    </div>
  </div>
{:else if needs}
  {#if looks.length > 0}
    <div class="group" style={risen(arrived[0] ?? 1)} data-testid="setup-needs">
      <div class="card">
        {#each looks as row (row.id)}{@render line(row)}{/each}
      </div>
    </div>
  {/if}
{:else}
<div class="group" style={risen(arrived[0] ?? 1)} data-testid="setup-agents">
  <div class="label">Harnesses<span>One is needed</span></div>
  <div class="card">
    {#each shown.agents as row (row.id)}{@render line(row)}{/each}
  </div>
</div>
<div class="group" style={risen(arrived[1] ?? 1)} data-testid="setup-tools">
  <div class="label">Source control<span>For worktrees and diffs</span></div>
  <div class="card">
    {#each shown.tools as row (row.id)}{@render line(row)}{/each}
  </div>
</div>
{#if files}
  <div class="group" data-testid="setup-manifests">
    <div class="label">Added harnesses<span>From <code class="path">~/.chord/harnesses</code></span></div>
    <div class="card">
      {#each files as row (row.file)}
        {@render file(row)}
      {:else}
        <div class="row added" data-testid="manifest-empty">
          {@render icon("none")}
          <span class="name">None added</span>
          <span class="meta">
            <button type="button" class="more" onclick={() => void showManifestFolder()} data-testid="manifest-folder"
              >Show folder</button
            >
          </span>
          <div class="do under">
            <p class="can">
              Put a TOML file for each harness in <code>~/.chord/harnesses</code>, named after its id, such as
              <code>grok.toml</code>. It shows here, off until you turn it on.
            </p>
          </div>
        </div>
      {/each}
    </div>
  </div>
  {#if manifests.error}
    <p class="s-after bad" role="alert" data-testid="manifest-error">{@render spans(manifests.error)}</p>
  {/if}
  {#if files.length > 0}
    <p class="s-after" data-testid="manifest-note">
      A harness runs its program with your rights, so each one is off until you turn it on.{synced
        ? " Your harness files sync through your Chord account and arrive off on each of your machines: each machine has its own switch."
        : ""} One that is off is not offered anywhere in Chord. An approved change takes effect at once or when its sessions end. External file changes wait until Chord starts again.
    </p>
  {/if}
{/if}
{/if}

<style>
  .label {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin: 0 2px 6px;
    font-size: var(--label-size);
    text-transform: var(--label-case);
    letter-spacing: var(--label-track);
    color: var(--ground-quiet);
    font-weight: 500;
  }

  .label span {
    font-weight: 400;
  }

  .card {
    background: var(--s-card-fill, var(--clear-surface));
    border-radius: var(--card-radius);
    box-shadow: inset 0 0 0 1px var(--rule);
    margin-bottom: 10px;
  }

  :global(:root[data-look="modern"]) .card {
    box-shadow:
      var(--card-shadow),
      inset 0 0 0 1px var(--card-edge);
  }

  .row {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr) auto;
    column-gap: 10px;
    align-items: center;
    padding: 7px 12px;
    min-height: 36px;
  }

  .row + .row {
    border-top: 1px solid var(--divider);
  }

  /* In the settings the groups stand on the grid the other tabs use. */
  :global(.s-dialog) .label {
    align-items: center;
    min-height: 22px;
    font-size: var(--heading-size);
    font-weight: var(--heading-weight);
    color: var(--heading-color);
  }

  :global(.s-dialog) .group:first-child .label {
    margin-top: 6px;
  }

  :global(.s-dialog) .label span {
    font-size: var(--label-size);
    color: var(--ground-quiet);
  }

  :global(.s-dialog) .card {
    margin-bottom: 22px;
  }

  :global(.s-dialog) .row {
    padding: 7px 14px;
    min-height: 42px;
  }

  .name {
    font-size: var(--row-size);
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .name code {
    font: 400 11.5px var(--mono);
    color: var(--ink-3);
    margin-left: 6px;
  }

  .meta {
    font-size: var(--meta-size);
    color: var(--ink-2);
    white-space: nowrap;
    text-align: right;
    display: flex;
    align-items: center;
    gap: 7px;
  }

  .meta .link,
  .meta .more {
    margin-left: 3px;
  }

  .v {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--ink);
    font-variant-numeric: tabular-nums;
  }

  .q {
    color: var(--ink-3);
  }

  /* A machine's name can be long: the origin gives way before the
     harness's name does. */
  .row.added {
    grid-template-columns: 16px minmax(min(8em, 40%), 1fr) minmax(0, auto);
  }

  .row.added .meta {
    min-width: 0;
  }

  .row.added .meta > * {
    flex-shrink: 0;
  }

  .row.added .meta > .origin {
    flex-shrink: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .w {
    color: var(--dormant);
  }

  .dotsep {
    width: 2px;
    height: 2px;
    border-radius: 50%;
    background: var(--ink-3);
  }

  .more {
    border: 0;
    background: none;
    padding: 0;
    cursor: pointer;
    color: var(--ink-2);
    text-decoration: underline;
    text-decoration-color: var(--rule-strong);
    text-underline-offset: 3px;
    font-size: var(--meta-size);
    font-family: var(--chrome);
  }

  .more:hover {
    color: var(--ink);
  }

  .do {
    grid-column: 1 / 4;
    min-width: 0;
    margin: 6px 0 2px;
  }

  .do p {
    margin: 0 0 5px;
    color: var(--ink-2);
    font-size: var(--meta-size);
  }

  .cmd {
    display: flex;
    align-items: center;
    background: var(--surface-2);
    border-radius: var(--radius-sm);
    min-height: 26px;
  }

  .cmd code {
    flex: 1;
    min-width: 0;
    font: 11px/1.45 var(--mono);
    padding: 5px 0 5px 9px;
    color: var(--ink);
    overflow-wrap: break-word;
    user-select: all;
    -webkit-user-select: all;
  }

  .cmd code::before {
    content: "$ ";
    color: var(--ink-3);
    user-select: none;
    -webkit-user-select: none;
  }

  .cmd :global(.copy) {
    align-self: stretch;
    border-radius: 0 var(--radius-sm) var(--radius-sm) 0;
  }

  .link {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    color: var(--accent);
    font-size: var(--meta-size);
    text-decoration: none;
    white-space: nowrap;
  }

  .link:hover {
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .link svg {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .ic {
    width: 16px;
    height: 16px;
    display: block;
  }

  .ic .bg {
    stroke: none;
  }

  .ic .st {
    fill: none;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .ic.ok .bg {
    fill: color-mix(in srgb, var(--add) 16%, transparent);
  }

  .ic.ok .st {
    stroke: var(--add);
  }

  .ic.need .bg {
    fill: color-mix(in srgb, var(--dormant) 18%, transparent);
  }

  .ic.need .st {
    stroke: var(--dormant);
  }

  .ic.none .bg {
    fill: none;
    stroke: var(--rule-strong);
    stroke-width: 1.2;
  }

  .ic.none .st {
    stroke: var(--ink-3);
  }

  .ic.busy .bg {
    fill: none;
    stroke: var(--rule);
    stroke-width: 1.6;
  }

  .ic.busy .st {
    stroke: var(--ink-3);
    stroke-width: 1.6;
    transform-origin: 8px 8px;
    animation: spin 0.8s linear infinite;
  }

  @media (prefers-reduced-motion: reduce) {
    .ic.busy .st {
      animation: none;
    }
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  /* An added harness: the switch ends the meta, and the details sit under
     the name, not under the icon. */
  .turn {
    display: flex;
    margin-left: 5px;
  }

  .file {
    font: 11.5px var(--mono);
    color: var(--ink-3);
  }

  .path {
    font: 11px var(--mono);
    text-transform: none;
    letter-spacing: 0;
  }

  .do.under {
    grid-column: 2 / 4;
    margin: 4px 0 3px;
  }

  .cmds {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    column-gap: 10px;
    row-gap: 4px;
    align-items: center;
  }

  .cmds .cmd code {
    padding-right: 9px;
  }

  /* Arguments added to a start read as added, and a path or an
     environment is no command. */
  .cmds .cmd.add code::before {
    content: "+ ";
  }

  .cmds .cmd.path code::before,
  .cmds .cmd.env code::before {
    content: none;
  }

  .k {
    font-size: var(--meta-size);
    color: var(--ink-3);
    white-space: nowrap;
  }

  .ph {
    color: var(--accent);
  }

  .do.under p {
    margin: 0;
    font-size: var(--meta-size);
    line-height: 1.45;
  }

  .do.under p.can {
    color: var(--ink-2);
  }

  /* The last line under a row, with Remove at its end. */
  .foot {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 16px;
  }

  .cmds + .foot {
    margin-top: 6px;
  }

  .bad + .foot {
    margin-top: 4px;
  }

  .more.remove {
    flex: none;
  }

  .more.remove.asking {
    color: var(--ink);
  }

  .ask {
    margin-top: 10px;
  }

  .do.under .ask p {
    margin: 0 0 10px;
    font-size: inherit;
    line-height: 1.5;
    color: var(--ink);
  }

  .do.under .ask p code {
    font-size: 11.5px;
  }

  .s-line.end {
    justify-content: flex-end;
  }

  .s-btn.danger,
  .s-btn.danger:hover:not(:disabled) {
    border-color: transparent;
    background: var(--del);
    color: var(--surface);
  }

  .do.under p.say {
    margin-bottom: 6px;
    color: var(--ink-2);
  }

  .do.under p.bad {
    color: var(--del);
  }

  .do.under p.still {
    color: var(--ink-2);
  }

  .do.under p code,
  .s-after code {
    font: 11px var(--mono);
    color: inherit;
  }

  .file-name {
    font-family: var(--mono);
    font-size: 12px;
    font-weight: 400;
  }

  .row.stale .name,
  .row.stale .meta,
  .row.stale .do {
    opacity: 0.5;
  }
</style>
