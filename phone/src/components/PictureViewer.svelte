<script lang="ts">
  import { onMount } from "svelte";
  import ZoomImage from "./ZoomImage.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { demo, strip } from "../demo/demo.svelte";
  import Strip from "../demo/Strip.svelte";
  import { endDemo } from "../pairing.svelte";
  import { covered } from "../route.svelte";

  let { src, status, close }: { src: string; status: string | null; close: () => void } = $props();
  let dialog: HTMLDialogElement;

  onMount(() => {
    const uncover = covered(close);
    dialog.showModal();
    strip.inDialog = demo() !== null;
    return () => {
      strip.inDialog = false;
      dialog.close();
      uncover();
    };
  });
</script>

<dialog bind:this={dialog} aria-label="Sent image" data-testid="picture-viewer"
  oncancel={(event) => { event.preventDefault(); close(); }}>
  <ZoomImage {src} alt="Full size attachment" />
  <button aria-label="Close image" onclick={close} data-testid="close-image"><Icon name="x" size={22} /></button>
  {#if demo()}<Strip leave={endDemo} />{/if}
  {#if status}<p role="status">{status}</p>{/if}
</dialog>

<style>
  dialog {
    position: fixed;
    inset: 0;
    width: 100%;
    height: 100%;
    max-width: none;
    max-height: none;
    padding: 0;
    margin: 0;
    border: 0;
    overflow: hidden;
    background: #101113;
    color: white;
    touch-action: none;
    user-select: none;
    -webkit-touch-callout: none;
  }
  button, p {
    position: absolute;
    background: #17181bd9;
    color: white;
    border-radius: 24px;
  }
  button {
    display: grid;
    place-items: center;
    top: calc(var(--inset-top) + 10px);
    right: calc(var(--inset-right) + 12px);
    width: 48px;
    height: 48px;
    border: 1px solid #ffffff36;
  }
  p {
    bottom: calc(var(--inset-bottom) + 12px);
    left: 50%;
    transform: translateX(-50%);
    width: max-content;
    max-width: 90%;
    padding: 8px 14px;
    font-size: 13px;
  }
</style>
