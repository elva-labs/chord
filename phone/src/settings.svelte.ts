import { accountPhone, words, type AccountSettings, type Phone } from './phone';

/** What Settings and the main screen show of the account, shared by both.
    It starts from what the phone kept and is refreshed behind what is shown. */
export const accountCopy = $state<{
  data: AccountSettings | null;
  /** What the phone kept has been read, whether or not there was any. */
  ready: boolean;
  refreshing: boolean;
  busy: boolean;
  /** Why the last refresh failed; `data` stays as it was. */
  stale: string | null;
  /** Why the last rename or sign-out failed. */
  error: string | null;
}>({ data: null, ready: false, refreshing: false, busy: false, stale: null, error: null });

/** Counts the accounts left, so a late answer is dropped. */
let left = 0;
let asked = 0;

export function forgetSettings() {
  left++;
  Object.assign(accountCopy, { data: null, ready: false, refreshing: false, busy: false, stale: null, error: null });
}

export async function refreshSettings(source: Phone) {
  const phone = accountPhone(source);
  const account = left;
  const request = ++asked;
  const current = () => account === left && request === asked;
  accountCopy.refreshing = true;
  try {
    const data = await phone.settings();
    if (!current()) return;
    if (JSON.stringify($state.snapshot(accountCopy.data)) !== JSON.stringify(data)) accountCopy.data = data;
    accountCopy.stale = null;
  } catch (e) {
    if (current()) accountCopy.stale = words(e);
  } finally {
    if (current()) accountCopy.refreshing = false;
  }
}

/** Shows what the phone kept, then asks the account service. */
export function followSettings(source: Phone): () => void {
  const phone = accountPhone(source);
  const account = left;
  let stopped = false;
  void (async () => {
    const kept = await phone.keptSettings?.().catch(() => null);
    if (stopped || account !== left) return;
    if (kept && !accountCopy.data) accountCopy.data = kept;
    accountCopy.ready = true;
    await refreshSettings(phone);
  })();
  return () => { stopped = true; };
}

async function act(call: () => Promise<void>) {
  if (accountCopy.busy) return;
  const account = left;
  accountCopy.busy = true;
  accountCopy.error = null;
  try { await call(); } catch (e) { if (account === left) accountCopy.error = words(e); }
  finally { if (account === left) accountCopy.busy = false; }
}

export function renamePhone(source: Phone, name: string) {
  const phone = accountPhone(source);
  return act(async () => {
    const account = left;
    await phone.rename(name);
    if (account !== left) return;
    const self = accountCopy.data?.devices.find(d => d.current);
    if (self) self.name = name;
    await refreshSettings(phone);
  });
}

export function signOutPhone(source: Phone) {
  const phone = accountPhone(source);
  return act(() => phone.signOut());
}

/** Notification choices changed on their own page. */
export function noteNotifications(choices: AccountSettings['notifications']) {
  if (accountCopy.data) accountCopy.data.notifications = choices;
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
  if (!computers.length) return 'No computers';
  // With no state known yet, the computers are named alone.
  return words.join(', ') || computers.map(c => c.name).join(', ');
}

/** The app hands the picture over as its bytes; an address is never loaded. */
export function profilePicture(picture: string | null | undefined): string | null {
  return picture && /^data:image\/(png|jpeg|webp|gif);base64,/i.test(picture) ? picture : null;
}
