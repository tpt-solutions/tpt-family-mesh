// SPDX-License-Identifier: MIT OR Apache-2.0
// Two-device tests. Each device is its own browser context, with its own
// storage, identity and WebRTC stack. The family key matches the tpt-cortex
// started by playwright.config.ts.
import { expect, test, type Browser, type Locator, type Page } from '@playwright/test';

const FAMILY_KEY = 'ab'.repeat(32);

async function openDevice(browser: Browser): Promise<Page> {
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.goto('/');
  // Startup is done when the device fingerprint appears.
  await expect(page.getByTestId('fingerprint')).toContainText('This device:');
  return page;
}

async function connectHub(page: Page, name: string, familyKey = FAMILY_KEY): Promise<void> {
  await page.getByTestId('peer-name').fill(name);
  await page.getByTestId('family-key').fill(familyKey);
  await page.getByTestId('connect-hub').click();
}

/** Approve the first pending device prompt on this page. */
async function approveFirst(page: Page): Promise<void> {
  const approval = page.getByTestId('approval').first();
  await expect(approval).toBeVisible({ timeout: 20_000 });
  await approval.getByTestId('approve').click();
}

async function sendChat(page: Page, text: string): Promise<void> {
  await page.getByTestId('chat-input').fill(text);
  await page.getByTestId('chat-send').click();
}

async function expectChat(page: Page, text: string): Promise<void> {
  const line: Locator = page.getByTestId('chat-line').filter({ hasText: text });
  await expect(line).toBeVisible({ timeout: 20_000 });
}

test('two devices find each other through the hub, approve, and chat', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);

  await connectHub(alice, 'alice');
  await connectHub(bob, 'bob');
  await expect(alice.getByTestId('hub-status')).toHaveText('Hub: online');
  await expect(bob.getByTestId('hub-status')).toHaveText('Hub: online');

  // Alice sees Bob at the hub and calls him.
  await expect(alice.getByTestId('hub-peers')).toContainText('bob');
  await alice.getByTestId('call-peer').first().click();

  // Both sides show the device code and must approve before any app traffic.
  await approveFirst(alice);
  await approveFirst(bob);

  await expect(alice.getByTestId('links')).toContainText('ready');
  await expect(bob.getByTestId('links')).toContainText('ready');

  await sendChat(alice, 'hello bob');
  await expectChat(bob, 'hello bob');
  await sendChat(bob, 'hi alice');
  await expectChat(alice, 'hi alice');
});

test('a device with the wrong family key cannot join the hub', async ({ browser }) => {
  const mallory = await openDevice(browser);
  await connectHub(mallory, 'mallory', 'cd'.repeat(32));
  await expect(mallory.getByTestId('notice')).toContainText('authentication failed');
  await expect(mallory.getByTestId('hub-status')).not.toHaveText('Hub: online');
});

test('two devices connect with copy-paste invite links, without a hub', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);

  // Alice creates an invite. It is a Magic Link carrying her SDP offer.
  await alice.getByTestId('create-invite').click();
  const invite = alice.getByTestId('invite-link');
  await expect(invite).toHaveValue(/#join=/);
  const inviteText = await invite.inputValue();
  expect(inviteText).toMatch(/^http:\/\/127\.0\.0\.1:9911\/#join=[A-Za-z0-9_-]+$/);

  // Bob pastes the invite and gets a reply link.
  await bob.getByTestId('accept-invite-input').fill(inviteText);
  await bob.getByTestId('accept-invite').click();
  const reply = bob.getByTestId('reply-link');
  await expect(reply).toHaveValue(/#join=/);
  const replyText = await reply.inputValue();

  // Alice pastes the reply to finish.
  await alice.getByTestId('complete-input').fill(replyText);
  await alice.getByTestId('complete-invite').click();

  await approveFirst(alice);
  await approveFirst(bob);
  await expect(alice.getByTestId('links')).toContainText('ready');
  await expect(bob.getByTestId('links')).toContainText('ready');

  await sendChat(bob, 'over a direct link');
  await expectChat(alice, 'over a direct link');
});

test('an invite opened from its link pre-fills the accept box', async ({ browser }) => {
  const alice = await openDevice(browser);
  await alice.getByTestId('create-invite').click();
  const inviteText = await alice.getByTestId('invite-link').inputValue();

  // A fresh page, as when the link is opened from a message. Changing only the
  // hash on an open page would not reload the app.
  const context = await browser.newContext();
  const bob = await context.newPage();
  await bob.goto(inviteText);
  await expect(bob.getByTestId('fingerprint')).toContainText('This device:');
  await expect(bob.getByTestId('accept-invite-input')).toHaveValue(inviteText);
});

test('a rejected device never reaches the chat', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await connectHub(alice, 'alice');
  await connectHub(bob, 'bob');
  await expect(alice.getByTestId('hub-status')).toHaveText('Hub: online');
  await expect(bob.getByTestId('hub-status')).toHaveText('Hub: online');
  await expect(alice.getByTestId('hub-peers')).toContainText('bob');
  await alice.getByTestId('call-peer').first().click();

  // Bob sees the device code and says no.
  const approval = bob.getByTestId('approval').first();
  await expect(approval).toBeVisible({ timeout: 20_000 });
  await approval.getByTestId('reject').click();

  // Nothing is sent over the link, so Alice's chat cannot reach Bob.
  await expect(alice.getByTestId('links')).not.toContainText('ready', { timeout: 10_000 });
  await sendChat(alice, 'should not arrive');
  await expect(bob.getByTestId('chat-line')).toHaveCount(0);
});

test('an approved device reconnects without a new prompt', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await connectHub(alice, 'alice');
  await connectHub(bob, 'bob');
  await expect(alice.getByTestId('hub-peers')).toContainText('bob');
  await alice.getByTestId('call-peer').first().click();
  await approveFirst(alice);
  await approveFirst(bob);
  await expect(alice.getByTestId('links')).toContainText('ready');

  // Bob restarts the app. His trust list is in IndexedDB, so no prompt returns.
  await bob.reload();
  await expect(bob.getByTestId('fingerprint')).toContainText('This device:');
  await connectHub(bob, 'bob');
  await expect(alice.getByTestId('hub-peers')).toContainText('bob');
  await alice.getByTestId('call-peer').first().click();
  await expect(bob.getByTestId('links')).toContainText('ready', { timeout: 20_000 });
  await expect(bob.getByTestId('approval')).toHaveCount(0);
  await expect(alice.getByTestId('approval')).toHaveCount(0);

  await sendChat(alice, 'welcome back');
  await expectChat(bob, 'welcome back');
});

test('the app runs under its content security policy without violations', async ({ browser }) => {
  const context = await browser.newContext();
  const page = await context.newPage();
  const violations: string[] = [];
  page.on('console', (msg) => {
    if (/Content Security Policy|Refused to/i.test(msg.text())) violations.push(msg.text());
  });
  page.on('pageerror', (err) => violations.push(err.message));

  await page.goto('/');
  await expect(page.getByTestId('fingerprint')).toContainText('This device:');
  // Creating an invite exercises the QR generator (data: image) and the wasm codec.
  await page.getByTestId('create-invite').click();
  await expect(page.getByTestId('invite-qr')).toBeVisible();
  // Hub connection exercises the WebSocket under connect-src.
  await connectHub(page, 'csp-check');
  await expect(page.getByTestId('hub-status')).toHaveText('Hub: online');

  expect(violations).toEqual([]);
});
