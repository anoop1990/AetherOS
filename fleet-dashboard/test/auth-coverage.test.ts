// SPDX-License-Identifier: Apache-2.0
// Every admin endpoint refuses an unauthenticated caller. Only the heartbeat, health and public key are open.
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import request from 'supertest';
import type { Pool } from 'pg';
import { makeApp, newPool, resetDb, signerFor } from './helpers.js';

let pool: Pool;
let app: ReturnType<typeof makeApp>;
beforeAll(async () => {
  pool = newPool();
  await resetDb(pool);
  app = makeApp(pool, signerFor());
});
afterAll(async () => pool.end());

const ADMIN_ROUTES: Array<[method: 'get' | 'post', path: string]> = [
  ['post', '/api/v1/tenants'],
  ['get', '/api/v1/oem-brands'],
  ['post', '/api/v1/oem-brands'],
  ['post', '/api/v1/oem-brands/acme/promote'],
  ['post', '/api/v1/licenses/issue'],
  ['post', '/api/v1/licenses/revoke'],
  ['get', '/api/v1/licenses'],
  ['post', '/api/v1/seats/6f1d6c2e-8f3a-4b57-9c1e-2a7d5e9b0a11/revoke'],
  ['get', '/api/v1/fleet/devices'],
  ['get', '/api/v1/fleet/stats'],
];

describe('admin endpoints require a key', () => {
  it.each(ADMIN_ROUTES)('%s %s refuses an anonymous caller', async (method, path) => {
    const res = await request(app)[method](path).send({});
    expect(res.status).toBe(401);
  });

  it('the open endpoints stay open', async () => {
    expect((await request(app).get('/healthz')).status).toBe(200);
    expect((await request(app).get('/api/v1/public-key')).status).toBe(200);
  });
});
