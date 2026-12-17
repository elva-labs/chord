<script lang="ts">
  import "@fontsource/archivo/600.css";
  import "@fontsource/archivo/700.css";
  import "@fontsource/ibm-plex-sans/400.css";
  import "@fontsource/ibm-plex-sans/500.css";
  import "@fontsource/ibm-plex-sans/600.css";
  import "@fontsource/ibm-plex-mono/400.css";
  import "$lib/styles/tokens.css";
  import "$lib/styles/palettes.css";
  import "$lib/styles/fonts.css";
  import "$lib/styles/looks.css";
  import "./app.css";

  import { onMount } from "svelte";
  import Locked from "./pages/Locked.svelte";
  import NoScreenLock from "./pages/NoScreenLock.svelte";
  import Page from "./pages/Page.svelte";
  import Unavailable from "./pages/Unavailable.svelte";
  import Welcome from "./pages/Welcome.svelte";
  import { followGate, lock } from "./gate.svelte";
  import { phone } from "./phone";
  import { followScreen } from "./screen.svelte";
  import { loadStage } from "./stage.svelte";

  onMount(() => {
    const stopScreen = followScreen(phone());
    const stopGate = followGate(phone());
    return () => {
      stopScreen();
      stopGate();
    };
  });

  // What the app says is asked for only once it is open; until then Rust
  // refuses it.
  $effect(() => {
    if (lock.state === "open") void loadStage(phone());
  });
</script>

{#if lock.state === "open"}
  <Welcome />
{:else if lock.state === "locked"}
  <Locked />
{:else if lock.state === "no-screen-lock"}
  <NoScreenLock />
{:else if lock.state === "unavailable"}
  <Unavailable />
{:else}
  <Page testid="starting">{""}</Page>
{/if}
