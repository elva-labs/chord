<script lang="ts">
  import { tick } from "svelte";
  import { core } from "$lib/core";
  import { chordAccount, hidePhone, leftWords, startPhone } from "$lib/chordAccount.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * Adding a phone, after the account's machines: a row that shows a code
   * for the phone to scan or type, what to do on the phone beside it, and
   * the time the code has left. Hide ends the code. One that ran out says
   * so and makes way for a new one, and an account service that takes no
   * phones is said as such. Once a phone used the code its request is at
   * the top of the list, and the row goes until that is settled.
   */

  let phone = $derived(chordAccount.overview.phone ?? null);
  let open = $derived(phone?.status === "open" ? phone : null);
  let expired = $derived(phone?.status === "expired");
  let unsupported = $derived(phone?.status === "unsupported");
  let asked = $derived(phone?.status === "request" || phone?.status === "adding");
  let busy = $derived(chordAccount.phoneBusy !== null);

  let now = $state(Date.now());
  $effect(() => {
    if (open === null) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1_000);
    return () => clearInterval(timer);
  });

  let shown = $state<HTMLElement>();

  /** Shows a code and brings it into view, since it opens below the row. */
  async function show() {
    await startPhone();
    await tick();
    shown?.scrollIntoView?.({ block: "nearest" });
  }

  const downloadUrl = "https://github.com/elva-labs/chord/releases";

  function openDownload(event: MouseEvent) {
    event.preventDefault();
    void core().openUrl(downloadUrl).catch(() => {});
  }

  /** The light edge a scanner needs around the code, in its modules. */
  const QUIET = 4;
</script>

{#if !asked}
  <div class="s-row" data-testid="phone-row" data-status={phone?.status ?? null}>
    <span class="who">
      <span class={["ic", { on: open !== null }]}><AccountGlyph name="phone" size={14} /></span>
      <span class="s-name"
        ><span>Add a phone</span><small data-testid="phone-row-line"
          >{#if open !== null}Scan this with Chord on the phone, or type the code under it. It works once, for 5 minutes.{:else if expired}The
            code ran out before a phone used it.{:else if unsupported}Phones cannot be added yet. Your account's service
            does not take them.{:else}Shows a code to scan with Chord on the phone. No sign-in is needed there.{/if}</small
        ></span
      >
    </span>
    <div class="s-ctl">
      {#if expired}
        <button class="s-btn" onclick={() => void hidePhone()} disabled={busy} data-testid="phone-expired-hide">Hide</button>
      {/if}
      <button
        class="s-btn"
        onclick={() => void (open !== null ? hidePhone() : show())}
        disabled={busy}
        data-testid={open !== null ? "phone-hide" : "phone-start"}
        >{open !== null ? "Hide" : expired ? "New code" : unsupported ? "Try again" : "Show code"}</button
      >
    </div>
  </div>
  {#if open !== null}
    <div class="pair" bind:this={shown} data-testid="phone-code">
      <div class="code">
        {#if open.qr !== null}
          <svg
            class="qr"
            viewBox="{-QUIET} {-QUIET} {open.qr.size + 2 * QUIET} {open.qr.size + 2 * QUIET}"
            role="img"
            aria-label="QR code for adding a phone"
            data-testid="phone-qr"><path d={open.qr.path} /></svg
          >
        {/if}
        <span class="short" data-testid="phone-short">{open.code}</span>
        <span class="left" data-testid="phone-left">{leftWords(open.expires, now)} left</span>
      </div>
      <ol>
        <li><b>Install Chord</b> for Android: <a href={downloadUrl} onclick={openDownload} data-testid="phone-download">github.com/elva-labs/chord/releases</a>.</li>
        <li><b>Scan this code</b>, or type the one under it.</li>
        <li>
          <b>Check the six digits</b> the phone shows, and add it here. This machine signs the phone's key.
        </li>
      </ol>
    </div>
  {/if}
  {#if chordAccount.phoneError !== null && (chordAccount.phoneErrorOf === "start" || open !== null || expired)}
    <p class="bad" role="alert" data-testid="phone-error">{chordAccount.phoneError}</p>
  {/if}
{/if}

<style>
  .who {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .ic {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
  }

  .ic.on {
    color: var(--accent);
  }

  .pair {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 16px 22px;
    padding: 16px;
    border-top: 1px solid var(--divider, var(--rule));
  }

  .code {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
  }

  /* Dark on white whatever the theme, as a scanner needs it. */
  .qr {
    box-sizing: border-box;
    width: 168px;
    height: 168px;
    border-radius: 10px;
    background: #fff;
    box-shadow: 0 0 0 1px var(--rule);
    fill: #000;
    shape-rendering: crispEdges;
  }

  .short {
    margin-top: 10px;
    font-family: var(--mono);
    font-size: 17px;
    line-height: 1.3;
    letter-spacing: 0.08em;
    color: var(--ink);
    user-select: text;
  }

  .left {
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    color: var(--ink-3);
  }

  ol {
    flex: 1 1 240px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding-left: 18px;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  ol a {
    color: var(--ink-3);
    text-decoration: underline;
    text-underline-offset: 2px;
    user-select: text;
  }

  ol a:hover {
    color: var(--ink-2);
  }

  ol b {
    font-weight: 500;
    color: var(--ink);
  }

  .bad {
    margin: 0;
    padding: 0 14px 10px;
    font-size: 12px;
    line-height: 1.45;
    color: var(--del);
  }
</style>
