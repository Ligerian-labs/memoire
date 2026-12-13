import { expect, test, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';

async function seed(page: Page, origin: string) {
  const slug = 'atlas-' + Date.now().toString(36);
  const email = slug + '@example.test';
  const headers = { Origin: origin, 'X-CSRF-Token': '' };
  const post = async (path: string, data: object) => {
    const response = await page.request.post('/v1/' + path, { data, headers });
    if (!response.ok()) throw new Error(path + ' ' + (await response.json()).error.code);
    return response.json();
  };
  await post('identity/registrations', {
    email,
    password: 'Synthetic-' + Date.now().toString(36) + '-Pa55phrase',
  });
  let token = '';
  await expect
    .poll(async () => {
      const captures = await (
        await page.request.get('/v1/notifications/dev/captures?channel=email')
      ).json();
      const mail = captures.find((m: { target: string }) => m.target === email);
      token = mail
        ? (/#token=([A-Za-z0-9_\-.~%]+)/.exec(JSON.stringify(mail.rendered))?.[1] ?? '')
        : '';
      return token;
    })
    .toBeTruthy();
  const login = await post('identity/email-verifications/confirm', { token });
  headers['X-CSRF-Token'] = login.csrf_token;
  const { organization } = await post('identity/organizations', { name: 'Flight systems', slug });
  const team = await page.request.put('/v1/identity/session/organization', {
    headers,
    data: { organization_id: organization.id },
  });
  expect(team.ok()).toBe(true);
  await post('memoire/databases', { name: 'mission', kind: 'persistent' });
  const api = 'memoire/databases/mission/memory/';
  await post(api + 'init', {});
  const first = await post(api + 'memories', {
    title: 'Relay clocks drift at high temperatures',
    body: 'The timer lost two seconds during the thermal test.',
    kind: 'pitfall',
    agent: 'Scout',
    tags: ['timing', 'relay'],
    evidence: ['systems/clock.ts:22'],
  });
  await post(api + 'memories/' + first.id + '/revise', {
    body: 'The timer lost three seconds during the thermal test.',
    reason: 'Repeat run',
    agent: 'Scout',
  });
  await post(api + 'memories/' + first.id + '/confirm', {
    session: 'second',
    agent: 'Observer',
    evidence: ['Thermal run 37'],
  });
  const second = await post(api + 'memories', {
    title: 'Sync packets before each burn',
    body: 'Use a fresh relay timestamp before firing the engines.',
    agent: 'Pilot',
    kind: 'decision',
    tags: ['relay', 'guidance'],
    evidence: ['systems/clock.ts:41', 'flight/burn.ts:83'],
    links: [{ to: first.id, relation: 'caused_by', note: 'Drift changes the ignition window.' }],
  });
  await post(api + 'memories/' + second.id + '/dispute', {
    agent: 'Analyst',
    session: 'third',
    reason: 'Offline burns cannot reach the relay.',
  });
  await page.goto('/databases/mission/console');
  return { first, second };
}

test('SQL studio and memory paths', async ({ page, baseURL }) => {
  const { first, second } = await seed(page, baseURL!);
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await button('New query').click();
  const editor = page.getByRole('textbox', { name: 'SQL', exact: true });
  await expect(button('Query 2')).toBeVisible();
  await editor.click();
  await page.keyboard.insertText(
    'SELECT id, status, kind, author_agent, rev, title FROM memoire_memory_memories ORDER BY seq;',
  );
  await editor.press('Control+Enter');
  const grid = page.locator('table.grid tbody tr');
  await expect(grid).toHaveCount(2);
  let queries = 0;
  page.on('request', (req) => {
    if (req.url().endsWith('/mission/query')) queries++;
  });
  await button('Focus results').click();
  await button('Flow').click();
  await page.getByRole('button', { name: 'Follow Scout → pitfall → confirmed' }).press('Enter');
  await expect(grid).toHaveCount(1);
  await expect(grid).toContainText('Scout');
  await button('Clear filters').click();
  await button('Profiles').click();
  await button('Filter status').click();
  await expect(page.getByLabel('Filter column')).toHaveValue('1');
  await button('Include disputed').click();
  await expect(grid).toHaveCount(1);
  await button('Pin comparison').click();
  await button('Clear filters').click();
  await expect(page.getByText('1 pinned', { exact: true })).toBeVisible();
  await button('Include confirmed').click();
  await expect(grid).toHaveCount(1);
  await expect(grid).toContainText('Scout');
  const file = page.waitForEvent('download');
  await button('Download JSON').click();
  const data = JSON.parse(readFileSync(await (await file).path(), 'utf8'));
  expect(data.rows).toHaveLength(1);
  expect(data.rows[0][0]).toBe(first.id);
  expect(queries).toBe(0);
  await expect(page.getByRole('link', { name: 'Map 1' })).toBeVisible();
  await page.screenshot({ path: 'test-results/screenshots/studio.png', animations: 'disabled' });
  await page.getByRole('link', { name: 'Trace ' + first.id }).click();
  await expect(page.getByRole('heading', { name: first.title })).toBeVisible();
  await expect(page.getByText('Thermal run 37')).toBeVisible();
  await expect(page.locator('app-inspector del')).toContainText('two seconds');
  await button('v1').click();
  await expect(page.locator('app-inspector del')).toHaveCount(0);
  await expect(page.getByText('1 from SQL')).toBeVisible();
  await button('Activity').click();
  await expect(page.getByRole('slider', { name: 'Browse events' })).toBeVisible();
  await button('Earlier event').click();
  await expect(page.locator('app-activity article')).toContainText('Pilot');
  await button('Matches').click();
  await page.getByLabel('Recall memories').fill('zzznosuchentry');
  await button('Recall').click();
  await expect(page.getByText('No memories found.', { exact: false })).toBeVisible();
  await button('Reset').click();
  await page.locator('.hit').filter({ hasText: first.title }).click();
  await expect(page.getByRole('heading', { name: first.title })).toBeVisible();
  await button('Toggle node lookup').click();
  await page.getByLabel('Node label').fill('systems/clock.ts');
  await button('Find node').click();
  await expect(page.getByRole('heading', { name: 'systems/clock.ts' })).toBeVisible();
  await button('Back one node').click();
  await expect(page.getByRole('heading', { name: first.title })).toBeVisible();
  await button('Start path').click();
  await button('Focus ' + second.title).click();
  await expect(page.getByText('Offline burns cannot reach the relay.')).toBeVisible();
  await page.screenshot({
    path: 'test-results/screenshots/neighborhood.png',
    animations: 'disabled',
  });
  await button('Find path').click();
  await expect(page.getByText('1 hop', { exact: true })).toBeVisible();
  await expect(page.getByText('Drift changes the ignition window.').first()).toBeVisible();
  await page.screenshot({ path: 'test-results/screenshots/atlas.png', animations: 'disabled' });
  await page.setViewportSize({ width: 320, height: 640 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
  await button('Open in console').click();
  await expect(editor).toContainText('memoire_memory_memories');
  expect(queries).toBe(0);
  await editor.press('Control+Enter');
  await expect(grid).toContainText('Pilot');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
});

test('SQL studio drafts, selection, plans, saved queries and a full-table drill down', async ({
  page,
  baseURL,
}) => {
  await seed(page, baseURL!);
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  const editor = page.getByRole('textbox', { name: 'SQL', exact: true });
  const grid = page.locator('table.grid tbody tr');
  await button('Explore flows').click();
  await editor.press('Control+Enter');
  await expect(page.locator('app-streams')).toBeVisible();
  const firstAxis = page.getByLabel('Flow column 1');
  await firstAxis.selectOption({ label: 'kind' });
  await button('Focus results').click();
  await expect(page.getByRole('dialog', { name: 'Result workspace' })).toBeVisible();
  await expect(firstAxis).toHaveValue('1');
  await firstAxis.selectOption({ label: 'agent' });
  await page.screenshot({ path: 'test-results/screenshots/flows.png', animations: 'disabled' });
  await button('Later matches').click();
  await expect(grid).toHaveCount(40);
  await button('Choose columns').click();
  await page.getByRole('checkbox', { name: 'kind' }).uncheck();
  await expect(page.getByRole('button', { name: 'Sort kind' })).toHaveCount(0);
  await button('Show all').click();
  await button('Choose columns').click();
  await page.locator('app-streams button').filter({ hasText: 'disputed' }).click();
  await expect(grid).toHaveCount(30);
  await button('Filter latency_ms').click();
  await page.getByLabel('Minimum').fill('40');
  await page.getByLabel('Maximum').fill('65');
  await expect(grid).toHaveCount(
    Array.from({ length: 30 }, (_, i) => (((i + 1) * 8 * 17) % 93) + 4).filter(
      (n) => n >= 40 && n <= 65,
    ).length,
  );
  await button('Exit focus').click();
  await button('New query').click();
  await expect(button('Query 2')).toBeVisible();
  await editor.click();
  await page.keyboard.insertText('select 4; select 7;');
  await editor.press('End');
  for (let i = 0; i < 9; i++) await page.keyboard.press('Shift+ArrowLeft');
  await editor.press('Control+Enter');
  await expect(page.getByTestId('results').locator('.result')).toHaveCount(1);
  await expect(grid).toContainText('7');
  await button('Format').click();
  await expect(editor).toContainText(/SELECT\s+4;/);
  await button('Query 1').click();
  await expect(grid.first()).toContainText('disputed');
  await button('Query 2').click();
  await expect(button('Query 2')).toHaveAttribute('aria-pressed', 'true');
  await expect(editor).toContainText(/SELECT\s+4;/);
  await editor.press('ControlOrMeta+z');
  await expect(editor).toContainText('select 4; select 7;');
  await button('Format').click();
  await expect(editor).toContainText(/SELECT\s+4;/);
  await button('Save').click();
  await page.getByLabel('Query name').fill('Two values');
  await button('Save query').click();
  await page.reload();
  await button('Library').click();
  await page.getByRole('button', { name: /Two values/ }).click();
  await expect(editor).toContainText(/SELECT\s+4;/);
  await page.getByRole('link', { name: 'memoire_memory_memories', exact: true }).click();
  await button('Filter status').click();
  await button('Include disputed').click();
  await expect(grid).toHaveCount(1);
  await button('Query whole table').click();
  await expect(editor).toContainText('LIMIT 10000');
  await expect(page.getByRole('textbox', { name: /Parameters/ })).toHaveValue('["disputed"]');
  await button('Explain').click();
  await expect(page.getByTestId('results')).toContainText('SCAN');
  await editor.press('Control+Enter');
  await expect(grid).toContainText('Pilot');
});

test('SQL studio searches all 10,000 rows, keeps source numbers and never runs a restored draft', async ({
  page,
  baseURL,
}) => {
  await seed(page, baseURL!);
  const editor = page.getByRole('textbox', { name: 'SQL', exact: true });
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  let queries = 0;
  page.on('request', (req) => {
    if (req.url().endsWith('/mission/query')) queries++;
  });
  await expect(button('Recent memories')).toBeVisible();
  await editor.click();
  await page.keyboard.insertText('SELECT * FROM memoire_memory_mem');
  await button('Suggest').click();
  await expect(page.getByRole('option', { name: /memoire_memory_memories/ })).toBeVisible();
  await page.keyboard.press('Escape');
  await editor.press('ControlOrMeta+a');
  await page.keyboard.insertText(
    "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<10000) SELECT n, 'reading-'||n AS name FROM seq;",
  );
  await editor.press('Control+Enter');
  const grid = page.locator('table.grid tbody tr');
  await expect(grid).toHaveCount(200);
  await page.getByLabel('Search rows').fill('reading-10000');
  await expect(grid).toHaveCount(1);
  await button('Explore row 10000').click();
  await expect(page.getByRole('dialog')).toContainText('reading-10000');
  await page.keyboard.press('Escape');
  await button('New query').click();
  await expect(button('Query 2')).toBeVisible();
  await button('Query 1').click();
  await expect(grid).toHaveCount(1);
  await expect(grid).toContainText('reading-10000');
  expect(queries).toBe(1);
});
