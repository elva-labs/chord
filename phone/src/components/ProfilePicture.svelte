<script lang="ts">
  /** The account's picture, or `fallback` where there is none or it does
      not load. */
  import type { Snippet } from "svelte";
  let { picture, fallback }: { picture: string | null; fallback: Snippet } = $props();
  let broken = $state<string | null>(null);
</script>

{#if picture && picture !== broken}
  <img src={picture} alt="" decoding="sync" onerror={() => (broken = picture)} />
{:else}
  {@render fallback()}
{/if}

<style>
  img {
    width: 100%;
    height: 100%;
    border-radius: 50%;
    object-fit: cover;
  }
</style>
