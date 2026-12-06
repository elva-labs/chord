<script lang="ts">
  /**
   * The Storage group in Settings -> Chord account: one meter bar for
   * Sessions (conversations and work snapshots together), a calm warning
   * strip when the limit is reached, and a "When space runs out" fold with
   * retention selection and "Free space now".
   */
  import { onMount } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import InfoTip from "./InfoTip.svelte";
  import {
    DEFAULT_STORAGE_LIMIT_BYTES,
    EVICT_AGES,
    RETENTION_OPTIONS,
    accountStorage,
    barWidths,
    currentStorage,
    evictOlderThan,
    evictedBeforeLabel,
    evictedThisWeek,
    formatBytes,
    freePreview,
    isStorageFull,
    loadStorage,
    retentionSummary,
    setRetention,
    type EvictAgeDays,
  } from "$lib/accountStorage.svelte";

  let { now }: { now: number } = $props();

  let foldOpen = $state(false);
  let freeOpen = $state(false);
  let ageDays = $state<EvictAgeDays>(30);

  let storage = $derived(currentStorage());
  let usedBytes = $derived(storage?.usedBytes ?? 0);
  let limitBytes = $derived(
    storage !== null && storage.limitBytes > 0 ? storage.limitBytes : DEFAULT_STORAGE_LIMIT_BYTES,
  );
  let retentionDays = $derived(storage?.retentionDays ?? null);
  let retentionValue = $derived(retentionDays === null ? "" : String(retentionDays));
  let full = $derived(storage !== null && isStorageFull(storage));
  let recentEvicted = $derived(storage === null ? [] : evictedThisWeek(storage, now));
  let evictedBefore = $derived(evictedBeforeLabel(recentEvicted));
  let preview = $derived(storage === null ? { count: 0, bytes: 0, cutoffSec: 0 } : freePreview(storage, ageDays, now));
  let widths = $derived(barWidths(usedBytes, limitBytes, freeOpen ? preview.bytes : 0));
  let showFullStrip = $derived(full || recentEvicted.length > 0);
  let selectedAgeShort = $derived(EVICT_AGES.find((a) => a.days === ageDays)?.short ?? "a month");

  onMount(() => {
    void loadStorage(false);
  });

  function openFreeSpace() {
    freeOpen = true;
    void loadStorage(true);
  }

  function onRetentionChange(event: Event) {
    const raw = (event.currentTarget as HTMLSelectElement).value;
    const days = raw === "" ? null : Number(raw);
    void setRetention(days);
  }

  async function confirmEvict() {
    const ok = await evictOlderThan(preview.cutoffSec);
    if (ok) freeOpen = false;
  }
</script>

