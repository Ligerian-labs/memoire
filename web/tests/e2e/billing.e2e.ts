import { expect, test } from '@playwright/test';
import { seed } from './mission.mjs';

test('compare plans, choose Pro and manage complimentary access and coupons', async ({
  page,
  baseURL,
}) => {
  const summary = {
    enabled: true,
    admin: true,
    manages: true,
    plan: 'free',
    paid: 'free',
    complimentary: 'free',
    active: 1,
    max_databases: 1,
    max_bytes: 31457280,
    customer: false,
    checkout: true,
  };
  const user = { ...summary, id: 'usr_01', email: 'pilot@example.test' };
  let promo: Record<string, unknown> | null = null;
  let plan = '';
  await page.route('**/v1/memoire/billing', (route) => route.fulfill({ json: summary }));
  await page.route('**/v1/memoire/billing/refresh', (route) => {
    expect(route.request().method()).toBe('POST');
    return route.fulfill({ json: { ...summary, active: 0 } });
  });
  await page.route('**/v1/memoire/billing/checkout', (route) => {
    plan = route.request().postDataJSON().plan;
    return route.fulfill({ status: 503, json: { error: { code: 'billing_unavailable' } } });
  });
  await page.route('**/v1/memoire/admin/**', (route) => {
    const url = new URL(route.request().url());
    const body = route.request().postDataJSON();
    if (url.pathname.endsWith('/accounts'))
      return route.fulfill({ json: { stripe: true, test: true, items: [user] } });
    if (url.pathname.endsWith('/grant')) {
      user.complimentary = body.plan;
      user.plan = body.plan;
      return route.fulfill({ status: 204 });
    }
    if (url.pathname.endsWith('/disable')) {
      promo = null;
      return route.fulfill({ status: 204 });
    }
    if (!body) return route.fulfill({ json: { items: promo ? [promo] : [] } });
    promo = { ...body, id: 'promo_demo', amount: body.percent + '%', active: true, used: 0 };
    return route.fulfill({ json: promo });
  });
  await seed(page, baseURL!);
  await page.getByRole('link', { name: 'Billing', exact: true }).click();
  await expect(page.getByText('€19.99', { exact: true })).toBeVisible();
  await expect(page.getByText('1 of 1 active database')).toBeVisible();
  await page.screenshot({ path: 'test-results/screenshots/billing.png', animations: 'disabled' });
  await page.getByRole('button', { name: 'Refresh', exact: true }).click();
  await expect(page.getByText('0 of 1 active database')).toBeVisible();
  await page.getByRole('button', { name: 'Choose Pro' }).click();
  await expect(page.getByRole('alert')).toContainText('Stripe');
  expect(plan).toBe('pro');
  await page.getByRole('link', { name: 'Admin dashboard' }).click();
  await expect(page.getByText(user.email)).toBeVisible();
  page.on('dialog', (d) => d.accept());
  await page.getByLabel('Complimentary plan').selectOption('ultra');
  await page.getByRole('button', { name: 'Save access' }).click();
  await expect.poll(() => user.complimentary).toBe('ultra');
  await page.getByLabel('Discount code').fill('ORBIT');
  await page.getByLabel('Percentage').fill('25');
  await page.getByRole('button', { name: 'Create code' }).click();
  await expect(page.getByText('ORBIT', { exact: true })).toBeVisible();
  expect(promo).toMatchObject({ percent: 25, duration: 'once', plan: null });
  await page.screenshot({ path: 'test-results/screenshots/admin.png', animations: 'disabled' });
  await page.getByRole('button', { name: 'Disable ORBIT' }).click();
  await expect(page.getByText('ORBIT', { exact: true })).toHaveCount(0);
  await page.setViewportSize({ width: 360, height: 800 });
  await expect
    .poll(() => page.evaluate(() => document.documentElement.scrollWidth))
    .toBeLessThanOrEqual(360);
});
