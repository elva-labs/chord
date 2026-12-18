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
  import Conversation from "./pages/Conversation.svelte";
  import Locked from "./pages/Locked.svelte";
  import NoScreenLock from "./pages/NoScreenLock.svelte";
  import Page from "./pages/Page.svelte";
  import Sessions from "./pages/Sessions.svelte";
  import Unavailable from "./pages/Unavailable.svelte";
  import Welcome from "./pages/Welcome.svelte";
  import { followGate, lock } from "./gate.svelte";
  import { phone } from "./phone";
  import { clearOutboxes } from "./outbox.svelte";
  import { current, followHistory } from "./route.svelte";
  import { followScreen } from "./screen.svelte";
  import { followSessions, following } from "./sessions.svelte";
  import { loadStage } from "./stage.svelte";
  import { closeTalk } from "./talk.svelte";

  onMount(() => {
    const stops = [followScreen(phone()), followGate(phone()), followHistory()];
    return () => stops.forEach((stop) => stop());
  });

  const open = $derived(lock.state === "open");

  // What the app says is asked for only once it is open; until then Rust
  // refuses it, and tells no sessions list. Each time it opens the list is
  // asked for anew, since it may have changed while the app was locked.
  $effect(() => {
    if (!open) return;
    void loadStage(phone());
    let gone = false;
    let stop = () => {};
    void followSessions(phone()).then((unfollow) => {
      if (gone) unfollow();
      else stop = unfollow;
    });
    return () => {
      gone = true;
      stop();
    };
  });

  /** The app has not said yet whether the phone follows an account. */
  const asking = $derived(following.list === null && !following.failed);
  /** A phone that follows no account yet shows Welcome. */
  const follows = $derived(following.list?.inAccount === true);
  const top = $derived(current());

  // The conversation followed is let go once no screen shows it; while the
  // app is locked over it, it is kept to catch up.
  $effect(() => {
    if (top.screen !== "session") closeTalk();
  });

  // Nothing of a conversation, nor what was written to one, is kept once
  // the phone has no screen lock or follows no account.
  $effect(() => {
    if (lock.state !== "no-screen-lock" && (following.list === null || follows)) return;
    closeTalk();
    clearOutboxes();
  });
</script>

{#if open && asking}
  <Page testid="starting">{""}</Page>
{:else if open && !follows}
  <Welcome />
{:else if open && top.screen === "session"}
  {#key JSON.stringify([top.machine, top.token])}
    <Conversation machine={top.machine} token={top.token} />
  {/key}
{:else if open}
  <Sessions />
{:else if lock.state === "locked"}
  <Locked />
{:else if lock.state === "no-screen-lock"}
  <NoScreenLock />
{:else if lock.state === "unavailable"}
  <Unavailable />
{:else}
  <Page testid="starting">{""}</Page>
{/if}
