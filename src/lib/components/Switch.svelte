<script lang="ts">
  /**
   * The one control for a thing that is on or off. It carries its own name
   * for assistive technology, either as a label or as the id of the text
   * beside it, and says the new state when it is pressed. `drawn` is only
   * its picture, for a row that is itself the control and says its state.
   */
  let {
    on,
    onchange = () => {},
    drawn = false,
    label,
    labelledby,
    describedby,
    role = "switch",
    tabindex,
    disabled = false,
    busy = false,
    compact = false,
    testid,
  }: {
    on: boolean;
    onchange?: (next: boolean) => void;
    drawn?: boolean;
    label?: string;
    labelledby?: string;
    describedby?: string;
    role?: "switch" | "menuitemcheckbox";
    tabindex?: number;
    disabled?: boolean;
    busy?: boolean;
    compact?: boolean;
    testid?: string;
  } = $props();
</script>

{#if drawn}<span class="switch" class:on class:compact class:disabled aria-hidden="true" data-testid={testid}><span class="knob"></span></span
>{:else}<button
  type="button"
  {role}
  {tabindex}
  class="switch"
  class:on
  class:compact
  class:busy
  aria-checked={on}
  aria-busy={busy ? "true" : undefined}
  aria-label={label}
  aria-labelledby={labelledby}
  aria-describedby={describedby}
  {disabled}
  onclick={() => onchange(!on)}
  data-testid={testid}><span class="knob"></span></button
>{/if}

<style>
  .switch {
    position: relative;
    flex: none;
    width: 30px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: 999px;
    background: var(--rule-strong);
    cursor: pointer;
  }

  .switch.on {
    background: var(--accent);
  }

  .switch.busy,
  .switch.disabled,
  .switch:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .switch:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--surface);
    transition: transform 0.12s;
  }

  .switch.on .knob {
    transform: translateX(12px);
  }

  .switch.compact {
    width: 26px;
    height: 15px;
  }

  .switch.compact .knob {
    width: 11px;
    height: 11px;
  }

  .switch.compact.on .knob {
    transform: translateX(11px);
  }

  :global(:root:not([data-look="modern"])) .switch,
  :global(:root:not([data-look="modern"])) .knob {
    border-radius: 1px;
  }
</style>
