// SPDX-License-Identifier: Apache-2.0
// Fleet query endpoints: devices, stats, admin-only access, and no secret leakage. Written before implementation (TDD).
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import request from 'supertest';
import type { Pool } from 'pg';
import { adminKey, DEVICE_A, DEVICE_B, heartbeatBody, makeApp, newPool, resetDb, seedBrand, signerFor } from './helpers.js';

let pool: Pool;
let app: ReturnType<typeof makeApp>;
let key: string;
beforeAll(async () => {
  pool = newPool();
  await resetDb(pool);
  app = makeApp(pool, signerFor());
});
beforeEach(async () => {
  await pool.query('TRUNCATE audit_logs, telemetry_snapshots, seats, licenses, oem_brands, tenants, admin_api_keys RESTART IDENTITY CASCADE');
  key = await adminKey(pool);
  await seedBrand(pool, 'acme');
  await seedBrand(pool, 'globex');
});
afterAll(async () => pool.end());

async function activeDevice(oem: string, device: string): Promise<void> {
  const lic = await request(app).post('/api/v1/licenses/issue').set('Authorization', `Bearer ${key}`).send({ oem_slug: oem, max_seats: 10, validity_days: 30 });
  const res = await request(app)
    .post('/api/v1/fleet/heartbeat')
    .set('X-Aether-License', lic.body.token)
    .send(heartbeatBody({ device_fingerprint_hash: device, license_id: lic.body.license_id, oem_slug: oem, os_version: '1.0', apt_channel: 'stable' }));
  expect(res.status).toBe(200);
}

describe('GET /api/v1/fleet/devices', () => {
  it('is admin-only', async () => {
    expect((await request(app).get('/api/v1/fleet/devices')).status).toBe(401);
  });

  it('lists devices without any seat token hash or token', async () => {
    await activeDevice('acme', DEVICE_A);
    const res = await request(app).get('/api/v1/fleet/devices').set('Authorization', `Bearer ${key}`);
    expect(res.status).toBe(200);
    expect(res.body.devices).toHaveLength(1);
    expect(res.body.devices[0]).toMatchObject({ oem_slug: 'acme', os_version: '1.0', apt_channel: 'stable' });
    const text = JSON.stringify(res.body);
    expect(text).not.toMatch(/seat_token|token_hash|key_hash/);
  });

  it('filters by OEM and bounds the page size', async () => {
    await activeDevice('acme', DEVICE_A);
    await activeDevice('globex', DEVICE_B);
    const acme = await request(app).get('/api/v1/fleet/devices?oem_slug=acme').set('Authorization', `Bearer ${key}`);
    expect(acme.body.devices.map((d: { device_fingerprint_hash: string }) => d.device_fingerprint_hash)).toEqual([DEVICE_A]);
    expect((await request(app).get('/api/v1/fleet/devices?limit=10000').set('Authorization', `Bearer ${key}`)).status).toBe(400);
    expect((await request(app).get("/api/v1/fleet/devices?oem_slug=acme' OR '1'='1").set('Authorization', `Bearer ${key}`)).status).toBe(400);
  });
});

describe('GET /api/v1/fleet/stats', () => {
  it('counts seats, channels, operating systems and licence states', async () => {
    await activeDevice('acme', DEVICE_A);
    await activeDevice('globex', DEVICE_B);
    const res = await request(app).get('/api/v1/fleet/stats').set('Authorization', `Bearer ${key}`);
    expect(res.status).toBe(200);
    expect(res.body.active_seats).toBe(2);
    expect(res.body.seats_by_channel).toEqual({ stable: 2 });
    expect(res.body.seats_by_os_version).toEqual({ '1.0': 2 });
    expect(res.body.licenses).toMatchObject({ active: 2, revoked: 0, expired: 0 });
    expect(res.body.reporting_last_24h).toBe(2);
  });

  it('is admin-only', async () => {
    expect((await request(app).get('/api/v1/fleet/stats')).status).toBe(401);
  });
});
