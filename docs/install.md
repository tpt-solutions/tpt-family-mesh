# Install and setup guide

This guide has two parts. Part A is for the person who runs the server. Part B is for
each family member's devices. Names such as `family.lan` and addresses such as
`192.168.1.20` are placeholders. Replace them with your own.

Status: written from the code on 2026-12-07. Installing the PWA on a phone and scanning
QR codes with a real camera are **not yet verified** on devices (todo Phase 3 and Phase 9).
Check those steps on your own devices before relying on them.

## What you need

- A computer on the home network that stays on. It runs tpt-cortex and Caddy.
- Rust (stable, 1.85 or later, as set in `Cargo.toml`), with the
  `wasm32-unknown-unknown` target: `rustup target add wasm32-unknown-unknown`.
- `wasm-pack`, installed as its own documentation describes. The PWA build calls it.
- Node.js (version 22 was used for the checks in `docs/dependency-audit.md`) and npm.
- Caddy, installed from its official website. It is the HTTPS reverse proxy.
- Phones and laptops that run a current Chrome, Edge, Firefox or Safari.

## Part A: the person running the server

### A1. Build the PWA

From the repository root:

```
cd apps/hub
npm ci
npm run build:wasm
npm run build
cd ../..
```

- `npm ci` installs exactly what `package-lock.json` lists.
- `npm run build:wasm` builds `crates/tpt-family-mesh-wasm` into `apps/hub/src/wasm`.
- `npm run build` writes the PWA to `apps/hub/dist`. That folder is what tpt-cortex serves.

### A2. Build tpt-cortex

```
cargo build --release -p tpt-cortex
```

The binary is `target\release\tpt-cortex.exe` on Windows, or `target/release/tpt-cortex`
on Linux and macOS.

### A3. Create the family key

The family key is 32 random bytes, written as 64 hexadecimal characters. Every device
needs it, and tpt-cortex checks it. Generate it with a cryptographically secure
generator, as in the command below. It writes the key to a file and does not print it.

```
node -e "process.stdout.write(require('crypto').randomBytes(32).toString('hex'))" > C:\tpt\family.key
```

Then restrict who can read the file (Windows PowerShell):

```
icacls C:\tpt\family.key /inheritance:r /grant:r "${env:USERNAME}:R"
```

If you use Windows PowerShell 5.1, the `>` redirect may write the file in UTF-16.
Open the file to check that it is plain text with 64 hexadecimal characters. A trailing
newline is fine. tpt-cortex trims whitespace, but it cannot read UTF-16.

Rules for the key:

- Never paste it into a chat, an email, a shared document, or a screenshot.
- Share it with each family member in person, or by a channel you trust. Each person
  types it into their devices (Part B).
- Do not use a hand-typed or made-up value. tpt-cortex checks only that it is at
  least 32 bytes and valid hex. It cannot check how random it is.
- To change it later, see `docs/backup-and-recovery.md`.

### A4. Start tpt-cortex

Windows PowerShell, from the repository root:

```
.\target\release\tpt-cortex.exe --bind 127.0.0.1:9911 --static-dir .\apps\hub\dist --key-file C:\tpt\family.key
```

The options, as the binary defines them (`crates/tpt-cortex/src/main.rs`):

| Option | Meaning | Default |
| --- | --- | --- |
| `--bind ADDR` | Address to listen on | `0.0.0.0:9911` |
| `--static-dir DIR` | Serve the PWA from DIR | none (no PWA served) |
| `--key-file PATH` | Read the family key from PATH | none |
| `--no-mdns` | Do not announce on the LAN | announces |
| `--max-peers N` | Peer limit | 64 |
| `--insecure-no-auth` | Accept peers without a token. **Development only** | off |

- Use `--bind 127.0.0.1:9911`, as above. Caddy runs on the same machine and connects
  to that address. The default `0.0.0.0` would also expose plain HTTP to the whole
  network. That is finding C1 in `docs/security-review.md`.
- The key can come from the environment variable `TPT_CORTEX_KEY` instead of
  `--key-file`. Use `--key-file` if you can. A key in an environment variable is
  visible to other programs running as your user. If both are set, the file is used.
- Without a key, tpt-cortex refuses to start, unless `--insecure-no-auth` is given.
- `tpt-cortex --help` prints the usage and exits with status 2. That is how the
  binary is written, not an error in your setup.
- Logs go to the console. Set `RUST_LOG` to change the level (default `info`).

Check that it is running, from the same machine:

```
curl.exe http://127.0.0.1:9911/health
```

The answer is JSON with `"status":"ok"`, the peer count, and the uptime.

### A5. Set up Caddy (HTTPS)

HTTPS is required for the camera. Browsers allow QR scanning only in a secure context.
`localhost` counts as secure, but any other address needs HTTPS.

1. Copy `deploy/Caddyfile.example` to a working folder, for example `C:\tpt\Caddyfile`.
2. In the copy, replace `family.lan` with the name your devices will use. Leave
   `tls internal` in place for a LAN-only name. Caddy then issues a certificate from its
   own local certificate authority.
3. Start Caddy:

   ```
   caddy run --config C:\tpt\Caddyfile
   ```

The example file does the following (`deploy/Caddyfile.example`):

- Terminates TLS and proxies everything to `127.0.0.1:9911`. WebSocket upgrades on
  `/mesh` are proxied automatically.
- Sets the security headers: HSTS, `nosniff`, `Referrer-Policy: no-referrer`, a
  `Permissions-Policy` that allows the camera only for this site, COOP, and the
  Content-Security-Policy with `frame-ancestors 'none'`.

