// SPDX-License-Identifier: Apache-2.0
import { Pool } from 'pg';

export function createPool(connectionString: string): Pool {
  // Errors from pg are logged by the caller as a class name only, never with query text.
  return new Pool({ connectionString, max: 10, idleTimeoutMillis: 30_000, statement_timeout: 15_000 } as ConstructorParameters<typeof Pool>[0]);
}
