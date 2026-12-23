import { test, expect } from '@playwright/test';
import { installFakePhone, onIphone, setAppearance, setPairing, setSessions, tellGate } from './fake';
import { LAB, NUC, STUDIO, mockupList } from '../lists';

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
        { id: 'phone', name: 'Sample Pixel', current: true, added: 1797292800, lastSeen: 0, addedBy: STUDIO, platform: 'android' },
        { id: STUDIO, name: 'studio', current: false, added: 0, lastSeen: 0, addedBy: null, platform: 'macos' },
        { id: LAB, name: 'lab', current: false, added: 0, lastSeen: 0, addedBy: null, platform: 'linux' },
        { id: NUC, name: 'nuc', current: false, added: 0, lastSeen: 0, addedBy: null, platform: 'windows' },
        { id: 'phone2', name: 'Other phone', current: false, added: 0, lastSeen: 0, addedBy: null, platform: 'ios' },
      ] },
      signOutOffline: true,
    });
    await page.goto('/');
    await expect(page.getByTestId('sessions')).toBeVisible();
    if (mode === 'dusk') {
      await expect(page.locator('html')).toHaveAttribute('data-background-rested', /.*/);
      if (process.env.CHORD_PHONE_SHOTS) await page.screenshot({ path: `${process.env.CHORD_PHONE_SHOTS}/${look}-background-dusk.png`, scale: 'css' });
    }
    const settingsButton = page.getByTestId('settings-button');
    const viewButton = page.getByTestId('view-button');
    const [settingsBox, viewBox] = await Promise.all([settingsButton.boundingBox(), viewButton.boundingBox()]);
    expect(settingsBox!.width).toBe(viewBox!.width);
    expect(settingsBox!.height).toBe(viewBox!.height);
    await expect(settingsButton.locator('svg')).toHaveAttribute('width', '20');
    await settingsButton.click();
    await expect(page.getByTestId('settings')).toBeVisible();
    await expect(page.getByTestId('rename-phone')).toContainText('Sample Pixel');
    const machines = page.getByTestId('settings-machines');
    await expect(machines).toContainText('studio and lab online, nuc asleep');
    await expect(machines.locator('.value')).toHaveText('3');
    await machines.click();
    await expect(page.getByTestId('settings-computer')).toHaveCount(3);
    await expect(page.getByRole('dialog')).not.toContainText('Other phone');
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(page.getByTestId('settings')).toContainText('15 Dec, from studio.');
    const following = page.getByTestId('follow-desktop');
    await expect(following).not.toContainText('On');
    const version = page.getByText(onIphone(page) ? /Chord .* for iPhone\./ : /Chord .* for Android\./);
    expect(await version.evaluate(el => getComputedStyle(el).textAlign)).toBe('left');
    const versionBounds = (await version.boundingBox())!;
    expect(versionBounds.x).toBeLessThan(20);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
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
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    if (shots) await page.screenshot({ path: `${shots}/${look}-sign-out-${mode}.png`, scale: 'css' });
    await dialog.getByRole('button', { name: 'Sign out', exact: true }).click();
    await expect(page.getByText('This phone was wiped.', { exact: false })).toBeVisible();
  });
}
}

test('account appearance follows cache events and survives locking', async ({ page }) => {
  await installFakePhone(page, { sessions: mockupList(), appearance: { look: { palette: 'indigo', appearance: 'dark' }, themes: [] } });
  await page.goto('/');
  const root = page.locator('html');
  await expect(root).toHaveAttribute('data-palette', 'indigo');
  await tellGate(page, { state: 'locked', ask: false });
  await expect(page.getByTestId('sessions')).not.toBeVisible();
  await expect(root).toHaveAttribute('data-palette', 'indigo');
  await tellGate(page, { state: 'open', ask: false });
  await expect(root).toHaveAttribute('data-palette', 'indigo');
  await setAppearance(page, { look: { palette: 'rose', look: 'terminal' }, themes: [] });
  await expect(root).toHaveAttribute('data-palette', 'rose');
  await setPairing(page, { state: 'unpaired', ended: 'removed' });
  await expect(root).not.toHaveAttribute('data-palette');
});

test("settings shares the list's grace during rediscovery", async ({ page }) => {
  await page.clock.install();
  const list = mockupList();
  await installFakePhone(page, { sessions: list, accountSettings: { name: "Sample", login: "sample", picture: null, devices: [
    { id: STUDIO, name: "studio", current: false, added: 0, lastSeen: 0, addedBy: null, platform: "macos" },
  ] } });
  await page.goto("/");
  await page.getByTestId("settings-button").click();
  const machines = page.getByTestId("settings-machines");
  await expect(machines).toContainText("studio online");
  list.machines[0].state = "looking";
  list.machines[0].follows = "synced";
  await setSessions(page, list);
  await expect(machines).toContainText("studio online");
  await page.clock.fastForward(12000);
  await expect(machines).toContainText("Looking for studio");
});
