<script lang="ts">
  import {
    KIND_NAMES,
    answerWords,
    answeredWords,
    keptAnsweredWords,
    keptLine,
    keptName,
    rowLine,
    rowName,
    shown,
  } from "$lib/accountChanges";
  import { tick } from "svelte";
  import {
    answerChange,
    answerKept,
    chordAccount,
    keptRows,
    reopenChange,
    waitingRows,
    type AnsweredChange,
  } from "$lib/chordAccount.svelte";
  import type { AccountKeptCopy, AccountWaiting } from "$lib/core";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * Waiting for your yes: the changes from other machines that change
   * what agents do, one row each with its name, its kind, and what
   * happened where and when. Look opens a row in place to the change
   * itself, with the two answers under it. A row answered stays, saying
   * what was kept, with Undo, until the settings close. There is no answer
   * for all of them at once. The keyboard follows: Look hands it to Close
   * and Close back to Look, and an answer hands it to the next row that
   * waits. A failed answer is said on its row.
   *
   * Under them come the things this machine keeps whose records are gone
   * from the account without a removal it trusts, each with Remove here
   * too and Write it back. An answered one stays, saying what was done,
   * until the settings close.
   */

  let { now }: { now: number } = $props();

  let rows = $derived(waitingRows(chordAccount.overview.waiting, chordAccount.answered));
  let open = $state<string | null>(null);
  let removing = $state<string | null>(null);
  let kept = $derived(keptRows(chordAccount.overview.kept, chordAccount.keptAnswered));
  let left = $derived(
    rows.filter((row) => row.answered === null).length + kept.filter((row) => row.answered === null).length,
  );
  let keptLeft = $derived(kept.some((row) => row.answered === null));
  let changesLeft = $derived(rows.some((row) => row.answered === null));
  let list = $state<HTMLElement | null>(null);

  async function focusIn(key: string, testid: string) {
    await tick();
    list?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"] [data-testid="${testid}"]`)?.focus();
  }

  function look(key: string) {
    open = key;
    void focusIn(key, "waiting-close");
  }

  function shut(key: string) {
    open = null;
    void focusIn(key, "waiting-look");
  }

  async function answer(key: string, item: AccountWaiting, used: boolean) {
    const at = rows.findIndex((row) => row.key === key);
    if (!(await answerChange(item, used))) return;
    open = null;
    const next = rows.slice(at + 1).find((row) => row.answered === null) ?? rows.find((row) => row.answered === null);
    if (next !== undefined) void focusIn(next.key, "waiting-look");
    else void focusIn(key, "waiting-undo");
  }

  async function answerKeptRow(key: string, item: AccountKeptCopy, remove: boolean) {
    const at = kept.findIndex((row) => row.key === key);
    if (!(await answerKept(item, remove))) return;
    removing = null;
    const next = kept.slice(at + 1).find((row) => row.answered === null) ?? kept.find((row) => row.answered === null);
    if (next !== undefined) void focusIn(next.key, "kept-write-back");
  }

  async function undo(key: string, done: AnsweredChange) {
    if (await reopenChange(done)) void focusIn(key, "waiting-look");
  }

  function errorOn(key: string): string | null {
    return chordAccount.rowError?.key === key ? chordAccount.rowError.text : null;
  }
</script>

