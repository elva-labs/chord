<script lang="ts">
  import { hiddenConversations } from "$lib/goingOn.svelte";
  let { read }: { read: () => void } = $props();
  $effect(() => { hiddenConversations("/p", new Set(["parent", "child"])); read(); });
</script>
