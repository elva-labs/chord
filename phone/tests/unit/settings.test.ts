import { describe, expect, it, vi } from 'vitest';
import { addedDate, settingsStore } from '../../src/settings.svelte';
import { fakePhone } from './fakePhone';

describe('settings', () => {
  it('discards a private read after its screen closes', async () => {
    const { phone } = fakePhone();
    let answer!: (value: Awaited<ReturnType<typeof phone.settings>>) => void;
    phone.settings = () => new Promise(resolve => answer = resolve);
    const store = settingsStore(phone);
    const pending = store.load();
    store.stop();
    answer({ name: 'Sample', login: null, picture: null, devices: [] });
    await pending;
    expect(store.state.data).toBeNull();
  });
  it('keeps a failed sign out available for retry', async () => {
    const { phone } = fakePhone();
    phone.signOut = vi.fn().mockRejectedValueOnce({ message: 'Try again.' }).mockResolvedValue(undefined);
    const store = settingsStore(phone);
    await store.signOut();
    expect(store.state.error).toBe('Try again.');
    expect(store.state.busy).toBe(false);
    await store.signOut();
    expect(phone.signOut).toHaveBeenCalledTimes(2);
    expect(store.state.error).toBeNull();
  });
});

describe('registration dates', () => {
  const seconds = (year: number) => new Date(year, 11, 15, 12).getTime() / 1000;
  const now = new Date(2026, 11, 18, 12).getTime();
  it('uses the short date within this year', () => {
    expect(addedDate(seconds(2026), now)).toBe('15 Dec');
  });
  it('includes the year for an older registration', () => {
    expect(addedDate(seconds(2025), now)).toBe('15 Dec 2025');
  });
});
