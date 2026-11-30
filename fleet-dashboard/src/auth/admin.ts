// SPDX-License-Identifier: Apache-2.0
// Admin API keys: 256-bit random values, shown once, stored only as SHA-256.
// Failed attempts are counted per client address. Too many failures return 429.
import { createHash, randomBytes } from 'node:crypto';
import type { NextFunction, Request, Response } from 'express';
import type { Pool } from 'pg';
import { ApiError, unauthorised } from '../errors.js';

const KEY_SHAPE = /^afk_[A-Za-z0-9_-]{32,128}$/;

export function hashKey(key: string): string {
  return createHash('sha256').update(key, 'utf8').digest('hex');
}

export async function createAdminKey(pool: Pool, name: string): Promise<string> {
  const key = `afk_${randomBytes(32).toString('base64url')}`;
  await pool.query('INSERT INTO admin_api_keys (name, key_hash) VALUES ($1, $2)', [name, hashKey(key)]);
  return key;
}

export class FailureLimiter {
  private readonly failures = new Map<string, number[]>();
  constructor(
    private readonly max = 30,
    private readonly windowMs = 10 * 60_000,
    private readonly clock: () => number = () => Date.now(),
  ) {}

  blocked(ip: string): boolean {
    return this.recent(ip).length >= this.max;
  }

  recordFailure(ip: string): void {
    const list = this.recent(ip);
    list.push(this.clock());
    this.failures.set(ip, list);
  }

  private recent(ip: string): number[] {
    const cutoff = this.clock() - this.windowMs;
    const list = (this.failures.get(ip) ?? []).filter((t) => t > cutoff);
    this.failures.set(ip, list);
    return list;
  }
}

function bearer(req: Request): string | undefined {
  const header = req.get('authorization') ?? '';
  const match = /^Bearer (\S+)$/.exec(header);
  return match?.[1];
}

export function requireAdmin(pool: Pool, limiter: FailureLimiter) {
  return async (req: Request, res: Response, next: NextFunction): Promise<void> => {
    const ip = req.socket.remoteAddress ?? 'unknown';
    if (limiter.blocked(ip)) {
      next(new ApiError(429, 'rate_limited', 'too many failed attempts; try again later'));
      return;
    }
    const token = bearer(req);
    if (!token || !KEY_SHAPE.test(token)) {
      limiter.recordFailure(ip);
      next(unauthorised());
      return;
    }
    try {
      const row = await pool.query<{ id: string }>('SELECT id FROM admin_api_keys WHERE key_hash = $1 AND revoked_at IS NULL', [hashKey(token)]);
      if (row.rows.length === 0) {
        limiter.recordFailure(ip);
        next(unauthorised());
        return;
      }
      res.locals.actorKeyId = row.rows[0]!.id;
      next();
    } catch (err) {
      next(err);
    }
  };
}
