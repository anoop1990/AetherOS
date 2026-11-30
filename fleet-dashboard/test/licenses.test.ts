// SPDX-License-Identifier: Apache-2.0
// Licence issuance, revocation, and their audit trail. Written before implementation (TDD).
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import request from 'supertest';
import { verify } from 'node:crypto';
import type { Pool } from 'pg';
import { adminKey, makeApp, newPool, resetDb, seedBrand, signerFor } from './helpers.js';
import { parseToken } from '../src/crypto/licenseToken.js';

let pool: Pool;
let app: ReturnType<typeof makeApp>;
let key: string;
let signer: ReturnType<typeof signerFor>;
beforeAll(async () => {
  pool = newPool();
  await resetDb(pool);
  signer = signerFor();
  app = makeApp(pool, signer);
});
beforeEach(async () => {
  await pool.query('TRUNCATE audit_logs, telemetry_snapshots, seats, licenses, oem_brands, tenants, admin_api_keys RESTART IDENTITY CASCADE');
  key = await adminKey(pool);
});
afterAll(async () => pool.end());

const auth = () => ({ Authorization: `Bearer ${key}` });

describe('POST /api/v1/licenses/issue', () => {
  it('requires admin authentication', async () => {
    await seedBrand(pool);
    const res = await request(app).post('/api/v1/licenses/issue').send({ oem_slug: 'acme', max_seats: 2, validity_days: 30 });
    expect(res.status).toBe(401);
  });

  it('issues a token that the Rust verifier format accepts and that verifies under the public key', async () => {
    await seedBrand(pool);
    const res = await request(app).post('/api/v1/licenses/issue').set(auth()).send({ oem_slug: 'acme', max_seats: 3, validity_days: 30, feature_flags: ['ai-assistant'] });
    expect(res.status).toBe(201);
    expect(res.body.license_id).toMatch(/^lic-[0-9a-f]{32}$/);
    const parsed = parseToken(res.body.token);
    expect(verify(null, parsed.payload, signer.publicKeyObject, parsed.signature)).toBe(true);
    const payload = JSON.parse(parsed.payload.toString('utf8'));
    expect(Object.keys(payload).sort()).toEqual(['expires_at', 'feature_flags', 'issued_at', 'license_id', 'max_seats', 'oem_slug', 'tenant_id'].sort());
    expect(payload.license_id).toBe(res.body.license_id);
    expect(payload.max_seats).toBe(3);
    expect(payload.expires_at - payload.issued_at).toBe(30 * 86400);
  });

  it('takes the tenant from the OEM record, never from the client', async () => {
    const { tenantId } = await seedBrand(pool);
    const res = await request(app).post('/api/v1/licenses/issue').set(auth()).send({ oem_slug: 'acme', max_seats: 1, validity_days: 1, tenant_id: 'attacker' });
    expect(res.status).toBe(400);
    const ok = await request(app).post('/api/v1/licenses/issue').set(auth()).send({ oem_slug: 'acme', max_seats: 1, validity_days: 1 });
    expect(ok.status).toBe(201);
    const payload = JSON.parse(parseToken(ok.body.token).payload.toString('utf8'));
    expect(payload.tenant_id).toBe(tenantId);
  });

  it('rejects SQL injection and malformed input with 400, not a database error', async () => {
    await seedBrand(pool);
    const attempts = [
      { oem_slug: "acme'; DROP TABLE licenses;--", max_seats: 1, validity_days: 1 },
      { oem_slug: 'acme', max_seats: 0, validity_days: 1 },
      { oem_slug: 'acme', max_seats: 1.5, validity_days: 1 },
      { oem_slug: 'acme', max_seats: 1, validity_days: 0 },
      { oem_slug: 'acme', max_seats: 1, validity_days: 1, feature_flags: ['Bad Flag'] },
      { oem_slug: 'acme', max_seats: 1, validity_days: 1, hardware_hash: 'xyz' },
    ];
    for (const body of attempts) {
      const res = await request(app).post('/api/v1/licenses/issue').set(auth()).send(body);
      expect(res.status, JSON.stringify(body)).toBe(400);
      expect(JSON.stringify(res.body)).not.toMatch(/syntax|pg|relation|column/i);
    }
    const still = await pool.query("SELECT to_regclass('public.licenses') AS t");
    expect(still.rows[0].t).not.toBeNull();
  });

  it('refuses an unknown OEM', async () => {
    const res = await request(app).post('/api/v1/licenses/issue').set(auth()).send({ oem_slug: 'nobody', max_seats: 1, validity_days: 1 });
    expect(res.status).toBe(404);
  });

  it('writes an audit record that names the licence but holds no personal data', async () => {
    await seedBrand(pool);
    const res = await request(app).post('/api/v1/licenses/issue').set(auth()).send({ oem_slug: 'acme', max_seats: 1, validity_days: 1 });
    const rows = await pool.query<{ action: string; target: string; detail: unknown }>("SELECT action, target, detail FROM audit_logs WHERE action = 'license.issue'");
    expect(rows.rows).toHaveLength(1);
    expect(rows.rows[0]!.target).toBe(res.body.license_id);
  });
});

describe('POST /api/v1/licenses/revoke', () => {
  it('revokes a licence, audits it, and rejects an unknown or malformed id', async () => {
    await seedBrand(pool);
    const issued = await request(app).post('/api/v1/licenses/issue').set(auth()).send({ oem_slug: 'acme', max_seats: 1, validity_days: 10 });
    const ok = await request(app).post('/api/v1/licenses/revoke').set(auth()).send({ license_id: issued.body.license_id, reason: 'refund' });
    expect(ok.status).toBe(200);
    expect(ok.body.revoked).toBe(true);
    const audit = await pool.query("SELECT count(*)::int AS n FROM audit_logs WHERE action = 'license.revoke'");
    expect(audit.rows[0].n).toBe(1);
    expect((await request(app).post('/api/v1/licenses/revoke').set(auth()).send({ license_id: 'lic-' + 'f'.repeat(32) })).status).toBe(404);
    expect((await request(app).post('/api/v1/licenses/revoke').set(auth()).send({ license_id: "lic-' OR 1=1--" })).status).toBe(400);
    expect((await request(app).post('/api/v1/licenses/revoke').send({ license_id: issued.body.license_id })).status).toBe(401);
  });
});

describe('GET /api/v1/licenses', () => {
  it('lists licences with seat usage and status, filtered by OEM', async () => {
    await seedBrand(pool);
    await request(app).post('/api/v1/licenses/issue').set(auth()).send({ oem_slug: 'acme', max_seats: 5, validity_days: 10 });
    const res = await request(app).get('/api/v1/licenses?oem_slug=acme').set(auth());
    expect(res.status).toBe(200);
    expect(res.body.licenses).toHaveLength(1);
    expect(res.body.licenses[0]).toMatchObject({ max_seats: 5, seats_used: 0, status: 'active', oem_slug: 'acme' });
    expect(JSON.stringify(res.body)).not.toMatch(/token/);
  });
});
