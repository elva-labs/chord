<script lang="ts">
  let { dot, testid = "session-dot" }: { dot: string; testid?: string } = $props();
</script>

<i class="dot {dot}" data-testid={testid} data-dot={dot} aria-hidden="true"></i>

<style>
  /* The desktop's dots, a step larger for a thumb's list. */
  .dot {
    --size: 8px;
    --done: color-mix(in srgb, var(--ink-3) 60%, transparent);
    display: inline-block;
    flex: none;
    width: var(--size);
    height: var(--size);
    border: 1px solid var(--done);
    border-radius: 50%;
    background: var(--done);
  }

  .dot.live {
    background: var(--add);
    border-color: var(--add);
  }

  .dot.stale {
    background: var(--dormant);
    border-color: var(--dormant);
  }

  .dot.working {
    animation: breathe 1.2s ease-in-out infinite;
  }

  .dot.unread {
    background: var(--accent);
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }

  .dot.permission {
    background: transparent;
    border: 1.5px solid var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }

  .dot.away {
    background: none;
    border-color: var(--ink-3);
    animation: none;
  }

  .dot.away.working {
    border-color: var(--add);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--add) 22%, transparent);
  }

  @keyframes breathe {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.35;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .dot.working {
      animation: none;
    }
  }
</style>
