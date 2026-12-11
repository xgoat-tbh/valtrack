# ValTrack Website & Backend API Contract

This document defines the exact HTTP API and cryptographic token contract that the ValTrack desktop client (`valtrack.exe`) already speaks. Implement these endpoints on your website backend when you deploy payment verification, user accounts, and authenticated binary downloads.

> **Security Rule:** Keep the private GitHub repository private (`xgoat-tbh/valtrack`), never distribute `valtrack-keygen.exe`, and keep `secrets/p256_private.hex` + your `HENRIK_API_KEY` strictly on the server. The desktop client ships ONLY the 64-byte public P-256 verifying key (`EMBEDDED_PUBKEY_HEX` in `src/licensing.rs`) and runs all Off-Angle Simulations deterministically offline.

---

## 1. Signed License Token (`VT1`) Format

Tokens follow a compact JWS-style dot format:

```text
VT1.<payload_b64url>.<sig_b64url>
```

- **Encoding:** URL-safe Base64 without padding (`RFC 4648` `URL_SAFE_NO_PAD`).
- **Signing Input:** ASCII/UTF-8 bytes of `"VT1." + payload_b64url`.
- **Signature Algorithm:** ECDSA over NIST P-256 (`prime256v1` / `secp256r1`) with SHA-256, encoded as raw IEEE P1363 `r || s` (exact 64 bytes: 32-byte big-endian `r`, 32-byte big-endian `s`).
- **Verifying Key in Client:** `EMBEDDED_PUBKEY_HEX` (`128` hex characters = raw `X || Y`, generated via `cargo run --bin valtrack-keygen -- init` into gitignored `secrets/p256_public.hex`). Override at compile time via `VALTRACK_LICENSE_PUBKEY_HEX` if you rotate keys.

### Payload JSON (`LicensePayload`)

```json
{
  "ver": 1,
  "token_id": "vt-1765400000",
  "email": "player@domain.com",
  "plan": "monthly",
  "exp_unix": 1767992000,
  "issued_unix": 1765400000,
  "bound_device_id": "3AD3FD319FCE27ABC0B75D4B79D5DF8F",
  "bound_ip_hash": "optional-sha256-of-ip",
  "ip_hint": "203.0.113.42"
}
```

Client-enforced offline checks (`src/licensing.rs::verify_token_with_pubkey`):
1. ECDSA P-256 signature matches `EMBEDDED_PUBKEY_HEX`.
2. `now_unix + 120 >= max_seen_unix` using DPAPI-sealed monotonic `clock.dat`.
3. `exp_unix > now_unix`.
4. If `bound_device_id` is non-empty, it must case-insensitively match the PC's Windows `MachineGuid`.
5. Session state (`api_url`, `raw_token`, `ip_hint`, `last_verified_unix`) is stored encrypted per Windows user via DPAPI (`CryptProtectData`) in `%LOCALAPPDATA%\ValTrack\license.dat`.

---

## 2. Authentication, Payment & IP/HWID Binding Endpoints

Configure default API base URL at compile time via `VALTRACK_API_URL` (and checkout site URL via `VALTRACK_WEB_URL`), or in the desktop UI's **Server API URL** field (`settings.license_api_url`).

### `POST /v1/auth/login`

Called when the user clicks **SIGN IN & BIND DEVICE** on the Auth Gate.

**Request JSON:**
```json
{
  "email": "player@domain.com",
  "license_key": "password-or-license-secret",
  "device_id": "3AD3FD319FCE27ABC0B75D4B79D5DF8F",
  "app_version": "0.2.0"
}
```

**Server-side checks to implement:**
1. Verify email + password (or license secret) and confirm active `"monthly"` (`exp_unix > now`) or `"lifetime"` subscription from verified bank/payment webhook state.
2. Enforce single-account IP & device policy: check requester IP (`CF-Connecting-IP` / `X-Forwarded-For` / socket IP) and `device_id` against allowed bindings or slot reset cooldowns.
3. Mint a `VT1` token signed with `secrets/p256_private.hex`, setting `bound_device_id` to `device_id`, short-lived or subscription `exp_unix`, and masked `ip_hint` (e.g. `203.0.113.x`).

**Success Response (`200 OK`):**
```json
{
  "token": "VT1.eyJ2ZXIiOjEs...",
  "ip_hint": "203.0.113.x"
}
```

**Error Response (`401` / `403`):**
```json
{
  "error": "IP_MISMATCH",
  "message": "Account is currently bound to another IP address."
}
```

### `POST /v1/auth/heartbeat`

Called automatically on startup (when a server URL is set) and every `600` seconds while unlocked. Also allows immediate IP/subscription revocation and silent token refresh.

**Headers:**
- `Authorization: Bearer <raw VT1 token>`
- `X-ValTrack-Device: <device_id>`

