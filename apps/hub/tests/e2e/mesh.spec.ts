// SPDX-License-Identifier: MIT OR Apache-2.0
// Multi-device tests. Each device is its own browser context, with its own
// storage, identity and WebRTC stack. The family key matches the tpt-cortex
// started by playwright.config.ts.
import { expect, test, type Browser, type Locator, type Page } from '@playwright/test';

const FAMILY_KEY = 'ab'.repeat(32);
const STRONG_PASS = 'correct horse battery staple river';

async function openDevice(browser: Browser): Promise<Page> {
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.goto('/');
  // Startup is done when the device fingerprint appears.
  await expect(page.getByTestId('fingerprint')).toContainText('This device:');
  return page;
}

async function tab(page: Page, name: string): Promise<void> {
  await page.getByTestId(`tab-${name}`).click();
}

async function connectHub(page: Page, name: string, familyKey = FAMILY_KEY): Promise<void> {
  await tab(page, 'connect');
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
  await tab(page, 'chat');
  await page.getByTestId('chat-input').fill(text);
  await page.getByTestId('chat-send').click();
}

async function expectChat(page: Page, text: string): Promise<void> {
  await tab(page, 'chat');
  const line: Locator = page.getByTestId('chat-line').filter({ hasText: text });
  await expect(line).toBeVisible({ timeout: 20_000 });
}

/** Call a hub peer by name, not by list position. */
async function callPeer(page: Page, name: string): Promise<void> {
  const row = page.getByTestId('hub-peers').getByRole('listitem').filter({ hasText: name });
  await row.getByTestId('call-peer').click();
}

/** Two hub devices, connected and approved. `a` calls `b`. */
async function pairOnHub(a: Page, b: Page, aName = 'alice', bName = 'bob'): Promise<void> {
  await connectHub(a, aName);
  await connectHub(b, bName);
  await expect(a.getByTestId('hub-status')).toHaveText('Hub: online');
  await expect(b.getByTestId('hub-status')).toHaveText('Hub: online');
  await expect(a.getByTestId('hub-peers')).toContainText(bName);
  await a.getByTestId('call-peer').first().click();
  await approveFirst(a);
  await approveFirst(b);
  await expect(a.getByTestId('links')).toContainText('ready');
  await expect(b.getByTestId('links')).toContainText('ready');
}

/** A noisy PNG of the given size, produced in the page, so it does not compress well. */
async function noisePng(page: Page, edge: number): Promise<Buffer> {
  const b64 = await page.evaluate(async (size) => {
    const c = document.createElement('canvas');
    c.width = size;
    c.height = size;
    const ctx = c.getContext('2d')!;
    const img = ctx.createImageData(size, size);
    for (let i = 0; i < img.data.length; i++) img.data[i] = Math.floor(Math.random() * 256);
    ctx.putImageData(img, 0, 0);
    const blob: Blob = await new Promise((r) => c.toBlob((b) => r(b!), 'image/png'));
    const bytes = new Uint8Array(await blob.arrayBuffer());
    let bin = '';
    for (let i = 0; i < bytes.length; i += 0x8000)
      bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(bin);
  }, edge);
  return Buffer.from(b64, 'base64');
}

test('two devices find each other through the hub, approve, and chat', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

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
  await tab(bob, 'chat');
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
  // Opening every app exercises Yjs, the vault and the album under the same policy.
  for (const name of ['lists', 'calendar', 'album', 'vault', 'settings']) await tab(page, name);

  expect(violations).toEqual([]);
});

test('lists and calendar sync between two devices', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

  await tab(alice, 'lists');
  await alice.getByTestId('new-list-name').fill('Groceries');
  await alice.getByRole('button', { name: 'Create list' }).click();
  await alice.getByPlaceholder('Add an item').first().fill('oat milk');
  await alice.getByRole('button', { name: 'Add', exact: true }).first().click();

  await tab(bob, 'lists');
  await expect(bob.getByRole('heading', { name: 'Groceries' })).toBeVisible({ timeout: 20_000 });
  await expect(bob.getByText('oat milk')).toBeVisible({ timeout: 20_000 });

  await tab(alice, 'calendar');
  await alice.getByTestId('event-title').fill('Family dinner');
  await alice.getByTestId('event-start').fill('2027-01-10T18:00');
  await alice.getByTestId('event-end').fill('2027-01-10T20:00');
  await alice.getByTestId('event-save').click();

  await tab(bob, 'calendar');
  await expect(bob.getByTestId('event-list')).toContainText('Family dinner', { timeout: 20_000 });
});

