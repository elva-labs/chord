<script lang="ts">
  import { onDestroy } from "svelte";
  import { fromAction } from "svelte/attachments";
  import { androidAddress, RELEASES } from "$lib/androidFile";
  import { chordAccount, hidePhone, leftWords, startPhone } from "$lib/chordAccount.svelte";
  import { core, type QrCode } from "$lib/core";
  import { reveal } from "$lib/keptFocus";
  import { machines } from "$lib/machines.svelte";

  /**
   * How a phone is added, in its row on Your machines: a picture for its
   * camera that fetches the app, and once a code is shown the code in its
   * place, with the time it has left. One picture stands there at a time,
   * so the phone never scans the wrong one. A code that ran out makes way
   * for a new one, and is put away with the row.
   */

  let phone = $derived(chordAccount.overview.phone ?? null);
  let open = $derived(phone?.status === "open" ? phone : null);
  let expired = $derived(phone?.status === "expired");
  let unsupported = $derived(phone?.status === "unsupported");

  let now = $state(Date.now());
  $effect(() => {
    if (open === null) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1_000);
    return () => clearInterval(timer);
  });

  /** This app's own version of the file, or null where there is none and
      the picture opens the list of releases. */
  let file = $derived(androidAddress(machines.app, import.meta.env.DEV));
  let address = $derived(file ?? RELEASES);
  /** The picture of the address: undefined until it is drawn, and null
      where it cannot be. */
  let drawn = $state<QrCode | null>();
  $effect(() => {
    const of = address;
    drawn = undefined;
    core()
      .qrCode(of)
      .catch(() => null)
      .then((qr) => {
        if (of === address) drawn = qr;
      });
  });

  function openAddress(event: MouseEvent) {
    event.preventDefault();
    void core().openUrl(address).catch(() => {});
  }

  function press(event: MouseEvent) {
    // The second click of two would undo the first.
    if (event.detail > 1) return;
    void (open !== null ? hidePhone() : startPhone());
  }

  // While the row is taken down, state still reads as it was before: a
  // phone that asks in its place must not be put away for the old code.
  onDestroy(() => {
    queueMicrotask(() => {
      if (chordAccount.overview.phone?.status === "expired") void hidePhone();
    });
  });

  /** The light edge a scanner needs around a code, in its modules. */
  const QUIET = 4;
</script>

{#snippet picture(qr: QrCode, label: string, testid: string)}
  <svg
    class="qr"
    viewBox="{-QUIET} {-QUIET} {qr.size + 2 * QUIET} {qr.size + 2 * QUIET}"
    role="img"
    aria-label={label}
    data-testid={testid}><path d={qr.path} /></svg
  >
{/snippet}

<div class="two">
  {#if open !== null}
    <div class="code" {@attach fromAction(reveal)} data-testid="phone-code">
      {#if open.qr !== null}{@render picture(open.qr, "QR code for adding a phone", "phone-qr")}{/if}
      <span class="short" data-testid="phone-short">{open.code}</span>
      <span class="left" data-testid="phone-left">{leftWords(open.expires, now)} left</span>
    </div>
  {:else}
    <div class="code" data-testid="phone-app">
      {#if drawn === undefined}
        <span class="qr"></span>
      {:else if drawn !== null}
        {@render picture(drawn, `QR code for ${address}`, "phone-app-qr")}
      {/if}
      {#if drawn === null}
        <a href={address} onclick={openAddress} data-testid="phone-download"
          >{file === null ? "Chord's releases" : "The app's file"}</a
        >
      {:else}
        <span class="left caption" data-testid="phone-app-caption"
          >{file === null ? "Opens the releases" : "Downloads the app"}</span
        >
      {/if}
    </div>
  {/if}
  <ol>
    <li data-testid="phone-step-install">
      <b>Install Chord on the phone.</b>
      {#if open === null}
        {#if drawn === null}
          Open the address beside this there{file === null
            ? ", and take the newest file that ends in arm64.apk."
            : ", and open the file."}
        {:else if file === null}
          Scan this with its camera, and take the newest file that ends in arm64.apk.
        {:else}
          Scan this with its camera, and open the file.
        {/if}
      {/if}
      <small>Android 11 or later. There is no iPhone app to download yet.</small>
    </li>
    <li>
      <b>Add it.</b>
      <span role="status" data-testid="phone-step-code"
        >{#if open !== null}Scan this in Chord on the phone, or type the code under it. It works once.{:else if expired}The
          code ran out before a phone used it. A new one lasts 5 minutes.{:else if unsupported}Phones cannot be added yet.
          Your account's service does not take them.{:else}Show a code for Chord on the phone to scan. It lasts 5 minutes.{/if}</span
      >
      <br />
      <button class="s-btn" onclick={press} data-testid={open !== null ? "phone-hide" : "phone-start"}
        >{open !== null ? "Hide code" : expired ? "New code" : unsupported ? "Try again" : "Show code"}</button
      >
      {#if chordAccount.phoneError !== null && (chordAccount.phoneErrorOf === "start" || open !== null || expired)}
        <span class="bad" role="alert" data-testid="phone-error">{chordAccount.phoneError}</span>
      {/if}
    </li>
    <li><b>Compare six digits.</b> Chord asks in this row. The phone needs no sign-in.</li>
  </ol>
</div>

<style>
  .two {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: 16px 24px;
  }

  .code {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
    width: 168px;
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

  .caption {
    margin-top: 8px;
  }

  .bad {
    display: block;
    margin-top: 6px;
    font-size: 12px;
    line-height: 1.45;
    color: var(--del);
  }
</style>
