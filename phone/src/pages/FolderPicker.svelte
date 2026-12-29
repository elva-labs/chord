<script lang="ts">
  /**
   * The folders that lie on the computer already, one level down in each
   * place that holds projects and in the home folder. A tap picks one and
   * goes back to New session. Nothing changes on the computer until the
   * session starts.
   */
  import { untrack } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import ChoiceSheet from "../components/ChoiceSheet.svelte";
  import PushedBar from "../pairing/PushedBar.svelte";
  import { holds, type Finding, type Folder } from "../folders.svelte";
  import type { NewSession } from "../newSession.svelte";
  import { phone } from "../phone";
  import { searchTyping } from "../platform";
  import { placeChoices, type Place } from "../projects.svelte";
  import { covered } from "../route.svelte";
  import { ownSheet, placeOf } from "../place.svelte";
  import { restTaps } from "../rest";
  import { following } from "../sessions.svelte";

  let { form, finding, reason, computer, mac, main = $bindable() }: {
    main?: HTMLElement;
    form: NewSession; finding: Finding; reason: string | null; computer: string; mac: boolean;
  } = $props();

  const page = placeOf();
  ownSheet(page, "places", () => shelves.length ? true : null);
  // Before a sheet that is open already mounts, as Back puts the last away first.
  $effect.pre(() => untrack(() => covered(() => form.finding = undefined)));
  // Another place and a line above the rows both put a row under the finger
  // that was not there.
  $effect(() => {
    void finding.path;
    void finding.missed;
    restTaps("page");
  });
  $effect(() => {
    if (!reason) untrack(() => {
      finding.missed = undefined;
      void finding.load(phone());
    });
  });

  const shelves = $derived(finding.shelves ?? []);
  const here = $derived(finding.here);
  const query = $derived(finding.query.trim().toLowerCase());
  const missed = $derived(finding.missed);

  type Row = Folder & { place: Place };
  const rows = $derived.by(() => {
    const all = (query ? shelves : here ? [here] : []).flatMap(({ place, folders }) => (folders ?? []).map((folder): Row => ({ ...folder, place })));
    if (!query) return all;
    const begins = (row: Row) => Number(row.name.toLowerCase().startsWith(query));
    return all.filter(row => row.name.toLowerCase().includes(query)).sort((a, b) => begins(b) - begins(a));
  });
  const groups = $derived([
    { title: "Git repositories", order: "latest first", icon: "branch", rows: rows.filter(row => row.kind === "git") },
    { title: "Other folders", order: "A to Z", icon: "folder", rows: rows.filter(row => row.kind === "folder" || row.kind === "place") },
    { title: "Already projects", order: "", icon: "check", rows: rows.filter(row => row.kind === "project") },
  ].filter(group => group.rows.length));
  /** Those of the places on screen that have not answered yet, and those the search says nothing of. */
  const pending = $derived((query ? shelves : here ? [here] : []).filter(shelf => !shelf.folders && !shelf.kind));
  const unread = $derived(query ? shelves.filter(shelf => shelf.kind && !shelf.folders) : []);
  const searched = $derived(shelves.filter(shelf => shelf.folders));
  const cut = $derived((query ? searched : here ? [here] : []).filter(shelf => shelf.cut));

  function list(names: string[]) {
    return names.length < 2 ? names.join("") : names.slice(0, -1).join(", ") + " or " + names.at(-1);
  }

  function go(path: string) {
    finding.go(path);
    if (!reason) void finding.look(phone(), path, false);
  }

  async function pick(row: Row) {
    if (reason) return;
    const inside = (path: string) => holds(row.place.path, row.name, path);
    const sessions = following.list?.sessions ?? [];
    if (row.kind === "place") {
      const place = shelves.find(shelf => inside(shelf.place.path));
      if (place) return go(place.place.path);
    }
    if (row.kind === "project") {
      const project = form.projects.find(project => inside(project.value));
      if (project) {
        form.use(project.value, sessions);
        form.finding = undefined;
        return;
      }
    }
    const folder = await finding.pick(phone(), row.place, row.name);
    // Back, another computer or an existing project came first.
    if (folder && form.finding === finding) form.take(folder, following.list?.sessions ?? []);
  }

  /** Its button goes, and rows may come up where it was. */
  function again(look: () => Promise<void>) {
    restTaps("page");
    void look();
  }

  function closePlaces() {
    page.places = false;
    restTaps("page");
  }

  let section = $state<HTMLElement>();
  // The list is as far down as it was left once its rows are back, and at its
  // top for other rows.
  let shown: string | undefined;
  $effect(() => {
    const now = finding.path + "\n" + query;
    if (!section || !rows.length || shown === now) return;
    section.scrollTop = shown === undefined ? page.top : 0;
    shown = now;
  });
</script>

