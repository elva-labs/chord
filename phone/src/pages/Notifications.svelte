<script lang="ts">
  import { rememberScroll } from "../place.svelte";
  import {onMount} from "svelte";
  import BladeMark from "$lib/components/BladeMark.svelte";
  import PushedBar from "../pairing/PushedBar.svelte";
  import {phone} from "../phone";
  import {platformWords} from "../platform";
  import {back} from "../route.svelte";
  import {following,machineName} from "../sessions.svelte";
  import {notificationsKnown} from "../hints.svelte";
  import {noteNotifications} from "../settings.svelte";
  import {notificationStore, channels, kinds, outdated, toggle, type Kind} from "../notifications.svelte";

  const says=platformWords();
  const store=notificationStore(phone());
  const state=store.state;
  const machines=$derived(following.list?.machines ?? []);
  const labels={question:"Asks a question", permission:"Waits for a permission", finished:"Finishes a turn"};
  const enabled=$derived(state.data?.choices.on);
  const noFcm=$derived(state.system.problem==="noFcm");
  const missing=$derived(!state.system.services);
  const old=$derived(state.data===null || state.system.problem==="older");
  const unsupported=$derived(state.data?.unsupported || state.system.problem==="unsupported");
  $effect(() => {
    if (state.data && !state.busy && !state.error) noteNotifications(JSON.parse(JSON.stringify(state.data)));
  });
  // Whoever has been here needs no hint of it.
  $effect(() => notificationsKnown());
  function retry() {
    window.ChordSystem?.retryNotices?.();
    void store.load();
  }
  onMount(()=>{
    store.refresh();
    if (!noFcm) void store.load();
    window.addEventListener("chord-notifications",store.refresh);
    return ()=>window.removeEventListener("chord-notifications",store.refresh);
  });
</script>