test('the vault keeps plaintext off the wire and out of IndexedDB', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

  await tab(alice, 'vault');
  await alice.getByLabel('Passphrase', { exact: true }).fill(STRONG_PASS);
  await alice.getByLabel('Confirm passphrase').fill(STRONG_PASS);
  await alice.getByRole('button', { name: 'Create vault' }).click();
  await expect(alice.getByRole('button', { name: 'Save entry' })).toBeVisible({ timeout: 20_000 });
  await alice.getByTestId('vault-title').fill('zz-secret-title');
  await alice.getByTestId('vault-body').fill('zz-secret-body-value');
  await alice.getByTestId('vault-add').click();
  await expect(alice.getByTestId('vault-rows')).toContainText('zz-secret-title');

  // Bob sees a locked vault. The entry's title does not reach him.
  await tab(bob, 'vault');
  await expect(bob.getByRole('heading', { name: 'Unlock' })).toBeVisible({ timeout: 20_000 });
  await expect(bob.getByTestId('vault-rows')).toHaveCount(0);
  await expect(bob.getByText('zz-secret')).toHaveCount(0);

  // Alice's stored data must contain no plaintext.
  const leaked = await alice.evaluate(async () => {
    const db: IDBDatabase = await new Promise((resolve, reject) => {
      const req = indexedDB.open('tpt-family-hub', 1);
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    const values: unknown[] = await new Promise((resolve, reject) => {
      const tx = db.transaction('kv', 'readonly');
      const req = tx.objectStore('kv').getAll();
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    db.close();
    const decoder = new TextDecoder('utf-8');
    const hits: string[] = [];
    for (const v of values) {
      if (!(v instanceof Uint8Array)) continue;
      if (decoder.decode(v).includes('zz-secret')) hits.push('plaintext found');
    }
    return hits;
  });
  expect(leaked).toEqual([]);
});

test('a photo reaches another device at full size, in chunks, with a checksum', async ({
  browser,
}) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

  const png = await noisePng(alice, 1200);
  expect(png.byteLength).toBeGreaterThan(5 * 1024 * 1024);
  await tab(alice, 'album');
  await alice.getByTestId('album-input').setInputFiles({
    name: 'noise.png',
    mimeType: 'image/png',
    buffer: png,
  });
  await expect(alice.getByTestId('photo')).toHaveCount(1, { timeout: 30_000 });

  await tab(bob, 'album');
  await expect(bob.getByTestId('photo')).toHaveCount(1, { timeout: 20_000 });
  await bob.getByTestId('photo-fetch').click();
  await expect(bob.getByTestId('photo-full')).toBeVisible({ timeout: 60_000 });
  await expect(bob.getByTestId('photo-state')).toContainText('Full size loaded');
});

test('chat stays responsive while a large photo is in transit', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

  const png = await noisePng(alice, 1200);
  expect(png.byteLength).toBeGreaterThan(5 * 1024 * 1024);
  await tab(alice, 'album');
  await alice
    .getByTestId('album-input')
    .setInputFiles({ name: 'big.png', mimeType: 'image/png', buffer: png });
  await expect(alice.getByTestId('photo')).toHaveCount(1, { timeout: 30_000 });
  await tab(bob, 'album');
  await expect(bob.getByTestId('photo')).toHaveCount(1, { timeout: 20_000 });
  await bob.getByTestId('photo-fetch').click();

  // The chat message must not wait for the photo to finish.
  const started = Date.now();
  await sendChat(alice, 'while the photo moves');
  await expectChat(bob, 'while the photo moves');
  expect(Date.now() - started).toBeLessThan(10_000);
  await tab(bob, 'album');
  await expect(bob.getByTestId('photo-full')).toBeVisible({ timeout: 90_000 });
});

test('a device that was away catches up on chat when it returns', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);
  await sendChat(alice, 'before you left');
  await expectChat(bob, 'before you left');

  // Bob closes the page, then Alice writes while he is away.
  const bobContext = bob.context();
  await bob.close();
  await sendChat(alice, 'while you were away');

  // Bob comes back in the same browser profile, so the same identity.
  const bob2 = await bobContext.newPage();
  await bob2.goto('/');
  await expect(bob2.getByTestId('fingerprint')).toContainText('This device:');
  await connectHub(bob2, 'bob');
  await tab(alice, 'connect');
  await expect(alice.getByTestId('hub-peers')).toContainText('bob', { timeout: 20_000 });
  await alice.getByTestId('call-peer').first().click();
  await expect(bob2.getByTestId('links')).toContainText('ready', { timeout: 20_000 });
  await expectChat(bob2, 'while you were away');
});

