// SPDX-License-Identifier: Apache-2.0
// The server's licence tokens must verify with the Rust verifier shipped on devices.
// Runs when AETHER_LIC_BIN points at a built aether-lic binary, and is skipped otherwise.
import { describe, expect, it } from 'vitest';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import request from 'supertest';
import { adminKey, makeApp, newPool, resetDb, seedBrand, signerFor } from './helpers.js';

const bin = process.env.AETHER_LIC_BIN;

describe.skipIf(!bin)('interop with aether-lic', () => {
  it('a token issued by the server verifies with the device verifier', async () => {
    const pool = newPool();
    await resetDb(pool);
    const signer = signerFor();
    const app = makeApp(pool, signer);
    await seedBrand(pool, 'acme');
    const key = await adminKey(pool);
    const issued = await request(app).post('/api/v1/licenses/issue').set('Authorization', `Bearer ${key}`).send({ oem_slug: 'acme', max_seats: 3, validity_days: 30 });
    const dir = mkdtempSync(path.join(tmpdir(), 'interop-'));
    const token = path.join(dir, 'license.lic');
    writeFileSync(token, issued.body.token);
    const pub = path.join(dir, 'root.pub');
    writeFileSync(pub, signer.publicKeyHex + '\n');
    const out = execFileSync(bin!, ['verify', '--public-key', pub, token], { encoding: 'utf8' });
    expect(out).toMatch(/^valid: .*oem_slug=acme/m);
    await pool.end();
  });
});
