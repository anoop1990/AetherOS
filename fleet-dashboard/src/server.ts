// SPDX-License-Identifier: Apache-2.0
import { readdirSync } from 'node:fs';
import path from 'node:path';
import { loadConfig } from './config.js';
import { loadSigningKey } from './crypto/signing.js';
import { createPool } from './db/pool.js';
import { DEFAULT_MIGRATIONS } from './db/migrate.js';
import { createApp } from './app.js';

const config = loadConfig(process.env);
const signer = loadSigningKey(config.signingKeyFile);
const pool = createPool(config.databaseUrl);

// Refuse to serve against a schema that is behind the code.
const expected = readdirSync(DEFAULT_MIGRATIONS).filter((f) => f.endsWith('.sql')).map((f) => f.replace(/\.sql$/, ''));
const { rows } = await pool.query<{ version: string }>('SELECT version FROM schema_migrations');
const applied = new Set(rows.map((r) => r.version));
const missing = expected.filter((v) => !applied.has(v));
if (missing.length > 0) {
  console.error(`database is missing migrations: ${missing.join(', ')}; run npm run migrate`);
  process.exit(1);
}

const webDir = config.webDir ? path.resolve(config.webDir) : undefined;
const app = createApp({ pool, signer, webDir });
const server = app.listen(config.port, config.host, () => {
  console.log(`fleet dashboard listening on ${config.host}:${config.port}`);
});

const shutdown = () => {
  server.close(() => {
    void pool.end().then(() => process.exit(0));
  });
};
process.on('SIGTERM', shutdown);
process.on('SIGINT', shutdown);