<div class="s-grp" data-testid="chord-account-storage">
  <div class="s-head">
    <h3 class="s-title">Storage</h3>
  </div>
  <div class="s-card">
    <div class="meter" class:full data-testid="storage-meter" data-full={full ? "true" : null}>
      <div class="top">
        <b>Sessions</b><InfoTip
          text="Cloud copies of conversations and work. Notes and the session list do not count toward the limit and always stay."
          label="About Sessions storage"
          testid="storage-sessions-info"
        />
        <span class="v" data-testid="storage-usage">
          {#if storage === null}
            Reading storage…
          {:else}
            {formatBytes(usedBytes)} of {formatBytes(limitBytes)}
          {/if}
        </span>
      </div>
      <div class="bar" role="progressbar" aria-label="Sessions storage used" aria-valuenow={usedBytes} aria-valuemin={0} aria-valuemax={limitBytes}>
        <i class="used" style="width: {widths.keptPct}%" data-testid="storage-bar-used"></i>{#if freeOpen && widths.leavingPct > 0}<i
            class="leaving"
            style="width: {widths.leavingPct}%"
            role="img"
            aria-label="Would leave: {formatBytes(preview.bytes)}"
            title="Would leave: {formatBytes(preview.bytes)}"
            data-testid="storage-bar-leaving"
          ></i>{/if}
      </div>
      <div class="under">
        <span>Conversations and work in progress</span>
        {#if freeOpen && widths.leavingPct > 0}
          <span class="leaving-legend" data-testid="storage-leaving-legend">
            <i class="swatch" aria-hidden="true"></i>Would leave: {formatBytes(preview.bytes)}
          </span>
        {/if}
      </div>
    </div>

    {#if showFullStrip}
      <div class="say warm" data-testid="storage-full-strip">
        <svg class="ic" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
          <circle cx="8" cy="8" r="6.2" />
          <path d="M8 4.6V8l2.2 1.4" stroke-linecap="round" />
        </svg>
        <span>
          <b>Full.</b>
          {#if recentEvicted.length > 0}
            {recentEvicted.length} old cloud {recentEvicted.length === 1 ? "copy" : "copies"} left this week.<InfoTip
              text={evictedBefore !== null
                ? `New copies push out the oldest. These ${recentEvicted.length} ${recentEvicted.length === 1 ? "copy was" : "copies were"} last used before ${evictedBefore}. Their notes and local copies stay.`
                : "New copies push out the oldest. Their notes and local copies stay."}
              label="About removed cloud copies"
              size={13}
              testid="storage-full-info"
            />
          {:else}
            Oldest cloud copies leave first as new ones arrive.<InfoTip
              text="When space runs out, the conversations and work least recently worked in leave the cloud first. Their notes and local copies stay."
              label="About full storage"
              size={13}
              testid="storage-full-info"
            />
          {/if}
        </span>
      </div>
    {/if}

    <button
      type="button"
      class="s-row s-fold"
      aria-expanded={foldOpen}
      onclick={() => {
        foldOpen = !foldOpen;
        if (!foldOpen) freeOpen = false;
      }}
      data-testid="storage-fold"
    >
      <span class="s-name">
        <span class="s-chev" class:rot={foldOpen} aria-hidden="true"><Icon name="chev" size={12} /></span>
        <span>When space runs out</span>
      </span>
      <span class="s-ctl">
        {#if !foldOpen}
          <span class="s-value" data-testid="storage-retention-summary">{retentionSummary(retentionDays)}</span>
        {/if}
      </span>
    </button>

    {#if foldOpen}
      {#if !freeOpen && !showFullStrip}
        <div class="say" data-testid="storage-say">
          <span>
            Oldest cloud copies leave first.<InfoTip
              text="When space runs out, the conversations and work of the sessions least recently worked in leave the cloud first. Their notes stay, and nothing on this machine is touched."
              label="About how space is freed"
              size={13}
              testid="storage-say-info"
            />
          </span>
        </div>
      {/if}

      <div class="s-row" data-testid="storage-retention-row">
        <span class="s-name">
          <span class="label-with-tip" id="storage-retention-label"
            >Keep cloud copies<InfoTip
              text="Covers conversations and work. Older copies leave on their own."
              label="About keeping cloud copies"
              size={13}
              testid="storage-retention-info"
            /></span
          >
        </span>
        <div class="s-ctl">
          <select
            class="s-sel"
            aria-labelledby="storage-retention-label"
            value={retentionValue}
            disabled={storage === null || accountStorage.busy}
            onchange={onRetentionChange}
            data-testid="storage-retention-select"
          >
            {#each RETENTION_OPTIONS as option (option.value)}
              <option value={option.value}>{option.label}</option>
            {/each}
          </select>
        </div>
      </div>

      <div class="s-row" data-testid="storage-free-row">
        <span class="s-name">
          <span class="label-with-tip"
            >Free space now<InfoTip
              text="Remove older conversations and work from the cloud. Notes and local copies stay."
              label="About freeing space now"
              size={13}
              testid="storage-free-info"
            /></span
          >
        </span>
        <div class="s-ctl">
          {#if !freeOpen}
            <button
              type="button"
              class="s-btn"
              disabled={storage === null || accountStorage.busy}
              onclick={openFreeSpace}
              data-testid="storage-free-open">Free space</button
            >
          {/if}
        </div>
      </div>

      {#if freeOpen}
        <div class="s-inset" data-testid="storage-free-inset">
          <div class="s-seg" role="group" aria-label="Age of copies to remove">
            {#each EVICT_AGES as age (age.days)}
              <button
                type="button"
                class:on={ageDays === age.days}
                onclick={() => (ageDays = age.days)}
                disabled={accountStorage.busy}
                data-testid="storage-age-{age.days}">{age.label}</button
              >
            {/each}
          </div>
          <p class="free-copy" data-testid="storage-free-summary">
            {#if preview.count > 0}
              Remove {preview.count} cloud {preview.count === 1 ? "copy" : "copies"}. Notes and local copies stay.<InfoTip
                text="Frees about {formatBytes(preview.bytes)} of conversations and work."
                label="About space freed"
                size={13}
                testid="storage-free-preview-info"
              />
            {:else}
              No cloud copies are older than {selectedAgeShort}.
            {/if}
          </p>
          <div class="s-line">
            <button
              type="button"
              class="s-btn pri"
              disabled={accountStorage.busy || preview.count === 0}
              onclick={() => void confirmEvict()}
              data-testid="storage-free-confirm">Take out {formatBytes(preview.bytes)}</button
            >
            <button
              type="button"
              class="s-btn"
              disabled={accountStorage.busy}
              onclick={() => (freeOpen = false)}
              data-testid="storage-free-cancel">Cancel</button
            >
          </div>
        </div>
      {/if}
    {/if}
  </div>
  {#if accountStorage.error !== null}
    <p class="s-after bad" role="alert" data-testid="storage-error">{accountStorage.error}</p>
  {/if}
</div>

<style>
  .meter {
    padding: 12px 14px 14px;
  }

  .meter .top {
    display: flex;
    align-items: baseline;
    gap: 6px;
    margin-bottom: 8px;
    font-size: var(--s-row-label);
  }

  .meter .top b {
    font-weight: 600;
  }

  .meter .top .v {
    margin-left: auto;
    font-size: 12.5px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .bar {
    height: 6px;
    border-radius: 3px;
    background: var(--surface-2);
    overflow: hidden;
    display: flex;
  }

  .bar i {
    display: block;
    height: 100%;
    background: var(--accent);
  }

  .bar i.leaving {
    background: repeating-linear-gradient(
      135deg,
      var(--dormant) 0 3px,
      color-mix(in srgb, var(--dormant) 45%, transparent) 3px 6px
    );
  }

  .meter.full .bar i.used {
    background: var(--dormant);
  }

  .meter .under {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-top: 7px;
    font-size: 12px;
    color: var(--ink-3);
    line-height: 1.4;
  }

  .leaving-legend {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--dormant);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .leaving-legend .swatch {
    display: inline-block;
    width: 14px;
    height: 6px;
    border-radius: 3px;
    background: repeating-linear-gradient(
      135deg,
      var(--dormant) 0 3px,
      color-mix(in srgb, var(--dormant) 45%, transparent) 3px 6px
    );
  }

  .say {
    padding: 10px 14px;
    border-top: 1px solid var(--divider, var(--rule));
    font-size: 12.5px;
    color: var(--ink-2);
    line-height: 1.5;
    display: flex;
    align-items: flex-start;
    gap: 9px;
  }

  .say b {
    color: var(--ink);
    font-weight: 600;
  }

  .say.warm {
    background: color-mix(in srgb, var(--dormant) 8%, var(--surface));
  }

  .say .ic {
    flex: none;
    margin-top: 3px;
    color: var(--ink-3);
  }

  .say.warm .ic {
    color: var(--dormant);
  }

  .say :global(button),
  .label-with-tip :global(button),
  .free-copy :global(button) {
    margin-left: 6px;
    vertical-align: middle;
  }

  .label-with-tip {
    display: inline-flex;
    align-items: center;
  }

  .free-copy {
    margin-top: 12px;
  }
</style>
