<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { covered, current } from "../route.svelte";
  import { pairing } from "../pairing.svelte";
  import { phone, accountPhone, completed, unsure, words, type ListedSession } from "../phone";
  let { session, onMedia, onClose, onOpen, top = false, onUnread }: { session: ListedSession; onMedia?: () => void; onClose: () => void; onOpen?: () => void; top?: boolean; onUnread?: () => void } = $props();
  const shown = untrack(() => ({ ...session }));
  const account = accountPhone(phone());
  const generation = untrack(() => pairing.view.account);
  async function done(method: string) {
    onClose();
    // The menu's entry in the history is left first. WebKit takes two steps
    // back asked for at once as one.
    await tick();
    const route = current();
    if (method === "sessions_held_unread" && pairing.view.state === "paired" && pairing.view.account === generation && route.screen === "session" && route.machine === shown.machine && route.token === shown.token) onUnread?.();
  }
  let element = $state<HTMLElement | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  onMount(() => {
    const from = document.activeElement;
    const uncover = covered(onClose);
    element?.querySelector<HTMLButtonElement>("button")?.focus();
    return () => { uncover(); if (from instanceof HTMLElement && from.isConnected) from.focus(); };
  });
  function key(event: KeyboardEvent) {
    if (event.key === "Escape") { event.preventDefault(); onClose(); }
    if (event.key === "Tab") {
      event.preventDefault();
      const buttons = [...(element?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
      const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
      buttons[(at + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length]?.focus();
    }
  }
  async function act(method: "integrated_interrupt" | "sessions_held_read" | "sessions_held_unread") {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await account.sessionAction(shown.machine, shown.token, method, { run: shown.run, instance: shown.instance, turn: shown.lastTurn });
      await done(method);
    } catch (failure) {
      if (completed(failure)) {
        await done(method);
        return;
      }
      const why = words(failure);
      error = unsure(failure) ? "The result is unknown. Refresh the list to check before trying again." : /unknown method|not supported/i.test(why) ? "Chord there is too old. Update it on the machine." : why;
      if (!unsure(failure)) busy = false;
    }
  }
</script>
<svelte:window onkeydown={key} />
<button class="shade" tabindex="-1" aria-label="Close session menu" onclick={onClose}></button>
<div class="menu" class:top bind:this={element} role="dialog" aria-modal="true" aria-label="Session menu" tabindex="-1" data-testid="session-menu">
  {#if !top}<button onclick={() => { onClose(); onOpen?.(); }}>Open</button>{/if}
  <button disabled={busy} data-testid="mark-unread" onclick={() => void act(top || !shown.unread ? "sessions_held_unread" : "sessions_held_read")}>Mark as {top || !shown.unread ? "unread" : "read"}</button>
  {#if top && !shown.terminal}
    <button data-testid="menu-media" disabled={busy || !onMedia} onclick={() => { onClose(); onMedia?.(); }}>
      Media{#if !onMedia}<small>Update Chord on this computer first.</small>{/if}
    </button>
  {/if}
  {#if shown.running}<hr /><button class="danger" disabled={busy} data-testid="menu-stop" onclick={() => void act("integrated_interrupt")}>Stop</button>{/if}
  {#if !top}<button disabled>Fork <small>On the desktop</small></button>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
</div>
<style>
  .shade { position: fixed; inset: 0; z-index: 20; border: 0; background: rgb(0 0 0 / .32); }
  .menu { position: fixed; right: calc(var(--inset-right) + 16px); top: 44%; z-index: 21; width: 246px; padding: 6px; border-radius: 12px; background: var(--surface); color: var(--ink); box-shadow: 0 8px 40px rgb(0 0 0 / .25); }
  button:not(.shade) { display: flex; align-items: center; justify-content: space-between; width: 100%; min-height: 48px; border: 0; border-radius: 8px; padding: 8px 12px; color: inherit; background: none; font: inherit; font-size: 15px; text-align: left; }
  button:not(.shade):focus-visible { outline: 2px solid var(--accent); }
  button:disabled { color: var(--ink-3); }
  button:not(.shade):has(small) { flex-direction: column; align-items: flex-start; justify-content: center; }
  small { font-size: 12px; color: var(--ink-2); }
  button.danger, p { color: var(--del); }
  p { padding: 0 12px; font-size: 13px; }
  hr { border: 0; border-top: 1px solid var(--rule); margin: 4px; }
  /* A phone on its side is too low for a menu that starts by its middle. */
  @media (max-height: 500px) {
    .menu { top: 50%; max-height: calc(100dvh - var(--inset-top) - 2 * var(--inset-bottom) - 16px); overflow-y: auto; translate: 0 -50%; }
  }
  /* Right under the conversation's ···, which stands in the middle of a
     bar 60 pixels high, or 44 on a low screen. */
  .menu.top { top: calc(var(--inset-top) + 54px); right: calc(var(--inset-right) + 8px); max-height: calc(100dvh - var(--inset-top) - var(--inset-bottom) - 62px); overflow-y: auto; translate: none; }
  @media (max-height: 500px) {
    .menu.top { top: calc(var(--inset-top) + 46px); max-height: calc(100dvh - var(--inset-top) - var(--inset-bottom) - 54px); }
  }
</style>
