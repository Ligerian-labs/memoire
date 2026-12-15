import { expect, test } from '@playwright/test';
import { seed } from './mission.mjs';

test('read a decision, understand the objection and follow its cause without SQL', async ({
  page,
  baseURL,
}) => {
  const { first, second } = await seed(page, baseURL!);
  const writes: string[] = [];
  page.on('request', (req) => {
    if (req.url().includes('/mission/') && req.method() !== 'GET') writes.push(req.url());
  });
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await page.getByRole('link', { name: 'Memory', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Team memory' })).toBeVisible();
  await expect(page.getByRole('heading', { name: second.title })).toBeVisible();
  await expect(page.getByText('Offline burns cannot reach the relay.').first()).toBeInViewport();
  await expect(page.locator('app-constellation')).toHaveCount(0);
  await expect(button('Open map')).toBeVisible();
  await page.screenshot({ path: 'test-results/screenshots/reader.png', animations: 'disabled' });
  await button('How memory works').click();
  const tour = page.getByRole('dialog', { name: 'How memory works' });
  await expect(tour).toContainText('Example');
  await button('Save example').click();
  await page.screenshot({ path: 'test-results/screenshots/guide.png', animations: 'disabled' });
  await button('Dispute').click();
  await expect(tour).toContainText('Disputed');
  await button('Try again').click();
  await button('Save example').click();
  await button('Confirm').click();
  await expect(tour).toContainText('Confirmed');
  await page.keyboard.press('Escape');
  await expect(tour).toHaveCount(0);
  await button('Filters').click();
  await page.getByLabel('Memory status').selectOption('disputed');
  await button('Apply filters').click();
  await expect(page.locator('.hit')).toHaveCount(1);
  await page.getByRole('button', { name: 'Read ' + first.title }).click();
  await expect(page.getByRole('heading', { name: first.title })).toBeVisible();
  await expect(page.locator('app-inspector')).toContainText('Thermal run 37');
  await button('Back').click();
  await expect(page.getByRole('heading', { name: second.title })).toBeVisible();
  await expect(page.locator('.hit')).toHaveCount(1);
  await button('Open map').click();
  await button('Focus ' + first.title).click();
  await button('Read memory').click();
  await expect(page.getByRole('heading', { name: first.title })).toBeVisible();
  expect(writes).toEqual([]);
});

test('browse on a small screen without scrolling past a map or losing the search', async ({
  page,
  baseURL,
}) => {
  await page.setViewportSize({ width: 320, height: 640 });
  const { first } = await seed(page, baseURL!);
  await page.goto('/databases/mission/memory');
  const search = page.getByRole('searchbox', { name: 'Search memories' });
  await search.fill('clocks');
  await search.press('Enter');
  await expect(page.locator('.hit')).toHaveCount(1);
  await page.locator('.hit').click();
  const heading = page.getByRole('heading', { name: first.title });
  await expect(heading).toBeInViewport();
  await page.screenshot({
    path: 'test-results/screenshots/mobile-reader.png',
    animations: 'disabled',
  });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
  await page.getByRole('button', { name: 'Back to list' }).click();
  await expect(search).toHaveValue('clocks');
  await expect(page.locator('.hit')).toBeFocused();
});

test('first visit explains setup, then an empty store and a new unverified note', async ({
  page,
  baseURL,
}) => {
  const { post } = await seed(page, baseURL!);
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await post('memoire/databases', { name: 'blank', kind: 'persistent' });
  await page.goto('/databases/blank/memory');
  await expect(page.getByText('Memory isn’t set up in blank yet')).toBeVisible();
  await expect(page.getByText(/memoire memory init/)).toBeHidden();
  await button('How memory works').click();
  await button('Close example').click();
  const api = 'memoire/databases/blank/memory/';
  await post(api + 'init', {});
  await button('Check again').click();
  await expect(button('Refresh memories')).toBeVisible();
  const note = await post(api + 'memories', {
    title: 'The bakery opens at 8 am',
    agent: 'Scout',
    evidence: ['Bakery website'],
  });
  await button('Refresh memories').click();
  await expect(page.getByRole('heading', { name: note.title })).toBeVisible();
  const review = page.getByRole('region', { name: 'Review status' });
  await expect(review).toContainText('Unverified');
  await expect(review).toContainText('Check the sources');
  await expect(button('Delete')).toBeHidden();
  await button('Database details').click();
  await expect(button('Delete')).toBeVisible();
  await button('Database details').click();
  await expect(button('Delete')).toBeHidden();
});

test('a map outage leaves the memory readable and retry restores its links', async ({
  page,
  baseURL,
}) => {
  const { second, first } = await seed(page, baseURL!);
  await page.route('**/memory/graph/explain?*', (route) => route.abort(), { times: 1 });
  await page.goto('/databases/mission/memory');
  await expect(page.getByRole('heading', { name: second.title })).toBeVisible();
  await page.getByRole('button', { name: 'Retry map' }).click();
  await expect(page.getByRole('button', { name: 'Read ' + first.title })).toBeVisible();
});

test('searching for the other end of a path keeps its starting memory', async ({
  page,
  baseURL,
}) => {
  const { first, second } = await seed(page, baseURL!);
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await page.goto('/databases/mission/memory');
  await button('Open map').click();
  await button('Start path').click();
  const search = page.getByRole('searchbox', { name: 'Search memories' });
  await search.fill('clocks');
  await search.press('Enter');
  await expect(page.getByRole('heading', { name: first.title })).toBeVisible();
  await expect(page.locator('.path')).toContainText(second.title);
  await button('Find path').click();
  await expect(page.locator('.path')).toContainText('Caused by');
  await button('Clear path').click();
  await expect(button('Start path')).toBeVisible();
});
