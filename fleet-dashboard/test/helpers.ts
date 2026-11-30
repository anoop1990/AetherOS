// SPDX-License-Identifier: Apache-2.0
// Test fixtures. Keys generated here are TEST ONLY and never written to the repository.
import { generateKeyPairSync } from 'node:crypto';
import { chmodSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { Pool } from 'pg';
import { createApp } from '../src/app.js';
import { loadSigningKey, type Signer } from '../src/crypto/signing.js';
import { migrate } from '../src/db/migrate.js';
import { createAdminKey } from '../src/auth/admin.js';

export const DB_URL = process.env.FLEET_TEST_DATABASE_URL ?? '';

export function newPool(): Pool {
  if (!DB_URL) throw new Error('set FLEET_TEST_DATABASE_URL to a disposable PostgreSQL database');
  return new Pool({ connectionString: DB_URL, max: 8 });
}

export async function resetDb(pool: Pool): Promise<void> {
  await migrate(pool);
  await pool.query('TRUNCATE audit_logs, telemetry_snapshots, seats, licenses, oem_brands, tenants, admin_api_keys RESTART IDENTITY CASCADE');
}

/** Write a fresh Ed25519 PKCS#8 key with the given file mode and return its path. */
export function keyFile(mode = 0o600): string {
  const dir = mkdtempSync(path.join(tmpdir(), 'fleet-key-'));
  const { privateKey } = generateKeyPairSync('ed25519');
  const file = path.join(dir, 'signing.pem');
  writeFileSync(file, privateKey.export({ type: 'pkcs8', format: 'pem' }) as string, { mode: 0o600 });
  chmodSync(file, mode);
  return file;
}

export function signerFor(file = keyFile()): Signer {
  return loadSigningKey(file);
}

export async function adminKey(pool: Pool, name = 'test-admin'): Promise<string> {
  return createAdminKey(pool, name);
}

export function makeApp(pool: Pool, signer: Signer, clock: () => Date = () => new Date()) {
  return createApp({ pool, signer, now: clock });
}

export async function seedBrand(pool: Pool, slug = 'acme'): Promise<{ tenantId: string }> {
  const t = await pool.query<{ id: string }>("INSERT INTO tenants (name) VALUES ('Acme Corp') RETURNING id");
  const tenantId = t.rows[0]!.id;
  await pool.query('INSERT INTO oem_brands (slug, tenant_id) VALUES ($1, $2)', [slug, tenantId]);
  return { tenantId };
}

export const DEVICE_A = 'a'.repeat(64);
export const DEVICE_B = 'b'.repeat(64);

export function heartbeatBody(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    device_fingerprint_hash: DEVICE_A,
    license_id: null,
    os_version: '1.0',
    oem_slug: null,
    apt_channel: 'unset',
    uptime_sec: 100,
    cpu_load_avg: 0.5,
    ram_used_pct: 40,
    disk_used_pct: 20,
    license_status: 'licensed',
    last_apt_update: null,
    ...overrides,
  };
}
