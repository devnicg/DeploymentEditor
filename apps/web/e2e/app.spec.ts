import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

async function signIn(page: Page, user: string) {
  await page.goto(`/auth/dev-login?user=${user}`);
  await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
}

async function accessible(page: Page) {
  const { violations } = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
}

async function openDemo(page: Page) {
  await page.getByRole('button', { name: 'Open demo' }).click();
  await expect(page.getByRole('navigation', { name: 'Command library' })).toBeVisible();
  return new URL(page.url()).pathname.split('/').pop()!;
}

test('signing in is required', async ({ page, request }) => {
  expect((await request.get('/api/projects')).status()).toBe(401);
  expect((await request.post('/api/projects', { data: { kind: 'demo' } })).status()).toBe(401);
  await page.goto('/healthz');
  await expect(page.locator('body')).toContainText('ok');
});

test('a user cannot reach the project of another user', async ({ browser }) => {
  const alice = await browser.newPage();
  await signIn(alice, 'e2e-alice');
  const id = await openDemo(alice);

  const bob = await browser.newPage();
  await signIn(bob, 'e2e-bob');
  const { csrf } = await (await bob.request.get('/api/me')).json();
  const headers = { 'x-csrf-token': csrf };
  for (const path of ['', '/script', '/export', '/files', '/report.pdf', '/file?path=Files', '/text?path=Files']) {
    expect((await bob.request.get(`/api/projects/${id}${path}`)).status(), path).toBe(404);
  }
  for (const path of ['/undo', '/duplicate', '/intunewin', '/branding']) {
    expect((await bob.request.post(`/api/projects/${id}${path}`, { headers })).status(), path).toBe(404);
  }
  expect((await bob.request.delete(`/api/projects/${id}`, { headers })).status()).toBe(404);
  // A valid session without the CSRF token changes nothing.
  expect((await alice.request.delete(`/api/projects/${id}`)).status()).toBe(403);
});

test('build a sequence, undo it and download a run kit', async ({ page }) => {
  const problems: string[] = [];
  page.on('console', (m) => m.type() === 'error' && problems.push(m.text()));
  page.on('pageerror', (e) => problems.push(e.message));
  await signIn(page, 'e2e-editor');
  await accessible(page);

  await page.getByRole('button', { name: 'New project' }).click();
  await page.getByLabel('Project name').fill('Keyboard project');
  await page.getByRole('button', { name: 'Create project' }).click();
  await expect(page.getByText('This sequence has no steps.')).toBeVisible();

  await page.keyboard.press('Control+k');
  await page.getByRole('combobox', { name: 'Command' }).fill('Start-ADTProcess');
  await page.keyboard.press('Enter');
  await expect(page.locator('.step')).toHaveCount(1);
  await page.getByRole('textbox', { name: /FilePath/ }).or(page.getByRole('combobox', { name: /FilePath/ })).fill('setup.exe');
  await page.getByLabel('Step name').fill('Run setup');
  await expect(page.locator('.step .name')).toHaveText('Run setup');
  await accessible(page);

  await page.keyboard.press('Control+p');
  await expect(page.locator('dialog .cm-content')).toContainText('.SYNOPSIS');
  // The editor renders only the visible lines, so read the script itself.
  const id = new URL(page.url()).pathname.split('/').pop();
  const { script } = await (await page.request.get(`/api/projects/${id}/script`)).json();
  expect(script).toContain("Start-ADTProcess -FilePath 'setup.exe'");
  await accessible(page);
  await page.keyboard.press('Escape');

  await page.locator('.step .body').click();
  await page.keyboard.press('Delete');
  await expect(page.locator('.step')).toHaveCount(0);
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(page.locator('.step')).toHaveCount(1);

  await page.keyboard.press('F5');
  const anyway = page.getByLabel('Continue anyway');
  if (await anyway.count()) await anyway.check();
  await accessible(page);
  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Download run kit' }).click();
  expect((await download).suggestedFilename()).toBe('Keyboard project - Sandbox.zip');
  expect(problems).toEqual([]);
});

test('dark theme and narrow screens stay usable', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' });
  await signIn(page, 'e2e-dark');
  await openDemo(page);
  await page.locator('.step .body').first().click();
  await accessible(page);
  await page.setViewportSize({ width: 390, height: 800 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
});
