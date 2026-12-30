import { test, expect } from '@playwright/test';
test('chat lifecycle', async ({ page: p }) => {
  const exact = true,
    btn = (name) => p.getByRole('button', { name, exact }),
    input = p.locator('#prompt');
  p.on('pageerror', (e) => {
    throw e;
  });
  await p.goto('/');
  await p.getByText('Continue with Google').click();
  await input.fill('Plan a weekend trip');
  await btn('Send').click();
  await expect(btn('Stop')).toBeVisible();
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
  await btn('Compact context').click();
  await expect(p.getByText('Context compacted')).toBeVisible();
  await btn('Fork from here').first().click();
  await expect(p.locator('.title', { hasText: 'Fork · Plan a weekend trip' })).toBeVisible();
  await expect(p.getByText('Updated answer')).toHaveCount(0);
  const actions = btn('Actions for Plan a weekend trip');
  await actions.click();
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
  await p
    .locator('input[type=file]')
    .setInputFiles({
      name: 'bad.bin',
      mimeType: 'application/octet-stream',
      buffer: Buffer.from([0, 1, 2])
    });
  await expect(p.getByText(/Use PNG/)).toBeVisible();
  await expect(btn('Send')).toBeDisabled();
  await btn('Remove file').click();
  await expect(btn('Send')).toBeEnabled();
});
