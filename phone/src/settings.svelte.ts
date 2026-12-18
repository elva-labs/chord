import { accountPhone, words, type AccountSettings, type Phone } from './phone';

export function settingsStore(source: Phone) {
  const phone = accountPhone(source);
  const state = $state<{ data: AccountSettings | null; busy: boolean; error: string | null }>({ data: null, busy: false, error: null });
  let stopped = false;
  async function load() {
    try {
      const data = await phone.settings();
      if (!stopped) state.data = data;
    } catch (e) { if (!stopped) state.error = words(e); }
  }
  async function act(call: () => Promise<void>) {
    if (state.busy || stopped) return;
    state.busy = true;
    state.error = null;
    try { await call(); } catch (e) { if (!stopped) state.error = words(e); }
    finally { if (!stopped) state.busy = false; }
  }
  return { state, load, rename: (name: string) => act(async () => { await phone.rename(name); await load(); }), signOut: () => act(() => phone.signOut()), stop() { stopped = true; state.data = null; } };
}
