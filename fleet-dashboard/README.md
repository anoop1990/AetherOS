# AetherOS fleet dashboard

The control plane for AetherOS. It signs licences, enforces seat limits, ingests non-personal heartbeats, and rolls APT channels out one stage at a time. The backend is TypeScript on Node.js and PostgreSQL. The frontend is React, TypeScript and Tailwind.

Licensed Apache-2.0.

## Layout

| Path | Purpose |
|------|---------|
| `src/app.ts` | Express application: security headers, body limits, routing, error mapping |
| `src/routes/admin.ts` | Admin API: tenants, OEM brands and promotion, licence issue and revoke, seat revoke, devices and stats |
| `src/routes/heartbeat.ts` | Device heartbeat: activation with a licence token, ongoing with a seat token |
| `src/crypto/signing.ts` | Ed25519 key loading with strict file checks |
| `src/crypto/licenseToken.ts` | `AETHER1.<payload>.<signature>` format, shared with `aether-licensed` |
| `src/validation/schemas.ts` | Strict request schemas (zod). Unknown fields are refused. |
| `src/auth/admin.ts` | Admin API keys (stored as SHA-256) and failed-attempt limiting |
| `src/db/migrate.ts` | Forward-only migrations with checksums; an edited migration is refused |
| `migrations/0001_init.sql` | `tenants`, `oem_brands`, `licenses`, `seats`, `telemetry_snapshots`, `admin_api_keys`, `audit_logs` |
| `web/` | Frontend: Fleet Overview, Licence Manager, Channel Rollout |
| `test/` | Backend tests against a real PostgreSQL database |

## Running it

```bash
export FLEET_DATABASE_URL=postgres://fleet:...@127.0.0.1:5432/fleet
export FLEET_SIGNING_KEY_FILE=/etc/aetheros/fleet/signing.pem   # owner-only, Ed25519 PKCS#8
export FLEET_HOST=127.0.0.1 FLEET_PORT=8080 FLEET_WEB_DIR=$PWD/web/dist
npm run build && npm run migrate
npm run admin:create-key -- --name ops        # prints the key once; store it in a password manager
npm start
```

Terminate TLS in front of the server. The server listens on loopback by default. Operators must not expose it on plain HTTP.

## API

Admin routes need `Authorization: Bearer <admin key>`. Device routes use the device's tokens.

| Method and path | Who | Purpose |
|-----------------|-----|---------|
| `GET /healthz` | anyone | liveness |
| `GET /api/v1/public-key` | anyone | the Ed25519 public key that verifies licence tokens |
| `POST /api/v1/tenants` | admin | create a tenant |
| `GET/POST /api/v1/oem-brands` | admin | list or create OEM brands (start on `canary`) |
| `POST /api/v1/oem-brands/:slug/promote` | admin | `{to: stable \| oem}`; one step at a time, forward only |
| `POST /api/v1/licenses/issue` | admin | sign a licence; returns the `.lic` token once |
| `POST /api/v1/licenses/revoke` | admin | revoke a licence; its devices lose paid features at the next heartbeat |
| `GET /api/v1/licenses` | admin | licences with seat usage and status |
| `POST /api/v1/seats/:id/revoke` | admin | free a seat; the device cannot reinstate it with its licence file |
| `POST /api/v1/fleet/heartbeat` | device | `X-Aether-License` on activation, `Authorization: Bearer <seat>` after |
| `GET /api/v1/fleet/devices` | admin | non-personal device list (keyset paging, filters) |
| `GET /api/v1/fleet/stats` | admin | seats by channel and OS, licence states, 24 h reporting |

Errors use `{error, message}`. Messages name fields, never values.

## Security model

**Authentication.** Admin keys are 256-bit random values with an `afk_` prefix. They are shown once, stored only as SHA-256, and are never accepted in a query string. Failed attempts are counted per client address; 30 failures in 10 minutes return 429.

**Device identity.** Activation needs a licence token that verifies under this server's key, names a licence that exists and is not revoked or expired, and matches the server record and any hardware binding. Ongoing heartbeats need the seat token, which is bound to one device hash. A revoked seat cannot be reinstated by activation.

**Seat limits.** Activation locks the licence row (`SELECT … FOR UPDATE`) before counting seats. Concurrent activations therefore cannot exceed `max_seats`. The test runs three parallel activations against a limit of two. Removing the lock makes that test fail.

**SQL.** Every statement is a constant string with `$n` parameters. A static test fails if a SQL template literal interpolates a value or a query call concatenates a string. Injection payloads in every input return 400 and never reach the database.

**Private keys.** The signing key must be a regular file, not a link, readable only by its owner, owned by the service user or root, and Ed25519. Parse errors never include key material. The key is never in the repository and never in the database.

**PII isolation.** The heartbeat schema is strict. Fields outside the eleven-field allowlist (hostname, username, paths, history, prompts) are refused with 400 and not stored. Stored snapshots contain only validated fields. Audit records hold identifiers, not personal data. The audit table is append-only, enforced by a trigger.

**APT signing.** The licence server and the repository use separate keys. Repository signing is covered in `apt-repo/README.md`.

**Logging.** Server errors log the error class only, not messages or request bodies.

## Verification

- Backend: 70 tests against a real PostgreSQL 16 database, including a check that every admin endpoint refuses anonymous callers. The interop test runs when `AETHER_LIC_BIN` points at a built `aether-lic`, and it verifies a server-issued token with the Rust device verifier.
- Web: 19 tests (client, sign-in gate, the three pages, and confirmation before destructive actions).
- Mutations: removing the seat lock, bypassing admin authentication, and loosening the payload schema each made a test fail.
- Dependency audit: `npm audit` reports zero vulnerabilities for both packages. `vitest` was upgraded from 3.x to 5.x for a critical `tinypool` advisory and a moderate `@vitest/mocker` advisory.
- Smoke test: the built server against PostgreSQL; a token issued through the API verified with `aether-lic verify`, and an activation returned a seat token.

## Known gaps

- **Rate limiting** applies to admin authentication only. Heartbeat has no limiter here; put one in the reverse proxy.
- **Proxy address.** The failure limiter keys on the socket address. Behind a proxy every client shares one bucket. Configure the proxy's rate limits to match.
- **Seat reinstatement.** A revoked seat cannot come back. Re-enabling a device means issuing a new licence.
- **Licence file leakage.** A leaked licence file can activate a new device while seats are free. This is how offline licences work. Revoke the licence if it leaks.
- **Frontend tests** run under jsdom. They have not been checked in a browser.
- **Deployment** (TLS, backups, log shipping) is not part of this package.
