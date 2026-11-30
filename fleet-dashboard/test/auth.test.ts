// SPDX-License-Identifier: Apache-2.0
// Admin API-key authentication and brute-force limiting. Written before implementation (TDD).
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import request from 'supertest';
import type { Pool } from 'pg';
import { adminKey, makeApp, newPool, resetDb, signerFor } from './helpers.js';
import { createAdminKey } from '../src/auth/admin.js';

let pool: Pool;
let app: ReturnType<typeof makeApp>;
beforeAll(async () => {
  pool = newPool();
  await resetDb(pool);
  app = makeApp(pool, signerFor());
});
beforeEach(async () => {
  await pool.query('TRUNCATE admin_api_keys CASCADE');
});
afterAll(async () => pool.end());

describe('admin authentication', () => {
  it('refuses requests without a key', async () => {
    const res = await request(app).get('/api/v1/fleet/stats');
    expect(res.status).toBe(401);
  });

  it('refuses a wrong key', async () => {
    const res = await request(app).get('/api/v1/fleet/stats').set('Authorization', 'Bearer afk_wrong');
    expect(res.status).toBe(401);
  });

  it('accepts a valid key and refuses it after revocation', async () => {
    const key = await adminKey(pool, 'ops');
    expect((await request(app).get('/api/v1/fleet/stats').set('Authorization', `Bearer ${key}`)).status).toBe(200);
    await pool.query('UPDATE admin_api_keys SET revoked_at = now()');
    expect((await request(app).get('/api/v1/fleet/stats').set('Authorization', `Bearer ${key}`)).status).toBe(401);
  });

  it('stores only a SHA-256 hash of the key, never the key itself', async () => {
    const key = await createAdminKey(pool, 'hash-check');
    const row = await pool.query<{ key_hash: string }>('SELECT key_hash FROM admin_api_keys');
    expect(row.rows[0]!.key_hash).toMatch(/^[0-9a-f]{64}$/);
    expect(row.rows[0]!.key_hash).not.toBe(key);
    expect(JSON.stringify(row.rows)).not.toContain(key);
  });

  it('does not accept a key in a query string', async () => {
    const key = await adminKey(pool, 'qs');
    const res = await request(app).get(`/api/v1/fleet/stats?api_key=${key}`);
    expect(res.status).toBe(401);
  });

  it('rate-limits repeated failed authentication attempts', async () => {
    let last = 0;
    for (let i = 0; i < 40; i++) {
      last = (await request(app).get('/api/v1/fleet/stats').set('Authorization', `Bearer afk_guess_${i}`)).status;
    }
    expect(last).toBe(429);
  });

  it('health and public key endpoints need no authentication', async () => {
    expect((await request(app).get('/healthz')).status).toBe(200);
    expect((await request(app).get('/api/v1/public-key')).status).toBe(200);
  });

  it('responses carry hardening headers and no framework banner', async () => {
    const res = await request(app).get('/healthz');
    expect(res.headers['x-powered-by']).toBeUndefined();
    expect(res.headers['x-content-type-options']).toBe('nosniff');
    expect(res.headers['cache-control']).toMatch(/no-store/);
  });
});
