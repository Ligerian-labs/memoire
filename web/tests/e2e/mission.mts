import { chromium, expect, type Page } from '@playwright/test';

const names = [
  'Separate sensor noise from repeated alerts',
  'Load terrain tiles before the descent window',
  'Use the alternate antenna during eclipse',
  'Check the fuel cells after a cold start',
  'Align the downlink with ground pass times',
  'Recover a stuck navigation queue',
  'Use one sequence number per packet',
  'Treat missing gyro readings as unknown',
  'Validate pressure readings against both sensors',
  'Reduce exposure on the horizon camera',
  'Stage map updates on the secondary computer',
  'Time the radio handshake before launch',
  'Log each correction with a reference clock',
  'Use the fallback when the blue beacon is dark',
  'Store the sample before acknowledging receipt',
  'Reject telemetry older than two orbits',
  'Wake the recorder before opening the channel',
  'Allow one buffer for late packets',
  'Recalibrate on every thermal cycle',
  'Freeze the offset during radio silence',
  'Avoid switching frequency during capture',
  'Reset the oscillator after overnight charging',
  'Record sensor time in UTC',
  'Drop stale observations after a restart',
];

export async function seed(page: Page, origin: string, sample: 'pair' | 'fleet' = 'pair') {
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
  if (sample === 'fleet') {
    for (const [i, title] of names.entries()) {
      const memory = await post(api + 'memories', {
        title,
        agent: ['Scout', 'Pilot', 'Vega', 'Atlas'][i % 4],
        kind: ['decision', 'procedure', 'fact', 'pitfall', 'fact'][i % 5],
        tags: ['telemetry', i % 2 ? 'radio' : 'thermal'],
        evidence: ['systems/clock.ts:' + (i + 1)],
        force: true,
      });
      if (i % 4 === 0) {
        await post(api + 'memories/' + memory.id + '/dispute', {
          reason: 'Ground tests are still pending.',
          agent: 'Analyst',
          session: 'review',
        });
      } else if (i % 3) {
        await post(api + 'memories/' + memory.id + '/confirm', {
          session: 'independent',
          agent: 'Observer',
          evidence: ['Ground test ' + i],
        });
      }
    }
  }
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
  return { first, second, post };
}

// Use the real sign-in cookie in a fresh browser context. Nothing is written to a user's profile.
export async function showcase(baseURL: string, check: boolean, memory: boolean) {
  const browser = await chromium.launch({ headless: check });
  try {
    const page = await browser.newPage({
      baseURL,
      viewport: check ? { width: 1440, height: 900 } : null,
    });
    const { second } = await seed(page, baseURL, 'fleet');
    const button = (name: string) => page.getByRole('button', { name, exact: true });
    if (memory) {
      await page.goto('/memory');
      await expect(page.getByRole('heading', { name: second.title })).toBeVisible();
      if (check) {
        await button('Mint tea').click();
        await button('Save example').click();
        await button('Dispute').click();
        await button('Start a new chat').click();
        await button('Without memory').click();
        const cafe = page.getByRole('region', { name: 'Café example' });
        await expect(cafe).toContainText('What would you like');
        await button('With memory').click();
        await expect(cafe).toContainText('still your usual');
        await button('Done').click();
        await button('Open map').click();
        await button('Focus Relay clocks drift at high temperatures').click();
        await button('Read memory').click();
        await expect(page.getByText('Thermal run 37').first()).toBeVisible();
        await button('Replay this memory').click();
        await button('Step 4, Now').click();
        await button('Try search').click();
        await expect(page.getByRole('dialog')).toContainText('This memory came up first');
        await button('Done').click();
        console.log('Demo verified. Traced a decision and found the edited memory in search.');
      } else {
        console.log(
          'Pick a drink and compare the two chats, then try Replay this memory. Close this tab to discard the example database.',
        );
        await page.waitForEvent('close', { timeout: 0 });
      }
      return;
    }
    await button('Recent memories').click();
    await page.getByRole('button', { name: /^Run/ }).click();
    await button('Focus results').click();
    await button('Flow').click();
    await expect(page.getByRole('link', { name: 'Map 26' })).toBeVisible();
    if (check) {
      await page.locator('app-streams button').filter({ hasText: 'disputed' }).click();
      await expect(page.getByRole('link', { name: 'Map 7' })).toBeVisible();
      await page.getByRole('link', { name: 'Trace ' + second.id }).click();
      await expect(page.getByText('Offline burns cannot reach the relay.').first()).toBeVisible();
      console.log('Demo verified. Explored 26 memories and traced a disputed decision.');
    } else {
      console.log('Try a ribbon or select disputed. Close the demo tab to discard the database.');
      await page.waitForEvent('close', { timeout: 0 });
    }
  } finally {
    await browser.close();
  }
}
