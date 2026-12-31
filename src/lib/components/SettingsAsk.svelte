<script lang="ts">
  import { remoteOf } from "$lib/secrets.svelte";
  import { activeSession } from "$lib/sessions.svelte";
  import { answerThere, claimLocal, questions } from "$lib/desktopQuestions.svelte";
  import { fromAction } from "svelte/attachments";
  import { onDestroy, untrack } from "svelte";
  import Plain from "$lib/components/conversation/Plain.svelte";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { SETTLE, type AskChoice, type AskNote } from "$lib/components/AskChoices.svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { aboveFoot } from "$lib/aboveFoot.svelte";
  import { escapeGivesBack, keepsKeyboard } from "$lib/floatingKeyboard.svelte";
  import { conductor } from "$lib/conductor.svelte";
  import { askDockedIn } from "$lib/docked.svelte";
  import { DEFAULTS, type CustomTheme } from "$lib/customThemes";
  import {
    allowChange,
    declineChange,
    dismissUndo,
    settingsAsk,
    undoChange,
    UNDO_FOR,
    type HarnessShown,
  } from "$lib/settingsTools.svelte";
  import type { ManifestCommands } from "$lib/core";
  import { ANSWER_KEY } from "$lib/thread";
  import { shorten } from "$lib/paths";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  /**
   * An agent's ask to change the settings, in the place over the window
   * where the asks float, above the composer and dock of the session on
   * screen: what changes from what to what, and Allow or Don't allow. It
   * waits while a session's own ask to start a session or for a round
   * shows, docked or floating, so two asks never stand at once. It never
   * takes the keyboard, and takes no answer for a moment after it comes,
   * so a click or key meant for what was there before answers nothing.
   */

  let remote = $derived(questions(activeSession()).find(q => q.kind === "settings"));
  let destination = $derived(remote && !settingsAsk.asking ? remoteOf(activeSession()?.project ?? "") : null);
  let ask = $derived(conductor.asking !== null ? null : settingsAsk.asking ??
    (remote?.card && "settings" in remote.card ? remote.card.settings : null));

  let identity = $derived(ask && !settingsAsk.asking ? remote?.mark : ask);
  let over = $state<HTMLDivElement | null>(null);
  const giveBack = keepsKeyboard(() => identity, () => over);
  /** A session's own ask floats in the place the undo shows in. */
  let floating = $derived(conductor.asking !== null && askDockedIn() === null);
  let undo = $derived(settingsAsk.undo);

  let pointed = $state<string | null>(null);
  /** What the choices say of the digit last pressed. */
  let note = $state<AskNote | null>(null);

  let armed = $state(false);
  let settling: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    const now = identity;
    untrack(() => {
      if (settling !== null) clearTimeout(settling);
      settling = null;
      armed = false;
      pointed = null;
      note = null;
      if (now === null) return;
      settling = setTimeout(() => {
        settling = null;
        armed = true;
      }, SETTLE);
    });
  });
  onDestroy(() => {
    if (settling !== null) clearTimeout(settling);
  });

  /** Gives the answer, and the keyboard back to where it goes from an ask. */
  function answered(answer: () => void) {
    const row = activeSession();
    if (settingsAsk.asking) claimLocal(settingsAsk.asking, answer === allowChange, answer);
    else if (remote && row) void answerThere(row, remote, answer === allowChange ? "allow" : "deny");
    giveBack();
  }

  /** Don't allow, once the card takes an answer. */
  function decline() {
    if (armed) answered(declineChange);
  }

  const choices: AskChoice[] = [
    { id: "allow", label: "Allow", testid: "settings-allow", key: ANSWER_KEY.allow, primary: true, run: () => answered(allowChange) },
    { id: "decline", label: "Don't allow", testid: "settings-decline", key: ANSWER_KEY.deny, run: () => answered(declineChange) },
  ];

  /** The commands a harness starts a session with, by the settings'
      labels, each with what it was where a change moves it; then, on a
      change, everything else it runs whose value the change moves, by
      the Setup row's labels. */
  function runsOf(shown: HarnessShown): { label: string; now: string; was: string | null }[] {
    const now = shown.checked.commands;
    const before = shown.checked.previous?.commands ?? null;
    const row = (label: string, pick: (commands: ManifestCommands) => string | null, always: boolean) => {
      const command = pick(now);
      const was = before === null ? null : pick(before);
      const moved = before !== null && was !== command;
      return (command === null && was === null) || (!always && !moved)
        ? []
        : [{ label, now: command ?? "none", was: moved ? (was ?? "none") : null }];
    };
    return [
      ...row("In Chord", (commands) => commands.conversation, true),
      ...row("In a terminal", (commands) => commands.terminal, true),
      ...row("Resume", (commands) => commands.resume, true),
      ...row("Model", (commands) => commands.model, false),
      ...row("Effort", (commands) => commands.effort, false),
      ...row("Mode", (commands) => commands.mode, false),
      ...row("Prompt", (commands) => commands.prompt, false),
      ...row("Version", (commands) => commands.version, false),
      ...row("Sign in", (commands) => commands.signIn, false),
      ...row("Sign in (browser)", (commands) => commands.signInBrowser, false),
      ...row("Status", (commands) => commands.status, false),
      ...row("Hooks file", (commands) => commands.hooksFile, false),
      ...row("Env", (commands) => commands.env, false),
    ];
  }

  /** A command's text in pieces, its placeholders marked. */
  function pieces(command: string): { text: string; placeholder: boolean }[] {
    return command
      .split(/(\{[a-z]+\})/)
      .filter((text) => text !== "")
      .map((text) => ({ text, placeholder: /^\{[a-z]+\}$/.test(text) }));
  }

  /** The file opens on the first line a change moves past its heading. */
  function toFirstChange(node: HTMLElement) {
    const first = [...node.querySelectorAll<HTMLElement>("[data-kind='del'], [data-kind='add']")].find(
      (line) => line.dataset.line !== "1",
    );
    if (first !== undefined) node.scrollTop = Math.max(0, first.offsetTop - node.offsetTop - 40);
  }

  /** A colour of a theme being saved, the default palette's where it sets none. */
  function tone(shown: CustomTheme, appearance: "light" | "dark", token: string): string {
    return shown[appearance][token] ?? DEFAULTS[appearance][token];
  }
