// SPDX-License-Identifier: Apache-2.0
// OEM brand records and the one-way channel rollout: canary -> stable -> oem-<slug>. Written before implementation (TDD).
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import request from 'supertest';
import type { Pool } from 'pg';
import { adminKey, makeApp, newPool, resetDb, signerFor } from './helpers.js';

let pool: Pool;
let app: ReturnType<typeof makeApp>;
let key: string;
let tenantId: string;
beforeAll(async () => {
  pool = newPool();
  await resetDb(pool);
  app = makeApp(pool, signerFor());
});
beforeEach(async () => {
  await pool.query('TRUNCATE audit_logs, telemetry_snapshots, seats, licenses, oem_brands, tenants, admin_api_keys RESTART IDENTITY CASCADE');
  key = await adminKey(pool);
  const t = await request(app).post('/api/v1/tenants').set('Authorization', `Bearer ${key}`).send({ name: 'Acme Corp' });
  tenantId = t.body.id;
});
afterAll(async () => pool.end());

const auth = () => ({ Authorization: `Bearer ${key}` });

describe('OEM brands', () => {
  it('creates a brand that starts on canary, and rejects unsafe slugs', async () => {
    const ok = await request(app).post('/api/v1/oem-brands').set(auth()).send({ slug: 'acme', tenant_id: tenantId });
    expect(ok.status).toBe(201);
    expect(ok.body).toMatchObject({ slug: 'acme', rollout_stage: 'canary', apt_channel: 'canary' });
    for (const slug of ['Acme', 'acme;drop', '-x', 'a--b', '../etc']) {
      expect((await request(app).post('/api/v1/oem-brands').set(auth()).send({ slug, tenant_id: tenantId })).status, slug).toBe(400);
    }
  });

  it('lists brands for admins only', async () => {
    await request(app).post('/api/v1/oem-brands').set(auth()).send({ slug: 'acme', tenant_id: tenantId });
    expect((await request(app).get('/api/v1/oem-brands')).status).toBe(401);
    const res = await request(app).get('/api/v1/oem-brands').set(auth());
    expect(res.body.brands).toHaveLength(1);
  });
});

describe('promotion', () => {
  beforeEach(async () => {
    await request(app).post('/api/v1/oem-brands').set(auth()).send({ slug: 'acme', tenant_id: tenantId });
  });

  it('moves canary -> stable -> oem one step at a time, recording each move', async () => {
    const first = await request(app).post('/api/v1/oem-brands/acme/promote').set(auth()).send({ to: 'stable' });
    expect(first.status).toBe(200);
    expect(first.body).toMatchObject({ rollout_stage: 'stable', apt_channel: 'stable' });
    const second = await request(app).post('/api/v1/oem-brands/acme/promote').set(auth()).send({ to: 'oem' });
    expect(second.body).toMatchObject({ rollout_stage: 'oem', apt_channel: 'oem-acme' });
    const audit = await pool.query("SELECT count(*)::int AS n FROM audit_logs WHERE action = 'oem.promote'");
    expect(audit.rows[0].n).toBe(2);
  });

  it('refuses to skip a stage or to move backwards', async () => {
    expect((await request(app).post('/api/v1/oem-brands/acme/promote').set(auth()).send({ to: 'oem' })).status).toBe(409);
    await request(app).post('/api/v1/oem-brands/acme/promote').set(auth()).send({ to: 'stable' });
    expect((await request(app).post('/api/v1/oem-brands/acme/promote').set(auth()).send({ to: 'canary' })).status).toBe(400);
    expect((await request(app).post('/api/v1/oem-brands/acme/promote').set(auth()).send({ to: 'stable' })).status).toBe(409);
  });

  it('refuses an unknown brand and an injected stage name', async () => {
    expect((await request(app).post('/api/v1/oem-brands/nobody/promote').set(auth()).send({ to: 'stable' })).status).toBe(404);
    expect((await request(app).post('/api/v1/oem-brands/acme/promote').set(auth()).send({ to: "stable' OR '1'='1" })).status).toBe(400);
  });

  it('requires admin authentication', async () => {
    expect((await request(app).post('/api/v1/oem-brands/acme/promote').send({ to: 'stable' })).status).toBe(401);
  });
});
