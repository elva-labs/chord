<script lang="ts">
  import {
    addPhone,
    chordAccount,
    hidePhone,
    newKeyAfterPhone,
    phoneLine,
    phoneNotMe,
    phoneSaid,
    type PhoneButton,
  } from "$lib/chordAccount.svelte";
  import { hosting, setOpen } from "$lib/hosting.svelte";
  import AccountApproval from "./AccountApproval.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";
  import HostOpenAsk from "./HostOpenAsk.svelte";
  import KeyPasswordAsk, { wrongPasswordWords } from "./KeyPasswordAsk.svelte";

  /**
   * A phone that asks to join, on the Chord account page and under the
   * account's machines on Your machines, where without `icon` it stands in a row that has one: who it says it is, and a field for its digits, with Not me and Add. Add
   * asks the operating system who is there, or here for the computer's
   * password where the system cannot. How it went stays in its place until
   * it is put away. Once a phone is added while this machine is closed to
   * the others, the question whether to open it comes with it, since a
   * phone opens nothing here otherwise. Add waits a moment on a phone that
   * starts to ask while the page is open, so a press meant for what stood
   * there before does not add it.
   */

  let { now, icon = true }: { now: number; icon?: boolean } = $props();

  let phone = $derived(chordAccount.overview.phone ?? null);
  let asks = $derived(phone?.status === "request" ? phone : null);
  let told = $derived(phone === null ? null : phoneSaid(phone));
  let ask = $derived(chordAccount.keyAsk?.action === "add" ? chordAccount.keyAsk : null);
  let busy = $derived(chordAccount.phoneBusy !== null);
  let failed = $derived(chordAccount.phoneErrorOf === "start" ? null : chordAccount.phoneError);
  let error = $derived(ask?.wrong ? (ask.alert ?? wrongPasswordWords("add")) : failed);
  let offerOpen = $derived(phone?.status === "added" && !hosting.open);

  const BUTTONS: Record<PhoneButton, string> = {
    close: "Close",
    later: "Later",
    makeNewKey: "Make a new key",
    notMe: "Not me",
  };

  async function declineHosting() {
    await setOpen(null);
    if (!hosting.error) await hidePhone();
  }

  function press(button: PhoneButton) {
    if (button === "notMe") void phoneNotMe();
    else if (button === "makeNewKey") void newKeyAfterPhone();
    else void hidePhone();
  }
</script>

{#if asks !== null}
  <div class="s-row" data-testid="phone-request">
    <span class="who" role="status">
      {#if icon}<span class="ic accent"><AccountGlyph name="phone" size={14} /></span>{/if}
      <span class="s-name"
        ><span>A phone wants to join your account</span><small data-testid="phone-request-line"
          >{phoneLine(asks, now)}</small
        ></span
      >
    </span>
  </div>
  {#key asks.pairing}
    <AccountApproval
      phone
      pairing={asks.pairing}
      {busy}
      blocked={chordAccount.phoneJustAsked}
      submit={(digits) => void addPhone(digits)}
      decline={() => void phoneNotMe()}
    />
  {/key}
  {#if ask !== null}
    <KeyPasswordAsk {ask} />
  {/if}
{:else if phone !== null && told !== null}
  <div class="s-row" data-testid="phone-said" data-status={phone.status}>
    <span class="who" role="status">
      {#if icon}<span class="ic {told.icon}"
          ><AccountGlyph name={told.icon === "warn" ? "caution" : told.icon} size={14} /></span
        >{/if}
      <span class="s-name"><span>{told.title}</span><small>{told.body}</small></span>
    </span>
    {#if !offerOpen}
      <div class="s-ctl">
        {#each told.buttons as button (button)}
          <button
            class={["s-btn", { pri: button === "makeNewKey" }]}
            onclick={() => press(button)}
            aria-disabled={busy}
            data-testid="phone-said-button"
            data-button={button}>{BUTTONS[button]}</button
          >
        {/each}
      </div>
    {/if}
  </div>
  {#if offerOpen}
    <HostOpenAsk lead="The phone can open this machine once you let it." cancelWords="Not now" cancel={declineHosting} />
  {/if}
{/if}
{#if error !== null && (asks !== null || told !== null)}
  <p class="bad" role="alert" data-testid="phone-error">{error}</p>
{/if}

<style>
  .who {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .who .s-name > span {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .ic {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
  }

  .ic.accent,
  .ic.turning {
    color: var(--accent);
  }

  .ic.check {
    color: var(--add);
  }

  .ic.warn,
  .ic.info {
    color: var(--dormant);
  }

  .bad {
    margin: 0;
    padding: 8px 14px 10px;
    font-size: 12px;
    line-height: 1.45;
    color: var(--del);
  }
</style>
