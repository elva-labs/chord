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
  import "$lib/styles/background.css";
  import "./app.css";
  import { demo, strip, visit } from "./demo/demo.svelte";
  import DemoSettings from "./demo/DemoSettings.svelte";
  import Strip from "./demo/Strip.svelte";
  import { draft } from "./newSession.svelte";
  import NewSession from "./pages/NewSession.svelte";
  import PushedBar from "./pairing/PushedBar.svelte";
  import { offers } from "./platform";
  import { followAppearance } from "./appearance.svelte";
  import { countSessions, followHints, hints, notificationsKnown } from "./hints.svelte";

  import { onMount, untrack } from "svelte";
  import CheckDigits from "./pages/CheckDigits.svelte";
  import Conversation from "./pages/Conversation.svelte";
  import Finishing from "./pages/Finishing.svelte";
  import Locked from "./pages/Locked.svelte";
  import NoScreenLock from "./pages/NoScreenLock.svelte";
  import Page from "./pages/Page.svelte";
  import Scan from "./pages/Scan.svelte";
  import Notifications from "./pages/Notifications.svelte";
  import { followNotices, notice } from "./notifications.svelte";
  import Settings from "./pages/Settings.svelte";
  import Sessions from "./pages/Sessions.svelte";
  import Stuck from "./pages/Stuck.svelte";
  import TypedCode from "./pages/TypedCode.svelte";
  import Unavailable from "./pages/Unavailable.svelte";
  import Welcome from "./pages/Welcome.svelte";
  import { followGate, lock } from "./gate.svelte";
  import { endDemo, followPairing, pairing } from "./pairing.svelte";
  import { phone } from "./phone";
  import { followCommands } from "./commands.svelte";
  import { clearOutboxes, followOutgoing, outgoing } from "./outbox.svelte";
  import { current, followHistory, route, startAtRoot, startup } from "./route.svelte";
  import { capturePlace, closeUnder, forgetPlace, lockPlace, placeRecord, placeShown, restorePlace, savePlace, screenUsed } from "./place.svelte";
  import { restTaps } from "./rest";
  import { followScreen, showStrip } from "./screen.svelte";
  import { accountCopy, followSettings, forgetSettings } from "./settings.svelte";
  import { display, followSessions, following } from "./sessions.svelte";
  import { loadStage } from "./stage.svelte";
  import { closeTalk } from "./talk.svelte";

  onMount(() => {
    const stops = [followScreen(phone()), followGate(phone()), followHistory(), startAtRoot()];
    return () => stops.forEach((stop) => stop());
  });

  const sample = $derived(demo() !== null);
  const open = $derived(lock.state === "open" || (sample && lock.state === "no-screen-lock"));

  $effect(() => {
    showStrip(sample);
  });

  $effect(() => {
    if (sample && (route.stack.length === 1 || (visit.withoutLock && lock.state !== "no-screen-lock"))) untrack(endDemo);
  });

  // What the app says is asked for only once it is open; until then Rust
  // refuses it, and tells no sessions list or pairing. Each time it opens
  // both are asked for anew, since they may have changed while the app was
  // locked.
  $effect(() => {
    if (!open) return;
    const leave = () => untrack(() => display.leave(following.list));
    const resume = () => {
      if (document.visibilityState === "visible") untrack(() => display.resume());
      else leave();
    };
    resume();
    document.addEventListener("visibilitychange", resume);
    if (!sample) void loadStage(phone());
    const unfollowPairing = followPairing(phone());
    const controller = new AbortController();
    let stop = () => {};
    void followSessions(phone(), controller.signal).then((unfollow) => {
      if (controller.signal.aborted) unfollow();
      else stop = unfollow;
    });
    return () => {
      leave();
      document.removeEventListener("visibilitychange", resume);
      controller.abort();
      stop();
      unfollowPairing();
    };
  });

  $effect(() => {
    if (open && pairing.view.state === "paired") return followAppearance(phone());
  });

  $effect(() => {
    if (open && pairing.view.state === "paired") return untrack(() => followHints(phone()));
  });
  $effect(() => {
    if (!sample) countSessions(following.list);
  });
  $effect(() => {
    if (hints.known && accountCopy.data?.notifications?.choices.on) untrack(notificationsKnown);
  });

  /** Which account Settings are read for, none while there is none to read. */
  const account = $derived(open && pairing.view.state === "paired" && following.list?.inAccount ? (pairing.view.account ?? 0) : null);
  $effect(() => {
    if (account !== null) return untrack(() => followSettings(phone()));
  });

  const paired = $derived(pairing.view);
  /** The app has not said yet where the pairing stands, or a paired phone
      has no sessions list yet. */
  const asking = $derived(
    (paired.state === "paired" && following.list?.inAccount === true && (!outgoing.ready || !accountCopy.ready)) || paired.state === "starting" || (paired.state === "paired" && following.list === null && !following.failed),
  );
  const follows = $derived(following.list?.inAccount === true);
  $effect(() => {
    if (open && paired.state === "paired" && follows) {
      return untrack(() => {
        const stops = [followOutgoing(phone(), () => following.list), followCommands(phone(), () => following.list)];
        return () => { for (const stop of stops) stop(); };
      });
    }
  });
  let wasLocked = false;
  $effect.pre(() => {
    const locked = lock.state === "locked";
    untrack(() => {
      if (wasLocked && lock.state === "open") restTaps("lock");
      wasLocked = locked;
      if (locked) capturePlace(true);
      lockPlace(locked);
      if (locked) keep();
    });
  });
  // Only a new web view needs to rebuild history. An explicit tap takes
  // precedence, including one waiting behind the unlock prompt.
  let started = $state(false);
  const device = $derived(accountCopy.data?.devices.find(d => d.current)?.id ?? null);
  $effect.pre(() => {
    if (sample) return;
    if (lock.state === "no-screen-lock" || paired.state === "unpaired" || following.list?.inAccount === false) {
      forgetPlace();
      return;
    }
    if (started || !open || !follows || asking || startup.rewinding || paired.state !== "paired") return;
    started = true;
    // A notification can have ended on the list with a message meanwhile.
    untrack(() => {
      if (!window.ChordSystem?.pendingNotice?.() && !notice.message) restorePlace(device);
    });
  });
  const keeps = $derived(started && !sample && follows && paired.state === "paired" && !asking && !notice.resolving && (open || lock.state === "locked"));
  function keep() {
    if (keeps) savePlace(device);
  }
  // Another screen, file, sheet or picture is written at once, as is what
  // hides or locks the app. Positions are written every 300 ms while they
  // change.
  const showing = $derived(keeps ? placeShown(device) : null);
  $effect(() => {
    if (showing !== null) untrack(keep);
  });
  let writing: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    if (!keeps) return;
    void placeRecord(device);
    if (lock.state === "locked" || document.hidden) return untrack(keep);
    writing ??= setTimeout(() => { writing = undefined; keep(); }, 300);
  });
  onMount(() => () => clearTimeout(writing));
  $effect(() => {
    const leaving = () => {
      if (document.hidden) capturePlace(false);
      keep();
    };
    const gone = () => { capturePlace(false); keep(); };
    document.addEventListener("visibilitychange", leaving);
    window.addEventListener("pagehide", gone);
    return () => {
      document.removeEventListener("visibilitychange", leaving);
      window.removeEventListener("pagehide", gone);
    };
  });
  $effect(() => {
    if (!open) return;
    window.addEventListener("pointerdown", screenUsed, true);
    window.addEventListener("keydown", screenUsed, true);
    return () => {
      window.removeEventListener("pointerdown", screenUsed, true);
      window.removeEventListener("keydown", screenUsed, true);
    };
  });
  $effect(() => {
    if (route.stack.length > 1) untrack(closeUnder);
  });
  $effect.pre(()=>{
    if(!sample && open && paired.state==="paired" && follows && !asking)return untrack(()=>followNotices(phone()));
  });
  $effect(() => {
    if (!open || !outgoing.ready) return;
    const machines = following.list?.machines ?? [];
    untrack(() => {
      for (const host of machines) draft.current.creation.follow(host, following.list?.sessions);
    });
  });
  const top = $derived(current());

  // The conversation followed is let go once no screen shows it; while the
  // app is locked over it, it is kept to catch up.
  $effect(() => {
    if (top.screen !== "session") closeTalk();
  });

  // Nothing of a conversation, nor what was written to one, is kept once
  // the phone has no screen lock or follows no account.
  $effect(() => {
    if (sample) return;
    if (lock.state !== "no-screen-lock" && (following.list === null || follows)) return;
    closeTalk();
    clearOutboxes();
    forgetSettings();
  });
