// SPDX-License-Identifier: Apache-2.0
// Heartbeat ingestion: activation, seat enforcement, race safety, payload strictness. Written before implementation (TDD).
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import request from 'supertest';
import type { Pool } from 'pg';
import { adminKey, DEVICE_A, DEVICE_B, heartbeatBody, makeApp, newPool, resetDb, seedBrand, signerFor } from './helpers.js';
import { encodeToken, canonicalPayload } from '../src/crypto/licenseToken.js';

let pool: Pool;
let app: ReturnType<typeof makeApp>;
let signer: ReturnType<typeof signerFor>;
let key: string;
let now = new Date('2027-01-15T08:00:00Z');
beforeAll(async () => {
  pool = newPool();
  await resetDb(pool);
  signer = signerFor();
  app = makeApp(pool, signer, () => now);
});
beforeEach(async () => {
  await pool.query('TRUNCATE audit_logs, telemetry_snapshots, seats, licenses, oem_brands, tenants, admin_api_keys RESTART IDENTITY CASCADE');
  key = await adminKey(pool);
  now = new Date('2027-01-15T08:00:00Z');
});
afterAll(async () => pool.end());

async function issue(maxSeats: number, validityDays = 30, extra: Record<string, unknown> = {}): Promise<{ licenseId: string; token: string }> {
  const res = await request(app).post('/api/v1/licenses/issue').set('Authorization', `Bearer ${key}`).send({ oem_slug: 'acme', max_seats: maxSeats, validity_days: validityDays, ...extra });
  expect(res.status).toBe(201);
  return { licenseId: res.body.license_id, token: res.body.token };
}

const beat = (body: Record<string, unknown>, headers: Record<string, string> = {}) =>
  request(app).post('/api/v1/fleet/heartbeat').set(headers).send(body);

describe('activation', () => {
  beforeEach(async () => {
    await seedBrand(pool);
  });

  it('a device with a valid licence token receives a one-time seat token and the desired channel', async () => {
    const lic = await issue(2);
    const res = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId, oem_slug: 'acme' }), { 'X-Aether-License': lic.token });
    expect(res.status).toBe(200);
    expect(res.body.seat_token).toMatch(/^[0-9a-f]{64}$/);
    expect(res.body.desired_apt_channel).toBe('canary');
    expect(res.body.license_status).toBe('active');
    const row = await pool.query<{ seat_token_hash: string }>('SELECT seat_token_hash FROM seats');
    expect(row.rows[0]!.seat_token_hash).not.toBe(res.body.seat_token);
  });

  it('refuses a forged licence token (signed by another key)', async () => {
    await issue(2);
    const payload = canonicalPayload({ license_id: 'lic-' + '1'.repeat(32), tenant_id: 't', oem_slug: 'acme', max_seats: 9, issued_at: 1, expires_at: 9999999999, feature_flags: [] });
    const forged = encodeToken(payload, signerFor().sign(payload));
    const res = await beat(heartbeatBody({ license_id: 'lic-' + '1'.repeat(32) }), { 'X-Aether-License': forged });
    expect(res.status).toBe(403);
  });

  it('refuses a licence that is revoked or expired on the server clock', async () => {
    const lic = await issue(2, 1);
    await request(app).post('/api/v1/licenses/revoke').set('Authorization', `Bearer ${key}`).send({ license_id: lic.licenseId });
    expect((await beat(heartbeatBody({ license_id: lic.licenseId }), { 'X-Aether-License': lic.token })).status).toBe(403);

    const old = await issue(2, 1);
    now = new Date(now.getTime() + 2 * 86400 * 1000);
    expect((await beat(heartbeatBody({ license_id: old.licenseId }), { 'X-Aether-License': old.token })).status).toBe(403);
  });

  it('refuses a device whose hash does not match the licence hardware binding', async () => {
    const lic = await issue(2, 30, { hardware_hash: 'c'.repeat(64) });
    const res = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    expect(res.status).toBe(403);
  });

  it('issues no seat when the request has neither a seat token nor a licence token', async () => {
    expect((await beat(heartbeatBody())).status).toBe(401);
  });
});

describe('seat enforcement', () => {
  beforeEach(async () => {
    await seedBrand(pool);
  });

  it('never allows more active seats than max_seats', async () => {
    const lic = await issue(2);
    const devices = ['1', '2', '3'].map((d) => d.repeat(64));
    const results = await Promise.all(
      devices.map((d) => beat(heartbeatBody({ device_fingerprint_hash: d, license_id: lic.licenseId }), { 'X-Aether-License': lic.token })),
    );
    const statuses = results.map((r) => r.status).sort();
    expect(statuses).toEqual([200, 200, 409]);
    const active = await pool.query<{ n: number }>('SELECT count(*)::int AS n FROM seats WHERE revoked_at IS NULL');
    expect(active.rows[0]!.n).toBe(2);
  });

  it('a revoked seat frees its slot for another device', async () => {
    const lic = await issue(1);
    const first = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    expect(first.status).toBe(200);
    expect((await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_B, license_id: lic.licenseId }), { 'X-Aether-License': lic.token })).status).toBe(409);
    const seat = await pool.query<{ id: string }>('SELECT id FROM seats LIMIT 1');
    await request(app).post(`/api/v1/seats/${seat.rows[0]!.id}/revoke`).set('Authorization', `Bearer ${key}`);
    expect((await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_B, license_id: lic.licenseId }), { 'X-Aether-License': lic.token })).status).toBe(200);
    expect((await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A }), { Authorization: `Bearer ${first.body.seat_token}` })).status).toBe(401);
  });

  it('re-activation of the same device rotates its token and does not consume a second seat', async () => {
    const lic = await issue(1);
    const a = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    const b = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    expect(b.status).toBe(200);
    expect(b.body.seat_token).not.toBe(a.body.seat_token);
    expect((await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A }), { Authorization: `Bearer ${a.body.seat_token}` })).status).toBe(401);
  });
});

