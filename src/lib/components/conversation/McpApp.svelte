<script lang="ts">
  import { getContext, onDestroy, tick } from "svelte";
  import Plain from "./Plain.svelte";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices from "$lib/components/AskChoices.svelte";
  import { core } from "$lib/core";
  import { appDocument, appServerName, appSession, bridge, type Pending, type View } from "$lib/mcpApp";
  import { serveWatchedFrame } from "$lib/pageWatch.svelte";

  let { app, stopped = false }: { stopped?: boolean; app: { token: string; server: string } } = $props();
  const questionId = $props.id();
  const fullName = $derived(appServerName(app.server, Infinity));
  const session = getContext<(() => string | null) | undefined>(appSession);
  let frame: HTMLIFrameElement | undefined = $state();
  let src = $state("");
  let height = $state(300);
  let status = $state<"closed" | "loading" | "ready" | "closing" | "failed">("closed");
  let pending = $state.raw<Pending | null>(null);
  let host: ReturnType<typeof bridge> | undefined;
  let release: (() => void) | undefined;
  let retried = $state(false);
  let timer: ReturnType<typeof setTimeout>;
  let generation = 0;
  let owner = $state("");
  let refusal = $state("");

  function focusQuestion(node: HTMLDivElement) {
    const previous = document.activeElement as HTMLElement | null;
    node.querySelector<HTMLButtonElement>('[data-choice="deny"]')?.focus();
    return { destroy() {
      void tick().then(() => {
        if (previous?.isConnected && status === "ready") previous.focus();
        else document.querySelector<HTMLElement>(`[data-app-owner="${questionId}"] button`)?.focus();
      });
    } };
  }

  function receive(event: MessageEvent) {
    if (!frame || event.source !== frame.contentWindow || event.origin !== "null") return;
    if (event.data === "navigation-blocked") return close(true);
    if (status === "closing") {
      if (event.data?.jsonrpc === "2.0" && event.data.id === "close") close();
    } else host?.receive(event.data);
  }

  function dismiss() {
    if (status !== "ready") return close();
    pending = null;
    status = "closing";
    host?.close();
    timer = setTimeout(close, 500);
  }

  function close(failed = false) {
    const restore = document.querySelector(`[data-app-owner="${questionId}"]`)?.contains(document.activeElement);
    generation++;
    clearTimeout(timer);
    host?.close();
    host = undefined;
    pending = null;
    release?.();
    release = undefined;
    src = "";
    status = failed ? "failed" : "closed";
    if (restore) void tick().then(() => document.querySelector<HTMLElement>(`[data-app-owner="${questionId}"] [data-testid="app-open"]`)?.focus());
  }

  onDestroy(() => close());
  $effect(() => {
    if (src && owner !== session?.()) close();
  });

  async function open() {
    const id = session?.();
    if (!id) return;
    retried = true;
    owner = id;
    refusal = "";
    const run = ++generation;
    status = "loading";
    timer = setTimeout(() => close(true), 15000);
    try {
      const view = await core().integratedMcpApp(id, app.token, "read") as View;
      if (run !== generation) return;
      host = bridge(view, message => frame?.contentWindow?.postMessage(message, "*"),
        () => { clearTimeout(timer); status = "ready"; },
        size => { if (!pending) height = size; }, request => pending = request);
      release = serveWatchedFrame(
        { owner: id, token: app.token, server: app.server },
        appDocument(view.html),
        address => {
          if (session?.() !== id) return close();
          src = address;
        },
        () => close(true),
      );
    } catch {
      if (run === generation) close(true);
    }
  }

  async function answer(allow: boolean) {
    if (!pending || !host) return;
    const { name, arguments: args } = pending;
    const target = host;
    pending = null;
    if (!allow || session?.() !== owner) return target.finish();
    try {
      target.finish(await core().integratedMcpApp(owner, app.token, { name, arguments: args }));
    } catch (error) { refusal = String(error); target.finish(); }
  }
</script>

<svelte:window onmessage={receive} />
{#if session?.()}
  <section data-testid="mcp-app" data-app-owner={questionId}>
    <header>
      <strong>MCP app · <Plain text={appServerName(app.server)} /></strong>
      {#if status === "closed" || status === "failed"}
        {#if stopped && !retried}<span data-testid="app-stopped">This app stopped answering and was stopped.</span>{/if}
        {#if status === "failed"}<span>App unavailable.</span>{/if}
        <button onclick={open} data-testid="app-open">Open app</button>
      {:else}
        {#if status === "loading"}<span>Loading…</span>{/if}
        <button onclick={dismiss} data-testid="app-close">Close app</button>
      {/if}
    </header>
    {#if appServerName(app.server) !== fullName}
      <details><summary>Full server name</summary><div class="server-name"><Plain text={fullName} /></div></details>
    {/if}
    {#if status !== "closed" && status !== "failed"}
      {#if src}
        <iframe bind:this={frame} {src} title="MCP app sandbox" sandbox="allow-scripts"
          referrerpolicy="no-referrer" hidden={status !== "ready"} style:height="{height}px" data-testid="app-frame"></iframe>
      {/if}
      {#if refusal}<p role="status">{refusal}</p>{/if}
      {#if pending}
        {@const question = pending}
        <div use:focusQuestion data-testid="app-consent">
          <AskCard whatId={questionId} role="alertdialog" aria-modal="false" aria-labelledby={questionId}
            onkeydown={(event) => { if (event.key === "Escape") { event.preventDefault(); answer(false); } }}>
            {#snippet what()}Run <bdi>{question.name}</bdi> on <Plain text={appServerName(app.server)} />?{/snippet}
            {#snippet thing()}<pre>{JSON.stringify(question.arguments, null, 2)}</pre>{/snippet}
            {#snippet actions()}
              <AskChoices label="App call permission" choices={[
                { id: "deny", label: "Deny", testid: "app-deny", run: () => answer(false) },
                { id: "allow", label: "Allow once", testid: "app-allow", primary: true, run: () => answer(true) },
              ]} />
            {/snippet}
          </AskCard>
        </div>
      {/if}
    {/if}
  </section>
{/if}

<style>
  section { border: 1px solid var(--rule); padding: 10px; border-radius: var(--radius); overflow-wrap: anywhere; background: var(--surface); color: var(--ink); font-family: var(--chrome); }
  header { display: flex; align-items: center; gap: 8px; font-size: 12px; color: var(--ink-2); }
  header strong { flex: 1; min-width: 0; color: var(--ink); }
  details { margin: 4px 0; font-size: 12px; color: var(--ink-2); }
  summary { cursor: pointer; }
  .server-name { max-height: 8em; overflow: auto; white-space: pre-wrap; }
  strong { font-size: 12px; font-weight: 500; }
  iframe { display: block; width: 100%; background: var(--surface-2); border: 1px solid var(--rule); border-radius: var(--radius); margin: 8px 0 0; max-height: 60vh; }
  button { border: 0; box-shadow: inset 0 0 0 1px var(--rule-strong); border-radius: var(--radius); padding: 4px 10px; cursor: pointer; font: inherit; font-size: 12px; color: var(--ink); background: var(--surface); }
  [data-testid="app-consent"] { margin-top: 8px; }
  button:hover { background: var(--surface-2); }
  pre { margin: 0; max-height: 12em; overflow: auto; white-space: pre-wrap; font-family: var(--mono); }
</style>
