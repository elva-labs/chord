<script lang="ts">
  import type { ComponentProps } from "svelte";
  import RequestCardBody from "./RequestCardBody.svelte";

  /**
   * A permission or a question an agent waits on, drawn afresh for each
   * request as it was put, by its id and its mark, since an id is used
   * again: what was picked, typed or opened for one never stands in the
   * next, and a draft is only ever kept under the request it was made
   * for. Where an answer goes is the window's, given in `answers`.
   */
  type Props = ComponentProps<typeof RequestCardBody>;

  let { element = $bindable(null), ...rest }: Props = $props();
</script>

{#key JSON.stringify([rest.request.request, rest.request.asked.mark])}
  <RequestCardBody {...rest} bind:element />
{/key}