describe('ongoing heartbeats', () => {
  beforeEach(async () => {
    await seedBrand(pool);
  });

  it('accepts a seat token, stores a snapshot, and refuses a token used for another device', async () => {
    const lic = await issue(2);
    const act = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    const seat = act.body.seat_token as string;
    const ok = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId, uptime_sec: 777 }), { Authorization: `Bearer ${seat}` });
    expect(ok.status).toBe(200);
    const snap = await pool.query("SELECT payload->>'uptime_sec' AS up FROM telemetry_snapshots ORDER BY id DESC LIMIT 1");
    expect(snap.rows[0].up).toBe('777');
    const wrong = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_B }), { Authorization: `Bearer ${seat}` });
    expect(wrong.status).toBe(401);
  });

  it('a seat token is stored only as a hash', async () => {
    const lic = await issue(1);
    const act = await beat(heartbeatBody({ license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    const dump = JSON.stringify((await pool.query('SELECT * FROM seats')).rows);
    expect(dump).not.toContain(act.body.seat_token);
  });

  it('reports the channel the OEM is rolled out to', async () => {
    const lic = await issue(1);
    await pool.query("UPDATE oem_brands SET rollout_stage = 'oem' WHERE slug = 'acme'");
    const act = await beat(heartbeatBody({ license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    expect(act.body.desired_apt_channel).toBe('oem-acme');
  });
});

describe('payload strictness', () => {
  beforeEach(async () => {
    await seedBrand(pool);
  });

  it('refuses any field outside the allowlist, such as a hostname or a username', async () => {
    const lic = await issue(1);
    for (const extra of [{ hostname: 'alice-laptop' }, { username: 'alice' }, { home_path: '/home/alice' }, { shell_history: 'ls' }, { ai_prompt: 'x' }]) {
      const res = await beat(heartbeatBody({ license_id: lic.licenseId, ...extra }), { 'X-Aether-License': lic.token });
      expect(res.status, JSON.stringify(extra)).toBe(400);
    }
    const stored = await pool.query('SELECT count(*)::int AS n FROM telemetry_snapshots');
    expect(stored.rows[0].n).toBe(0);
  });

  it('refuses out-of-range or badly typed values', async () => {
    const lic = await issue(1);
    const bad = [
      { ram_used_pct: 101 },
      { cpu_load_avg: -1 },
      { uptime_sec: 1.5 },
      { apt_channel: '../../etc' },
      { os_version: '1.0; rm -rf /' },
      { license_status: 'pirated' },
      { device_fingerprint_hash: 'ABC' },
    ];
    for (const override of bad) {
      const res = await beat(heartbeatBody({ license_id: lic.licenseId, ...override }), { 'X-Aether-License': lic.token });
      expect(res.status, JSON.stringify(override)).toBe(400);
    }
  });

  it('refuses a body that is not a JSON object', async () => {
    const res = await request(app).post('/api/v1/fleet/heartbeat').set('Content-Type', 'application/json').set('X-Aether-License', 'AETHER1.x.y').send('[1,2]');
    expect(res.status).toBe(400);
  });

  it('caps the request body size', async () => {
    const res = await request(app).post('/api/v1/fleet/heartbeat').set('Content-Type', 'application/json').send('{"x":"' + 'a'.repeat(40_000) + '"}');
    expect(res.status).toBe(413);
  });
});

describe('admin revocation is final for a seat', () => {
  beforeEach(async () => {
    await seedBrand(pool);
  });

  it('a device cannot reinstate its own seat with the licence token after an admin revoked it', async () => {
    const lic = await issue(2);
    const first = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    expect(first.status).toBe(200);
    const seat = await pool.query<{ id: string }>('SELECT id FROM seats LIMIT 1');
    expect((await request(app).post(`/api/v1/seats/${seat.rows[0]!.id}/revoke`).set('Authorization', `Bearer ${key}`)).status).toBe(200);

    const again = await beat(heartbeatBody({ device_fingerprint_hash: DEVICE_A, license_id: lic.licenseId }), { 'X-Aether-License': lic.token });
    expect(again.status).toBe(403);
    expect(again.body.error).toBe('seat_revoked');
    const still = await pool.query<{ revoked_at: Date | null }>('SELECT revoked_at FROM seats WHERE id = $1', [seat.rows[0]!.id]);
    expect(still.rows[0]!.revoked_at).not.toBeNull();
  });
});
