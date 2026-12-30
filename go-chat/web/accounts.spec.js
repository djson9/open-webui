import { test, expect } from '@playwright/test';

const origin = 'http://127.0.0.1:18769';
const button = (page, name) => page.getByRole('button', { name, exact: true });
const identity = (ctx, name) =>
  ctx.addCookies([{ url: origin, name: 'fixture_user', value: name }]);
async function login(page, name) {
  await identity(page.context(), name);
  await page.goto('/');
  await page.getByText('Continue with Google').click();
}
async function invite(admin, name) {
  await button(admin, 'Manage access').click();
  await expect(admin.getByRole('dialog')).toContainText('use your Codex subscription');
  await admin.getByLabel('Google email address').fill(name + '@example.org');
  await button(admin, 'Add').click();
  await expect(admin.getByText(name + '@example.org', { exact: true })).toBeVisible();
  await button(admin, 'Close dialog').click();
}
const post = (ctx, id, path, data = {}) =>
  ctx.request.post(origin + '/api/' + path, {
    headers: { 'X-Chat-Account': id, Origin: origin },
    data
  });
const me = async (ctx) => (await ctx.request.get(origin + '/api/me')).json();

test('invited Google users can chat immediately with isolated history and no second login', async ({
  browser,
  page: admin
}) => {
  const ctx = await browser.newContext({ baseURL: origin });
  const guest = await ctx.newPage();
  try {
    await login(guest, 'blair');
    await expect(guest.getByRole('alert')).toContainText('doesn’t have access');
    expect((await ctx.request.get(origin + '/api/me')).status()).toBe(401);
    await login(admin, 'alex');
    await admin.locator('input[type=file]').setInputFiles({
      name: 'private.txt',
      mimeType: 'text/plain',
      buffer: Buffer.from('Only for Alex')
    });
    await expect(admin.getByText('Ready', { exact: true })).toBeVisible();
    await admin.locator('#prompt').fill('Private plans for Alex');
    await button(admin, 'Send').click();
    await expect(button(admin, 'Regenerate')).toBeVisible();
    const chatId = admin.url().split('/').pop();
    const filePath = await admin.locator('a[download]').getAttribute('href');
    expect(await (await admin.request.get(filePath)).text()).toBe('Only for Alex');
    await invite(admin, 'blair');
    const host = await me(admin.context());
    expect(host.admin).toBe(true);
    expect((await post(admin.context(), host.id, 'codex/disconnect')).status()).toBe(404);
    expect((await post(admin.context(), host.id, 'codex/connect')).status()).toBe(404);
    await guest.getByText('Continue with Google').click();
    await expect(guest.locator('#prompt')).toBeEditable();
    await expect(guest.locator('body')).not.toContainText('Connect Codex');
    await expect(guest.locator('footer')).toContainText('host’s Codex subscription');
    const who = await me(ctx);
    expect(who.email).toBe('blair@example.org');
    expect(Object.keys(who).sort()).toEqual(['admin', 'email', 'id']);
    expect((await post(ctx, who.id, 'codex/connect')).status()).toBe(404);
    expect((await post(ctx, who.id, 'codex/disconnect')).status()).toBe(404);
    await expect(guest.getByLabel('Model', { exact: true })).toHaveValue('gpt-5.4');
    expect(who.admin).toBe(false);
    await expect(button(guest, 'Manage access')).toHaveCount(0);
    expect(await (await ctx.request.get('/api/chats')).json()).toEqual([]);
    for (const path of [filePath, '/api/chat/' + chatId, '/api/chat/' + chatId + '/events']) {
      expect((await ctx.request.get(path)).status()).toBe(404);
    }
    expect((await post(ctx, who.id, 'chat/' + chatId, { op: 'delete' })).status()).toBe(404);
    expect(
      (
        await post(ctx, who.id, 'chat/new', {
          op: 'send',
          text: 'Use private file',
          files: [filePath.split('/').pop()]
        })
      ).status()
    ).toBe(404);
    expect((await post(ctx, host.id, 'chat/new', { op: 'send', text: 'Spoofed' })).status()).toBe(
      401
    );
    expect((await ctx.request.get('/api/members')).status()).toBe(403);
    expect(
      (await post(ctx, who.id, 'members', { email: 'chris@example.org', allow: true })).status()
    ).toBe(403);
    await guest.locator('input[type=file]').setInputFiles({
      name: 'invited.txt',
      mimeType: 'text/plain',
      buffer: Buffer.from('Only for Blair')
    });
    await expect(guest.getByText('Ready', { exact: true })).toBeVisible();
    await guest.locator('#prompt').fill('Use my notes');
    await button(guest, 'Send').click();
    await expect(guest.locator('pre')).toBeVisible();
    const download = await guest.locator('a[download]').getAttribute('href');
    expect((await admin.request.get(download)).status()).toBe(404);
    await guest.reload();
    await expect(guest.locator('pre')).toBeVisible();
    await guest.locator('#prompt').fill('Inspect isolated context');
    await button(guest, 'Send').click();
    await expect(guest.locator('article').last()).toContainText('Only for Blair');
    await expect(guest.locator('body')).not.toContainText('Only for Alex');
    await button(guest, 'Actions for Use my notes').click();
    await button(guest, 'Compact context').click();
    await expect(guest.getByText('Context compacted')).toBeVisible();
    await guest.reload();
    await expect(guest.getByText('Context compacted')).toBeVisible();
    await guest.locator('#prompt').fill('Inspect isolated context');
    await button(guest, 'Send').click();
    await expect(guest.locator('article').last()).toContainText('Short recap for the test.');
    await expect(guest.locator('article').last()).not.toContainText('Only for Blair');
    const saved = await (await ctx.request.get('/api/chat/' + guest.url().split('/').pop())).json();
    expect(saved.thread).toBe('');
    expect(saved).not.toHaveProperty('recap');
    expect(JSON.stringify(saved)).not.toContain('fixture-owner');
    await button(guest, 'New chat').click();
    await guest.locator('#prompt').fill('Plan a weekend for Blair');
    await button(guest, 'Send').click();
    await expect(button(guest, 'Stop')).toBeVisible();
    const guestChat = guest.url().split('/').pop();
    expect((await admin.request.get('/api/chat/' + guestChat)).status()).toBe(404);
    await guest.locator('#prompt').fill('This should stay paused');
    await button(guest, 'Queue message').click();
    await expect(button(guest, 'Remove pending message')).toBeVisible();
    await button(admin, 'Manage access').click();
    await button(admin, 'Remove blair@example.org').click();
    await button(admin, 'Revoke').click();
    await expect(admin.getByText('blair@example.org')).toHaveCount(0);
    expect((await ctx.request.get('/api/me')).status()).toBe(401);
    await guest.reload();
    await expect(guest.getByText('Continue with Google')).toBeVisible();
    await guest.getByText('Continue with Google').click();
    await expect(guest.getByRole('alert')).toContainText('doesn’t have access');
    await button(admin, 'Close dialog').click();
    await invite(admin, 'blair');
    await guest.getByText('Continue with Google').click();
    await expect(guest.locator('#prompt')).toBeEditable();
    await expect(guest.locator('body')).not.toContainText('Connect Codex');
    await expect(guest.locator('footer')).toContainText('host’s Codex subscription');
    const restored = await (await ctx.request.get('/api/chat/' + guestChat)).json();
    expect(restored.run).toBe('');
    expect(restored.error).toContain('Access removed');
    expect(restored.pending).toHaveLength(1);
    expect(restored.thread).toBe('');
    expect((await me(admin.context())).admin).toBe(true);
  } finally {
    await ctx.close();
  }
});

