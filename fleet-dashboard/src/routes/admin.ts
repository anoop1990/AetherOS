// SPDX-License-Identifier: Apache-2.0
// Admin routes. Every statement is parameterised. Audit records carry identifiers, never personal data.
import { randomBytes } from 'node:crypto';
import { Router } from 'express';
import type { Pool, PoolClient } from 'pg';
import type { Signer } from '../crypto/signing.js';
import { canonicalPayload, encodeToken } from '../crypto/licenseToken.js';
import { conflict, notFound } from '../errors.js';
import { requireAdmin, FailureLimiter } from '../auth/admin.js';
import { withTx, audit } from '../db/tx.js';
import { channelFor } from '../channel.js';
import {
  devicesQuerySchema,
  issueSchema,
  licensesQuerySchema,
  oemCreateSchema,
  promoteSchema,
  revokeSchema,
  seatIdSchema,
  slugParamSchema,
  tenantSchema,
} from '../validation/schemas.js';
import { asyncRoute } from './util.js';

export interface AdminDeps {
  pool: Pool;
  signer: Signer;
  now: () => Date;
  limiter: FailureLimiter;
}

export function adminRouter(deps: AdminDeps): Router {
  const { pool, signer, now } = deps;
  const router = Router();
  router.use(requireAdmin(pool, deps.limiter));

  router.post(
    '/tenants',
    asyncRoute(async (req, res) => {
      const body = tenantSchema.parse(req.body);
      const row = await withTx(pool, async (c) => {
        const r = await c.query<{ id: string; name: string }>('INSERT INTO tenants (name) VALUES ($1) RETURNING id, name', [body.name]);
        await audit(c, res.locals.actorKeyId, 'tenant.create', r.rows[0]!.id, {});
        return r.rows[0]!;
      });
      res.status(201).json(row);
    }),
  );

  router.get(
    '/oem-brands',
    asyncRoute(async (_req, res) => {
      const r = await pool.query<{ slug: string; tenant_id: string; rollout_stage: 'canary' | 'stable' | 'oem' }>(
        'SELECT slug, tenant_id, rollout_stage FROM oem_brands ORDER BY slug',
      );
      res.json({ brands: r.rows.map((b) => ({ ...b, apt_channel: channelFor(b.rollout_stage, b.slug) })) });
    }),
  );

  router.post(
    '/oem-brands',
    asyncRoute(async (req, res) => {
      const body = oemCreateSchema.parse(req.body);
      try {
        const brand = await withTx(pool, async (c) => {
          const r = await c.query<{ slug: string; tenant_id: string; rollout_stage: 'canary' }>(
            "INSERT INTO oem_brands (slug, tenant_id) VALUES ($1, $2) RETURNING slug, tenant_id, rollout_stage",
            [body.slug, body.tenant_id],
          );
          await audit(c, res.locals.actorKeyId, 'oem.create', body.slug, {});
          return r.rows[0]!;
        });
        res.status(201).json({ ...brand, apt_channel: channelFor(brand.rollout_stage, brand.slug) });
      } catch (err) {
        const code = (err as { code?: string }).code;
        if (code === '23503') throw notFound('tenant');
        if (code === '23505') throw conflict('exists', 'an OEM brand with this slug already exists');
        throw err;
      }
    }),
  );

  router.post(
    '/oem-brands/:slug/promote',
    asyncRoute(async (req, res) => {
      const slug = slugParamSchema.parse(req.params.slug);
      const { to } = promoteSchema.parse(req.body);
      const from = to === 'stable' ? 'canary' : 'stable';
      const result = await withTx(pool, async (c) => {
        const moved = await c.query<{ rollout_stage: string }>(
          'UPDATE oem_brands SET rollout_stage = $2 WHERE slug = $1 AND rollout_stage = $3 RETURNING rollout_stage',
          [slug, to, from],
        );
        if (moved.rows.length === 0) {
          const current = await c.query<{ rollout_stage: string }>('SELECT rollout_stage FROM oem_brands WHERE slug = $1', [slug]);
          if (current.rows.length === 0) throw notFound('OEM brand');
          throw conflict('invalid_transition', `promotion from ${current.rows[0]!.rollout_stage} to ${to} is not allowed`);
        }
        await audit(c, res.locals.actorKeyId, 'oem.promote', slug, { from, to });
        return moved.rows[0]!.rollout_stage;
      });
      res.json({ slug, rollout_stage: result, apt_channel: channelFor(result as 'canary' | 'stable' | 'oem', slug) });
    }),
  );

  router.post(
    '/licenses/issue',
    asyncRoute(async (req, res) => {
      const body = issueSchema.parse(req.body);
      const issuedAt = Math.floor(now().getTime() / 1000);
      const expiresAt = issuedAt + body.validity_days * 86_400;
      const licenseId = `lic-${randomBytes(16).toString('hex')}`;
      const flags = body.feature_flags ?? [];

      const tenantId = await withTx(pool, async (c) => {
        const brand = await c.query<{ tenant_id: string }>('SELECT tenant_id FROM oem_brands WHERE slug = $1', [body.oem_slug]);
        if (brand.rows.length === 0) throw notFound('OEM brand');
        const tenant = brand.rows[0]!.tenant_id;
        await c.query(
          `INSERT INTO licenses (license_id, tenant_id, oem_slug, max_seats, issued_at, expires_at, hardware_hash, feature_flags)
           VALUES ($1, $2, $3, $4, to_timestamp($5), to_timestamp($6), $7, $8)`,
          [licenseId, tenant, body.oem_slug, body.max_seats, issuedAt, expiresAt, body.hardware_hash ?? null, flags],
        );
        await audit(c, res.locals.actorKeyId, 'license.issue', licenseId, { oem_slug: body.oem_slug, max_seats: body.max_seats, validity_days: body.validity_days });
        return tenant;
      });

      const fields: Record<string, unknown> = {
        license_id: licenseId,
        tenant_id: tenantId,
        oem_slug: body.oem_slug,
        max_seats: body.max_seats,
        issued_at: issuedAt,
        expires_at: expiresAt,
      };
      if (body.hardware_hash) fields.hardware_hash = body.hardware_hash;
      fields.feature_flags = flags;
      const payload = canonicalPayload(fields);
      const token = encodeToken(payload, signer.sign(payload));
      res.status(201).json({ license_id: licenseId, token, expires_at: new Date(expiresAt * 1000).toISOString() });
    }),
  );

  router.post(
    '/licenses/revoke',
    asyncRoute(async (req, res) => {
      const body = revokeSchema.parse(req.body);
      await withTx(pool, async (c) => {
        const r = await c.query<{ id: string }>(
          'UPDATE licenses SET revoked_at = now(), revoke_reason = $2 WHERE license_id = $1 AND revoked_at IS NULL RETURNING id',
          [body.license_id, body.reason ?? null],
        );
        if (r.rows.length === 0) {
          const exists = await c.query('SELECT 1 FROM licenses WHERE license_id = $1', [body.license_id]);
          if (exists.rows.length === 0) throw notFound('licence');
          return;
        }
        await audit(c, res.locals.actorKeyId, 'license.revoke', body.license_id, {});
      });
      res.json({ license_id: body.license_id, revoked: true });
    }),
  );

  router.get(
    '/licenses',
    asyncRoute(async (req, res) => {
      const q = licensesQuerySchema.parse(req.query);
      const r = await pool.query(
        `SELECT l.license_id, l.oem_slug, l.max_seats, l.issued_at, l.expires_at, l.revoked_at,
                (SELECT count(*)::int FROM seats s WHERE s.license_id = l.id AND s.revoked_at IS NULL) AS seats_used,
                CASE WHEN l.revoked_at IS NOT NULL THEN 'revoked'
                     WHEN l.expires_at <= now() THEN 'expired'
                     ELSE 'active' END AS status
           FROM licenses l
          WHERE ($1::text IS NULL OR l.oem_slug = $1)
          ORDER BY l.issued_at DESC
          LIMIT 200`,
        [q.oem_slug ?? null],
      );
      res.json({ licenses: r.rows });
    }),
  );

  router.post(
    '/seats/:id/revoke',
    asyncRoute(async (req, res) => {
      const id = seatIdSchema.parse(req.params.id);
      await withTx(pool, async (c: PoolClient) => {
        const r = await c.query<{ id: string }>('UPDATE seats SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL RETURNING id', [id]);
        if (r.rows.length === 0) {
          const exists = await c.query('SELECT 1 FROM seats WHERE id = $1', [id]);
          if (exists.rows.length === 0) throw notFound('seat');
          return;
        }
        await audit(c, res.locals.actorKeyId, 'seat.revoke', id, {});
      });
      res.json({ seat_id: id, revoked: true });
    }),
  );

  router.get(
    '/fleet/devices',
    asyncRoute(async (req, res) => {
      const q = devicesQuerySchema.parse(req.query);
      const r = await pool.query(
        `SELECT s.id AS seat_id, l.license_id, l.oem_slug, s.device_fingerprint_hash,
                s.first_seen, s.last_seen, s.revoked_at,
                snap.os_version, snap.apt_channel, snap.license_status, snap.payload
           FROM seats s
           JOIN licenses l ON l.id = s.license_id
           LEFT JOIN LATERAL (
             SELECT t.os_version, t.apt_channel, t.license_status, t.payload
               FROM telemetry_snapshots t
              WHERE t.seat_id = s.id
              ORDER BY t.received_at DESC, t.id DESC
              LIMIT 1) snap ON true
          WHERE ($1::text IS NULL OR l.oem_slug = $1)
            AND ($2::text IS NULL OR snap.apt_channel = $2)
            AND ($3::timestamptz IS NULL OR s.last_seen < $3::timestamptz)
          ORDER BY s.last_seen DESC, s.id DESC
          LIMIT $4`,
        [q.oem_slug ?? null, q.apt_channel ?? null, q.before ?? null, q.limit],
      );
      const last = r.rows[r.rows.length - 1] as { last_seen: Date } | undefined;
      res.json({ devices: r.rows, next_before: r.rows.length === q.limit && last ? last.last_seen.toISOString() : null });
    }),
  );

  router.get(
    '/fleet/stats',
    asyncRoute(async (_req, res) => {
      const [seats, byChannel, byOs, licences, oems] = await Promise.all([
        pool.query<{ active: number; reporting: number }>(
          `SELECT count(*) FILTER (WHERE s.revoked_at IS NULL AND l.revoked_at IS NULL)::int AS active,
                  count(*) FILTER (WHERE s.revoked_at IS NULL AND s.last_seen > now() - interval '24 hours')::int AS reporting
             FROM seats s JOIN licenses l ON l.id = s.license_id`,
        ),
        pool.query<{ k: string; n: number }>(
          `SELECT snap.apt_channel AS k, count(*)::int AS n
             FROM seats s JOIN licenses l ON l.id = s.license_id
             JOIN LATERAL (SELECT t.apt_channel FROM telemetry_snapshots t WHERE t.seat_id = s.id ORDER BY t.received_at DESC, t.id DESC LIMIT 1) snap ON true
            WHERE s.revoked_at IS NULL AND l.revoked_at IS NULL
            GROUP BY snap.apt_channel`,
        ),
        pool.query<{ k: string; n: number }>(
          `SELECT snap.os_version AS k, count(*)::int AS n
             FROM seats s JOIN licenses l ON l.id = s.license_id
             JOIN LATERAL (SELECT t.os_version FROM telemetry_snapshots t WHERE t.seat_id = s.id ORDER BY t.received_at DESC, t.id DESC LIMIT 1) snap ON true
            WHERE s.revoked_at IS NULL AND l.revoked_at IS NULL
            GROUP BY snap.os_version`,
        ),
        pool.query<{ active: number; expired: number; revoked: number }>(
          `SELECT count(*) FILTER (WHERE revoked_at IS NULL AND expires_at > now())::int AS active,
                  count(*) FILTER (WHERE revoked_at IS NULL AND expires_at <= now())::int AS expired,
                  count(*) FILTER (WHERE revoked_at IS NOT NULL)::int AS revoked
             FROM licenses`,
        ),
        pool.query<{ n: number }>('SELECT count(*)::int AS n FROM oem_brands'),
      ]);
      const toMap = (rows: { k: string; n: number }[]) => Object.fromEntries(rows.map((r) => [r.k, r.n]));
      res.json({
        active_seats: seats.rows[0]!.active,
        reporting_last_24h: seats.rows[0]!.reporting,
        seats_by_channel: toMap(byChannel.rows),
        seats_by_os_version: toMap(byOs.rows),
        licenses: licences.rows[0],
        oem_brands: oems.rows[0]!.n,
      });
    }),
  );

  return router;
}