</script>

{#if sample && !strip.inDialog}
  <Strip leave={endDemo} />
{/if}

{#if open && (asking || notice.resolving)}
  <Page testid="starting">{outgoing.error ?? ""}</Page>
{:else if open && paired.state === "joined"}
  <CheckDigits digits={paired.digits} desktop={paired.desktop} name={paired.phone} trouble={paired.trouble} />
{:else if open && paired.state === "confirm"}
  <Finishing trouble={false} confirm />
{:else if open && paired.state === "finishing"}
  <Finishing trouble={paired.trouble} />
{:else if open && paired.state === "cancelling"}
  <Finishing trouble={false} cancelling />
{:else if open && paired.state === "stuck"}
  <Stuck trouble={paired.trouble} />
{:else if open && paired.state !== "paired" && top.screen === "scan"}
  <Scan />
{:else if open && paired.state !== "paired" && top.screen === "code"}
  <TypedCode />
{:else if open && paired.state !== "paired"}
  <Welcome />
{:else if open && top.screen === "notifications"}
  <Notifications />
{:else if open && top.screen === "settings"}
  {#if sample}
    <DemoSettings notifications={offers().notifications} leave={endDemo}>
      {#snippet bar()}<PushedBar title="Settings" />{/snippet}
    </DemoSettings>
  {:else}
    <Settings />
  {/if}
{:else if open && top.screen === "new"}
  <NewSession />
{:else if open && top.screen === "session"}
  {#key JSON.stringify([top.machine, top.token])}
    <Conversation first={top.first} notice={top.notice} machine={top.machine} token={top.token} unsent={top.unsent} />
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
  <Page testid="starting">{outgoing.error ?? ""}</Page>
{/if}