{#snippet choice(name:string,label:string,hint:string,on:boolean,disabled:boolean,change:()=>void,status="")}
  <button class={["row", { dim: disabled }]} data-testid="notification-switch" role="switch" aria-label={name} aria-checked={on}
    disabled={disabled || state.busy} onclick={change}>
    {#if status}<span class={["dot", { live: status==="online", stale: status==="update" }]}></span>{/if}
    <span class="label">{label}{#if hint}<small>{hint}</small>{/if}</span>
    <i class={{ on }}></i>
  </button>
{/snippet}
<main {@attach rememberScroll} class="settings" data-testid="notifications">
  <PushedBar title="Notifications"/>
  {#if state.error}
    <p role="alert">Could not load notifications. <button onclick={()=>store.load()}>Try again</button></p>
  {:else if noFcm || missing || old || unsupported || state.data && !enabled}
    <div class="explain" data-testid="notification-explanation">
      <div class="mark"><BladeMark/><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true"><path d="M5 10a7 7 0 0 1 14 0v4l2 3H3l2-3zM10 20q2 3 4 0"/></svg></div>
      {#if noFcm}
        <h1>This build of Chord cannot receive notifications</h1>
        <p>You can follow sessions while Chord is open.</p>
      {:else if missing}
        <h1>Google Play services missing</h1>
        <p>Notifications need Google Play services; sessions update while Chord is open.</p>
      {:else if old}
        <h1>Notifications need a newer account service</h1>
        <p>You can follow sessions while Chord is open. Try again after the account service is updated.</p>
      {:else if unsupported}
        <h1>This service cannot send notifications to this phone</h1>
        <p>You can follow sessions while Chord is open.</p>
      {:else}
        <h1>When a session needs you</h1>
        <p>Get questions, permissions and finished turns on this phone. Your lock screen shows only “A session needs you”. You can choose machines and projects next.</p>
      {/if}
    </div>
    {#if !noFcm && !missing}
      <footer>
        {#if old || unsupported}<button class="primary" onclick={retry}>Try again</button>
        {:else}
          <button class="primary" data-testid="notification-enable" disabled={state.busy} onclick={()=>store.change(c=>c.on=true)}>Turn on notifications</button>
          <button onclick={back}>Not now</button>
        {/if}
      </footer>
    {/if}
  {:else if state.data}
    {const choices = $derived(state.data.choices)}
    <div class="set">
      {#if !state.system.enabled}
        <section class="warning" data-testid="notification-blocked">
          <b>Notifications are off in {says.noticesIn}</b>
          <small>Allow notifications for Chord in {says.noticesIn}. Your choices on this phone are saved.</small>
          <button class="primary" onclick={()=>window.ChordSystem?.noticeSettings?.("")}>{says.openNoticeSettings}</button>
        </section>
      {:else}
        {#each state.system.blocked as kind}
          <section class="warning" data-testid="notification-blocked">
            <b>{channels[kind]} are off in {says.noticesIn}</b>
            <small>Turn on {channels[kind]} in {says.noticesIn} to hear about {kind==="permission"?"permission requests":channels[kind].toLowerCase()}.</small>
            <button class="primary" onclick={()=>window.ChordSystem?.noticeSettings?.(kind)}>{says.openNoticeSettings}</button>
          </section>
        {/each}
        {#if !state.system.blocked.length}
          <p>The same moments your desktop tells you about. {says.pushContents}</p>
        {/if}
      {/if}
      <h3>When a session</h3>
      <section>
        {#each Object.keys(kinds) as key}
          {const kind = $derived(key as Kind)}
          {@render choice(kinds[kind],labels[kind],kind==="finished"?"Only turns you started or answered from here or the desktop":"",choices[kind]!==false,false,()=>store.change(c=>c[kind]=c[kind]===false))}
        {/each}
      </section>
      <small>Quiet for 3 minutes after input on the session’s computer.</small>
      {#if says.notificationDetails}
        <section>
          {@render choice(says.notificationDetails,says.notificationDetails,"Include the question and what the agent showed.",choices.text!==false,false,()=>store.change(c=>c.text=c.text===false))}
        </section>
      {/if}
      <h3>Machines <small>Off for all its projects</small></h3>
      <section>
        {#each machines as machine}
          {const name = $derived(machineName(machine))}
          {const platform = $derived(({macos:"Mac",linux:"Linux",windows:"Windows"} as Record<string,string>)[machine.platform] ?? machine.platform)}
          {const seen = $derived(machine.state==="asleep" && machine.lastSeen ? " since "+new Date(machine.lastSeen*1000).toLocaleTimeString([],{hour:"2-digit",minute:"2-digit"}) : "")}
          {@render choice(name,name,outdated(machine)?`Update Chord on ${name} for notifications`:`${platform} · ${machine.state}${seen}`,!choices.machines.includes(machine.device),outdated(machine),()=>store.change(c=>c.machines=toggle(c.machines,[machine.device])),outdated(machine)?"update":machine.state)}
        {/each}
      </section>
      <h3>Projects</h3>
      <section>
        {#each state.data.projects as project}
          {const machine = $derived(machines.find(m=>m.device===project.host))}
          {#if machine}
            {const off = $derived(choices.machines.includes(project.host))}
            {const muted = $derived(project.ids.some(id=>choices.projects[project.host]?.includes(id)))}
            {@render choice(project.name,project.name,machineName(machine)+(outdated(machine)?" · update required":off?" · its machine is off":""),!muted,off||outdated(machine),()=>store.change(c=>c.projects[project.host]=toggle(c.projects[project.host]??[],project.ids)))}
          {/if}
        {/each}
      </section>
      <section class="disable" data-card>
        <div class="row">
          <span class="label">Notifications on this phone<small>Keeps your choices for next time.</small></span>
          <button data-testid="notification-disable" disabled={state.busy} onclick={()=>store.change(c=>c.on=false)}>Turn off</button>
        </div>
      </section>
    </div>
  {/if}
</main>
<style>
  button {border:none;background:none;color:var(--accent);font-weight:600;min-height:44px}
  .settings {display:flex;flex-direction:column}
  .explain {flex:1;display:grid;justify-items:center;align-content:center;padding:24px;text-align:center}
  .mark {width:72px;position:relative;color:var(--accent)}
  svg {position:absolute;width:32px;right:-6px;bottom:-6px;background:var(--surface);padding:6px;border-radius:50%}
  h1 {font:600 23px var(--chrome);margin:24px 0 0}
  footer {display:grid;gap:8px;padding:24px 24px calc(24px + var(--inset-bottom))}
  .primary {background:var(--accent);color:var(--on-accent,var(--surface));height:48px;border-radius:var(--radius-sm)}
  p {color:var(--ink-2);font-size:15px;line-height:1.5}
  .warning {padding:14px 14px 0;margin-top:12px}
  .warning button {padding:0;width:100%;margin:12px 0}
  .dot {width:9px;height:9px;border-radius:50%;border:1px solid var(--ink-3)}
  .dot.live {background:var(--add);border-color:var(--add)}
  .dot.stale {background:var(--ink-3)}
  .set > p {font-size:14px;margin:2px 4px 4px}
  .set > small {margin:8px 4px}

  .disable { margin-top: 20px; }
  .disable button {
    border-radius: var(--radius, 7px);
    padding: 8px 12px;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--del);
    white-space: nowrap;
  }
  .row {font-weight:500}
  .dim {opacity:.5}
  i {display:block;flex:none;width:40px;padding:3px;border-radius:16px;background:var(--rule-strong)}
  i:before {content:"";display:block;width:18px;height:18px;border-radius:50%;background:white}
  i.on {background:var(--accent)}
  i.on:before {margin-left:auto}
  .settings {
    min-height: 100dvh;
    color: var(--ink);
    background: var(--bg);
  }

  .set {
    padding: 0 calc(var(--inset-right) + 14px) calc(24px + var(--inset-bottom)) calc(var(--inset-left) + 14px);
  }

  h3 {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin: 20px 2px 8px;
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
  }

  section {
    border-radius: var(--card-radius, 12px);
    background: var(--paint-card, var(--surface));
    overflow: hidden;
    box-shadow: var(--card-cast);
  }

  .row {
    display: flex;
    width: 100%;
    gap: 12px;
    align-items: center;
    justify-content: space-between;
    min-height: 52px;
    padding: 9px 14px;
    text-align: left;
    border: 0;
    background: none;
    color: inherit;
    font-size: 15px;
  }

  .row + .row {
    border-top: 1px solid var(--rule);
  }

  .row > .label {
    overflow-wrap:anywhere;
    flex: 1;
  }

  small {
    display: block;
    color: var(--ink-2);
    font-size: 13px;
    line-height: 1.4;
    margin-top: 3px;
  }

  h3 small {
    font-size: 12px;
  }

</style>
