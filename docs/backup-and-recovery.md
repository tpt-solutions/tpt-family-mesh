# Backup and recovery

Status: 2026-12-07. The procedures below follow from the code. None of them has been
rehearsed on a real restore yet. The post-release checklist in `todo.md` asks for a
backup and restore test of tpt-cortex, and that test is still open.

## What lives where

| Item | Lives on | Backed up by | If lost |
| --- | --- | --- | --- |
| tpt-cortex binary | Server | Rebuild from the repository, or keep a copy | Rebuild with `cargo build --release -p tpt-cortex` |
| PWA build (`apps/hub/dist`) | Server | Rebuild from the repository | Rebuild with `npm run build` |
| Family key | Server (key file), and each device (localStorage) | The key file | Rotate it (section 4) |
| Caddyfile | Server | Keep a copy | Rewrite from `deploy/Caddyfile.example` |
| Caddy's local certificate authority (`tls internal`) | Caddy's data directory on the server | Copy the data directory | Every device must trust a new root (section 3) |
| Device identity key | Each device's browser storage (IndexedDB) | Not backed up | Device gets a new identity and must be re-approved (section 2) |
| Trusted-device list | Each device's browser storage | Not backed up | Re-approve the devices |
| Family documents (chat, lists, calendar, album) | Each device's browser storage, and copies on each peer | Not backed up by the project | Recovered from peers, if they still have them. Sync between real devices is not yet verified |
| Vault entries | Each device's browser storage, and copies on each peer | Not backed up by the project | Lost if no device still holds them, and only readable with the passphrase |
| Vault passphrase | People's heads, or wherever they wrote it down | You | Lost data. See section 5 |

tpt-cortex holds **no family data**. Its only persistent input is the family key and the
command line. Its peer registry is in memory and is empty after a restart
(`crates/tpt-cortex/src/registry.rs`). It writes no files.

## 1. Back up and restore tpt-cortex

### What to back up

1. The family key file, for example `C:\tpt\family.key`. Store it encrypted or in a
   secure place. It is the only secret the server holds.
2. The exact start command. It is not stored in a config file, so write it down. For
   example:

   ```
   tpt-cortex.exe --bind 127.0.0.1:9911 --static-dir C:\tpt\apps\hub\dist --key-file C:\tpt\family.key
   ```

3. The Caddyfile (a copy of `deploy/Caddyfile.example`, with your name in it).
4. Caddy's data directory. It holds the local certificate authority that `tls internal`
   created. Its private key is sensitive. Keep the copy protected. Caddy's documentation
   gives the location for your operating system.

### Restore

1. Put the tpt-cortex binary back, or rebuild it from the repository.
2. Restore the key file and set its permissions again (`docs/install.md`, A3).
3. Restore the Caddyfile and Caddy's data directory. Restoring the data directory keeps
   the same root certificate, so devices that already trust it need no change.
4. Start tpt-cortex with the same command. Check `http://127.0.0.1:9911/health`.
5. Start Caddy, and open the PWA on one device to check it loads with no warning.

### If you lose the server entirely

Install the same software on a new machine, restore the key file and the Caddyfile, and
start it. If Caddy's data directory is not recovered, Caddy creates a new root. Then
each device must trust the new root (section 3).

## 2. Device key loss (re-approval)

The identity key is created the first time the PWA starts on a device, if none exists
(`apps/hub/src/lib/mesh.ts`, around line 194). It is stored in IndexedDB. It is not
backed up. This follows decision D9, which keeps the app usable without a passphrase.
A backup of the key would be a second copy that needs protecting.

### Case A: the device's browser data was cleared, or the browser profile was reset

The device starts with a new identity key. Its trusted-device list (IndexedDB) and its
family key and peer name (localStorage) are gone with the site data.

1. On the device, enter the peer name and the family key again (`docs/install.md`, B3).
2. On each other device, the approval block appears: `Approve <name>?`. Because the name
   was used before with a different key, the warning "This name was used before with a
   different key" is shown. Expect it. It is the reason the warning exists.
3. Compare the codes as in `docs/install.md`, B5. Approve only if the codes match.
4. Remove the old entry. On each device, open **Settings**, under **Trusted devices**,
   and press **Revoke** on the old key. The list shows the name and the first characters
   of each key, so match the old entry by its name and its old prefix.

### Case B: the device is lost or stolen

Go to "Lost device" below. Do not wait for a replacement to connect first.

### Case C: the PWA was reinstalled, but the browser data survived

Nothing changes. The identity and trust list are in the same origin storage and are kept.

## 3. Caddy root certificate loss

