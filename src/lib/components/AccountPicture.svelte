<script lang="ts">
  import { initials } from "$lib/chordAccount.svelte";

  /** The account's GitHub picture in a circle, or the initials of its
      name, else of its login, where there is no picture or it does not
      load. */
  let {
    login,
    name = null,
    picture,
    size = 16,
    testid,
  }: { login: string | null; name?: string | null; picture: string | null; size?: number; testid?: string } =
    $props();

  /** The picture that failed to load, so a new one is tried again. */
  let failed = $state<string | null>(null);
  let shown = $derived(picture !== null && picture !== failed ? picture : null);
</script>

<span
  class="picture"
  style:width="{size}px"
  style:height="{size}px"
  style:font-size="{Math.round(size * 0.4)}px"
  data-testid={testid}
>
  {#if shown !== null}
    <img src={shown} alt="" width={size} height={size} onerror={() => (failed = shown)} />
  {:else}
    <span aria-hidden="true">{initials(name ?? login)}</span>
  {/if}
</span>

<style>
  .picture {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    border-radius: 50%;
    background: linear-gradient(135deg, #f28db6, #7f6bd6);
    color: #fff;
    font-family: var(--chrome);
    font-weight: 700;
    line-height: 1;
    letter-spacing: 0;
  }

  img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
</style>
