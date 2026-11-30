// SPDX-License-Identifier: Apache-2.0
import type { Pool, PoolClient } from 'pg';

/** Run `fn` in one transaction. Any thrown error rolls everything back. */
export async function withTx<T>(pool: Pool, fn: (client: PoolClient) => Promise<T>): Promise<T> {
  const client = await pool.connect();
  try {
    await client.query('BEGIN');
    const result = await fn(client);
    await client.query('COMMIT');
    return result;
  } catch (err) {
    await client.query('ROLLBACK').catch(() => undefined);
    throw err;
  } finally {
    client.release();
  }
}

/** Append an audit record. `target` is an identifier (licence, seat, OEM slug). `detail` holds no personal data. */
export async function audit(
  client: PoolClient,
  actorKeyId: unknown,
  action: string,
  target: string,
  detail: Record<string, unknown>,
): Promise<void> {
  await client.query('INSERT INTO audit_logs (actor_key_id, action, target, detail) VALUES ($1, $2, $3, $4::jsonb)', [
    typeof actorKeyId === 'string' ? actorKeyId : null,
    action,
    target,
    JSON.stringify(detail),
  ]);
}
