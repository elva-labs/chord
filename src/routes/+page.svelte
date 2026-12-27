<script lang="ts">
  import { mount, onMount, unmount } from "svelte";
  import Workspace from "./Workspace.svelte";

  let target: HTMLDivElement;

  // Mount after the route's effect has returned. An effect in the workspace
  // can then report an error without Kit replacing every draft with a 500.
  onMount(() => {
    let workspace: ReturnType<typeof mount> | undefined;
    queueMicrotask(() => {
      if (target) workspace = mount(Workspace, { target });
    });
    return () => {
      if (workspace) void unmount(workspace);
    };
  });
</script>

<div bind:this={target} style="display: contents"></div>
