<script lang="ts">
  import { tick } from "svelte";
  import { accountLabel, accountOf, names } from "$lib/accounts.svelte";
  import { installed, harnessLabel } from "$lib/harness.svelte";
  import { settleChatStart } from "$lib/integrated.svelte";
  import type { Session } from "$lib/sessions.svelte";
  import type { Choice } from "$lib/settingChoices";
  import ChoiceMenu from "./ChoiceMenu.svelte";
  import Icon from "./conversation/Icon.svelte";

  let { session }: { session: Session } = $props();
  let open = $state(false);
  let button: HTMLButtonElement;
  let holder = $state<HTMLDivElement>();
  let choices = $derived<Choice[]>([
    ...[accountOf(session.project), ...names(), null].filter((value, at, all) => all.indexOf(value) === at).map(account => ({
      value: `account:${account ?? ""}`, name: accountLabel(account), about: null,
      end: account === accountOf(session.project) ? "from Settings" : undefined,
      on: session.account === account, section: "Start this chat under",
    })),
    ...installed().map(agent => ({ value: `harness:${agent}`, name: harnessLabel(agent), about: null, on: session.agent === agent, section: "With" })),
  ]);
  function close(how: "escape" | "tab" | "away") {
    open = false;
    if (how !== "away") void tick().then(() => button?.focus());
  }
  function pick(value: string) {
    if (value.startsWith("account:")) {
      settleChatStart(session.key, { account: value.slice(8) || null });
    } else {
      const agent = installed().find(agent => `harness:${agent}` === value);
      if (agent) settleChatStart(session.key, { agent });
    }
    close("escape");
  }
</script>

<div class="picker chat-start" bind:this={holder}>
  <button class="chip" bind:this={button} aria-label="Chat account" aria-haspopup="menu" aria-expanded={open}
    data-testid="chat-account-chip" onclick={() => open = !open}>
    <Icon name="agent" size={13}/><span>{accountLabel(session.account)}</span><Icon name="down" size={12}/>
  </button>
  {#if open}
    <ChoiceMenu label="Start this chat" {choices} onpick={pick} onclose={close} within={holder?.closest<HTMLElement>('[role="dialog"]') ?? null}
      leadingChecks testid="chat-account-menu" optionTestid="chat-account-option"/>
  {/if}
</div>
