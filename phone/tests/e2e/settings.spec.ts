import { test, expect } from '@playwright/test';
import { installFakePhone } from './fake';
import { mockupList } from '../lists';

for (const look of ['modern', 'terminal'] as const) {
for (const mode of ['light', 'dark', 'dusk'] as const) {
  test(`settings and sign out at phone size, ${mode}, ${look}`, async ({ page }) => {
    await page.clock.install({ time: new Date('2026-12-18T12:00:00Z') });
    await page.emulateMedia({ colorScheme: mode === 'light' ? 'light' : 'dark' });
    await installFakePhone(page, {
      sessions: mockupList(),
      insets: { top: 24, bottom: 24, left: 0, right: 0 },
      appearance: { look: { look, palette: mode === 'dusk' ? 'indigo' : 'teal', ...(mode === 'dusk' ? { backgrounds: { indigo: { dots: [{ hue: 282, chroma: .85 }, { hue: 352, chroma: .8 }], harmony: 'free', strength: .6, grain: .3 } }, cards: { indigo: .2 } } : {}) }, themes: [] },
      accountSettings: { name: 'Sample Person', login: 'sample', picture: null, devices: [
        { id: 'phone', name: 'Sample Pixel', current: true, added: 1797292800, lastSeen: 0, addedBy: 'studio', platform: 'android' },
        { id: 'studio', name: 'studio', current: false, added: 0, lastSeen: 0, addedBy: null, platform: 'macos' },
      ] },
      signOutOffline: true,
    });
    await page.goto('/');
    await expect(page.getByTestId('sessions')).toBeVisible();
    if (mode === 'dusk') {
      await expect(page.locator('html')).toHaveAttribute('data-background-rested', /.*/);
      if (process.env.CHORD_PHONE_SHOTS) await page.screenshot({ path: `${process.env.CHORD_PHONE_SHOTS}/${look}-background-dusk.png`, scale: 'css' });
    }
    await page.getByTestId('settings-button').click();
    await expect(page.getByTestId('settings')).toBeVisible();
    await expect(page.getByTestId('rename-phone')).toContainText('Sample Pixel');
    await expect(page.getByTestId('settings')).toContainText('15 Dec, from studio.');
    const following = page.getByTestId('follow-desktop');
    await expect(following).not.toContainText('On');
    const version = page.getByText(/Chord .* for Android\./);
    expect(await version.evaluate(el => getComputedStyle(el).textAlign)).toBe('left');
    const versionBounds = (await version.boundingBox())!;
    expect(versionBounds.x).toBeLessThan(20);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(412);
    const shots = process.env.CHORD_PHONE_SHOTS;
    if (shots) { await page.evaluate(() => document.fonts.ready); await page.screenshot({ path: `${shots}/${look}-settings-${mode}.png`, scale: 'css' }); }
    await page.getByTestId('rename-phone').click();
    await page.getByTestId('phone-name').fill('Travel phone');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByTestId('rename-phone')).toContainText('Travel phone');
    await page.getByTestId('sign-out').click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('To come back, add it from a desktop again.');
    const bounds = (await dialog.boundingBox())!;
    expect(bounds.x).toBeGreaterThanOrEqual(0);
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(412);
    if (shots) await page.screenshot({ path: `${shots}/${look}-sign-out-${mode}.png`, scale: 'css' });
    await dialog.getByRole('button', { name: 'Sign out', exact: true }).click();
    await expect(page.getByText('This phone was wiped.', { exact: false })).toBeVisible();
  });
}
}
