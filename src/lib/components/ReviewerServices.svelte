<script lang="ts">
  import { tick } from "svelte";
  import { core, type ListedReviewer, type ReviewerService } from "$lib/core";
  import type { Reviewers } from "$lib/reviewers.svelte";
  import Switch from "./Switch.svelte";

  let { page }: { page: Reviewers } = $props();
  let editing = $state.raw<ListedReviewer | null>(null);
  let action = $state<"edit" | "remove" | null>(null);
  let kind = $state<ReviewerService["kind"]>("ollama");
  let name = $state("");
  let address = $state("");
  let program = $state("");
  let args = $state("");
  let modelArg = $state("");
  let models = $state("");
  let removeKey = $state(false);
  let plainHttp = $state(false);
  let typingAddress = $state(false);
  let submitting = $state(false);
  let field = $state<HTMLInputElement>();
  let secret = $state<HTMLInputElement>();
  let add: HTMLButtonElement;
  let back: HTMLElement;
  let choice = $derived(page.status?.choice);
  let pinned = $derived(choice?.kind === "pinned" && choice.pin.route === editing?.route);
  let blocked = $derived(page.busy || !!page.readError || !!page.status?.pending);

  function needsConsent(value: string) {
    const raw = value.trim().toLowerCase();
    if (typingAddress && ["http://localhost", "http://127.", "http://[::1]"].some(prefix => prefix.startsWith(raw))) return false;
    try {
      const { protocol, hostname } = new URL(raw);
      return protocol === "http:" && hostname !== "localhost" && hostname !== "[::1]" &&
        !/^127[.]\d+[.]\d+[.]\d+$/.test(hostname);
    } catch {
      return false;
    }
  }

  $effect(() => {
    if (!editing || submitting || blocked || page.services.some(s => s.id === editing?.id)) return;
    page.serviceError = editing.name + " was removed on this machine.";
    void close();
  });

  async function begin(button: HTMLElement, entry: ListedReviewer | null, remove = false) {
    back = button;
    typingAddress = false;
    page.serviceError = "";
    editing = entry;
    name = entry?.name ?? "";
    kind = entry?.kind ?? "ollama";
    models = entry?.models?.join("\n") ?? "";
    address = entry && entry.kind !== "bridge" ? entry.url : "";
    plainHttp = !!entry && entry.kind !== "bridge" && !!entry.plainHttp;
    removeKey = false;
    program = entry?.kind === "bridge" ? entry.program : "";
    args = entry?.kind === "bridge" ? entry.args?.join("\n") ?? "" : "";
    modelArg = entry?.kind === "bridge" ? entry.modelArg ?? "" : "";
    action = remove ? "remove" : "edit";
    await tick();
    (remove ? cancelButton : field)?.focus();
  }

  let cancelButton = $state<HTMLButtonElement>();
  async function close() {
    action = null;
    editing = null;
    await tick();
    (back.isConnected ? back : add).focus();
  }

  function write() {
    if (action === "remove") return core().reviewerServiceRemove(page.project, editing!.id);
    const common = { name, models: models.split("\n").map(m => m.trim()).filter(Boolean) };
    const service: ReviewerService = kind === "bridge"
      ? { ...common, kind, program, args: args ? args.split("\n") : [], modelArg: modelArg || undefined }
      : { ...common, kind, url: address, plainHttp };
    // Read the password once, directly into the call. It never enters the draft.
    const key = secret?.value || undefined;
    if (secret) secret.value = "";
    return editing
      ? core().reviewerServiceChange(page.project, editing.id, service, key, removeKey)
      : core().reviewerServiceAdd(page.project, service, key);
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (blocked) return;
    submitting = true;
    await page.refresh(write, "service");
    if (!page.serviceError || (!page.readError && editing && !page.services.some(s => s.id === editing!.id))) await close();
    else field?.focus();
    submitting = false;
  }
</script>