If Caddy's root certificate changes (for example, the data directory was lost), the
devices see a certificate warning until they trust the new root. Repeat the steps in
`docs/install.md`, A7, on each device. Remove the old root from the device's trusted
roots, so only the current one remains.

## 4. Family key rotation

Use this when the family key may be known to someone who should not have it, when a
device that held it was lost, or as routine hygiene. The server accepts exactly one key,
so the family is offline until every device has the new key.

Rotation changes the hub's shared secret only. It does not change device identities,
the trusted-device lists, the vault, or any data.

Steps:

1. Generate a new key to a new file, as in `docs/install.md`, A3, for example
   `C:\tpt\family-new.key`. Do not reuse the old file's name.
2. Stop tpt-cortex (Ctrl+C in its window).
3. Start tpt-cortex with the new key file:

   ```
   .\target\release\tpt-cortex.exe --bind 127.0.0.1:9911 --static-dir .\apps\hub\dist --key-file C:\tpt\family-new.key
   ```

   Or set `TPT_CORTEX_KEY` to the new value. If both are set, the key file is used and the
   variable is ignored (`crates/tpt-cortex/src/main.rs`). Avoid setting both.
4. On each device, open **Connect**, enter the new key in **Family key**, and press
   **Connect to hub**. The app saves the key on connect (`mesh.ts`, `connectHub`), which
   replaces the old copy in localStorage.
5. Devices still using the old key show `hub: authentication failed`, and stop retrying.
   Enter the new key on each.
6. Give the new key to each family member in person, or by a channel you trust. Never
   in chat or email.
7. Delete the old key file securely once every device is on the new key.

What rotation does not do: it does not stop a device that already holds approved trust
from connecting over a direct link (Magic Link, P2P Mode), because the approval gate
works on device keys, not the family key. That is why a lost device needs revocation
as well (below).

## 5. Vault passphrase: there is no recovery

**If the vault passphrase is lost, the vault data cannot be recovered.** That is the
design. The key is derived from the passphrase with Argon2id and a per-vault salt, and
nothing else can produce it. There is no recovery code, no reset, no escrow, and no
server copy. Anyone who knows the passphrase can read the vault. Anyone who does not,
including the family and the project, cannot.

What you can do:

- Choose a strong passphrase. The app's strength check is a heuristic, not a measure of
  guessing resistance (`docs/security-review.md`, V2). Four or five unrelated words plus a
  number is a reasonable start.
- Write the passphrase down and keep it somewhere safe, away from the devices. A sealed
  envelope in a known place is one option. A password manager that you control is
  another.
- Tell one trusted person where the written copy is kept. Do not share it in chat.
- Do not rely on a device to remember it. The unlock is session-bound, and the vault
  locks after 5 minutes of inactivity (`apps/hub/src/lib/vault.ts`).

The app does not provide a passphrase change flow at this snapshot. The core library has
`reencrypt_all` (`crates/tpt-family-mesh-core/src/passphrase.rs`), but the PWA does not
call it. The PWA has vault setup and unlock only (`apps/hub/src/lib/vault.ts`). Treat a
vault passphrase change, and a way to start a fresh vault, as open items. Until they
exist, a passphrase you suspect is exposed cannot be replaced in the app.

## 6. Lost device

Do these in order. Each one is independent, so do not wait for the earlier one to finish.

1. **Revoke the lost device on every other device.** On each one, open Settings, under
   Trusted devices, and press Revoke on the lost device's entry. Revoke acts only on the
   device where you press it, so every remaining device must do this (see
   `docs/security-review.md`, N4).
2. **Rotate the family key** (section 4) if the lost device ever connected to the hub,
   because its browser storage then held the family key. Rotation stops the lost device
   from registering with the hub. It does not remove the device's trust on the peers.
   Step 1 does that.
3. **Protect the vault.** If the thief might learn the vault passphrase, treat the vault
   contents as exposed. Every device keeps a ciphertext copy, and anyone with the
   passphrase can read any of them. The app has no passphrase change flow yet (section 5).
4. **Check the rest of the family.** Ask each member to confirm no unfamiliar device
   appears under Connected devices or Trusted devices.
5. **Approve the replacement** when it connects, after checking the code (`docs/install.md`, B5).

If the lost device is recovered later, its key is still revoked. It must be approved
again, and the approval is a new decision.

## Checklist

- [ ] Key file copied to a secure place, with permissions set
- [ ] Start command written down
- [ ] Caddyfile copied
- [ ] Caddy data directory copied, and protected
- [ ] Restore test done on a second machine (open item)
- [ ] Vault passphrase written down and stored away from the devices
- [ ] One trusted person knows where the written passphrase is kept
- [ ] Each family member knows how to revoke a device, and how to re-enter the key
