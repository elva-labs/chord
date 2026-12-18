import { describe, expect, it, vi } from 'vitest';
import { settingsStore } from '../../src/settings.svelte';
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
