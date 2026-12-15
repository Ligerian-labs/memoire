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
  await button('Start a new chat').click();
  await expect(tour).toContainText('Disputed');
  await button('Try again').click();
  await button('Save example').click();
  await button('Confirm').click();
  await button('Start a new chat').click();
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

test('open team memory from the main menu and replay a real correction and review', async ({
  page,
  baseURL,
}) => {
  const { first, second } = await seed(page, baseURL!, 'fleet');
  await page.goto('/databases');
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await page.getByRole('link', { name: 'Team memory', exact: true }).click();
  await expect(page).toHaveURL(/\/memory$/);
  await button('Skip example').click();
  await expect(page.getByRole('heading', { name: second.title })).toBeVisible();
  await expect(page.getByText('26 memories from 4 agents')).toBeVisible();
  await expect(page.locator('.hit')).toHaveCount(26);
  await expect(page.getByRole('link', { name: 'Console' })).toHaveCount(0);
  await page.screenshot({
    path: 'test-results/screenshots/team-memory.png',
    animations: 'disabled',
  });
  await button('Disputed memories').click();
  await expect(page.locator('.hit')).toHaveCount(7);
  await button('Read ' + first.title).click();
  await button('Replay this memory').click();
  const dialog = page.getByRole('dialog', { name: 'Memory replay' });
  await expect(dialog).toContainText('Scout saved');
  await expect(dialog).toContainText('two seconds');
  await button('Next').click();
  await expect(dialog).toContainText('Repeat run');
  await expect(dialog.locator('del')).toContainText('two seconds');
  await expect(dialog.locator('ins')).toContainText('three seconds');
  await expect(dialog.locator('ins mark')).toHaveText('three');
  await page.screenshot({ path: 'test-results/screenshots/replay.png', animations: 'disabled' });
  await page.keyboard.press('ArrowRight');
  await expect(dialog).toContainText('Observer confirmed');
  await expect(dialog).toContainText('Thermal run 37');
  await button('Next').click();
  await expect(dialog).toContainText('What an agent can find now');
  await expect(dialog).toContainText('three seconds');
  await expect(dialog).not.toContainText('two seconds');
  await page.keyboard.press('Escape');
  await expect(button('Replay this memory')).toBeFocused();
  await button('Back').click();
  await expect(page.locator('.hit')).toHaveCount(7);
  await button('Replay this memory').click();
  await button('Next').click();
  await expect(dialog).toContainText('Offline burns cannot reach the relay.');
  await button('Next').click();
  await expect(dialog).toContainText('Disputed');
  await button('Done').click();
  await expect(dialog).toHaveCount(0);
});

