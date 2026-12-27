<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { getContext, onDestroy, tick, untrack } from "svelte";
  import Plain from "./Plain.svelte";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices from "$lib/components/AskChoices.svelte";
  import { core } from "$lib/core";
  import type { AppView } from "$lib/conversation.svelte";
  import { appFrames, appVisible, type AppFrames, appDocument, appServerName, appSession, bridge, type Pending, type View } from "$lib/mcpApp";
  import { isWebKit } from "$lib/platform";
  import { serveWatchedFrame } from "$lib/pageWatch.svelte";

  let { app, row, result, stopped = false }: { stopped?: boolean; app: AppView; row: string; result: string } = $props();
  const frames = getContext<ReturnType<AppFrames["thread"]>>(appFrames);
  const visible = getContext<(() => boolean) | undefined>(appVisible);
  let foreground = $state(!document.hidden);
  let unpin: (() => void) | undefined;
  const questionId = $props.id();
  const name = $derived(appServerName(app.name));
  const fullName = $derived(appServerName(app.server, Infinity));
  const session = getContext<(() => string | null) | undefined>(appSession);
  const available = $derived(!!session?.() && app.token !== null);
  let frame: HTMLIFrameElement | undefined = $state();
  let src = $state("");
  let height = $state(300);
  let status = $state<"closed" | "loading" | "ready" | "closing">("closed");
  let pending = $state.raw<Pending | null>(null);
  let host: ReturnType<typeof bridge> | undefined;
  let release: (() => void) | undefined;
  let retried = $state(false);
  let timer: ReturnType<typeof setTimeout>;
  let generation = 0;
  let owner = $state("");
  let refusal = $state("");

  // Chromium cannot see :active across renderer processes. Only a
  // trusted press since the field gained focus, or Tab, admits a move.
  let input: MessagePort | undefined;
  let checks = 0;
  $effect(() => {
    const target = frame;
    if (!target) return;
    const localPress = isWebKit();
    let entered = performance.timeOrigin + performance.now();
    let tabbing = false;
    let leftForFrame = false;
    function windowBlur() {
      leftForFrame = document.activeElement === target;
    }
    function enter(event: FocusEvent) {
      entered = performance.timeOrigin + event.timeStamp;
    }
    function key(event: KeyboardEvent) {
      if (!event.isTrusted || event.key !== "Tab") return;
      tabbing = true;
      requestAnimationFrame(() => tabbing = false);
    }
    function guard(event: FocusEvent) {
      leftForFrame = false;
      const field = event.target;
      if (tabbing || (localPress && target?.matches(":active")) || !(field instanceof HTMLElement)) return;
      if (!field.matches("input, textarea") && !field.isContentEditable) return;
      const since = entered;
      const restore = () => {
        // Removing a focused nested frame can leave Chromium on the body
        // before the reply arrives. Only restore after a move into this app.
        const active = document.activeElement;
        if ((active === target || (leftForFrame && active === document.body)) &&
          entered === since && field.isConnected)
          field.focus({ preventScroll: true });
      };
      const port = input;
      if (!port) {
        requestAnimationFrame(restore);
        return;
      }
      // Ask after the press has reached the renderer. A message sent on
      // pointerdown alone can reach the window after its next paint.
      const check = ++checks;
      const timeout = setTimeout(restore, 100);
      port.onmessage = ({ data }) => {
        if (data.check !== check) return;
        clearTimeout(timeout);
        port.onmessage = null;
        if (!(data.pressed >= since)) restore();
      };
      port.postMessage(null);
    }
    window.addEventListener("blur", windowBlur);
    document.addEventListener("focusin", enter, true);
    document.addEventListener("keydown", key, true);
    document.addEventListener("focusout", guard, true);
    return () => {
      input?.close();
      input = undefined;
      checks = 0;
      window.removeEventListener("blur", windowBlur);
      document.removeEventListener("focusin", enter, true);
      document.removeEventListener("keydown", key, true);
      document.removeEventListener("focusout", guard, true);
    };
  });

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
    if (event.data === "app-input" && !input && event.ports.length === 1) {
      input = event.ports[0];
      return;
    }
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
    unpin?.();
    unpin = undefined;
    if (failed) app.failed = true;
    status = "closed";
    if (restore) void tick().then(() => document.querySelector<HTMLElement>(`[data-app-owner="${questionId}"] [data-testid="app-open"]`)?.focus());
  }

  onDestroy(() => close());
  $effect(() => {
    const id = session?.();
    if (owner && (owner !== id || !available)) {
      untrack(() => close());
      app.token = null;
      owner = "";
    } else if (available && visible?.() && foreground && app.takeAutomaticStart()) {
      untrack(() => void open(true));
    }
  });

  async function open(automatic = false) {
    const id = session?.();
    if (!id || !app.token || status !== "closed") return;
    unpin = frames.keep(row, close, automatic);
    if (!unpin) return;
    app.failed = false;
    retried = true;
    owner = id;
    refusal = "";
    const run = ++generation;
    status = "loading";
    timer = setTimeout(() => close(true), 15000);
    try {
      const view = await core().integratedMcpApp(id, app.token, "read") as View;
      if (run !== generation) return;
      if (view.title) app.title = view.title;
      host = bridge(view, message => frame?.contentWindow?.postMessage(message, "*"),
        () => { clearTimeout(timer); status = "ready"; },
        size => { if (!pending) height = size; }, request => pending = request);
      release = serveWatchedFrame(
        { owner: id, token: app.token, server: app.server, name },
        appDocument(view.html, name),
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
    if (!allow || !app.token || session?.() !== owner) return target.finish();
    try {
      target.finish(await core().integratedMcpApp(owner, app.token, { name, arguments: args }));
    } catch (error) { refusal = String(error); target.finish(); }
  }
</script>

<svelte:window onmessage={receive} />
<svelte:document onvisibilitychange={() => foreground = !document.hidden} />
<section data-testid="mcp-app" data-app-owner={questionId}>
  {#if !available}
    <span class="expired">This app is no longer running.</span>
  {:else}
    <header>
      <strong><Plain text={name} /></strong>
      {#if !app.presented}<span class="server">· <Plain text={appServerName(app.server)} /></span>{/if}
      {#if stopped && !retried}<span data-testid="app-stopped">This app stopped answering and was stopped.</span>{/if}
      {#if app.failed}
        <span class="fallback" role="status">App unavailable.{#if result}{" "}<Plain text={result.slice(0, 256)} />{/if}</span>
      {/if}
      {#if status === "closed"}
        <button onclick={() => open()} aria-label="Open {name}" data-thread-item data-testid="app-open">Open</button>
      {:else}
        {#if status === "loading"}<span>Loading…</span>{/if}
        <button onclick={dismiss} data-thread-item aria-label="Close {name}" data-testid="app-close">Close</button>
      {/if}
    </header>
    {#if !app.presented && appServerName(app.server) !== fullName}
      <details><summary>Full server name</summary><div class="server-name"><Plain text={fullName} /></div></details>
    {/if}
    {#if status !== "closed"}
      <div class="view" style:height="{height}px">
        {#if src}
          <iframe bind:this={frame} {src} title={name} aria-label={name} sandbox="allow-scripts" allow="focus-without-user-activation 'none'"
            referrerpolicy="no-referrer" inert={status !== "ready"} hidden={status !== "ready"} data-testid="app-frame"></iframe>
        {/if}
      </div>
      {#if refusal}<p role="status">{refusal}</p>{/if}
      {#if pending}
        {const question = $derived(pending)}
        <div {@attach fromAction(focusQuestion)} data-testid="app-consent">
          <AskCard whatId={questionId} role="alertdialog" aria-modal="false" aria-labelledby={questionId}
            onkeydown={(event) => { if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); answer(false); } }}>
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
  {/if}
</section>

<style>
  section { min-width: 0; max-width: var(--conv-measure); overflow-wrap: anywhere; color: var(--ink); font-family: var(--chrome); }
  .expired { color: var(--ink-2); font-size: var(--conv-small); }
  header { display: flex; align-items: center; gap: 8px; font-size: 12px; color: var(--ink-2); }
  header strong, .server, .fallback { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  header strong { color: var(--ink); font-weight: 500; }
  .fallback { flex: 1; }
  header button { margin-left: auto; }
  details { margin: 4px 0; font-size: 12px; color: var(--ink-2); }
  summary { cursor: pointer; }
  .server-name { max-height: 8em; overflow: auto; white-space: pre-wrap; }
  .view { margin-top: 5px; max-height: 60vh; background: var(--surface-2); border-radius: var(--radius); overflow: hidden; }
  iframe { width: 100%; height: 100%; border: 0; }
  iframe:not([hidden]) { display: block; }
  button { border: 0; border-radius: var(--radius-sm); padding: 4px 8px; cursor: pointer; font: inherit; color: var(--ink); background: transparent; }
  [data-testid="app-consent"] { margin-top: 8px; }
  button:hover { background: var(--surface-2); }
  pre { margin: 0; max-height: 12em; overflow: auto; white-space: pre-wrap; font-family: var(--mono); }
</style>
