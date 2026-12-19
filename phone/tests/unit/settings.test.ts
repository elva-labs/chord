import { describe, expect, it, vi } from 'vitest';
import { addedDate, computersOf, computerSummary, profilePicture, settingsStore } from '../../src/settings.svelte';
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

it('clears a failed load after a successful retry', async () => {
  const { phone } = fakePhone();
  const data = { name: 'Sample', login: null, picture: null, devices: [] };
  phone.settings = vi.fn().mockRejectedValueOnce({ message: 'Unavailable.' }).mockResolvedValue(data);
  const store = settingsStore(phone);
  await store.load();
  expect(store.state.error).toBe('Unavailable.');
  await store.load();
  expect(store.state.error).toBeNull();
  expect(store.state.data).toEqual(data);
});

it('counts and describes computers without either phone', () => {
  const device = (id: string, platform: string) => ({ id, platform, name: id, current: false, added: 0, lastSeen: 0, addedBy: null });
  const devices = [device('studio', 'macos'), device('lab', 'linux'), device('nuc', 'windows'), device('phone', 'android'), device('other phone', 'ios')];
  const followed = devices.slice(0, 3).map((d, i) => ({ device: d.id, name: d.name, platform: d.platform, state: i === 2 ? 'asleep' as const : 'online' as const, lastSeen: 0, follows: 'held' as const }));
  const computers = computersOf(devices, followed);
  expect(computers).toHaveLength(3);
  expect(computerSummary(computers)).toBe('studio and lab online, nuc asleep');
});

it('restricts pictures to GitHub avatars and raster data URLs', () => {
  expect(profilePicture('https://avatars.githubusercontent.com/u/123')).toBe('https://avatars.githubusercontent.com/u/123');
  expect(profilePicture('https://unrelated.example/avatar')).toBeNull();
  expect(profilePicture('https://avatars.githubusercontent.com.evil.example/a')).toBeNull();
  expect(profilePicture('data:image/svg+xml,<svg/>')).toBeNull();
  expect(profilePicture('data:image/png;base64,AAAA')).toBe('data:image/png;base64,AAAA');
});

it('describes discovery without refusal advice', () => {
  expect(computerSummary([{ id: 'mac', name: 'Mac', state: 'looking' }])).toBe('Looking for Mac');
});
