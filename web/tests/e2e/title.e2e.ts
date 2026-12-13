import { expect, test } from '@playwright/test';

test('the optional star hunt can be finished and replayed without disturbing sign-in', async ({
  page,
}) => {
  await page.goto('/');
  const password = page.getByLabel('Password', { exact: true });
  await expect(password).toBeVisible();
  await password.fill('synthetic-example');
  await page.getByRole('button', { name: 'Show password' }).click();
  await expect(password).toHaveAttribute('type', 'text');
  await page.getByRole('button', { name: 'Hide password' }).click();
  await expect(password).toHaveAttribute('type', 'password');
  const sound = page.getByRole('button', { name: 'Sound' });
  await expect(sound).toHaveAttribute('aria-pressed', 'false');
  await sound.click();
  await expect(sound).toHaveAttribute('aria-pressed', 'true');
  await sound.click();
  await page.getByRole('button', { name: 'Pause animations' }).click();
  await expect(page.getByRole('button', { name: 'Resume animations' })).toBeVisible();
  await expect.poll(() => page.evaluate(() => document.getAnimations().length)).toBe(0);
  await page.getByRole('button', { name: 'Resume animations' }).click();
  await expect.poll(() => page.evaluate(() => document.getAnimations().length)).toBeGreaterThan(0);
  await page.getByRole('button', { name: 'Collect star 1' }).press('Enter');
  await expect(page.getByRole('status')).toContainText('1 / 3');
  await page.getByRole('button', { name: 'Collect star 2' }).click();
  await page.getByRole('button', { name: 'Collect star 3' }).click();
  await expect(page.getByRole('status')).toContainText('Starfall');
  await page.getByRole('button', { name: 'Play again' }).click();
  await expect(page.getByRole('button', { name: /Collect star/ })).toHaveCount(3);
  await expect(password).toHaveValue('synthetic-example');
});

test('the whole scene and forms fit a small phone with reduced motion', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Welcome back' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Resume animations' })).toBeVisible();
  await expect.poll(() => page.evaluate(() => document.getAnimations().length)).toBe(0);
  for (const number of [1, 2, 3]) {
    const star = page.getByRole('button', { name: 'Collect star ' + number });
    await expect(star).toBeInViewport({ ratio: 1 });
    await star.click();
  }
  await expect(page.getByRole('status')).toContainText('Starfall');
  await expect(page.getByRole('button', { name: 'Sign in' })).toBeEnabled();
  await page.getByRole('link', { name: 'Create one' }).click();
  await expect(page.getByRole('heading', { name: 'Create an account' })).toBeVisible();
  await expect(page.getByRole('status')).toContainText('Starfall');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
  await expect(page.getByRole('button', { name: 'Create account' })).toBeEnabled();
});

test('the stack opens even without WebGL and replay reassembles it', async ({ page }) => {
  await page.addInitScript(() => {
    const get = HTMLCanvasElement.prototype.getContext;
    Object.defineProperty(HTMLCanvasElement.prototype, 'getContext', {
      value: function (type: string, ...args: unknown[]) {
        return type === 'webgl2' ? null : Reflect.apply(get, this, [type, ...args]);
      },
    });
  });
  await page.goto('/');
  const stack = page.getByRole('img', { name: 'Database stack' });
  await expect(stack).toBeVisible();
  for (const n of [1, 2, 3]) await page.getByRole('button', { name: 'Collect star ' + n }).click();
  await expect(page.getByRole('img', { name: 'Open database layers' })).toBeVisible();
  await page.getByRole('button', { name: 'Play again' }).click();
  await expect(stack).toBeVisible();
});

test('a failed attempt stays on the form and paused registration skips the launch', async ({
  page,
}) => {
  await page.goto('/register');
  await page.getByLabel('Email').fill('nova@example.test');
  await page.getByLabel('Password', { exact: true }).fill('synthetic-password');
  let attempts = 0;
  await page.route('**/v1/identity/registrations', async (route) => {
    attempts++;
    if (attempts === 1) {
      await route.fulfill({ status: 409, json: { error: { code: 'email_taken' } } });
    } else {
      await route.fulfill({ json: { status: 'pending' } });
    }
  });
  const create = page.getByRole('button', { name: 'Create account' });
  await create.click();
  await expect(page.getByRole('alert')).toContainText('already exists');
  await expect(page.locator('app-warp')).toHaveCount(0);
  await page.getByRole('button', { name: 'Pause animations' }).click();
  await page.locator('form').evaluate((form: HTMLFormElement) => {
    form.requestSubmit();
    form.requestSubmit();
  });
  await expect(page.getByRole('heading', { name: 'Check your email' })).toBeVisible();
  expect(attempts).toBe(2);
  await expect(page.locator('app-warp')).toHaveCount(0);
});
