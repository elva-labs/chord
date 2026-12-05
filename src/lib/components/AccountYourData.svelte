<script lang="ts">
  import { chordAccount } from "$lib/chordAccount.svelte";
  import {
    cancelExport,
    exportData,
    fileManager,
    leaving,
    openDelete,
    progressWords,
    showExport,
    sizeWords,
  } from "$lib/accountLeaving.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * The last group of the Chord account page: exporting what the account
   * holds, which follows its progress in its row and says where the file
   * went, and deleting the account, which opens its dialog. Exporting
   * needs the account's keys on this machine, so its row shows only where
   * they are held.
   */

  let overview = $derived(chordAccount.overview);
  let exporting = $derived(leaving.export);
  let canExport = $derived(overview.keys === "held");
  let exportLine = $derived(
    exporting.state === "running"
      ? progressWords(exporting.progress)
      : exporting.state === "done"
        ? `Saved to Downloads as ${exporting.exported.name}, ${sizeWords(exporting.exported.bytes)}`
        : "Everything stored on your account, as files you can read.",
  );
</script>

<div class="s-grp" data-testid="account-your-data">
  <div class="s-head">
    <h3 class="s-title">Your data</h3>
  </div>
  <div class="s-card">
    {#if canExport}
      <div class="s-row" data-testid="account-export" data-state={exporting.state}>
        <span class="who">
          {#if exporting.state === "done"}
            <span class="ok"><AccountGlyph name="check" size={14} /></span>
          {/if}
          <span class="s-name"
            ><span>Export my data</span><small data-testid="account-export-line">{exportLine}</small
            ></span
          >
        </span>
        <div class="s-ctl">
          {#if exporting.state === "running"}
            <span class="spin" aria-hidden="true"><AccountGlyph name="turning" size={14} /></span>
            <button class="s-btn" onclick={() => void cancelExport()} data-testid="account-export-cancel"
              >Cancel</button
            >
          {:else if exporting.state === "done"}
            <button class="s-btn" onclick={showExport} data-testid="account-export-show"
              >Show in {fileManager()}</button
            >
          {:else}
            <button class="s-btn" onclick={() => void exportData()} data-testid="account-export-start"
              >{exporting.state === "failed" ? "Try again" : "Export"}</button
            >
          {/if}
        </div>
      </div>
    {/if}
    <div class="s-row" data-testid="account-delete">
      <span class="s-name"
        ><span>Delete account</span><small
          >Removes the account and everything stored on it. Nothing on your machines is touched.</small
        ></span
      >
      <div class="s-ctl">
        <button
          class="s-btn danger"
          onclick={openDelete}
          disabled={leaving.deleteOpen || exporting.state === "running"}
          data-testid="account-delete-open">Delete account</button
        >
      </div>
    </div>
  </div>
  {#if exporting.state === "failed"}
    <p class="s-after bad" role="alert" data-testid="account-export-error">{exporting.text}</p>
  {/if}
</div>

<style>
  .who {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .ok {
    display: inline-flex;
    flex: none;
    color: var(--add);
  }

  .spin {
    display: inline-flex;
    color: var(--accent);
  }

  .s-btn.danger,
  .s-btn.danger:hover:not(:disabled) {
    border-color: transparent;
    background: var(--del);
    color: var(--on-accent, var(--surface));
  }
</style>
