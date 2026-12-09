<!--
  What stands for something on a machine out of reach: "Reconnecting" after
  a small turning mark while the app tries it again, "Disconnected" alone
  once the user let go of it. Any other words turn the same way.
-->
<script lang="ts">
  let {
    turning,
    text,
    testid,
  }: { turning: boolean; text: string; testid?: string } = $props();
</script>

<span class="off-word" data-testid={testid}
  >{#if turning}<span class="turn" aria-hidden="true"></span>{/if}{text}</span
>

<style>
  .off-word {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    white-space: nowrap;
  }
  .turn {
    flex: none;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    box-sizing: border-box;
    border: 1.5px solid var(--rule-strong);
    border-top-color: var(--ink-2);
    animation: turn 0.9s linear infinite;
  }
  @media (prefers-reduced-motion: reduce) {
    .turn {
      animation: none;
    }
  }
  @keyframes turn {
    to {
      transform: rotate(360deg);
    }
  }
</style>