test('mobile invited chat, logout and shared browser account changes', async ({ page: p }) => {
  await login(p, 'alex');
  await invite(p, 'chris');
  await p.locator('#prompt').fill('Sensitive unsent draft');
  const stale = await p.context().newPage();
  await stale.goto('/');
  await expect(stale.locator('#prompt')).toBeVisible();
  await button(p, 'Sign out').click();
  await expect(stale.getByText('Continue with Google')).toBeVisible();
  await stale.close();
  await p.setViewportSize({ width: 360, height: 740 });
  await login(p, 'chris');
  await expect(p.locator('#prompt')).toBeEditable();
  await expect(p.locator('body')).not.toContainText('Connect Codex');
  await expect.poll(() => p.evaluate(() => document.body.scrollWidth)).toBe(360);
  await expect(p.locator('#prompt')).toBeEditable({ timeout: 10000 });
  await expect(p.locator('#prompt')).toHaveValue('');
  expect(await p.evaluate(() => Object.values(sessionStorage).join(''))).not.toContain(
    'Sensitive unsent draft'
  );
  await p.locator('#prompt').fill('A small code sample');
  await p.locator('#prompt').press('Enter');
  await expect(button(p, 'Regenerate')).toBeVisible();
  await button(p, 'Open sidebar').click();
  await expect(button(p, 'Disconnect Codex')).toHaveCount(0);
  await expect(button(p, 'Manage access')).toHaveCount(0);
  await button(p, 'Sign out').click();
  await expect(p.getByText('Continue with Google')).toBeVisible();
  expect((await p.request.get('/api/me')).status()).toBe(401);
});

