import { test, expect } from '@playwright/test';
test('chat lifecycle', async ({ page: p }) => {
  const exact = true,
    btn = (name) => p.getByRole('button', { name, exact }),
    input = p.locator('#prompt');
  p.on('pageerror', (e) => {
    throw e;
  });
  await p.goto('/');
  await expect(p).toHaveTitle('Chat');
  await expect(p.getByRole('heading', { name: 'Chat', exact: true })).toBeVisible();
  await p.getByText('Continue with Google').click();
  await input.fill('Plan a weekend trip');
  await btn('Send').click();
  await expect(btn('Stop')).toBeVisible();
  await expect(p).toHaveTitle('Plan a weekend trip · Chat');
  const actions = btn('Actions for Plan a weekend trip');
  await expect(btn('Compact context')).toHaveCount(0);
  await actions.click();
  await expect(btn('Compact context')).toBeDisabled();
  await actions.click();
  await input.fill('Add code');
  await btn('Queue message').click();
  await expect(btn('Remove pending message')).toBeVisible();
  await p.reload();
  await expect(p.locator('pre')).toBeVisible({ timeout: 12000 });
  await expect(btn('Regenerate')).toBeVisible();
  await btn('Edit response').last().click();
  await p.getByLabel('Edit message', { exact }).fill('Updated answer');
  await btn('Save').click();
  await expect(p.getByText('Updated answer')).toBeVisible();
  await p.reload();
  await expect(p.getByText('Updated answer')).toBeVisible();
  await expect(btn('Compact context')).toHaveCount(0);
  await actions.click();
  await expect(p.locator('header').getByRole('button', { name: 'Compact context' })).toHaveCount(0);
  await btn('Compact context').click();
  await expect(p.getByText('Context compacted')).toBeVisible();
  await btn('Fork from here').first().click();
  await expect(p.locator('.title', { hasText: 'Fork · Plan a weekend trip' })).toBeVisible();
  await expect(p.getByText('Updated answer')).toHaveCount(0);
  await actions.click();
  await expect(btn('Compact context')).toHaveCount(0);
  await btn('Pin').click();
  await expect(p.getByText('Pinned', { exact })).toBeVisible();
  await actions.click();
  await btn('Archive').click();
  await expect(actions).toHaveCount(0);
  await btn('Archived chats').click();
  await actions.click();
  await btn('Restore').click();
  await expect(actions).toHaveCount(0);
  await btn('New chat').click();
  await p
    .locator('input[type=file]')
    .setInputFiles({ name: 'ideas.txt', mimeType: 'text/plain', buffer: Buffer.from('data') });
  await expect(p.getByText('Ready', { exact })).toBeVisible();
  await input.fill('Use this file');
  await btn('Send').click();
  await expect(p.getByText('ideas.txt')).toBeVisible();
  await btn('Stop').click();
  await expect(p.getByText('Stopped', { exact })).toBeVisible();
  await p.setViewportSize({ width: 375, height: 760 });
  await expect(btn('Open sidebar')).toBeVisible();
  await expect(btn('Compact context')).toHaveCount(0);
  await expect.poll(() => p.evaluate(() => document.body.scrollWidth)).toBe(375);
  await btn('Open sidebar').click();
  await btn('Sign out').click();
  await expect(p.getByText('Continue with Google')).toBeVisible();
});

test('switch chats, reconnect, search, theme and rejected attachment', async ({ page: p }) => {
  const btn = (name) => p.getByRole('button', { name, exact: true }),
    input = p.locator('#prompt');
  await p.goto('/');
  await p.getByText('Continue with Google').click();
  await input.fill('Other weekend plans');
  await input.press('Enter');
  await expect(btn('Stop')).toBeVisible();
  const chat = p.url();
  await btn('New chat').click();
  await input.fill('Separate draft');
  await p.getByRole('searchbox').fill('Other weekend');
  await p.locator('.title', { hasText: 'Other weekend plans' }).click();
  await expect(p).toHaveURL(chat);
  await expect(p.getByText(/Take the ferry/)).toBeVisible({ timeout: 10000 });
  await btn('New chat').click();
  await expect(input).toHaveValue('Separate draft');
  await btn('Change theme').click();
  await btn('Change theme').click();
  await expect(p.locator('html')).toHaveAttribute('data-theme', 'dark');
  await p.locator('input[type=file]').setInputFiles({
    name: 'bad.bin',
    mimeType: 'application/octet-stream',
    buffer: Buffer.from([0, 1, 2])
  });
  await expect(p.getByText(/Use PNG/)).toBeVisible();
  await expect(btn('Send')).toBeDisabled();
  await btn('Remove file').click();
  await expect(btn('Send')).toBeEnabled();
});

