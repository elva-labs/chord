import Started from "$lib/components/conversation/Started.svelte";
import { focusPane } from "$lib/layout.svelte";
import { leftOutOf, sessionName, timeOf } from "$lib/senders.svelte";
import type { ThreadHost } from "$lib/threadHost";
import { goTo } from "$lib/workspace.svelte";

/** What the desktop's window gives every thread it draws: the times and
    images it kept of what was sent from it, its sessions' names, the way to
    a session's row with the agent pane focused, and the sessions a run
    started under that run. */
export const deskThreads: ThreadHost = {
  timeOf,
  leftOutOf,
  sessionName,
  goTo: (key) => {
    if (goTo(key)) focusPane("agent");
  },
  started: Started,
};
