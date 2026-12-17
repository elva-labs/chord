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
  import Welcome from "./pages/Welcome.svelte";
  import { phone } from "./phone";
  import { followScreen } from "./screen.svelte";
  import { loadStage } from "./stage.svelte";

  onMount(() => {
    const stop = followScreen(phone());
    void loadStage(phone());
    return stop;
  });
</script>

<Welcome />
