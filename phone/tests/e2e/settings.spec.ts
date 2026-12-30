import { test, expect } from '@playwright/test';
import { answerSettings, installFakePhone, onIphone, setAppearance, setPairing, setSessions, tellGate } from './fake';
import type { Page } from '@playwright/test';
import { writeFileSync } from 'node:fs';
import { deflateSync, crc32 } from 'node:zlib';
import type { AccountSettings } from '../../src/phone';
import { LAB, NUC, STUDIO, mockupList } from '../lists';

for (const look of ['modern', 'terminal'] as const) {
for (const mode of ['light', 'dark', 'dusk'] as const) {
  test(`settings and sign out at phone size, ${mode}, ${look}`, async ({ page }) => {
    await page.clock.install({ time: new Date('2026-12-18T12:00:00Z') });
    await page.emulateMedia({ colorScheme: mode === 'light' ? 'light' : 'dark' });
    await installFakePhone(page, {
      sessions: mockupList(),
      directDenied: !onIphone(page),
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
    const direct = page.getByTestId('settings-direct');
    if (!onIphone(page)) {
      await expect(direct).toBeVisible();
      const bounds = (await direct.boundingBox())!;
      expect(bounds.y + bounds.height).toBeLessThanOrEqual((await page.getByTestId('settings-hints').boundingBox())!.y + 1);
      await direct.click();
    }
    await expect(direct).toHaveCount(0);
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
  list.machines[0].follows = "away";
  await setSessions(page, list);
  await expect(machines).toContainText("studio online");
  await page.clock.fastForward(12000);
  await expect(machines).toContainText("Looking for studio");
});

/** A drawn portrait, so that the screenshots show a picture. */
function portrait(size = 128) {
  const rows = Buffer.alloc((size * 3 + 1) * size);
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
    const at = y * (size * 3 + 1) + 1 + x * 3;
    const head = Math.hypot(x - 64, y - 50) < 26;
    const body = Math.hypot((x - 64) / 1.35, y - 132) < 46;
    rows.set(head || body ? [244, 214, 190] : [70 + y / 2, 120, 150 + x / 3], at);
  }
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc32(body), body.length + 4);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  header.set([8, 2, 0, 0, 0], 8);
  const png = Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', header), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0))]);
  return `data:image/png;base64,${png.toString('base64')}`;
}

const account: AccountSettings = {
  name: 'Sample Person', login: 'sample', picture: portrait(),
  notifications: { choices: { on: true, machines: [], projects: {} }, projects: [] },
  devices: [
    { id: 'phone', name: 'Sample Pixel', current: true, added: 1797292800, lastSeen: 0, addedBy: STUDIO, platform: 'android' },
    { id: STUDIO, name: 'studio', current: false, added: 0, lastSeen: 0, addedBy: null, platform: 'macos' },
    { id: LAB, name: 'lab', current: false, added: 0, lastSeen: 0, addedBy: null, platform: 'linux' },
    { id: NUC, name: 'nuc', current: false, added: 0, lastSeen: 0, addedBy: null, platform: 'windows' },
  ],
};
const phoneScreen = { insets: { top: 24, bottom: 24, left: 0, right: 0 } };

/** Where every heading, card and row of Settings stands. */
async function places(page: Page) {
  await page.evaluate(() => document.fonts.ready);
  return page.locator('.set h3, .set .row, .set .avatar, .set .about').evaluateAll((all) => all.map((el) => {
    const { x, y, width, height } = el.getBoundingClientRect();
    return { x, y, width, height };
  }));
}

function moved(before: Awaited<ReturnType<typeof places>>, after: Awaited<ReturnType<typeof places>>) {
  expect(after).toHaveLength(before.length);
  return Math.max(...before.map((box, i) => Math.max(...(['x', 'y', 'width', 'height'] as const).map((k) => Math.abs(box[k] - after[i][k])))));
}

async function shot(page: Page, name: string) {
  const shots = process.env.CHORD_PHONE_SHOTS;
  if (!shots) return;
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ path: `${shots}/${name}.png`, scale: 'device' });
}

function record(name: string, pixels: number) {
  const shots = process.env.CHORD_PHONE_SHOTS;
  if (shots) writeFileSync(`${shots}/moved-${name}.txt`, `${pixels}px\n`);
}

