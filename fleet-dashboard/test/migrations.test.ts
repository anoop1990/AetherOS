// SPDX-License-Identifier: Apache-2.0
// Migrations, checksum enforcement and database-level invariants. Written before implementation (TDD).
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Pool } from 'pg';
import { migrate, MigrationError } from '../src/db/migrate.js';
import { newPool, resetDb } from './helpers.js';
import { mkdtempSync, writeFileSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

let pool: Pool;
beforeAll(async () => {
  pool = newPool();
  await resetDb(pool);
});
afterAll(async () => pool.end());

describe('migrations', () => {
  it('records each applied version and is idempotent on re-run', async () => {
    const recorded = await pool.query<{ version: string }>('SELECT version FROM schema_migrations');
    expect(recorded.rows.map((r) => r.version)).toContain('0001_init');
    const again = await migrate(pool);
    expect(again.applied).toEqual([]);
  });

  it('refuses to run when an applied migration has been edited', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'mig-'));
    mkdirSync(dir, { recursive: true });
    writeFileSync(path.join(dir, '0900_probe.sql'), 'CREATE TABLE probe_a (id int);');
    await migrate(pool, dir);
    writeFileSync(path.join(dir, '0900_probe.sql'), 'CREATE TABLE probe_b (id int);');
    await expect(migrate(pool, dir)).rejects.toBeInstanceOf(MigrationError);
    await pool.query('DROP TABLE IF EXISTS probe_a');
    await pool.query('DELETE FROM schema_migrations WHERE version = $1', ['0900_probe']);
  });

  it('rejects a licence with zero seats at the database level', async () => {
    const t = await pool.query<{ id: string }>("INSERT INTO tenants (name) VALUES ('T') RETURNING id");
    await pool.query("INSERT INTO oem_brands (slug, tenant_id) VALUES ('dbcheck', $1)", [t.rows[0]!.id]);
    await expect(
      pool.query(
        `INSERT INTO licenses (license_id, tenant_id, oem_slug, max_seats, issued_at, expires_at)
         VALUES ('lic-00000000000000000000000000000000', $1, 'dbcheck', 0, now(), now() + interval '1 day')`,
        [t.rows[0]!.id],
      ),
    ).rejects.toThrow();
  });

  it('rejects a slug that fails the database pattern even if the application check is bypassed', async () => {
    const t = await pool.query<{ id: string }>("INSERT INTO tenants (name) VALUES ('T2') RETURNING id");
    await expect(pool.query("INSERT INTO oem_brands (slug, tenant_id) VALUES ('Bad Slug;', $1)", [t.rows[0]!.id])).rejects.toThrow();
  });

  it('makes the audit log append-only', async () => {
    await pool.query("INSERT INTO audit_logs (action, target) VALUES ('probe', 'x')");
    await expect(pool.query("UPDATE audit_logs SET target = 'tampered' WHERE action = 'probe'")).rejects.toThrow(/append-only/);
    await expect(pool.query("DELETE FROM audit_logs WHERE action = 'probe'")).rejects.toThrow(/append-only/);
  });
});