If tpt-cortex runs on a different machine from Caddy, change the `reverse_proxy` line
to that machine's address. Then the link between them is plain HTTP on your network.
Only do that on a network you trust.

### A6. Make the name resolve

Each device must resolve `family.lan` (or your name) to the server's address, for
example `192.168.1.20`. Two common ways:

- Add a DNS entry for the name in your router, if it supports one.
- Add a line to each device's hosts file. On Windows that is
  `C:\Windows\System32\drivers\etc\hosts`, and the line is `192.168.1.20 family.lan`.

### A7. Install the local certificate authority on each device

Caddy's `tls internal` signs the certificate with its own root certificate. Each
device must trust that root once, or the browser will warn on every visit. Caddy
keeps the root in its data directory. The location depends on the operating system, so
follow Caddy's documentation for the path.

- On the server machine, `caddy trust` installs the root into that machine's own store.
  It does not help the other devices.
- For each phone or laptop, copy the root certificate file to the device and install it
  as a trusted root, using that device's own steps.

Keep the root private. Anyone who holds the root's private key can issue certificates
your devices will trust. The private key is in Caddy's data directory and must be
backed up with care (see `docs/backup-and-recovery.md`).

## Part B: family members' devices

### B1. Open the app

Open `https://family.lan` in the browser (with your name in place of `family.lan`).
You should see the TPT Family Hub page, with no certificate warning. If you do see one,
the root certificate from A7 is not installed on this device.

### B2. Install it on a phone (home screen app)

Installing is optional. The app also works in a browser tab.

- **Android Chrome:** open the page, then the menu, then "Install app" or "Add to Home
  screen".
- **iPhone Safari:** open the page, then the Share button, then "Add to Home Screen".

Not yet verified on a real phone (todo Phase 9). Test it on your phones before relying on it.

### B3. Connect to the hub

1. Open the **Connect** page. Under **Hub Mode**, fill in:
   - **Your name on this network.** Letters, digits, `_` and `-`, up to 64 characters.
     Use something that identifies the device, such as `alice-phone`. It is shown to
     the other devices.
   - **Family key.** The 64-character key you received from the server operator.
2. Press **Connect to hub**.

If the key is wrong, the app shows `hub: authentication failed`, and it stops retrying
until you connect again.

### B4. Call another device

Devices that are online appear in the list under Hub Mode. Press **Call** next to the
one you want. The connection is then set up directly between the two devices.

### B5. Approve a new device

The first time two devices meet, each one asks the person using it to approve the other.
The approval block heading reads `Approve <name>?` and shows the other device's key in
full. A warning appears if that name was used before with a different key.

Before you press **Approve**:

1. On the new device, read **This device:** and the 16 characters after it. The app
   header shows them, and so does Settings.
2. Check that those 16 characters match the start of the key shown in the approval
   block on this device.
3. Only then press **Approve**. If the codes do not match, or if you did not expect a
   new device, press **Reject**.

Approved devices are remembered. Later connections with the same key need no approval.

### B6. Connect without the hub (direct link)

Use this when the hub cannot be reached, or on a network without tpt-cortex.

1. On device A, open Connect, under **Direct link**, and press **Create invite**. Send
   the link it shows, or show its QR code.
2. On device B, under **Accept invite**, paste the link or press **Scan invite QR**, and
   press **Accept invite**. Device B shows a reply link.
3. Send the reply to device A. On device A, under **Finish connection**, paste it or
   press **Scan reply QR**, and press **Finish connection**.
4. Approve each device on the other, as in B5.

Invite links are not secret. They carry the connection details of one attempt, and they
stay in the browser history. Do not treat them as passwords.

### B7. Remove a device

Open **Settings**, find the device under **Trusted devices**, and press **Revoke**.

Revoke acts only on the device where you press it. To remove a device from the family,
revoke it on **every** other device.

## Protect the devices

Only vault entries are encrypted inside the app (see `docs/decisions.md`, D9 and
D17). Chat, lists, calendar and album data, and the device's identity key, sit in
the browser's storage in plain form. Anyone who can read the device's disk can read
them. Turn on full-disk encryption on every device that runs the app:

- Windows: BitLocker (or Device Encryption on Windows 11 Home).
- macOS: FileVault.
- Linux: LUKS, at install time.
- Android and iOS: enable device encryption, which is on by default on current versions. Set a screen lock.

## If a device is lost or stolen

Follow the runbook in `docs/backup-and-recovery.md`, section "Lost device". In short:

1. On every other device, revoke the lost one under Settings, Trusted devices.
2. If the lost device might still have the family key, rotate the family key and
   restart tpt-cortex. Then every device enters the new key.
3. Approve the replacement device when it connects, after checking its code.

## When something does not work

| Symptom | Likely cause |
| --- | --- |
| Certificate warning in the browser | The root certificate from A7 is not installed on this device |
| Camera scan does not start | The page is not on HTTPS, or the browser denied the camera |
| `hub: authentication failed` | Wrong family key, or the key was changed on the server |
| The device list stays empty | tpt-cortex is not running, or the name does not resolve |
| Two devices never connect directly | Different networks, or a firewall blocks the local connection. The app has no TURN relay configured (decision D3) |

## For developers: checks

From the repository root, as listed in `README.md`:

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

From `apps/hub`:

```
npm test
npm run check
npm run test:e2e
```

`npm run test:e2e` runs Playwright. Playwright needs its browsers installed, as its own
documentation describes.