</script>

{#if ask !== null}
  {#key identity}
    <div class="over" bind:this={over} data-card {@attach windowDialog(decline, { floats: true })} {@attach fromAction(coversBrowser)} {@attach fromAction(aboveFoot)} {@attach escapeGivesBack}>
      <AskCard
        class="floating"
        role="alertdialog"
        aria-labelledby="settings-ask-what"
        aria-describedby={ask.reason === null ? undefined : "settings-ask-fact"}
        whatId="settings-ask-what"
        factId="settings-ask-fact"
        meansId="settings-ask-means"
        fact={ask.reason === null ? undefined : reason}
        thing={ask.harness === null ? thing : undefined}
        data-testid="settings-ask"
      >
        {#snippet what()}<b><Plain text={ask.caller} /></b>
          {ask.harness === null
            ? "wants to change settings"
            : ask.harness.checked.previous === null
              ? "wants to add a harness"
              : "wants to change a harness"}{#if destination} on <Plain text={destination} />{/if}{/snippet}
        {#if ask.harness !== null}
          {const shown = $derived(ask.harness)}
          {const changed = $derived(Math.max(
            shown.lines.filter((line) => line.kind === "add").length,
            shown.lines.filter((line) => line.kind === "del").length,
          ))}
          <div class="harness" data-testid="settings-ask-harness">
            <div class="head">
              <b><Plain text={shown.checked.product} /></b>
              <span class="bin">{shown.checked.binary}</span>
              <span class="path" data-testid="settings-ask-harness-file">{shorten(shown.checked.path)}</span>
            </div>
            <dl class="runs" data-testid="settings-ask-harness-runs">
              {#each runsOf(shown) as run (run.label)}
                <dt>{run.label}</dt>
                <dd>
                  {#if run.was !== null}
                    <code class="was" data-testid="settings-ask-harness-was"
                      ><span class="p" aria-hidden="true">−</span><span class="sr">was </span>{#each pieces(run.was) as piece, at (at)}<span
                          class={{ ph: piece.placeholder }}>{piece.text}</span
                        >{/each}</code
                    >
                  {/if}
                  <code class="now"
                    ><span class="p" aria-hidden="true">{run.was === null ? "$" : "+"}</span>{#if run.was !== null}<span
                        class="sr">now </span
                      >{/if}{#each pieces(run.now) as piece, at (at)}<span class={{ ph: piece.placeholder }}>{piece.text}</span
                      >{/each}</code
                  >
                </dd>
              {/each}
            </dl>
            <p class="label">
              The whole file{shown.checked.previous === null
                ? ""
                : `, ${changed} ${changed === 1 ? "line" : "lines"} changed`}
            </p>
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <pre
              class="file"
              tabindex="0"
              role="region"
              aria-label="The whole file"
              data-testid="settings-ask-harness-text"
              {@attach fromAction(toFirstChange)}>{#each shown.lines as line, at (at)}<span
                  class="line"
                  data-kind={line.kind}
                  data-line={line.new ?? line.old}
                  >{#if shown.checked.previous !== null}<span class="mark" aria-hidden="true"
                      >{line.kind === "add" ? "+" : line.kind === "del" ? "−" : " "}</span
                    >{#if line.kind !== "ctx"}<span class="sr">{line.kind === "add" ? "added " : "removed "}</span
                      >{/if}{/if}{line.text}</span
                >{/each}</pre>
            <p class="off" data-testid="settings-ask-harness-off">
              {#if shown.checked.previous === null}
                It is written switched off. You turn it on in Settings, under Setup, and Chord offers it at once.
              {:else if shown.checked.previous.on}
                <Plain text={shown.checked.product} /> is on. A changed file goes off. A running session keeps the version it started with. With no session using it, the harness is off until you turn it on again in Settings, under Setup.
              {:else}
                It stays off. You turn it on in Settings, under Setup.
              {/if}
            </p>
          </div>
        {/if}
        {#if ask.css !== null && ask.css.trim() !== ""}
          <pre class="css" data-testid="settings-ask-css">{ask.css}</pre>
        {/if}
        {#if ask.theme !== null}
          {const shown = $derived(ask.theme)}
          <div class="previews" data-testid="settings-ask-theme">
            {#each ["light", "dark"] as const as appearance (appearance)}
              <div
                class="preview"
                data-appearance={appearance}
                style:background={ask.ground?.[appearance] ?? tone(shown, appearance, "bg")}
                style:border-radius={shown.shape.radius ?? "var(--radius)"}
              >
                <div
                  class="card"
                  style:background={tone(shown, appearance, "surface")}
                  style:border-color={tone(shown, appearance, "rule")}
                  style:border-radius={shown.shape["radius-sm"] ?? "var(--radius-sm)"}
                >
                  <span class="bar" style:background={tone(shown, appearance, "accent")}></span>
                  <span class="ink" style:color={tone(shown, appearance, "ink")}
                    >{appearance === "light" ? "Light" : "Dark"}</span
                  >
                  <span class="ink-2" style:color={tone(shown, appearance, "ink-2")}>Aa</span>
                  <span class="add" style:color={tone(shown, appearance, "add")}>+2</span>
                  <span class="del" style:color={tone(shown, appearance, "del")}>−1</span>
                </div>
              </div>
            {/each}
          </div>
        {/if}
        {#snippet actions()}
          <AskChoices {choices} {armed} bind:pointed bind:note describedby="settings-ask-means" />
        {/snippet}
        {#snippet means()}{#if note !== null}<Plain text={note.text} />{:else if pointed === "decline"}{ask.harness === null ? "Changes nothing" : "Writes nothing"}, and
            <Plain text={ask.caller} /> is told you did not allow it.{:else if ask.harness === null}Makes the change
            now. It can be undone for {UNDO_FOR / 1000} seconds after.{:else if ask.harness.checked.previous === null}Writes
            the file, switched off. It can be taken back for {UNDO_FOR / 1000} seconds after.{:else}Writes the
            changed file. It can be put back as it was for {UNDO_FOR / 1000} seconds after.{/if}{#if destination} Undo is available on <Plain text={destination} />.{/if}{/snippet}
      </AskCard>
    </div>
  {/key}
{/if}

{#snippet reason()}<span data-testid="settings-ask-reason">{ask?.reason}</span>{/snippet}

{#snippet thing()}
  <ul class="changes">
    {#each ask?.changes ?? [] as change (change.field)}
      <li data-testid="settings-ask-change" data-field={change.field}>
        <span class="name">{change.label}</span>
        <span class="from">{change.from}</span>
        <span class="arrow" aria-hidden="true">→</span>
        <span class="sr">to</span>
        <span class="to"><Plain text={change.to} /></span>
      </li>
    {/each}
  </ul>
{/snippet}

<!-- The asks and the undo share a place: an ask there hides the undo until
     it is answered. -->
{#if undo !== null && settingsAsk.asking === null && !floating}
  <div class="over undo-over" data-card {@attach fromAction(coversBrowser)} {@attach fromAction(aboveFoot)}>
    <div class="undo" role="status" data-testid="settings-undo">
      <span class="said">
        <Plain text={undo.caller} />
        {#if undo.did !== undefined}<Plain text={undo.did} />{:else}changed {undo.changes.length === 1
            ? undo.changes[0].label.toLowerCase()
            : "the settings"}{/if}
      </span>
      <button type="button" class="go" onclick={undoChange} data-testid="settings-undo-button">Undo</button>
      <button
        type="button"
        class="close"
        onclick={dismissUndo}
        aria-label="Keep the change"
        data-testid="settings-undo-close">×</button
      >
    </div>
  </div>
{/if}

<style>
  /* Over the window and a peeked sessions pane, standing above the
     composer and dock of the conversation on screen, the same place a
     session's own ask floats. The left, bottom and height here are where
     it starts. */
  .over {
    position: fixed;
    bottom: 28px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 7;
    width: min(460px, calc(100vw - 48px));
    max-height: calc(100vh - 56px);
    display: flex;
    flex-direction: column;
  }

  .over > :global(.ask-card.floating) {
    min-height: 0;
    overflow: auto;
    box-shadow:
      inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, var(--rule)),
      0 22px 50px -24px rgb(0 0 0 / 0.55);
  }

  /* Where the cards let a background through, the ask and the undo are
     laid over the card's paint so they still cover what is under them. */
  :global(:root[data-cards]) .over > :global(.ask-card.floating) {
    background: var(--paint-surface);
  }

  :global(:root[data-cards]) .undo {
    background: linear-gradient(var(--surface-2), var(--surface-2)), var(--paint-surface);
  }

  .changes {
    margin: 0;
    padding: 0;
    list-style: none;
    white-space: normal;
  }

  .changes li {
    display: flex;
    gap: 6px;
    align-items: baseline;
    flex-wrap: wrap;
  }

  .name {
    min-width: 54px;
    color: var(--ink-2);
  }

  .from {
    color: var(--ink-2);
  }

  .arrow {
    color: var(--ink-3);
  }

  .to {
    color: var(--ink);
  }

  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }

  /* The sheet as it would be written, to be read before it is allowed. */
  .css {
    flex: none;
    margin: 0 0 0 var(--indent);
    max-height: 220px;
    overflow: auto;
    padding: 7px 10px;
    border-radius: var(--radius);
    background: var(--surface-2);
    font-family: var(--mono);
    font-size: var(--ask-fine, 12px);
    line-height: 1.45;
    color: var(--ink);
    white-space: pre;
  }

  /* A harness manifest: the commands it runs first and largest, then the
     whole file as it will be written, a change's lines marked where they
     stand. */
  .harness {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-left: var(--indent);
    min-width: 0;
  }

  .head {
    display: flex;
    align-items: baseline;
    gap: 6px;
    flex-wrap: wrap;
    color: var(--ink);
  }

  .head b {
    font-weight: 600;
  }

  .bin,
  .path {
    font-family: var(--mono);
    font-size: 0.92em;
  }

  .bin {
    color: var(--ink-3);
  }

  .path {
    margin-left: auto;
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }

  .runs {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 6px 10px;
    align-items: baseline;
    margin: 0;
    padding: 9px 11px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--accent) 9%, var(--surface-2));
    box-shadow: inset 2px 0 0 var(--accent);
  }

  .runs dt {
    color: var(--ink-2);
    font-size: 0.95em;
  }

  .runs dd {
    margin: 0;
    min-width: 0;
  }

  .runs code {
    display: block;
    font-family: var(--mono);
    font-size: 14px;
    font-weight: 500;
    line-height: 1.35;
    color: var(--ink);
    overflow-wrap: anywhere;
  }

  .runs .p {
    margin-right: 0.5ch;
    color: var(--ink-3);
    font-weight: 400;
  }

  .runs .was {
    color: var(--ink-2);
    text-decoration: line-through;
    text-decoration-color: color-mix(in srgb, var(--del) 70%, transparent);
  }

  .runs .was .p {
    color: var(--del);
  }

  .runs .was + .now .p {
    color: var(--add);
  }

  .ph {
    color: var(--accent);
  }

  .label {
    margin: 2px 0 -3px;
    color: var(--ink-2);
    font-size: 0.95em;
  }

  .file {
    flex: none;
    margin: 0;
    max-height: 168px;
    overflow: auto;
    padding: 7px 10px;
    border-radius: var(--radius);
    background: var(--surface-2);
    font-family: var(--mono);
    font-size: var(--ask-fine, 12px);
    line-height: 1.45;
    color: var(--ink);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .file .line {
    display: block;
    min-height: 1lh;
  }

  .file .line[data-kind="del"] {
    background: color-mix(in srgb, var(--del) 13%, transparent);
  }

  .file .line[data-kind="add"] {
    background: color-mix(in srgb, var(--add) 13%, transparent);
  }

  .off {
    margin: 0;
    color: var(--ink-2);
  }

  :global(:root[data-look="terminal"]) .runs {
    border-radius: 0;
  }

  /* The theme as it would paint, one small card on its ground for each
     appearance, the ground carrying the background it keeps. */
  .previews {
    flex: none;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin-left: var(--indent);
  }

  .preview {
    padding: 8px;
    border: 1px solid var(--rule);
  }

  .card {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border: 1px solid;
    font-size: 12px;
  }

  .bar {
    width: 3px;
    height: 14px;
    border-radius: 1px;
  }

  .ink {
    font-weight: 600;
  }

  /* Where the question was, clear of the composer, for as long as the
     change can be undone. */
  .undo-over {
    width: auto;
    max-width: calc(100vw - 48px);
  }

  .undo {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px 6px 14px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--surface-2);
    box-shadow:
      inset 0 0 0 1px var(--rule-strong),
      0 22px 50px -24px rgb(0 0 0 / 0.55);
    font-family: var(--chrome);
    font-size: 12.5px;
    color: var(--ink);
  }

  .said {
    overflow-wrap: anywhere;
  }

  .undo button {
    border: 0;
    background: none;
    font: inherit;
    cursor: pointer;
  }

  .go {
    height: 26px;
    padding: 0 11px;
    border-radius: var(--radius);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--ink);
    font-weight: 500;
  }

  .go:hover {
    background: var(--paint-surface);
  }

  .close {
    padding: 0 4px;
    color: var(--ink-3);
    font-size: 15px;
    line-height: 1;
  }

  .close:hover {
    color: var(--ink);
  }
</style>
