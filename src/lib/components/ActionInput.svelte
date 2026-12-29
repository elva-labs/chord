<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { onMount } from "svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { returnFocus } from "$lib/layout.svelte";
  import { cancelAction, pluginSections, run, sectionOf } from "$lib/pluginSections.svelte";
  import SheetClose from "$lib/components/SheetClose.svelte";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  /**
   * What an action asks for before it runs, over the workbench: a line of
   * text or a choice, one per field the plugin declared, under the title
   * and line of help the action gives, if any. Escape, the × and Cancel
   * leave it alone; Run, or the label the action gives its button, takes
   * the answers to the plugin.
   */

  let dialog: HTMLElement;

  let pending = $derived(pluginSections.pending);
  let section = $derived(pending === null ? null : sectionOf(pending.key));
  let fields = $derived(pending?.action.input ?? []);

  /** An answer per field: empty for a line of text, the first option for a
      choice, so running without touching a choice still says something. */
  let values = $state<Record<string, string>>(
    Object.fromEntries(
      (pluginSections.pending?.action.input ?? []).map((field) => [
        field.id,
        field.kind === "choice" ? (field.options?.[0]?.id ?? "") : "",
      ]),
    ),
  );

  // The keyboard is taken on the way in, by the first field, and handed
  // back on the way out, whichever way the dialog closed.
  onMount(() => {
    const field = dialog.querySelector<HTMLElement>("input, select");
    (field ?? dialog).focus();
    return returnFocus;
  });

  function submit() {
    if (pending !== null && section !== null) {
      void run(section, pending.action, pending.row, { ...values });
    }
    cancelAction();
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      cancelAction();
    }
  }
</script>

<!-- A click on the scrim leaves the action alone, as Escape does; the
     dialog itself takes the keyboard. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<!-- svelte-ignore a11y_click_events_have_key_events -->
<div class="s-scrim" onclick={cancelAction} {@attach windowDialog(cancelAction)} {@attach fromAction(coversBrowser)} data-testid="action-scrim">
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="dialog s-dialog s-sheet"
    data-card
    role="dialog"
    aria-modal="true"
    aria-labelledby="action-title"
    tabindex="-1"
    bind:this={dialog}
    onclick={(e) => e.stopPropagation()}
    onkeydown={onKeydown}
    data-testid="action-input"
  >
    <header class="s-sheet-head">
      <h2 class="s-sheet-title" id="action-title">{pending?.action.title ?? pending?.action.label ?? ""}</h2>
      <SheetClose onclick={cancelAction} testid="action-close" />
    </header>

    <div class="s-sheet-body">
      {#if pending?.action.help}
        <p class="s-say" data-testid="action-help">{pending.action.help}</p>
      {/if}
      {#each fields as field (field.id)}
        <label class="field">
          <span class="name">{field.label}</span>
          {#if field.kind === "choice"}
            <select class="s-sel" bind:value={values[field.id]} data-field={field.id} data-testid="action-choice">
              {#each field.options ?? [] as option (option.id)}
                <option value={option.id}>{option.label}</option>
              {/each}
            </select>
          {:else}
            <input
              class="s-field"
              type="text"
              bind:value={values[field.id]}
              placeholder={field.placeholder ?? ""}
              spellcheck="false"
              autocomplete="off"
              onkeydown={(e) => {
                if (e.key !== "Enter") return;
                e.preventDefault();
                submit();
              }}
              data-field={field.id}
              data-testid="action-text"
            />
          {/if}
        </label>
      {/each}

      <div class="s-sheet-foot">
        <button class="s-btn" onclick={cancelAction} data-testid="action-cancel">Cancel</button>
        <button class="s-btn pri" onclick={submit} data-testid="action-run">{pending?.action.run ?? "Run"}</button>
      </div>
    </div>
  </div>
</div>

<style>
  .dialog {
    width: min(440px, calc(100vw - 48px));
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .name {
    font-size: var(--s-row-label);
    color: var(--ink);
  }

  .s-field,
  .s-sel {
    width: 100%;
  }

  .s-sel {
    box-sizing: border-box;
    height: 28px;
  }

  .s-sheet-foot {
    margin-top: 4px;
  }
</style>
