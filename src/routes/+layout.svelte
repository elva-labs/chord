<script lang="ts">
  import "@fontsource/ibm-plex-sans/400.css";
  import "@fontsource/ibm-plex-sans/500.css";
  import "@fontsource/ibm-plex-sans/600.css";
  import "@fontsource/ibm-plex-mono/400.css";
  import "@fontsource/ibm-plex-mono/400-italic.css";
  import "@fontsource/ibm-plex-mono/500.css";
  import "@fontsource/ibm-plex-mono/700.css";
  import "@fontsource/ibm-plex-mono/700-italic.css";
  import "@fontsource/inter/400.css";
  import "@fontsource/inter/500.css";
  import "@fontsource/inter/600.css";
  import "@fontsource/jetbrains-mono/400.css";
  import "@fontsource/jetbrains-mono/400-italic.css";
  import "@fontsource/jetbrains-mono/500.css";
  import "@fontsource/jetbrains-mono/700.css";
  import "@fontsource/jetbrains-mono/700-italic.css";
  import "@fontsource/archivo/600.css";
  import "@fontsource/archivo/700.css";
  import "$lib/styles/tokens.css";
  import "$lib/styles/palettes.css";
  import "$lib/styles/fonts.css";
  import "$lib/styles/looks.css";
  import "$lib/styles/background.css";
  import "$lib/styles/settings.css";

  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { loadTheme } from "$lib/theme.svelte";
  import { loadKeys } from "$lib/keys.svelte";
  import { loadHooks, startChecks } from "$lib/hook.svelte";
  import { followSettings } from "$lib/preferences.svelte";
  import { loadUserStyles } from "$lib/userStyles.svelte";
  import { chordAccount, followChordAccount } from "$lib/chordAccount.svelte";
  import { loadLayout } from "$lib/layout.svelte";
  import { loadCompact } from "$lib/compact.svelte";
  import { loadWrap } from "$lib/wrap.svelte";
  import { loadTextSize } from "$lib/textSize.svelte";
  import { smallWindow } from "$lib/desktopSnapshot";
  import { onStorageTrouble } from "$lib/windowStorage";
  import { sayError } from "$lib/flash.svelte";
  import { loadStarted, watchStops } from "$lib/conductor.svelte";
  import { tellPluginsOfSessions } from "$lib/sessionsTold.svelte";
  import { followSetting } from "$lib/sessionMoves.svelte";
  import { countConversations } from "$lib/firstConversations";
  import { followSessionStore, followWaiting, loadRemembered, sessions } from "$lib/sessions.svelte";
  import { followGoals } from "$lib/goals.svelte";
  import { loadUsed } from "$lib/projects.svelte";
  import { beginWatch } from "$lib/pageWatch.svelte";
  import { appEnding, recoveryImages, recoverySnapshot, reopen, restoreDesktop, settleWhen } from "$lib/reopen.svelte";
  import { repairMedia } from "$lib/media.svelte";
  import { core } from "$lib/core";
  import { followClients } from "$lib/clients.svelte";
  import { dirKnown } from "$lib/orchestratorFolder.svelte";
  import { chatsKnown } from "$lib/chats.svelte";
  import { listenIntegrated } from "$lib/integrated.svelte";
  import { followClones } from "$lib/cloneJobs.svelte";
  import { cloneFinished } from "$lib/remote.svelte";
  import { followOpenRequests, restore, workspace } from "$lib/workspace.svelte";
  import { followTabStops } from "$lib/tabStops";
  import { followStrayKeys } from "$lib/strayKeys";

  let { children } = $props();

  const notificationsEnabled = $derived(chordAccount.overview.notificationsEnabled === true);
  $effect(() => {
    if (!notificationsEnabled || !window.__TAURI_INTERNALS__) return;
    const controller = new AbortController();
    const { signal } = controller;
    void invoke<boolean>("needs_notification_input").then((needed) => {
      if (!needed || signal.aborted) return;
      let last = -Infinity;
      const input = (event: Event) => {
        const now = performance.now();
        if (!event.isTrusted || now - last < 1000) return;
        last = now;
        void invoke("notification_input");
      };
      for (const type of ["keydown", "pointerdown", "pointermove", "wheel"]) {
        window.addEventListener(type, input, { capture: true, passive: true, signal });
      }
    }).catch(console.error);
    return () => controller.abort();
  });

  onMount(() => {
    // The welcome and About are small windows of their own: they take the
    // look and nothing of the workspace.
    if (smallWindow(location.pathname)) {
      loadTheme();
      return;
    }
    // The window's own copies first, so the first frame is painted as the
    // last one was; the core's settings follow as soon as it answers. The
    // hooks are read before the workspace is, which is what tells a fresh
    // install from a setup that predates the hooks choice.
    loadTheme();
    loadKeys();
    loadHooks();
    loadUserStyles();
    loadLayout();
    loadCompact();
    loadWrap();
    loadTextSize();
    onStorageTrouble((trouble, setAside) =>
      sayError(
        {
          full: "The window's storage is full, so what changes now is not kept after a restart.",
          unsaved: "Chord could not save what it remembers of your sessions. It tries again while it is open.",
          unread:
            "Chord could not read what it remembers of your sessions and started without it. Quit and open Chord to try again.",
          damaged: `Chord's file of what it remembers of your sessions was damaged. It is kept as ${setAside}, and Chord began a new one.`,
          gone: "Chord's file of what it remembers of your sessions was missing, so Chord began a new one.",
        }[trouble],
      ),
    );
    loadRemembered();
    // What waits on the user is kept as it changes, so it comes back after
    // a quit or a crash.
    const stopWaiting = followWaiting();
    loadUsed();
    loadStarted();
    // Tab reaches every control in WebKit as it does elsewhere.
    const stopTabStops = followTabStops();
    const stopStops = watchStops();
    // The plugins hear a session's name and starter as they change.
    const stopTelling = tellPluginsOfSessions();
    // No key types its own name into a field.
    const stopStray = followStrayKeys();
    // The open sessions move when the setting of how their agent's
    // sessions run is switched.
    const stopMoves = followSetting();
    let closed = false;
    let stopSettings = () => {};
    void followSettings().then((stop) => {
      if (closed) stop();
      else stopSettings = stop;
    });
    // The Chord account, as the core tells it.
    let stopAccount = () => {};
    void followChordAccount().then((stop) => {
      if (closed) stop();
      else stopAccount = stop;
    });
    // The sessions that were open come back into the projects on this
    // machine, and only then are the folders asked for from outside opened
    // in front. A project on another machine brings its sessions back when
    // it arrives; nothing here waits for it.
    let stopReopen = () => {};
    // The integrated sessions' events are listened to before any session
    // comes back, so one the core still runs after a reload misses none.
    let stopIntegrated = () => {};
    const listening = listenIntegrated().then((stop) => {
      if (closed) stop();
      else stopIntegrated = stop;
    });
    // The core's session store loads before open rows come back so names and
    // tokens from `sessions.json` are already in place when rows reopen.
    let stopSessionStore = () => {};
    // Goal events are listened to before the store loads, so a change made
    // meanwhile is heard as well as its snapshot.
    let stopGoals = () => {};
    void followGoals().then(
      (stop) => {
        if (closed) stop();
        else stopGoals = stop;
      },
      () => {},
    );
    const sessionStoreReady = followSessionStore(repairMedia).then((stop) => {
      if (closed) stop();
      else {
        stopSessionStore = stop;
        return restoreDesktop().catch(() => console.warn("Could not restore open sessions"));
      }
    });
    void sessionStoreReady.then(() => {
      if (!closed) countConversations(sessions.all.length > 0 || Object.values(sessions.mine).some((ids) => ids.length > 0));
    }, () => {});
    // The projects the window opened with are asked about together: those
    // on this machine when they are in, and each other machine's when its
    // projects have arrived or been given up.
    const open = () => workspace.open.map((project) => project.path);
    let arrivals: ReadonlyMap<string, Promise<void>> = new Map();
    // As the app ends, the record of what ran keeps what it was as the
    // end began, while the sessions the app stops end.
    let stopEnding = () => {};
    void core()
      .onAppEnding(appEnding)
      .then(
        (stop) => {
          if (closed) stop();
          else stopEnding = stop;
        },
        () => {},
      );
    const recovery = beginWatch(recoverySnapshot, recoveryImages).catch(() => null);
    const restored = Promise.all([restore(), listening, sessionStoreReady, recovery]).then(([arriving, , , saved]) => {
      arrivals = arriving;
      if (!closed) stopReopen = reopen(arrivals, dirKnown, chatsKnown, saved);
    });
    const startHooks = () => startChecks(open, arrivals);
    void restored.then(startHooks, startHooks);
    // The start is settled however the restore ends, so the terminal panel
    // never waits on it for good.
    void settleWhen(restored);
    const stopOpening = followOpenRequests(restored);
    const stopClones = restored.then(() => followClones(cloneFinished));
    // Local rows come first. The client follower waits separately for
    // each remote machine's rows while offline machines hold nothing up.
    let stopClients = () => {};
    void followClients(restored, () => arrivals).then((stop) => {
      if (closed) stop();
      else stopClients = stop;
    });
    return () => {
      closed = true;
      stopSettings();
      stopSessionStore();
      stopGoals();
      stopAccount();
      stopStops();
      stopTelling();
      stopStray();
      stopMoves();
      stopOpening();
      void stopClones.then(stop => stop());
      stopReopen();
      stopEnding();
      stopClients();
      stopIntegrated();
      stopTabStops();
      stopWaiting();
    };
  });
</script>

{@render children()}
