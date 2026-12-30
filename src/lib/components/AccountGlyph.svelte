<script lang="ts">
  /** The Chord account's small marks, on a 16 by 16 grid in the current
      colour: the person signed out, the sync line's marks, the machines'
      laptop, the server and the phone, the read-only lock, the account key with its copy and save,
      the triangle of a warning that weighs more than a line's, the empty
      ring of something that came to nothing, and GitHub's own mark. `turning` turns unless motion is reduced. */
  type Name =
    | "person"
    | "check"
    | "turning"
    | "offline"
    | "warn"
    | "info"
    | "none"
    | "laptop"
    | "server"
    | "phone"
    | "lock"
    | "key"
    | "copy"
    | "save"
    | "caution"
    | "github";

  let { name, size = 14 }: { name: Name; size?: number } = $props();
</script>

<svg
  class={["glyph", { turning: name === "turning" }]}
  viewBox="0 0 16 16"
  width={size}
  height={size}
  aria-hidden="true"
>
  {#if name === "person"}
    <circle cx="8" cy="8" r="6.2" /><circle cx="8" cy="6.6" r="2" /><path
      d="M4.3 12.6c.8-1.7 2.1-2.4 3.7-2.4s2.9.7 3.7 2.4"
    />
  {:else if name === "check"}
    <circle cx="8" cy="8" r="6.2" /><path d="m5.4 8.2 1.8 1.8 3.4-3.6" />
  {:else if name === "turning"}
    <circle cx="8" cy="8" r="6.2" opacity=".25" /><path d="M8 1.8a6.2 6.2 0 0 1 6.2 6.2" />
  {:else if name === "offline"}
    <path
      d="M4.6 12.2h6.6a2.6 2.6 0 0 0 1.4-4.8M10.9 6.1A3.4 3.4 0 0 0 5 5.2M4.3 6.4a3 3 0 0 0 .3 5.8M2.5 2.5l11 11"
    />
  {:else if name === "warn" || name === "info"}
    <circle cx="8" cy="8" r="6.2" /><path d="M8 4.9v3.6M8 10.9v.1" />
  {:else if name === "none"}
    <circle cx="8" cy="8" r="6.2" />
  {:else if name === "laptop"}
    <rect x="3" y="3.5" width="10" height="7" rx="1.2" /><path d="M1.5 12.8h13" />
  {:else if name === "server"}
    <rect x="2.5" y="2.8" width="11" height="4.4" rx="1.2" /><rect x="2.5" y="8.8" width="11" height="4.4" rx="1.2" /><path
      d="M5 5h.01M5 11h.01"
    />
  {:else if name === "phone"}
    <rect x="4.5" y="1.8" width="7" height="12.4" rx="1.7" /><path d="M7.3 11.9h1.4" />
  {:else if name === "key"}
    <circle cx="5.2" cy="10.8" r="2.6" /><path d="m7.1 8.9 5.6-5.6M10.6 5.4l1.6 1.6M12.2 3.8l1.2 1.2" />
  {:else if name === "copy"}
    <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" /><path
      d="M10.5 5.5v-2a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2"
    />
  {:else if name === "save"}
    <path d="M8 2.5V10M5 7.2l3 3 3-3M3 13.2h10" />
  {:else if name === "caution"}
    <path d="M8 2.2l6.2 11H1.8z" /><path d="M8 6.6v3M8 11.6v.1" />
  {:else if name === "lock"}
    <path d="M4.5 7.5h7v5.5h-7zM6 7.5V5.8a2 2 0 0 1 4 0v1.7" />
  {:else if name === "github"}
    <path
      class="fill"
      d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"
    />
  {/if}
</svg>

<style>
  .glyph {
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .fill {
    fill: currentColor;
    stroke: none;
  }

  .turning {
    animation: turn 0.9s linear infinite;
  }

  @keyframes turn {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .turning {
      animation: none;
    }
  }
</style>
