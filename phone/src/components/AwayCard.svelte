<script lang="ts">
  /**
   * What a machine away says under its project, as the desktop's line
   * under a remote project does: why its sessions are not all here, when
   * it was last seen, Try now, and a cross that puts away the card of a
   * machine asleep or offline.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Away } from "../sessions.svelte";
  import { screen } from "../screen.svelte";

  let { away, onTry, onClose }: { away: Away; onTry: () => void; onClose: () => void } = $props();
</script>

<div class="away" class:quiet={away.quiet} class:light={!screen.dark} class:closable={away.closable} data-testid="away-card" data-device={away.device}>
  {#if away.closable}
    <button class="x" aria-label="Put away" data-testid="away-close" onclick={onClose}><Icon name="x" size={16} /></button>
  {/if}
  <p title={away.seen ?? undefined}>{away.text}</p>
  <div class="foot">
    {#if !away.quiet}<span>{away.seen ?? ""}</span>{/if}
    {#if away.tryNow}
      <button class="btn" data-testid="away-try" onclick={onTry}>Try now</button>
    {/if}
  </div>
</div>

<style>
  .away {
    position: relative;
    margin: 4px 4px 6px;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--surface-2) 75%, transparent);
    color: var(--ink-2);
    font-size: 13.5px;
  }

  .away.light {
    background: color-mix(in srgb, var(--ink) 5%, transparent);
  }

  .away.closable {
    padding-right: 48px;
  }

  p {
    overflow-wrap: anywhere;
    margin: 0;
  }

  .x {
    position: absolute;
    top: 0;
    right: 0;
    width: 48px;
    height: 48px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--ink-3);
  }

  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: 6px;
    color: var(--ground-quiet);
    font-size: 12.5px;
  }

  .closable .foot {
    margin-right: -22px;
  }

  .btn {
    min-height: 48px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    background: none;
    color: var(--ink);
    font: inherit;
    font-size: 14px;
    font-weight: 500;
  }

  .away.quiet {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    background: transparent;
    padding: 0 4px;
    color: var(--ground-quiet);
  }

  .quiet.closable { padding-right: 48px; }
  .quiet .foot { margin: 0; flex-shrink: 0; }
  .quiet .btn {
    position: relative;
    min-height: 30px;
    padding: 0 6px;
    box-shadow: none;
    font-size: 13px;
  }
  .quiet { margin-block: 9px; }
  .quiet .btn::after {
    content: "";
    position: absolute;
    inset: -9px 0;
  }
  .quiet .x { top: -9px; }
  .quiet p { overflow-wrap: anywhere; }
</style>