test('the app shell still works offline after it has been installed', async ({ browser }) => {
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.goto('/');
  await expect(page.getByTestId('fingerprint')).toContainText('This device:');
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await page.reload();
  await expect(page.getByTestId('fingerprint')).toContainText('This device:');

  await context.setOffline(true);
  await page.reload();
  await expect(page.getByTestId('fingerprint')).toContainText('This device:', { timeout: 20_000 });
  await context.setOffline(false);
});

test('a changed key under a known name is flagged before approval', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

  // Bob's device is reinstalled: a fresh browser profile, the same name.
  const bobAgain = await openDevice(browser);
  await connectHub(bobAgain, 'bob');
  await alice.getByTestId('call-peer').first().click();
  await expect(alice.getByTestId('approval').first()).toBeVisible({ timeout: 20_000 });
  await expect(alice.getByTestId('key-changed')).toBeVisible();
});

test('revoking a device drops its link, and it must be approved again', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

  await tab(alice, 'settings');
  await alice.getByTestId('trust-revoke').first().click();
  await expect(alice.getByTestId('links')).not.toContainText('ready', { timeout: 10_000 });

  await tab(bob, 'connect');
  await bob.getByTestId('call-peer').first().click();
  await expect(alice.getByTestId('approval').first()).toBeVisible({ timeout: 20_000 });
});

test('switching to P2P only does not drop a connected peer', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

  await tab(alice, 'settings');
  await alice.getByTestId('mode-p2p').check();
  await expect(alice.getByTestId('mode-indicator')).toContainText('P2P');
  await expect(alice.getByTestId('links')).toContainText('ready');

  await sendChat(alice, 'still here after switching');
  await expectChat(bob, 'still here after switching');
});

test('three devices on the hub all see each other’s chat', async ({ browser }) => {
  test.setTimeout(120_000);
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  const carol = await openDevice(browser);
  await connectHub(alice, 'alice');
  await connectHub(bob, 'bob');
  await connectHub(carol, 'carol');
  await expect(alice.getByTestId('hub-peers')).toContainText('carol');

  // Full mesh: alice calls bob and carol, and bob calls carol.
  await callPeer(alice, 'bob');
  await approveFirst(alice);
  await approveFirst(bob);
  await callPeer(alice, 'carol');
  await approveFirst(alice);
  await approveFirst(carol);
  await callPeer(bob, 'carol');
  await approveFirst(bob);
  await approveFirst(carol);
  await expect(alice.getByTestId('links')).toContainText('ready');

  await sendChat(carol, 'carol here');
  await expectChat(alice, 'carol here');
  await expectChat(bob, 'carol here');
});

