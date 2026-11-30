// SPDX-License-Identifier: Apache-2.0
// Forward-only migration runner. Each applied file is recorded with its SHA-256; an edited file is refused.
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Pool } from 'pg';

export const DEFAULT_MIGRATIONS = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'migrations');
const LOCK_KEY = 718_293_041;

export class MigrationError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'MigrationError';
  }
}

export interface MigrationResult {
  applied: string[];
}

function sha256(text: string): string {
  return createHash('sha256').update(text, 'utf8').digest('hex');
}

export async function migrate(pool: Pool, dir: string = DEFAULT_MIGRATIONS): Promise<MigrationResult> {
  const client = await pool.connect();
  try {
    await client.query('SELECT pg_advisory_lock($1)', [LOCK_KEY]);
    await client.query(`CREATE TABLE IF NOT EXISTS schema_migrations (
      version text PRIMARY KEY,
      checksum text NOT NULL,
      applied_at timestamptz NOT NULL DEFAULT now())`);

    const files = readdirSync(dir)
      .filter((f) => f.endsWith('.sql'))
      .sort();
    const done = await client.query<{ version: string; checksum: string }>('SELECT version, checksum FROM schema_migrations');
    const known = new Map(done.rows.map((r) => [r.version, r.checksum]));

    const applied: string[] = [];
    for (const file of files) {
      const version = file.replace(/\.sql$/, '');
      const text = readFileSync(path.join(dir, file), 'utf8');
      const checksum = sha256(text);
      const previous = known.get(version);
      if (previous !== undefined) {
        if (previous !== checksum) {
          throw new MigrationError(`migration ${version} was edited after it was applied`);
        }
        continue;
      }
      await client.query('BEGIN');
      try {
        await client.query(text);
        await client.query('INSERT INTO schema_migrations (version, checksum) VALUES ($1, $2)', [version, checksum]);
        await client.query('COMMIT');
      } catch (err) {
        await client.query('ROLLBACK');
        throw new MigrationError(`migration ${version} failed and was rolled back`);
      }
      applied.push(version);
    }
    return { applied };
  } finally {
    await client.query('SELECT pg_advisory_unlock($1)', [LOCK_KEY]).catch(() => undefined);
    client.release();
  }
}
