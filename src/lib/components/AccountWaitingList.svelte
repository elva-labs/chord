<script lang="ts">
  import {
    KIND_NAMES,
    answerWords,
    answeredWords,
    rowLine,
    rowName,
    shown,
  } from "$lib/accountChanges";
  import { answerChange, chordAccount, waitingRows } from "$lib/chordAccount.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * Waiting for your yes: the changes from other machines that change
   * what agents do, one row each with its name, its kind, and what
   * happened where and when. Look opens a row in place to the change
   * itself, with the two answers under it. A row answered stays, saying
   * what was kept, until the settings close. There is no answer for all of
   * them at once.
   */

  let { now }: { now: number } = $props();

  let rows = $derived(waitingRows(chordAccount.overview.waiting, chordAccount.answered));
  let open = $state<string | null>(null);
  let left = $derived(rows.filter((row) => row.answered === null).length);
</script>

{#if rows.length > 0}
  <div class="s-grp" data-testid="account-waiting">
    <div class="s-head">
      <h3 class="s-title">Waiting for your yes</h3>
      <span class="s-hint">From your other machines</span>
    </div>
    <div class="s-card">
      {#each rows as row (row.key)}
        {@const item = row.item}
        {#if row.answered !== null}
          {@const told = answeredWords(item, row.answered.used)}
          <div class="s-row done" data-testid="waiting-answered" data-key={row.key} data-used={row.answered.used}>
            <span class="s-name">
              <span class="line"
                ><span class="mk" class:used={row.answered.used}
                  >{#if row.answered.used}<AccountGlyph name="check" size={13} />{:else}<span class="dash"
                    ></span>{/if}</span
                >{told.line}</span
              >
              {#if told.sub !== null}<small>{told.sub}</small>{/if}
            </span>
          </div>
        {:else}
          {@const opened = open === row.key}
          <div class="wrap" class:opened data-testid="waiting-row" data-key={row.key} data-kind={item.kind}>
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
                  <button class="s-quiet accent" onclick={() => (open = null)} data-testid="waiting-close"
                    >Close</button
                  >
                {:else}
                  <button class="s-btn" onclick={() => (open = row.key)} data-testid="waiting-look">Look</button>
                {/if}
              </div>
            </div>
            {#if opened}
              {@const change = shown(item)}
              {@const answers = answerWords(item)}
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
                    onclick={() => void answerChange(item, true)}
                    data-testid="waiting-use">{answers.use}</button
                  >
                  <button
                    class="s-btn"
                    disabled={chordAccount.answering !== null}
                    onclick={() => void answerChange(item, false)}
                    data-testid="waiting-keep">{answers.keep}</button
                  >
                  {#if change.note !== null}<span class="note" data-testid="waiting-note">{change.note}</span>{/if}
                </div>
              </div>
            {/if}
          </div>
        {/if}
      {/each}
    </div>
    <p class="s-after" data-testid="waiting-after">
      {#if left === 0}
        All answered. This list goes away when you close Settings.
      {:else}
        Until you say yes, this machine keeps what it had. Themes, key chords and preferences follow without asking.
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
    background: color-mix(in srgb, var(--accent-soft) 55%, transparent);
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
    background: var(--bg);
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