test('sign-in recovers from a network error and pending server setup without reloading', async ({
  page
}) => {
  await page.clock.install();
  let status = 503;
  await page.route('**/auth/status', (route) =>
    route.fulfill({ status, json: { configured: status === 200 } })
  );
  await page.goto('/');
  await expect(page.getByRole('status')).toContainText('Can’t reach');
  status = 202;
  await button(page, 'Check again').click();
  await expect(page.getByRole('status')).toContainText('Google OAuth web client');
  await expect(page.getByRole('link', { name: 'Continue with Google' })).toHaveCount(0);
  status = 200;
  await page.clock.fastForward(16000);
  await expect(page.getByRole('link', { name: 'Continue with Google' })).toBeVisible();
});

test('stale Google callbacks stay rejected and offer a fresh sign-in', async ({ page }) => {
  const result = await page.goto('/auth/callback?state=stale&code=private-example');
  expect(result.status()).toBe(403);
  await expect(page.getByRole('alert')).toContainText('expired or is invalid');
  await expect(page).toHaveURL(origin + '/');
  expect((await page.request.get('/api/me')).status()).toBe(401);
  await expect(page.locator('body')).not.toContainText('private-example');
  await identity(page.context(), 'alex');
  await page.getByRole('link', { name: 'Continue with Google' }).click();
  await expect(page.locator('#prompt')).toBeEditable();
});

test('cancelling Google sign-in clears the request and allows another attempt', async ({
  page
}) => {
  const login = await page.request.get('/auth/login', { maxRedirects: 0 });
  const state = new URL(login.headers().location).searchParams.get('state');
  const callback = '/auth/callback?error=access_denied&state=' + encodeURIComponent(state);
  await page.goto(callback);
  await expect(page.getByRole('status')).toContainText('cancelled');
  await expect(page.getByRole('link', { name: 'Continue with Google' })).toBeVisible();
  expect((await page.request.get(callback)).status()).toBe(403);
  expect((await page.request.get('/api/me')).status()).toBe(401);
});

test('a rejected Google account switch cannot keep the previous admin session', async ({
  page,
  browser
}) => {
  const other = await browser.newContext({ baseURL: origin });
  try {
    const separate = await other.newPage();
    await login(separate, 'alex');
    await expect(button(separate, 'Manage access')).toBeVisible();
    await login(page, 'alex');
    await expect(button(page, 'Manage access')).toBeVisible();

    await identity(page.context(), 'devon');
    await page.goto('/auth/login');
    expect((await page.request.get('/api/me')).status()).toBe(401);
    expect((await page.request.get('/api/members')).status()).toBe(401);
    await expect(page.getByRole('alert')).toContainText('doesn’t have access');
    await expect(button(page, 'Manage access')).toHaveCount(0);
    expect((await me(other)).admin).toBe(true);
  } finally {
    await other.close();
  }
});
