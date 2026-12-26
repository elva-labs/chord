<script lang="ts">
  import { hosting, setOpen, thisKind } from "$lib/hosting.svelte";

  /**
   * The question before this machine lets the account's other machines open
   * it, with what that allows: under its switch in Settings › Your
   * machines, and once a phone was added while the switch is off. Turning
   * it on answers `done`; a failure is said here and leaves it off.
   */

  let {
    lead = null,
    brief = false,
    cancelWords = "Cancel",
    cancel,
    done = () => {},
  }: { lead?: string | null; brief?: boolean; cancelWords?: string; cancel: () => void; done?: () => void } = $props();

  let kind = $derived(thisKind());

  async function turnOn() {
    await setOpen(true);
    if (hosting.open) done();
  }
</script>

<div class="s-inset" data-testid="host-open-ask">
  <p>
    {#if lead !== null}{lead}{/if}
    <b>Use this machine from my others?</b>
    {#if brief}
      Your other machines and phones can see sessions, start work, run commands and change files here.
    {:else}
      Any machine signed in to your Chord account can then start sessions here, run commands and read and change files,
      as you can at this keyboard. It is reached only while Chord runs here and the {kind} is awake. You can close a
      machine's connection here at any time.
    {/if}
  </p>
  {#if hosting.error !== null}<p class="bad" role="alert" data-testid="host-open-error">{hosting.error}</p>{/if}
  <div class="s-line">
    <span class="grow"></span>
    <button
      class="s-btn"
      onclick={() => {
        hosting.error = null;
        cancel();
      }}
      data-testid="host-open-cancel">{cancelWords}</button
    >
    <button class="s-btn pri" onclick={() => void turnOn()} disabled={hosting.changing} data-testid="host-open-confirm"
      >Turn on</button
    >
  </div>
</div>

<style>
  .grow {
    flex: 1;
    min-width: 0;
  }

  .bad {
    color: var(--del);
  }
</style>
