/** A conversation gets one opportunity to show the system question.
    Closing a sheet or answering an agent must never bring it up. */
export function directView() {
  let interrupted = false;
  let previous = "";
  return (device: string, ready: boolean, busy: boolean) => {
    interrupted ||= busy;
    const view = ready ? (interrupted ? "-" : "+") + device : "";
    if (view === previous) return;
    previous = view;
    window.ChordSystem?.directView?.(view);
  };
}

export function localPermission() {
  const state = $state({ denied: false });
  function read() {
    state.denied = window.ChordSystem?.directDenied?.() === true;
  }
  return {
    state,
    follow() {
      read();
      window.addEventListener("chord-local", read);
      return () => window.removeEventListener("chord-local", read);
    },
  };
}