test('team memory keeps databases separate and never creates a store', async ({
  page,
  baseURL,
}) => {
  const { post, second } = await seed(page, baseURL!);
  await post('memoire/databases', { name: 'alpha', kind: 'persistent' });
  await page.goto('/memory');
  const picker = page.getByLabel('Memory database');
  await expect(picker).toHaveValue('');
  await expect(page.getByRole('region', { name: 'Café example' })).toBeVisible();
  await page.getByRole('button', { name: 'Mint tea' }).click();
  await expect(page.getByText(/Each database keeps its own notes/)).toBeVisible();
  await expect(page.locator('app-atlas')).toHaveCount(0);
  await picker.selectOption('mission');
  await expect(page.getByRole('button', { name: 'Mint tea' })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await post('memoire/databases', { name: 'memory', kind: 'persistent' });
  await page.reload();
  await expect(page.getByText('Memory isn’t set up in memory yet')).toBeVisible();
  await expect(picker).toHaveValue('memory');
  await picker.selectOption('mission');
  await expect(page.getByRole('heading', { name: second.title })).toBeVisible();
  await picker.selectOption('memory');
  await expect(page.getByText('Memory isn’t set up in memory yet')).toBeVisible();
  await expect(page.getByRole('heading', { name: second.title })).toHaveCount(0);
});

test('try a live search on a phone without changing the note, list or filters', async ({
  page,
  baseURL,
}) => {
  await page.setViewportSize({ width: 320, height: 640 });
  const { first } = await seed(page, baseURL!);
  await page.goto('/memory');
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await expect(page.locator('.hit')).toHaveCount(2);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
  await button('Confirmed memories').click();
  await expect(page.locator('.hit')).toHaveCount(1);
  await page.locator('.hit').click();
  await expect(page.getByRole('heading', { name: first.title })).toBeInViewport();
  await button('Replay this memory').click();
  await button('Step 4, Now').click();
  const dialog = page.getByRole('dialog', { name: 'Memory replay' });
  const trial = dialog.getByRole('searchbox');
  await expect(trial).toHaveValue('Relay');
  expect(await trial.evaluate((el) => el.clientWidth)).toBeGreaterThan(110);
  await button('Try search').click();
  await expect(dialog).toContainText('This memory came up first');
  await page.screenshot({
    path: 'test-results/screenshots/mobile-lookup.png',
    animations: 'disabled',
  });
  await trial.fill('banana');
  await trial.press('ArrowLeft');
  await trial.press('Enter');
  await expect(dialog).toContainText('No matches');
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await button('Done').click();
  await button('Back to list').click();
  await expect(page.locator('.hit')).toHaveCount(1);
  await expect(button('Confirmed memories')).toHaveAttribute('aria-pressed', 'true');
});

test('explain when a check stops counting and when a concern is resolved', async ({
  page,
  baseURL,
}) => {
  const { first, second, post } = await seed(page, baseURL!);
  const api = 'memoire/databases/mission/memory/memories/';
  await post(api + first.id + '/revise', {
    agent: 'Vega',
    body: 'The loss was four seconds.',
    reason: 'Corrected clock',
  });
  await post(api + second.id + '/resolve', { agent: 'Pilot', reason: 'Added an offline option' });
  await page.goto('/memory');
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await page.locator('.hit').filter({ hasText: first.title }).click();
  await button('Replay this memory').click();
  const dialog = page.getByRole('dialog', { name: 'Memory replay' });
  await expect(page.locator('app-inspector > header')).toContainText('Saved by Scout');
  await button('Step 3, Confirmed').click();
  await expect(dialog).toContainText('doesn’t count for the current text');
  await button('Step 5, Now').click();
  await expect(dialog).toContainText('Unverified');
  await button('Done').click();
  await page.locator('.hit').filter({ hasText: second.title }).click();
  await button('Replay this memory').click();
  await button('Step 3, Resolved').click();
  await expect(dialog).toContainText('Added an offline option');
  await button('Next').click();
  await expect(dialog).not.toContainText('Offline burns cannot reach');
});

test('teach a preference to one agent and compare the next chat with and without memory', async ({
  page,
  baseURL,
}) => {
  await seed(page, baseURL!, 'fleet');
  await page.goto('/memory');
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  const cafe = page.getByRole('region', { name: 'Café example' });
  await expect(cafe).toBeVisible();
  await expect(page.locator('.hit')).toHaveCount(26);
  await expect(button('Save example')).toBeInViewport();
  const writes: string[] = [];
  page.on('request', (req) => {
    if (req.url().includes('/mission/') && req.method() !== 'GET') writes.push(req.url());
  });
  await button('Mint tea').click();
  await page.screenshot({ path: 'test-results/screenshots/cafe.png', animations: 'disabled' });
  await button('Save example').click();
  await expect(cafe).toContainText('Scout saved');
  await expect(cafe).toContainText('Mint tea');
  await expect(cafe).toContainText('Unverified');
  await button('Start a new chat').click();
  await expect(cafe).toContainText('Nova');
  await expect(cafe).toContainText('Mint tea');
  await button('Without memory').click();
  await expect(cafe).toContainText('What would you like');
  await expect(cafe).not.toContainText('Mint tea');
  await page.screenshot({
    path: 'test-results/screenshots/without-memory.png',
    animations: 'disabled',
  });
  await button('With memory').click();
  await expect(cafe).toContainText('Mint tea');
  await expect(button('With memory')).toHaveAttribute('aria-pressed', 'true');
  await page.screenshot({
    path: 'test-results/screenshots/with-memory.png',
    animations: 'disabled',
  });
  await button('Try again').click();
  await button('Cocoa').click();
  await button('Save example').click();
  await button('Dispute').click();
  await button('Start a new chat').click();
  await expect(cafe).toContainText('Disputed');
  await expect(cafe).toContainText('still your usual');
  await button('Done').click();
  await expect(cafe).toBeHidden();
  await expect(page.locator('.hit')).toHaveCount(26);
  await page.reload();
  await expect(page.locator('.hit')).toHaveCount(26);
  await expect(cafe).toBeHidden();
  await button('How memory works').click();
  await expect(cafe).toBeVisible();
  await expect(button('Latte')).toHaveAttribute('aria-pressed', 'true');
  await button('Skip example').click();
  expect(writes).toEqual([]);
});

test('the café example fits a small phone, pauses motion and leaves the search alone', async ({
  page,
  baseURL,
}) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await seed(page, baseURL!);
  await page.goto('/memory');
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await button('Skip example').click();
  const search = page.getByRole('searchbox', { name: 'Search memories' });
  await search.fill('clocks');
  await search.press('Enter');
  await expect(page.locator('.hit')).toHaveCount(1);
  await button('How memory works').click();
  const cafe = page.getByRole('region', { name: 'Café example' });
  await expect(cafe).toBeVisible();
  await expect(button('Save example')).toBeInViewport();
  await page.screenshot({
    path: 'test-results/screenshots/cafe-phone.png',
    animations: 'disabled',
  });
  expect(
    await cafe.evaluate(
      (n) => n.getAnimations({ subtree: true }).filter((a) => a.playState === 'running').length,
    ),
  ).toBe(0);
  await button('Save example').click();
  await button('Confirm').click();
  await button('Start a new chat').click();
  await expect(cafe).toContainText('Confirmed');
  await expect(cafe).toContainText('Latte');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
  await button('Done').click();
  await expect(search).toHaveValue('clocks');
  await expect(page.locator('.hit')).toHaveCount(1);
});
