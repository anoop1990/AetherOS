// SPDX-License-Identifier: Apache-2.0
import { existsSync } from 'node:fs';
import path from 'node:path';
import express, { type NextFunction, type Request, type Response } from 'express';
import helmet from 'helmet';
import { ZodError } from 'zod';
import type { Pool } from 'pg';
import type { Signer } from './crypto/signing.js';
import { ApiError } from './errors.js';
import { FailureLimiter } from './auth/admin.js';
import { adminRouter } from './routes/admin.js';
import { heartbeatRouter } from './routes/heartbeat.js';

export interface AppDeps {
  pool: Pool;
  signer: Signer;
  now?: () => Date;
  webDir?: string;
}

export function createApp(deps: AppDeps): express.Express {
  const now = deps.now ?? (() => new Date());
  const limiter = new FailureLimiter(30, 10 * 60_000);
  const app = express();
  app.disable('x-powered-by');

  app.use(helmet({ contentSecurityPolicy: { directives: { defaultSrc: ["'self'"], scriptSrc: ["'self'"], styleSrc: ["'self'"], imgSrc: ["'self'", 'data:'], connectSrc: ["'self'"], frameAncestors: ["'none'"] } } }));
  app.use((_req: Request, res: Response, next: NextFunction) => {
    res.setHeader('Cache-Control', 'no-store');
    next();
  });
  app.use(express.json({ limit: '16kb', strict: true }));

  app.get('/healthz', (_req, res) => {
    res.json({ ok: true });
  });
  app.get('/api/v1/public-key', (_req, res) => {
    res.json({ algorithm: 'Ed25519', public_key_hex: deps.signer.publicKeyHex });
  });

  // The heartbeat authenticates devices itself, so it is mounted before the admin-only routes.
  app.use(heartbeatRouter({ pool: deps.pool, signer: deps.signer, now }));
  app.use('/api/v1', adminRouter({ pool: deps.pool, signer: deps.signer, now, limiter }));

  if (deps.webDir && existsSync(path.join(deps.webDir, 'index.html'))) {
    app.use(express.static(deps.webDir, { index: 'index.html', dotfiles: 'deny' }));
  }

  app.use((_req, res) => {
    res.status(404).json({ error: 'not_found', message: 'no such route' });
  });

  app.use((err: unknown, _req: Request, res: Response, _next: NextFunction) => {
    if (err instanceof ApiError) {
      res.status(err.status).json({ error: err.code, message: err.message });
      return;
    }
    if (err instanceof ZodError) {
      const fields = [...new Set(err.issues.map((i) => i.path.join('.') || '(body)'))];
      res.status(400).json({ error: 'invalid_request', message: `invalid fields: ${fields.join(', ')}` });
      return;
    }
    const type = (err as { type?: string }).type;
    if (type === 'entity.too.large') {
      res.status(413).json({ error: 'too_large', message: 'request body is too large' });
      return;
    }
    if (type === 'entity.parse.failed') {
      res.status(400).json({ error: 'invalid_json', message: 'request body is not valid JSON' });
      return;
    }
    // Log the error class only. Messages and request bodies may contain data that must not be logged.
    console.error(`request failed: ${(err as Error)?.name ?? 'Error'}`);
    res.status(500).json({ error: 'internal', message: 'internal error' });
  });

  return app;
}
