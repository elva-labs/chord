<script lang="ts">
  import { onMount, untrack, type Snippet } from "svelte";
  import ZoomImage from "./ZoomImage.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { demo, strip } from "../demo/demo.svelte";
  import Strip from "../demo/Strip.svelte";
  import { endDemo } from "../pairing.svelte";
  import { covered } from "../route.svelte";

  import { whole, MissingHistoryImage } from "$lib/historyImages";
  import { pictureOf, UNSHOWABLE } from "../pictures";
  import { accountPhone, phone, words } from "../phone";
  import type { IntegratedImage } from "../core";
  import type { Position } from "../place.svelte";

  let { gone, reason, reached, image, thumbnail, point, online, close }: {
    /** The way on where the picture cannot come back, and why. */ gone?: Snippet; reason?: string;
    image?: IntegratedImage; thumbnail?: string; /** How far the picture has come. */ reached: (state: "opening" | "waiting" | "shown") => void; point: Position; online: boolean; close: () => void;
  } = $props();
  let full = $state<string>();
  let status = $state<string>();
  $effect(() => {
    if (full) return;
    const source = image;
    untrack(() => reached(source ? "opening" : "waiting"));
    if (!source) { status = "Image unavailable."; return; }
    const scope = accountPhone(phone());
    const connected = online;
    const controller = new AbortController();
    const { signal } = controller;
    let timer: ReturnType<typeof setTimeout>;
    let delay = 1000;
    status = "Loading image…";
    async function read(image: IntegratedImage) {
      try {
        const part = image.picture ? await pictureOf(scope, image, true, connected, signal)
          : thumbnail || (!connected && !image.data) ? null : await whole(image);
        if (signal.aborted) return;
        if (part) full = `data:${part.mediaType};base64,${part.data}`;
        else reached("waiting");
        status = part || (!image.picture && thumbnail) ? undefined : "Image unavailable while offline.";
      } catch (error) {
        if (signal.aborted) return;
        reached("waiting");
        if (error instanceof MissingHistoryImage) status = "Gone from computer.";
        else if (words(error) === UNSHOWABLE) status = "This image can’t be shown.";
        else {
          status = "Trying again…";
          timer = setTimeout(() => void read(image), delay);
          delay = Math.min(delay * 2, 60000);
        }
      }
    }
    void read(source);
    return () => { controller.abort(); clearTimeout(timer); };
  });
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
  {#if full || thumbnail}<ZoomImage {point} src={full ?? thumbnail!} shown={full ? () => reached("shown") : undefined} alt="Full size attachment" />{/if}
  <button aria-label="Close image" onclick={close} data-testid="close-image"><Icon name="x" size={22} /></button>
  {#if demo()}<Strip leave={endDemo} />{/if}
  {#if gone && !full && !thumbnail}
    <div class="gone"><span role="status">{reason}</span>{@render gone()}</div>
  {:else if status}<p role="status">{status}</p>{/if}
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
  .gone {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    padding: 0 30px;
    text-align: center;
    overflow-wrap: anywhere;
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
