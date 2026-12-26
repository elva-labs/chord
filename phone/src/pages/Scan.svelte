<script lang="ts">
  /**
   * The camera, pushed over Welcome. The scanner draws the camera behind
   * the page, so the page is see-through while this screen is up, apart
   * from its top bar and the words and the way out at its foot. Leaving it
   * puts the camera away.
   */
  import { onMount } from "svelte";
  import "../pairing/pairing.css";
  import PushedBar from "../pairing/PushedBar.svelte";
  import { phone } from "../phone";
  import { leaveScan } from "../pairing.svelte";
  import { home, replace } from "../route.svelte";

  onMount(() => {
    const root = document.documentElement;
    root.classList.add("scanning");
    const hidden = () => {
      if (document.visibilityState !== "hidden") return;
      leaveScan(phone());
      home();
    };
    document.addEventListener("visibilitychange", hidden);
    return () => {
      document.removeEventListener("visibilitychange", hidden);
      root.classList.remove("scanning");
      leaveScan(phone());
    };
  });

  function typeInstead() {
    leaveScan(phone());
    replace({ screen: "code" });
  }
</script>

<main class="scan" data-testid="scan">
  <PushedBar title="Add this phone" />
  <div class="viewfinder" data-testid="viewfinder">
    <div class="frame" aria-hidden="true"><i></i><i></i><i></i><i></i></div>
    <p class="say">Point at the code on your desktop</p>
  </div>
  <div class="under">
    <p>On your desktop open <b>Settings › Your machines › Add a computer, server or phone…</b>.</p>
    <button class="pair-btn" data-testid="type-instead" onclick={typeInstead}>Type the pairing code instead</button>
  </div>
</main>

<style>
  :global(html.scanning),
  :global(html.scanning body) {
    background: transparent;
  }

  .scan {
    display: flex;
    flex-direction: column;
    min-height: 100vh;
    min-height: 100dvh;
    color: var(--ink);
  }

  .viewfinder {
    position: relative;
    flex: 1;
    min-height: 300px;
  }

  .frame {
    position: absolute;
    left: 50%;
    top: 44%;
    translate: -50% -50%;
    width: 236px;
    height: 236px;
  }

  .frame i {
    position: absolute;
    width: 34px;
    height: 34px;
    border: 3px solid #fff;
    filter: drop-shadow(0 1px 2px rgb(0 0 0 / 0.5));
  }

  .frame i:nth-child(1) {
    left: 0;
    top: 0;
    border-right: 0;
    border-bottom: 0;
    border-radius: 12px 0 0 0;
  }

  .frame i:nth-child(2) {
    right: 0;
    top: 0;
    border-left: 0;
    border-bottom: 0;
    border-radius: 0 12px 0 0;
  }

  .frame i:nth-child(3) {
    left: 0;
    bottom: 0;
    border-right: 0;
    border-top: 0;
    border-radius: 0 0 0 12px;
  }

  .frame i:nth-child(4) {
    right: 0;
    bottom: 0;
    border-left: 0;
    border-top: 0;
    border-radius: 0 0 12px 0;
  }

  .say {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 18px;
    margin: 0;
    text-align: center;
    color: #fff;
    font-size: 15px;
    text-shadow: 0 1px 3px rgb(0 0 0 / 0.6);
  }

  .under {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 16px calc(var(--inset-right) + 18px) calc(var(--inset-bottom) + 16px) calc(var(--inset-left) + 18px);
    background: var(--bg);
  }

  .under p {
    margin: 0;
    color: var(--ink-2);
    font-size: 14px;
  }

  .under b {
    color: var(--ink);
    font-weight: 600;
  }
</style>