{#snippet looking(label: string)}
  <div class="picks"><div class="line" role="status"><i class="spin"></i><span>Looking in {label} on {computer}</span></div></div>
{/snippet}

<main bind:this={main} tabindex="-1" aria-label="Open a folder" data-testid="folder-picker">
  <p class="sr-only" role="status" data-testid="folder-reading">{finding.picking ? `Looking in ${finding.picking.name} on ${computer}` : ""}</p>
  <PushedBar title="Open a folder" />
  <div class="find">
    <div class="picks">
      <label class="entry"><Icon name="search" size={16} />
        <input bind:value={finding.query} data-testid="folder-query" placeholder="Find a folder" aria-label="Find a folder" autocomplete="off" enterkeyhint="search" {...searchTyping()}
          oninput={() => finding.drop()}
          onkeydown={e => { if (e.key === "Enter" && !e.isComposing) e.currentTarget.blur(); }} />
        {#if finding.query}<button class="clear" aria-label="Clear" data-testid="folder-clear" onclick={() => { finding.query = ""; finding.drop(); }}><Icon name="x" size={16} /></button>{/if}
      </label>
      {#if !query}
        <button class="field" data-testid="folder-place" disabled={!shelves.length} onclick={() => { finding.drop(); page.places = true; }}>
          <span>In</span><b>{here?.place.label ?? "–"}</b><Icon name="chev" size={16} />
        </button>
      {/if}
    </div>
    {#if reason}<p role="alert">{reason} Nothing was opened.</p>
    {:else if missed}
      <p class="bad" role="alert">
        {#if missed.kind === "place"}{missed.name} is no longer on {computer}.
        {:else if missed.kind === "gone" || missed.kind === "invalidName"}{missed.name} is no longer in {missed.label}.
        {:else if missed.kind === "invalidPlace"}{missed.name} can’t be opened from here now.
        {:else if missed.kind === "noAccess" && mac}macOS doesn’t let Chord look in {missed.name}. It has to be allowed on {computer}.
        {:else if missed.kind === "noAccess"}Chord may not look in {missed.name} on {computer}. The user it runs as has no access.
        {:else if missed.kind === "noAnswer"}{computer} doesn’t answer for {missed.name}. {mac ? "macOS may be asking there whether Chord may look in it." : "Its disk may be slow or gone."}
        {:else}{missed.message}{/if}
      </p>
    {/if}
  </div>
  <section bind:this={section} data-testid="folder-list" onscroll={() => { if (section && shown !== undefined) page.top = section.scrollTop; }}>
    {#each groups as group (group.title)}
      <div class="sub"><h2>{group.title}</h2>{#if !query && group.order}<span>{group.rows.length}, {group.order}</span>{/if}</div>
      <div class="picks opts">
        {#each group.rows as row (row.place.path + "\n" + row.name)}
          {const busy = $derived(finding.picking?.name === row.name && finding.picking.path === row.place.path)}
          <button disabled={!!reason} aria-busy={busy} data-testid="folder" data-kind={row.kind} onclick={() => pick(row)}>
            <span class={["lead", { quiet: row.kind !== "git" }]}><Icon name={group.icon} size={18} /></span>
            <span class="words"><span>{row.name}</span>
              {#if row.kind === "place"}<small>Holds {row.count} {row.count === 1 ? "project" : "projects"}. Look inside.</small>
              {:else if query}<small>{row.place.label}</small>{/if}
            </span>
            {#if busy}<i class="spin"></i>{:else if row.kind === "place"}<Icon name="chev" size={16} />{/if}
          </button>
        {/each}
      </div>
    {/each}
    {#if reason}
      <!-- Why is said above. -->
    {:else if !shelves.length}
      {#if finding.error}
        <p role="alert">{finding.error}</p>
        <button class="go" onclick={() => again(() => finding.load(phone()))}>Try again</button>
      {:else}
        <div class="picks"><div class="line" role="status"><i class="spin"></i><span>Looking for folders on {computer}</span></div></div>
      {/if}
    {:else}
      {#if pending.length}
        {@render looking(list(pending.map(shelf => shelf.place.label)))}
      {:else if here?.kind && !here.folders && !query}
        {const place = $derived(here.place.label)}
        <div class="picks"><div class="line" role="alert"><Icon name="info" size={16} /><span>
          {#if here.kind === "noAnswer"}<b>{computer} doesn’t answer for {place}.</b> {mac ? "macOS may be asking there whether Chord may look in it." : "Its disk may be slow or gone."}
          {:else if here.kind === "noAccess" && mac}<b>macOS doesn’t let Chord look in {place}.</b> It has to be allowed on {computer}.
          {:else if here.kind === "noAccess"}<b>Chord may not look in {place} on {computer}.</b> The user it runs as has no access.
          {:else if here.kind === "gone" || here.kind === "invalidPlace"}<b>{place} is no longer on {computer}.</b>
          {:else}<b>Chord could not look in {place}.</b> {here.message}{/if}
        </span></div></div>
        {#if mac && here.kind === "noAnswer"}<p>Answer it on {computer}. You can open folders in other places until then.</p>
        {:else if mac && here.kind === "noAccess"}<p>Open System Settings there, then Privacy &amp; Security, Files &amp; Folders, and turn it on for Chord. You can open folders in other places until then.</p>{/if}
        <button class="go" onclick={() => again(() => finding.look(phone(), here.place.path))}>Try again</button>
      {:else if query && !rows.length && searched.length}
        <p class="none"><b>No folder called “{finding.query.trim()}”</b> in {list(searched.map(shelf => shelf.place.label))}.</p>
        <p>Folders further down are not listed. Open one once from Chord on a computer, and the folders beside it show up here too.</p>
      {:else if here?.folders && !query && !rows.length}
        <p class="none"><b>There are no folders in {here.place.label}.</b></p>
        <p>Hidden folders and links are not listed.</p>
      {:else if here?.folders && !query}
        <p>Names only. Hidden folders{here.place.home ? ", links and the system’s own folders" : " and links"} are not listed.</p>
      {/if}
      {#each cut as shelf (shelf.place.path)}
        <p>{shelf.place.label} has more folders than the {shelf.folders?.length.toLocaleString("en")} listed here.</p>
      {/each}
      {#each unread as shelf (shelf.place.path)}
        <p>Chord could not look in {shelf.place.label}.</p>
      {/each}
    {/if}
  </section>
</main>
{#if page.places && shelves.length}
  <ChoiceSheet title="In" testid="folder-places" onClose={closePlaces} onPick={go}
    choices={placeChoices(shelves.map(shelf => shelf.place), finding.path)} />
{/if}

<style>
  main, section, .find { display: flex; flex-direction: column; }
  main { height: 100dvh; padding-bottom: max(var(--inset-bottom), var(--inset-keyboard)); background: var(--deep); color: var(--ink); --bg: var(--deep); }
  .find { flex: none; gap: 8px; padding: 4px calc(14px + var(--inset-right)) 8px calc(14px + var(--inset-left)); }
  section { flex: 1; min-height: 0; overflow: auto; overscroll-behavior: contain; gap: 8px; padding: 0 calc(14px + var(--inset-right)) 8px calc(14px + var(--inset-left)); }
  section > * { flex: none; }
  main { overflow-wrap: anywhere; outline: none; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .picks { background: var(--surface); border-radius: var(--radius); box-shadow: inset 0 0 0 1px var(--rule); }
  button, input { background: none; border: 0; color: inherit; font: inherit; min-height: 48px; }
  button:disabled { opacity: .55; }
  input { flex: 1; min-width: 0; outline: none; padding: 0; caret-color: var(--accent); font-size: 16px; }
  input::placeholder { color: var(--quiet-ink); font-size: 15px; }
  .field, .entry { display: flex; align-items: center; gap: 10px; padding: 0 14px; width: 100%; text-align: left; }
  .entry > :global(svg) { flex: none; color: var(--quiet-ink); }
  .entry:focus-within { box-shadow: inset 0 0 0 1px var(--accent); border-radius: var(--radius); }
  .clear { flex: none; width: 48px; margin-right: -14px; display: grid; place-items: center; color: var(--quiet-ink); }
  .field { border-top: 1px solid var(--rule); }
  .field span { width: 66px; color: var(--quiet-ink); }
  .field b { flex: 1; min-width: 0; }
  b { font-weight: 500; }
  p, .line { font-size: 14px; line-height: 1.45; }
  p { padding: 0 4px; margin: 0; color: var(--ink-2); }
  .none { padding-top: 6px; }
  .none b { color: var(--ink); }
  .bad, .line :global(svg) { color: var(--del); }
  .line { display: flex; gap: 10px; padding: 12px 14px; }
  .line :global(svg) { flex: none; margin-top: 2px; }
  .line b { font-weight: 600; }
  .spin { flex: none; width: 16px; height: 16px; border: 2px solid var(--rule-strong); border-top-color: var(--accent); border-radius: 50%; }
  .line .spin { margin-top: 2px; }
  @media (prefers-reduced-motion: no-preference) { .spin { animation: spin 1s linear infinite; } }
  @keyframes spin { to { transform: rotate(360deg); } }
  .go { margin-top: auto; border-radius: var(--radius); font-weight: 600; background: var(--accent); color: var(--surface); padding: 0 12px; }
  .sub { display: flex; justify-content: space-between; gap: 10px; padding: 6px 4px 0; font-size: 13px; color: var(--ink-2); }
  h2 { margin: 0; font: inherit; font-weight: 600; }
  small { display: block; font-size: 13px; color: var(--ink-2); }
  .opts button { display: flex; align-items: center; gap: 12px; width: 100%; text-align: left; padding: 6px 14px; font-size: 15.5px; content-visibility: auto; contain-intrinsic-block-size: auto 48px; }
  .opts button + button { border-top: 1px solid var(--rule); }
  .opts button:active { background: var(--surface-2); }
  .opts button > :global(svg) { flex: none; color: var(--quiet-ink); }
  .lead { display: inline-flex; color: var(--accent); }
  .lead.quiet { color: var(--quiet-ink); }
  .words { flex: 1; min-width: 0; }
</style>