**Request JSON:**
```json
{
  "device_id": "3AD3FD319FCE27ABC0B75D4B79D5DF8F",
  "app_version": "0.2.0"
}
```

**Success Response (`200 OK`):**
```json
{
  "valid": true,
  "token": "optional-refreshed-VT1-token",
  "ip_hint": "203.0.113.x"
}
```

**Revocation Behavior:**
- Returning HTTP `401`, HTTP `403`, or `200` with `"valid": false` immediately clears the stored DPAPI session on the desktop client, halts Riot polling, and locks the UI back to `#auth-gate` displaying `message` / `error`.
- If the server is unreachable due to network outage while `api_url` is configured, the client permits up to `3600` seconds (`HEARTBEAT_OFFLINE_GRACE_SECS`) since `last_verified_unix` before requiring online re-verification.

---

## 3. Website Checkout & Gated Installer Delivery Flow

1. User clicks **BUY SUBSCRIPTION** (`OpenCheckout` IPC -> opens `VALTRACK_WEB_URL`, default `https://valtrack.gg`).
2. User completes payment (Stripe / Razorpay / UPI / bank webhook verification on your backend; **never** trust client redirect query params without webhook/bank API verification).
3. Webhook activates the subscriber row in your database (`plan`, `exp_unix`, `status = "active"`).
4. Authenticated dashboard unlocks the signed installer download link (`valtrack-setup.exe`), tied to their logged-in account and downloadable only after payment status is verified.
5. User runs `valtrack-setup.exe`, opens ValTrack, and signs in on `#auth-gate` — which binds `device_id` + requester IP and unlocks live match features and the deterministic 60 FPS Off-Angle Simulator.

---

## 4. Cloud HenrikDev Telemetry Proxy (Server-Managed)

The client removes any end-user HenrikDev API key input from Settings and routes HenrikDev lookups through your backend so `HENRIK_API_KEY` stays strictly on the server and responses can be cached per player/match across subscribers.

*(For local developer testing before deploying the server, set `$env:VALTRACK_DEV_HENRIK_KEY` in PowerShell when `license_api_url` is blank.)*

### `GET /v1/henrik/mmr?region={region}&name={name}&tag={tag}`

**Headers:**
- `Authorization: Bearer <raw VT1 token>`
- `X-ValTrack-Device: <device_id>`

**Server action:** Forward to `https://api.henrikdev.xyz/valorant/v3/mmr/{region}/pc/{name}/{tag}` using your server's `HENRIK_API_KEY` and return the standard `{ "status": 200, "data": ... }` JSON payload. HTTP `401` / `403` locks the client back to `#auth-gate`.

### `GET /v1/henrik/account?name={name}&tag={tag}`

**Headers:**
- `Authorization: Bearer <raw VT1 token>`
- `X-ValTrack-Device: <device_id>`

**Server action:** Forward to `https://api.henrikdev.xyz/valorant/v2/account/{name}/{tag}` and return the `{ "status": 200, "data": { "account_level": ... } }` JSON payload.

---

## 5. Authenticated Auto-Updater Endpoints

When `license_api_url` is set, the client checks your backend instead of public GitHub Releases so paying subscribers receive verified updates without exposing private repository assets.

### `GET /v1/updates/latest?current=0.2.0`

**Headers:** `Authorization: Bearer <VT1>`, `X-ValTrack-Device: <device_id>`

**Response (`200 OK`):**
```json
{
  "version": "0.2.1",
  "download_url": "https://api.yourdomain.com/v1/updates/download?version=0.2.1",
  "sha256": "<64-char hex SHA-256 of valtrack.exe>",
  "notes": "Patch notes summary"
}
```

### `GET /v1/updates/download?version=0.2.1`

**Headers:** `Authorization: Bearer <VT1>`, `X-ValTrack-Device: <device_id>`

**Response:** Raw `valtrack.exe` binary (`application/octet-stream`). Client verifies PE `MZ` header, size >= `500_000` bytes, and `sha256` match before atomic self-swap (`src/updater.rs::download_backend_binary`).

---

## 6. Local Owner Testing Before Website Launch

1. View your Windows HWID (`MachineGuid`):
   ```powershell
   cargo run --bin valtrack-keygen -- hwid
   ```
2. Mint a hardware-bound owner `VT1` token using your gitignored private key (`secrets/p256_private.hex`):
   ```powershell
   cargo run --bin valtrack-keygen -- mint --email owner@yourdomain.com --plan lifetime --days 3650 --device <THIS_PC_DEVICE_ID>
   ```
3. Paste that `VT1....` string into the **SIGNED LICENSE TOKEN** tab on ValTrack's Auth Gate.
4. Optionally test HenrikDev telemetry locally before deploying your backend:
   ```powershell
   $env:VALTRACK_DEV_HENRIK_KEY = "your-henrik-key"
   cargo run --bin valtrack
   ```