test('a hub peer and a P2P peer share the same chat', async ({ browser }) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  const carol = await openDevice(browser);
  await pairOnHub(alice, bob);

  // Carol joins with a copy-paste invite, with no hub involved.
  await carol.getByTestId('create-invite').click();
  const invite = await carol.getByTestId('invite-link').inputValue();
  await alice.getByTestId('accept-invite-input').fill(invite);
  await alice.getByTestId('accept-invite').click();
  const reply = await alice.getByTestId('reply-link').inputValue();
  await carol.getByTestId('complete-input').fill(reply);
  await carol.getByTestId('complete-invite').click();
  await approveFirst(alice);
  await approveFirst(carol);
  await expect(carol.getByTestId('links')).toContainText('ready');

  await sendChat(alice, 'hello from a mixed mesh');
  await expectChat(bob, 'hello from a mixed mesh');
  await expectChat(carol, 'hello from a mixed mesh');
});

test('every app fits a phone-width screen without horizontal scrolling', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 360, height: 740 } });
  const page = await context.newPage();
  await page.goto('/');
  await expect(page.getByTestId('fingerprint')).toContainText('This device:');
  for (const name of ['connect', 'chat', 'lists', 'calendar', 'album', 'vault', 'settings']) {
    await tab(page, name);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow, `${name} overflows horizontally`).toBeLessThanOrEqual(1);
    await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible();
  }
});

/**
 * The batching windows in a real browser (spec 8). The sender's clock is
 * frozen after pairing, so its batch timer fires only when the test says so.
 * The receiver's clock is real. The edit must not arrive before the window
 * closes, and must arrive once it does.
 */
test('lists flush at 50 ms and calendar at 500 ms, measured in the browser', async ({
  browser,
}) => {
  const alice = await openDevice(browser);
  const bob = await openDevice(browser);
  await pairOnHub(alice, bob);

  await tab(alice, 'lists');
  await alice.getByTestId('new-list-name').fill('Window');
  await alice.getByRole('button', { name: 'Create list' }).click();
  await tab(bob, 'lists');
  await expect(bob.getByRole('heading', { name: 'Window' })).toBeVisible({ timeout: 20_000 });

  await alice.clock.install();
  await alice.clock.pauseAt(new Date(Date.now() + 60_000));

  await tab(alice, 'lists');
  await alice.getByPlaceholder('Add an item').first().fill('timed oat');
  await alice.getByRole('button', { name: 'Add', exact: true }).first().click();

  await alice.clock.runFor(49);
  await bob.waitForTimeout(500);
  await expect(bob.getByText('timed oat')).toHaveCount(0);
  await alice.clock.runFor(1);
  await expect(bob.getByText('timed oat')).toBeVisible({ timeout: 20_000 });

  await alice.clock.install();
  await alice.clock.pauseAt(new Date(Date.now() + 60_000));
  await tab(alice, 'calendar');
  await alice.getByTestId('event-title').fill('Timed event');
  await alice.getByTestId('event-start').fill('2027-02-01T09:00');
  await alice.getByTestId('event-end').fill('2027-02-01T10:00');
  await alice.getByTestId('event-save').click();

  await alice.clock.runFor(499);
  await bob.waitForTimeout(500);
  await tab(bob, 'calendar');
  await expect(bob.getByTestId('event-list')).not.toContainText('Timed event');
  await alice.clock.runFor(1);
  await expect(bob.getByTestId('event-list')).toContainText('Timed event', { timeout: 20_000 });
});

test('relay servers are validated, saved, and kept across a reload', async ({ browser }) => {
  const alice = await openDevice(browser);
  await tab(alice, 'settings');
  const box = alice.getByTestId('ice-servers');

  await box.fill('[{"urls":"turn:turn.example.net:3478"}]');
  await alice.getByTestId('ice-save').click();
  await expect(alice.getByTestId('ice-status')).toContainText('needs a username and credential');

  await box.fill(
    '[{"urls":"turn:turn.example.net:3478","username":"family","credential":"secret"}]',
  );
  await alice.getByTestId('ice-save').click();
  await expect(alice.getByTestId('ice-status')).toContainText('Saved 1 relay server');

  await alice.reload();
  await expect(alice.getByTestId('fingerprint')).toContainText('This device:');
  await tab(alice, 'settings');
  await expect(alice.getByTestId('ice-servers')).toHaveValue(/turn\.example\.net/);
});
