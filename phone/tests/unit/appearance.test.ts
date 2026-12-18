import { expect, it, vi } from 'vitest';
import { adoptAppearance, clearAppearance, followAppearance } from '../../src/appearance.svelte';
import { theme } from '../../../src/lib/themePaint.svelte';

it('takes the known account appearance and resets unknown values', () => {
  adoptAppearance({ look: { look: 'terminal', palette: 'indigo', appearance: 'dark', userStyles: 'body { display: none }' }, themes: [] });
  expect(theme.look).toBe('terminal');
  expect(theme.palette).toBe('indigo');
  expect(theme.choice).toBe('dark');
  expect(document.querySelector('style')?.textContent).not.toContain('display: none');
  adoptAppearance({ look: { look: 'future', palette: 'future', appearance: 'future' }, themes: [] });
  expect(theme.look).toBe('modern');
  expect(theme.palette).toBe('teal');
  expect(theme.choice).toBe('system');
});

it('reads on unlock and cache events, retaining the look while locked', async () => {
  const { fakePhone } = await import('./fakePhone');
  const { phone } = fakePhone();
  let changed = () => {};
  phone.onAppearance = vi.fn(async (heard) => { changed = heard; return () => {}; });
  phone.appearance = vi.fn(async () => ({ look: { palette: 'indigo', appearance: 'dark', look: 'terminal' }, themes: [] }));
  const flush = async () => { await Promise.resolve(); await Promise.resolve(); await Promise.resolve(); };
  const stop = followAppearance(phone);
  await flush();
  expect(phone.appearance).toHaveBeenCalledTimes(1);
  changed();
  await flush();
  expect(phone.appearance).toHaveBeenCalledTimes(2);
  stop();
  changed();
  await flush();
  expect(phone.appearance).toHaveBeenCalledTimes(2);
  expect(theme.palette).toBe('indigo');
  const unlock = followAppearance(phone);
  await flush();
  expect(phone.appearance).toHaveBeenCalledTimes(3);
  unlock();
  clearAppearance();
  expect(theme.palette).toBe('teal');
});
