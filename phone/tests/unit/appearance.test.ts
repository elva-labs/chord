import { expect, it } from 'vitest';
import { adoptAppearance } from '../../src/appearance.svelte';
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
