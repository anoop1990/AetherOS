// SPDX-License-Identifier: Apache-2.0
// Create an admin API key. The key is printed once and only its hash is stored.
import { createAdminKey } from '../auth/admin.js';
import { loadDatabaseUrl } from '../config.js';
import { createPool } from '../db/pool.js';
import { migrate } from '../db/migrate.js';

const nameIndex = process.argv.indexOf('--name');
const name = nameIndex >= 0 ? process.argv[nameIndex + 1] : undefined;
if (!name || name.length > 64) {
  console.error('usage: create-admin-key --name <label, up to 64 characters>');
  process.exit(2);
}
const pool = createPool(loadDatabaseUrl(process.env));
try {
  await migrate(pool);
  const key = await createAdminKey(pool, name);
  console.log(key);
  console.error('store this key now. It cannot be shown again.');
} finally {
  await pool.end();
}
