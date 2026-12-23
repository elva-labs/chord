import { beforeEach, describe, expect, it, vi } from 'vitest';
import { accountCopy, addedDate, computersOf, computerSummary, followSettings, forgetSettings, profilePicture, refreshSettings, renamePhone, signOutPhone } from '../../src/settings.svelte';
import { fakePhone } from './fakePhone';

const data = { name: 'Sample', login: null, picture: null, devices: [] };
const self = { id: 'phone', name: 'Old', current: true, added: 0, lastSeen: 0, addedBy: null, platform: 'android' };

describe('the copy of the account', () => {
  beforeEach(forgetSettings);

  it('shows what was kept before the account service answers', async () => {
    const { phone } = fakePhone();
    phone.keptSettings = async () => data;
    phone.settings = () => new Promise(() => {});
    followSettings(phone);
    await vi.waitFor(() => expect(accountCopy.ready).toBe(true));
    expect(accountCopy.data).toEqual(data);
  });

  it('keeps what is shown when a refresh fails, and clears the failure after', async () => {
    const { phone } = fakePhone();
    phone.settings = vi.fn().mockResolvedValueOnce(data).mockRejectedValueOnce({ message: 'Unavailable.' }).mockResolvedValue(data);
    await refreshSettings(phone);
    const shown = accountCopy.data;
    await refreshSettings(phone);
    expect(accountCopy.stale).toBe('Unavailable.');
    expect(accountCopy.data).toBe(shown);
    await refreshSettings(phone);
    expect(accountCopy.stale).toBeNull();
    // An equal answer replaces nothing.
    expect(accountCopy.data).toBe(shown);
  });

  it('drops answers that come after the account is left', async () => {
    const { phone } = fakePhone();
    let kept!: (value: typeof data) => void;
    let answer!: (value: typeof data) => void;
    phone.keptSettings = () => new Promise(resolve => kept = resolve);
    phone.settings = () => new Promise(resolve => answer = resolve);
    followSettings(phone);
    forgetSettings();
    kept(data);
    const pending = refreshSettings(phone);
    forgetSettings();
    answer(data);
    await pending;
    await Promise.resolve();
    expect(accountCopy.data).toBeNull();
    expect(accountCopy.ready).toBe(false);
  });

  it('shows a saved name even if the refresh after it fails', async () => {
    const { phone } = fakePhone();
    phone.settings = vi.fn().mockResolvedValueOnce({ ...data, devices: [{ ...self }] }).mockRejectedValue({ message: 'Unavailable.' });
    await refreshSettings(phone);
    await renamePhone(phone, 'New');
    expect(accountCopy.data!.devices[0].name).toBe('New');
  });

  it('keeps a failed sign out available for retry', async () => {
    const { phone } = fakePhone();
    phone.signOut = vi.fn().mockRejectedValueOnce({ message: 'Try again.' }).mockResolvedValue(undefined);
    await signOutPhone(phone);
    expect(accountCopy.error).toBe('Try again.');
    expect(accountCopy.busy).toBe(false);
    await signOutPhone(phone);
    expect(phone.signOut).toHaveBeenCalledTimes(2);
    expect(accountCopy.error).toBeNull();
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

it('counts and describes computers without either phone', () => {
  const device = (id: string, platform: string) => ({ id, platform, name: id, current: false, added: 0, lastSeen: 0, addedBy: null });
  const devices = [device('studio', 'macos'), device('lab', 'linux'), device('nuc', 'windows'), device('phone', 'android'), device('other phone', 'ios')];
  const followed = devices.slice(0, 3).map((d, i) => ({ device: d.id, name: d.name, platform: d.platform, state: i === 2 ? 'asleep' as const : 'online' as const, lastSeen: 0, follows: 'held' as const }));
  const computers = computersOf(devices, followed);
  expect(computers).toHaveLength(3);
  expect(computerSummary(computers)).toBe('studio and lab online, nuc asleep');
});

it('shows pictures only from their bytes', () => {
  expect(profilePicture('https://avatars.githubusercontent.com/u/123')).toBeNull();
  expect(profilePicture('data:image/svg+xml,<svg/>')).toBeNull();
  expect(profilePicture('data:image/png;base64,AAAA')).toBe('data:image/png;base64,AAAA');
});

it('names computers whose state is not known', () => {
  expect(computerSummary([{ id: 'a', name: 'studio', state: null }, { id: 'b', name: 'lab', state: null }])).toBe('studio, lab');
});

it('describes discovery without refusal advice', () => {
  expect(computerSummary([{ id: 'mac', name: 'Mac', state: 'looking' }])).toBe('Looking for Mac');
});