test('each file stays pending until acknowledged, then the files survive an assistant fork', async ({
  page
}) => {
  const btn = (name) => page.getByRole('button', { name, exact: true });
  await page.goto('/');
  await page.getByText('Continue with Google').click();
  await page.locator('#prompt').fill('Keep my attachments');
  let open;
  const hold = new Promise((resolve) => {
    open = resolve;
  });
  let first = true;
  await page.route('**/api/files', async (route) => {
    if (first) {
      first = false;
      await hold;
    }
    await route.continue();
  });
  const attach = page.locator('input[type=file]');
  try {
    await attach.setInputFiles({
      name: 'slow.txt',
      mimeType: 'text/plain',
      buffer: Buffer.from('first file')
    });
    await expect(page.getByRole('progressbar', { name: 'Uploading slow.txt' })).toBeVisible();
    await attach.setInputFiles({
      name: 'quick.txt',
      mimeType: 'text/plain',
      buffer: Buffer.from('second file')
    });
    await expect(page.getByText('Ready', { exact: true })).toHaveCount(1);
    await expect(page.getByRole('progressbar')).toHaveCount(1);
    await expect(btn('Send')).toBeDisabled();
  } finally {
    open();
  }
  await expect(page.getByText('Ready', { exact: true })).toHaveCount(2);
  await expect(page.getByRole('progressbar')).toHaveCount(0);
  await expect(btn('Send')).toBeEnabled();
  await btn('Send').click();
  await expect(btn('Regenerate')).toBeVisible();
  const original = page.url();
  const download = await page.locator('a[download="slow.txt"]').getAttribute('href');
  await btn('Fork from here').last().click();
  await expect(page).not.toHaveURL(original);
  await expect(page.locator('article')).toHaveCount(2);
  await expect(page.locator('a[download]')).toHaveCount(2);
  await btn('Actions for Keep my attachments').click();
  page.once('dialog', (dialog) => dialog.accept());
  await btn('Delete').click();
  await expect(btn('Actions for Keep my attachments')).toHaveCount(0);
  await page.reload();
  await expect(page.locator('a[download="slow.txt"]')).toHaveAttribute('href', download);
  expect(await (await page.request.get(download)).text()).toBe('first file');
});

test('queued work finishes with every browser tab closed', async ({ context, page }) => {
  const btn = (name) => page.getByRole('button', { name, exact: true });
  await page.goto('/');
  await page.getByText('Continue with Google').click();
  await page.locator('#prompt').fill('One more weekend');
  await btn('Send').click();
  await expect(btn('Stop')).toBeVisible();
  const url = page.url();
  const id = url.split('/').pop();
  await page.locator('#prompt').fill('Next queued task');
  await btn('Queue message').click();
  await expect(btn('Remove pending message')).toBeVisible();
  await page.close();
  expect(context.pages()).toHaveLength(0);
  await expect
    .poll(
      async () => {
        const c = await (await context.request.get('/api/chat/' + id)).json();
        return [c.run, c.pending?.length, c.messages?.length, c.error];
      },
      { timeout: 20000 }
    )
    .toEqual(['', 0, 4, '']);
  const reopened = await context.newPage();
  await reopened.goto(url);
  await expect(reopened.locator('article')).toHaveCount(4);
  await expect(reopened.getByText('Next queued task', { exact: true })).toHaveCount(1);
  await expect(reopened.getByRole('button', { name: 'Regenerate' })).toBeVisible();
});
