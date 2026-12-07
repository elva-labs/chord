<script lang="ts">
  /** The conversation's small line icons, drawn on a 16 by 16 grid in the
      current colour. */
  interface Props {
    name: string;
    size?: number;
  }

  let { name, size = 14 }: Props = $props();

  const PATHS: Record<string, string> = {
    chev: "m6 4 4 4-4 4",
    down: "m4 6 4 4 4-4",
    upc: "m4 10 4-4 4 4",
    circle: "M8 3a5 5 0 1 1 0 10A5 5 0 0 1 8 3",
    dash: "M4.5 8h7",
    skip: "M8 3a5 5 0 1 1 0 10A5 5 0 0 1 8 3M4.6 11.4l6.8-6.8",
    "chev-up": "m4 10 4-4 4 4",
    up: "M8 13V3M4 7l4-4 4 4",
    stop: "M5 5h6v6H5z",
    clip: "M13 7.5 8 12.4a3 3 0 0 1-4.2-4.2l5.4-5.4a2 2 0 0 1 2.8 2.8L6.7 10.9a1 1 0 0 1-1.4-1.4L10 4.8",
    terminal: "M2.5 3.5h11v9h-11zM5 6.5l2 1.5-2 1.5M8.5 10h2.5",
    edit: "M10.5 3 13 5.5 6 12.5H3.5V10zM9 4.5 11.5 7",
    file: "M4 2h5l3 3v9H4zM9 2v3h3",
    search: "M7 2.8a4.2 4.2 0 1 1 0 8.4 4.2 4.2 0 0 1 0-8.4M10.2 10.2l3 3",
    globe: "M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2M2 8h12M8 2c1.8 1.8 2.6 3.8 2.6 6S9.8 12.2 8 14M8 2C6.2 3.8 5.4 5.8 5.4 8s.8 4.2 2.6 6",
    agent: "M8 2.5a2.2 2.2 0 1 1 0 4.4 2.2 2.2 0 0 1 0-4.4M3.5 13.5c.4-2.4 2.2-4 4.5-4s4.1 1.6 4.5 4",
    team: "M6 3a2 2 0 1 1 0 4 2 2 0 0 1 0-4M11.5 4.5a1.6 1.6 0 1 1 0 3.2 1.6 1.6 0 0 1 0-3.2M2 13c.4-2.2 2-3.6 4-3.6s3.6 1.4 4 3.6M10.5 9.6c1.8 0 3.1 1.1 3.5 3",
    shield: "M8 2 13 4v4c0 3-2.2 5-5 6-2.8-1-5-3-5-6V4zM5.8 8l1.6 1.6 3-3",
    dots: "M3.5 7.4a.6.6 0 1 1 0 1.2.6.6 0 0 1 0-1.2M8 7.4a.6.6 0 1 1 0 1.2.6.6 0 0 1 0-1.2M12.5 7.4a.6.6 0 1 1 0 1.2.6.6 0 0 1 0-1.2",
    plug: "M6 2v3M10 2v3M4.5 5h7v2.5a3.5 3.5 0 0 1-7 0zM8 11v3",
    tool: "M10.5 2.5a3 3 0 0 0-2.9 3.8L3 10.9 5.1 13l4.6-4.6a3 3 0 0 0 3.8-2.9l-1.7 1.7-1.6-.4-.4-1.6z",
    thought: "M5 11.5c-1.7 0-3-1.2-3-2.8 0-1.4 1-2.5 2.4-2.7C4.8 4 6.2 3 8 3c2 0 3.5 1.3 3.7 3 1.3.3 2.3 1.4 2.3 2.7 0 1.6-1.3 2.8-3 2.8zM6 14h.5",
    check: "m3.5 8.5 3 3 6-7",
    copy: "M5.5 5.5h7v8h-7zM3.5 10.5v-8h7",
    x: "M4 4l8 8M12 4l-8 8",
    plus: "M8 3.5v9M3.5 8h9",
    folder: "M2 4.5h4l1.5 1.5H14v6.5H2z",
    branch:
      "M5 2a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3M5 11a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3M11 4.5a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3M5 5v6M11 7.5c0 2.5-6 1.5-6 3.5",
    info: "M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2M8 7.5V11M8 5h.01",
    warn: "M8 2.5 14 13H2zM8 6.5v3M8 11.2h.01",
    lock: "M4 7.5h8v6H4zM5.5 7.5V5.5a2.5 2.5 0 0 1 5 0v2",
    plan: "M3 4h1M6 4h7M3 8h1M6 8h7M3 12h1M6 12h7",
    compact: "M3 5h10M5 8h6M7 11h2",
    open: "M9 3h4v4M13 3 7.5 8.5M11 9.5V13H3V5h3.5",
    flow: "M2 2.5h4v3H2zM10 10.5h4v3h-4zM6 4h3a2 2 0 0 1 2 2v4.5",
    again: "M13 8a5 5 0 1 1-1.6-3.7M13 2.5v3h-3",
    run: "M5.5 3.8v8.4L12 8z",
    "pull-request":
      "M4.5 1.9a1.6 1.6 0 1 1 0 3.2 1.6 1.6 0 0 1 0-3.2M4.5 10.9a1.6 1.6 0 1 1 0 3.2 1.6 1.6 0 0 1 0-3.2M11.5 10.9a1.6 1.6 0 1 1 0 3.2 1.6 1.6 0 0 1 0-3.2M4.5 5.1v5.8M11.5 10.9V6.5a2 2 0 0 0-2-2H7.2M8.6 2.9 7 4.5l1.6 1.6",
    issue: "M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2M8 7a1 1 0 1 1 0 2 1 1 0 0 1 0-2",
    comment: "M2.5 3.5h11v7.5H7l-3 2.5V11H2.5z",
    chat: "M3 3.5h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H7l-3 2.5v-2.5H3a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1z",
    dot: "M8 5.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5",
    /* The file tree's: a folder closed and open, and a page for each kind
       of file, plain, text, code and hidden. */
    dir: "M2.5 4.2c0-.4.3-.7.7-.7h2.9l1.5 1.5h5.2c.4 0 .7.3.7.7v6.6c0 .4-.3.7-.7.7H3.2a.7.7 0 0 1-.7-.7z",
    "dir-open":
      "M2.5 12V4.2c0-.4.3-.7.7-.7h2.9l1.5 1.5h4.6c.4 0 .7.3.7.7v1.1M2.5 12l1.5-4.6c.1-.3.4-.5.7-.5h9.1c.5 0 .8.5.7.9L13.2 12c-.1.3-.4.5-.7.5H3c-.3 0-.5-.2-.5-.5",
    "page-plain": "M4.5 2.5h4.2l2.8 2.8v8a.7.7 0 0 1-.7.7H4.5a.7.7 0 0 1-.7-.7V3.2c0-.4.3-.7.7-.7zM8.5 2.5v3h3",
    "page-text":
      "M4.5 2.5h4.2l2.8 2.8v8a.7.7 0 0 1-.7.7H4.5a.7.7 0 0 1-.7-.7V3.2c0-.4.3-.7.7-.7zM8.5 2.5v3h3M6 8.5h3.5M6 11h3.5",
    "page-code":
      "M4.5 2.5h4.2l2.8 2.8v8a.7.7 0 0 1-.7.7H4.5a.7.7 0 0 1-.7-.7V3.2c0-.4.3-.7.7-.7zM8.5 2.5v3h3M6.8 8.2 5.6 9.6l1.2 1.4M8.6 8.2l1.2 1.4-1.2 1.4",
    "page-hidden":
      "M4.5 2.5h4.2l2.8 2.8v8a.7.7 0 0 1-.7.7H4.5a.7.7 0 0 1-.7-.7V3.2c0-.4.3-.7.7-.7zM8.5 2.5v3h3M6 9.75h.01M7.75 9.75h.01M9.5 9.75h.01",
  };
</script>

<svg
  class="icon"
  viewBox="0 0 16 16"
  width={size}
  height={size}
  aria-hidden="true"
  fill="none"
  stroke="currentColor"
  stroke-width="1.5"
  stroke-linecap="round"
  stroke-linejoin="round"><path d={PATHS[name] ?? PATHS.tool} /></svg
>

<style>
  .icon {
    flex: none;
    display: block;
  }
</style>