{#if rows.length > 0 || kept.length > 0}
  <div class="s-grp" data-testid="account-waiting">
    <div class="s-head">
      <h3 class="s-title">{keptLeft ? "Waiting for your answer" : "Waiting for your yes"}</h3>
      <span class="s-hint">{keptLeft ? "Changes and copies kept here" : "From your other machines"}</span>
    </div>
    <div class="s-card" bind:this={list}>
      {#each rows as row (row.key)}
        {const item = $derived(row.item)}
        {const error = $derived(errorOn(row.key))}
        {#if row.answered !== null}
          {const done = $derived(row.answered)}
          {const used = $derived(done.used && done.applied)}
          {const told = $derived(answeredWords(item, done.used, done.applied))}
          <div class="wrap" data-key={row.key}>
            <div class="s-row done" data-testid="waiting-answered" data-used={used}>
              <span class="s-name">
                <span class="line"
                  ><span class={["mk", { used }]}
                    >{#if used}<AccountGlyph name="check" size={13} />{:else}<span class="dash"></span>{/if}</span
                  >{told.line}</span
                >
                {#if told.sub !== null}<small>{told.sub}</small>{/if}
              </span>
              {#if done.applied}
                <div class="s-ctl">
                  <button
                    class="s-quiet accent"
                    disabled={chordAccount.answering !== null}
                    onclick={() => void undo(row.key, done)}
                    data-testid="waiting-undo">Undo</button
                  >
                </div>
              {/if}
            </div>
            {#if error !== null}<p class="bad" role="alert" data-testid="waiting-error">{error}</p>{/if}
          </div>
        {:else}
          {const opened = $derived(open === row.key)}
          <div class={["wrap", { opened }]} data-testid="waiting-row" data-key={row.key} data-kind={item.kind}>
            <div class="s-row">
              <span class="s-name">
                <span class="line"
                  ><span class="nm" data-testid="waiting-name">{rowName(item)}</span><span class="kind"
                    >{KIND_NAMES[item.kind] ?? item.kind}</span
                  ></span
                >
                <small data-testid="waiting-line">{rowLine(item, now)}</small>
              </span>
              <div class="s-ctl">
                {#if opened}
                  <button class="s-quiet accent" onclick={() => shut(row.key)} data-testid="waiting-close"
                    >Close</button
                  >
                {:else}
                  <button class="s-btn" onclick={() => look(row.key)} data-testid="waiting-look">Look</button>
                {/if}
              </div>
            </div>
            {#if opened}
              {const change = $derived(shown(item))}
              {const answers = $derived(answerWords(item))}
              <div class="change" data-testid="waiting-change">
                {#if change.lines.length > 0}
                  <div class="diff" data-testid="waiting-diff">
                    {#each change.lines as line, at (at)}
                      {#if line.kind === "gap"}
                        <div class="ln gap" aria-label="Lines left out">⋯</div>
                      {:else}
                        <div class="ln {line.kind}" data-testid="waiting-line-{line.kind}">
                          <span class="sg">{line.kind === "add" ? "+" : line.kind === "del" ? "−" : ""}</span><span
                            class="tx">{line.text === "" ? " " : line.text}</span
                          >
                        </div>
                      {/if}
                    {/each}
                  </div>
                {/if}
                {#if change.facts.length > 0}
                  <div class="facts" data-testid="waiting-facts">
                    {#each change.facts as fact (fact.label)}
                      <span class="lab">{fact.label}</span>
                      <span class="val">
                        {#if fact.here !== null && fact.incoming !== null && fact.here !== fact.incoming}
                          <span class="was">{fact.here}</span><span class="to">to</span>
                        {/if}<span class="now">{fact.incoming ?? fact.here}</span>
                      </span>
                    {/each}
                  </div>
                {/if}
                {#if change.plugins.length > 0}
                  <div class="facts" data-testid="waiting-plugins">
                    {#each change.plugins as plugin (plugin.id)}
                      <span class="lab">Turned on</span>
                      <span class="val"
                        ><code>{plugin.id}</code>{#if plugin.location !== null}<span class="from"
                            >from {plugin.location}</span
                          >{/if}</span
                      >
                    {/each}
                  </div>
                {/if}
                <div class="s-line answers">
                  <button
                    class="s-btn pri"
                    disabled={chordAccount.answering !== null}
                    onclick={() => void answer(row.key, item, true)}
                    data-testid="waiting-use">{answers.use}</button
                  >
                  <button
                    class="s-btn"
                    disabled={chordAccount.answering !== null}
                    onclick={() => void answer(row.key, item, false)}
                    data-testid="waiting-keep">{answers.keep}</button
                  >
                  {#if change.note !== null}<span class="note" data-testid="waiting-note">{change.note}</span>{/if}
                </div>
              </div>
            {/if}
            {#if error !== null}<p class="bad" role="alert" data-testid="waiting-error">{error}</p>{/if}
          </div>
        {/if}
      {/each}
      {#each kept as row (row.key)}
        {const item = $derived(row.item)}
        {const error = $derived(errorOn(row.key))}
        {#if row.answered !== null}
          {const removed = $derived(row.answered.removed)}
          <div class="wrap" data-key={row.key}>
            <div class="s-row done" data-testid="kept-answered" data-removed={removed}>
              <span class="s-name">
                <span class="line"
                  ><span class={["mk", { used: !removed }]}
                    >{#if removed}<span class="dash"></span>{:else}<AccountGlyph name="check" size={13} />{/if}</span
                  >{keptAnsweredWords(item, removed)}</span
                >
              </span>
            </div>
            {#if error !== null}<p class="bad" role="alert" data-testid="kept-error">{error}</p>{/if}
          </div>
        {:else}
          <div class="wrap" data-testid="kept-row" data-key={row.key} data-kind={item.kind}>
            <div class="s-row">
              <span class="s-name">
                <span class="line"
                  ><span class="nm" data-testid="kept-name">{keptName(item)}</span><span class="kind"
                    >{KIND_NAMES[item.kind] ?? item.kind}</span
                  ></span
                >
                <small data-testid="kept-line">{keptLine(item, now)}</small>
              </span>
              <div class="s-ctl">
                {#if removing === row.key}
                  <span class="note">Remove the only copy left?</span>
                  <button class="s-btn" onclick={() => { removing = null; void focusIn(row.key, "kept-remove"); }} data-testid="kept-cancel">Cancel</button>
                  <button class="s-btn" disabled={chordAccount.answering !== null} onclick={() => void answerKeptRow(row.key, item, true)} data-testid="kept-confirm">Remove here too</button>
                {:else}
                  <button class="s-btn" disabled={chordAccount.answering !== null} onclick={() => { removing = row.key; void focusIn(row.key, "kept-cancel"); }} data-testid="kept-remove">Remove here too</button>
                {/if}
                <button
                  class="s-btn"
                  disabled={chordAccount.answering !== null}
                  onclick={() => void answerKeptRow(row.key, item, false)}
                  data-testid="kept-write-back">Write it back</button
                >
              </div>
            </div>
            {#if error !== null}<p class="bad" role="alert" data-testid="kept-error">{error}</p>{/if}
          </div>
        {/if}
      {/each}
    </div>
    <p class="s-after" data-testid="waiting-after">
      {#if left === 0}
        All answered. This list goes away when you close Settings.
      {:else if changesLeft && keptLeft}
        Changes wait for your yes. Copies gone from your account stay here until you choose.
        Themes, key chords and preferences follow without asking.
      {:else if changesLeft}
        Until you say yes, this machine keeps what it had. Themes, key chords and preferences follow without asking.
      {:else}
        Until you choose, this machine keeps its copy.
      {/if}
    </p>
  </div>
{/if}

<style>
  .wrap {
    display: block;
  }

  :global(.s-card) > * + .wrap,
  :global(.s-card) > .wrap + :global(.s-row) {
    border-top: 1px solid var(--divider, var(--rule));
  }

  .wrap.opened {
    background: color-mix(in srgb, var(--accent-soft) 30%, transparent);
  }

  .bad {
    margin: 0;
    padding: 0 14px 12px;
    font-size: 12px;
    color: var(--del);
  }

  .line {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .nm {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .kind {
    display: inline-flex;
    flex: none;
    align-items: center;
    height: 17px;
    padding: 0 5px;
    border: 1px solid var(--rule-strong, var(--rule));
    border-radius: var(--radius-tag, 4px);
    font-size: 10.5px;
    color: var(--ink-3);
  }

  .done .line {
    gap: 9px;
    color: var(--ink-2);
  }

  .done small {
    padding-left: 22px;
  }

  .mk {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 13px;
    color: var(--ink-3);
  }

  .mk.used {
    color: var(--add);
  }

  .dash {
    width: 8px;
    height: 1.5px;
    border-radius: 1px;
    background: currentColor;
  }

  .change {
    padding: 0 14px 14px;
  }

  .diff {
    padding: 6px 0;
    border: 1px solid var(--rule);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--ink) 3%, transparent);
    font: 12px/1.6 var(--mono);
    overflow-x: auto;
  }

  .ln {
    display: flex;
    padding: 0 12px;
    white-space: pre;
    color: var(--ink-3);
  }

  .ln.add {
    background: color-mix(in srgb, var(--add) 12%, transparent);
    color: var(--ink);
  }

  .ln.del {
    background: color-mix(in srgb, var(--del) 12%, transparent);
    color: var(--ink-2);
  }

  .ln.del .tx {
    text-decoration: line-through;
    text-decoration-color: color-mix(in srgb, var(--del) 60%, transparent);
  }

  .ln.gap {
    color: var(--ink-3);
    opacity: 0.7;
  }

  .sg {
    flex: none;
    width: 14px;
  }

  .ln.add .sg {
    color: var(--add);
  }

  .ln.del .sg {
    color: var(--del);
  }

  .facts {
    display: grid;
    grid-template-columns: 110px minmax(0, 1fr);
    gap: 6px 12px;
    align-items: baseline;
    margin-top: 10px;
    font-size: 12.5px;
  }

  .diff + .facts {
    margin-top: 12px;
  }

  .change > .facts:first-child {
    margin-top: 2px;
  }

  .lab {
    color: var(--ink-3);
  }

  .val {
    min-width: 0;
    color: var(--ink);
    overflow-wrap: anywhere;
  }

  .was {
    color: var(--ink-3);
    text-decoration: line-through;
  }

  .to {
    margin: 0 6px;
    color: var(--ink-3);
  }

  .val code {
    padding: 1px 5px;
    border: 1px solid var(--rule);
    border-radius: var(--radius-tag, 4px);
    font: 11.5px var(--mono);
  }

  .from {
    margin-left: 8px;
    font-size: 12px;
    color: var(--ink-3);
  }

  .answers {
    margin-top: 12px;
  }

  .note {
    margin-left: auto;
    font-size: 12px;
    text-align: right;
    color: var(--ink-3);
  }
</style>