<div class="s-grp" data-testid="reviewer-services">
  <div class="s-head">
    <h3 class="s-title">Endpoints and bridges</h3>
    <button class="s-btn ground" disabled={blocked || !!action} bind:this={add}
      onclick={e => begin(e.currentTarget, null)} data-testid="service-add">Add…</button>
  </div>
  {#if page.services.length || action}
    <div class="s-card">
      {#each page.services as entry (entry.id)}
        <div class="s-row" data-testid="service-row">
          <span class="s-name">{entry.name}<small>{entry.kind === "bridge" ? entry.program : entry.url}{entry.keyed ? " · Key saved" : ""}</small></span>
          <div class="s-ctl">
            <button class="s-btn" disabled={blocked || !!action} onclick={e => begin(e.currentTarget, entry)}
              aria-label="Edit {entry.name}" data-testid="service-edit">Edit…</button>
            <button class="s-btn" disabled={blocked || !!action} onclick={e => begin(e.currentTarget, entry, true)}
              aria-label="Remove {entry.name}" data-testid="service-remove">Remove…</button>
          </div>
        </div>
        {#if editing?.id === entry.id}{@render editor()}{/if}
      {/each}
      {#if action && !editing}{@render editor()}{/if}
    </div>
  {/if}
  {#if page.serviceError && !page.readError}<p class="s-after" role="alert">{page.serviceError}</p>{/if}
</div>

{#snippet editor()}
  <form class="s-inset" onsubmit={save} autocomplete="off" data-testid="service-form">
    {#if action === "remove"}
      <p>Remove {name}{editing?.keyed ? " and its saved key" : ""} from this machine?</p>
      {#if pinned}<p>Reviews stop until you choose another reviewer.</p>{/if}
    {:else}
      <label>Name <input class="s-field" required bind:this={field} bind:value={name} data-testid="service-name" /></label>
      <label>Kind
        <select class="s-sel" bind:value={kind} data-testid="service-kind">
          <option value="ollama">Ollama</option>
          <option value="openai">OpenAI compatible</option>
          <option value="bridge">Bridge</option>
        </select>
      </label>
      {#if kind === "bridge"}
        <label>Program <input class="s-field" required placeholder="Absolute path" bind:value={program} /></label>
        <label>Arguments <textarea class="s-field" placeholder="One per line" bind:value={args}></textarea></label>
        <label>Model argument <input class="s-field" placeholder="--model" bind:value={modelArg} /></label>
        <p>Chord runs this program with the model ID last. Use a program you trust.</p>
        {#if editing?.keyed}<p>Saving a bridge removes the endpoint’s key.</p>{/if}
      {:else}
        <label>Address <input class="s-field" required bind:value={address} onfocus={() => typingAddress = true} onblur={() => typingAddress = false} data-testid="service-address"
          placeholder={kind === "ollama" ? "http://localhost:11434" : "https://example.com/v1"} /></label>
        {#if plainHttp || needsConsent(address)}
          <div>Allow unencrypted HTTP beyond this machine
            <Switch label="Allow unencrypted HTTP" on={plainHttp} onchange={v => plainHttp = v} />
          </div>
          <p>Anyone on the way can read the key and review and change the verdict.</p>
        {/if}
        {#if editing?.keyed}
          <div>Remove saved key <Switch label="Remove saved key" on={removeKey} onchange={v => removeKey = v} /></div>
        {/if}
        {#if !removeKey}
          <label>{editing?.keyed ? "Replace key" : "Key"}
            <input class="s-field" type="password" autocomplete="new-password" bind:this={secret}
              placeholder={editing?.keyed ? "Leave blank to keep it" : "Optional"} data-testid="service-key" />
          </label>
        {/if}
      {/if}
      <label>Models <textarea class="s-field" placeholder="One model ID per line" bind:value={models}></textarea></label>
      {#if pinned}<p>After changing the kind, address, key, program or arguments, choose this reviewer again.</p>{/if}
    {/if}
    <div class="buttons">
      <button type="button" class="s-btn" bind:this={cancelButton} disabled={page.busy} onclick={close}>Cancel</button>
      <button type="submit" class="s-btn pri" disabled={blocked} data-testid="service-save">
        {action === "remove" ? "Remove" : editing ? "Save" : "Add"}
      </button>
    </div>
  </form>
{/snippet}

<style>
  .s-head button { margin-left: auto; }
  .s-name, p { overflow-wrap: anywhere; }
  form.s-inset { display: grid; gap: 10px; padding: 14px; font-size: var(--s-row-label); }
  form label { display: grid; grid-template-columns: minmax(100px, 30%) 1fr; align-items: center; }
  form div { display: flex; align-items: center; gap: 8px; }
  .buttons { justify-content: flex-end; }
  textarea.s-field { padding: 6px 10px; resize: vertical; min-height: 52px; }
  p { color: var(--ink-2); margin: 0; }
  [role="alert"] { color: var(--del); }
</style>
