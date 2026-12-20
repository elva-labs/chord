import { accountPhone, words, type AccountSettings, type Phone } from './phone';

export function settingsStore(source: Phone) {
  const phone = accountPhone(source);
  const state = $state<{ data: AccountSettings | null; busy: boolean; error: string | null }>({ data: null, busy: false, error: null });
  let stopped = false;
  async function load() {
    try {
      const data = await phone.settings();
      if (!stopped) {
        state.data = data;
        state.error = null;
      }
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

/** The registration date, with the year only outside the current year. */
export function addedDate(seconds: number, now = Date.now()): string {
  const date = new Date(seconds * 1000);
  return date.toLocaleDateString('en-GB', {
    day: 'numeric', month: 'short',
    ...(date.getFullYear() === new Date(now).getFullYear() ? {} : { year: 'numeric' }),
  });
}

/** Only computers belong to Machines; phones keep their own account row. */
export function computersOf(devices: AccountSettings['devices'], followed: import('./phone').FollowedMachine[], unknown: (id: string) => boolean = () => false) {
  return devices.filter(d => ['macos', 'linux', 'windows'].includes(d.platform)).map(d => ({
    id: d.id,
    name: d.name ?? 'Unnamed machine',
    state: unknown(d.id) ? null : followed.find(m => m.device === d.id)?.state ?? 'offline',
  }));
}

export function computerSummary(computers: ReturnType<typeof computersOf>): string {
  const states = ['looking', 'online', 'asleep', 'offline', 'closed', 'connecting', 'update', 'app_update'];
  const words = states.flatMap(state => {
    const names = computers.filter(c => c.state === state).map(c => c.name);
    if (!names.length) return [];
    const joined = names.length < 2 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
    if (state === 'looking') return [`Looking for ${joined}`];
    const label = state === 'update' || state === 'app_update' ? 'needs an update' : state;
    return [`${joined} ${label}`];
  });
  return computers.length ? words.join(', ') : 'No computers';
}

/** The desktop draws the issuer's profile URL; the phone allows GitHub avatars. */
export function profilePicture(picture: string | null): string | null {
  if (!picture) return null;
  if (/^data:image\/(png|jpeg|webp|gif);base64,/i.test(picture)) return picture;
  try {
    const url = new URL(picture);
    return url.origin === 'https://avatars.githubusercontent.com' && !url.username && !url.password ? url.href : null;
  } catch { return null; }
}
