// SPDX-License-Identifier: Apache-2.0
import { loadDatabaseUrl } from '../config.js';
import { createPool } from './pool.js';
import { migrate } from './migrate.js';

const pool = createPool(loadDatabaseUrl(process.env));
try {
  const result = await migrate(pool);
  console.log(result.applied.length ? `applied: ${result.applied.join(', ')}` : 'database is up to date');
} catch (err) {
  console.error(`migration failed: ${(err as Error).message}`);
  process.exitCode = 1;
} finally {
  await pool.end();
}