for (const mode of ['light', 'dark'] as const) {
  test(`the main screen shows the picture, ${mode}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: mode });
    await installFakePhone(page, { ...phoneScreen, sessions: mockupList(), keptSettings: account, settingsHeld: true });
    await page.goto('/');
    const button = page.getByTestId('settings-button');
    const picture = button.locator('img');
    await expect(picture).toBeVisible();
    const [own, view, drawn] = await Promise.all([button, page.getByTestId('view-button'), picture].map((l) => l.boundingBox()));
    expect([own!.width, own!.height]).toEqual([view!.width, view!.height]);
    expect([drawn!.width, drawn!.height]).toEqual([30, 30]);
    await expect(button).toHaveAccessibleName('Settings');
    await shot(page, `main-picture-${mode}`);
  });

  test(`the main screen shows a person without a picture, ${mode}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: mode });
    await installFakePhone(page, { ...phoneScreen, sessions: mockupList(), accountSettings: { ...account, picture: null } });
    await page.goto('/');
    await expect(page.getByTestId('settings-button').locator('svg')).toBeVisible();
    await expect(page.getByTestId('settings-button').locator('img')).toHaveCount(0);
    await shot(page, `main-no-picture-${mode}`);
  });

  test(`Settings opens with what was kept and nothing moves, ${mode}`, async ({ page }) => {
    await page.clock.install({ time: new Date('2026-12-18T12:00:00Z') });
    await page.emulateMedia({ colorScheme: mode });
    await installFakePhone(page, { ...phoneScreen, sessions: mockupList(), keptSettings: account, accountSettings: account, settingsHeld: true });
    await page.goto('/');
    await page.getByTestId('settings-button').click();
    await expect(page.getByTestId('settings-avatar').locator('img')).toBeVisible();
    await expect(page.getByTestId('rename-phone')).toContainText('Sample Pixel');
    await expect(page.getByTestId('settings-notifications')).toContainText('On');
    const first = await places(page);
    await shot(page, `settings-known-${mode}`);
    await answerSettings(page);
    await expect(page.getByTestId('settings-machines')).toContainText('online');
    const distance = moved(first, await places(page));
    record(`known-${mode}`, distance);
    expect(distance).toBe(0);
  });

  test(`Settings keeps its rows in place the first time, ${mode}`, async ({ page }) => {
    await page.clock.install({ time: new Date('2026-12-18T12:00:00Z') });
    await page.emulateMedia({ colorScheme: mode });
    await installFakePhone(page, { ...phoneScreen, sessions: mockupList(), accountSettings: account, settingsHeld: true });
    await page.goto('/');
    await page.getByTestId('settings-button').click();
    await expect(page.getByTestId('settings')).toContainText('Loading account…');
    await expect(page.getByTestId('settings')).not.toContainText('No computers');
    await expect(page.getByTestId('settings-notifications')).toBeDisabled();
    const first = await places(page);
    await shot(page, `settings-first-loading-${mode}`);
    await answerSettings(page);
    await expect(page.getByTestId('settings-avatar').locator('img')).toBeVisible();
    await expect(page.getByTestId('settings-notifications')).toBeEnabled();
    const distance = moved(first, await places(page));
    record(`first-${mode}`, distance);
    expect(distance).toBe(0);
    await shot(page, `settings-first-loaded-${mode}`);
  });

  test(`a failed refresh keeps what is shown, ${mode}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: mode });
    await installFakePhone(page, { ...phoneScreen, sessions: mockupList(), keptSettings: account, settingsError: 'The devices could not be reached. Try again.', settingsHeld: true });
    await page.goto('/');
    await page.getByTestId('settings-button').click();
    await expect(page.getByTestId('settings-avatar').locator('img')).toBeVisible();
    const first = await places(page);
    await answerSettings(page);
    const notice = page.getByTestId('settings-notice');
    await expect(notice).toContainText('Could not refresh.');
    await expect(notice).toBeInViewport();
    expect(moved(first, await places(page))).toBe(0);
    await expect(page.getByTestId('rename-phone')).toContainText('Sample Pixel');
    await shot(page, `settings-offline-${mode}`);
    // The end of the page scrolls clear of the notice.
    await page.getByTestId('sign-out').scrollIntoViewIfNeeded();
    await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
    const [about, over] = await Promise.all([page.locator('.about').boundingBox(), notice.boundingBox()]);
    expect(about!.y + about!.height).toBeLessThanOrEqual(over!.y);
  });
}

test('signing out leaves nothing of the account for the next one', async ({ page }) => {
  await installFakePhone(page, { sessions: mockupList(), keptSettings: account, settingsHeld: true });
  await page.goto('/');
  await expect(page.getByTestId('settings-button').locator('img')).toBeVisible();
  await page.getByTestId('settings-button').click();
  await page.getByTestId('sign-out').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Sign out', exact: true }).click();
  await expect(page.getByTestId('settings')).not.toBeVisible();
  await setPairing(page, { state: 'paired', login: null, account: 2 });
  await expect(page.getByTestId('settings-button').locator('svg')).toBeVisible();
  // The read asked for before the sign-out answers late.
  await answerSettings(page);
  await page.getByTestId('settings-button').click();
  await expect(page.getByTestId('settings')).not.toContainText('Sample Pixel');
});
