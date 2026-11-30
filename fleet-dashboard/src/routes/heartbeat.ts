// SPDX-License-Identifier: Apache-2.0
// Heartbeat ingestion. A device proves itself in one of two ways:
//  * activation: a licence token (X-Aether-License) signed by this server, which receives a seat token once;
//  * ongoing: the seat token (Authorization: Bearer), bound to one device hash.
import { createHash, randomBytes, verify } from 'node:crypto';
import { Router } from 'express';
import type { Pool } from 'pg';
import type { Signer } from '../crypto/signing.js';
import { parseToken } from '../crypto/licenseToken.js';
import { ApiError, forbidden, unauthorised } from '../errors.js';
import { withTx } from '../db/tx.js';
import { channelFor, type RolloutStage } from '../channel.js';
import { heartbeatSchema } from '../validation/schemas.js';
import { asyncRoute } from './util.js';

export interface HeartbeatDeps {
  pool: Pool;
  signer: Signer;
  now: () => Date;
}

const sha256 = (s: string) => createHash('sha256').update(s, 'utf8').digest('hex');

function bearer(header: string | undefined): string | undefined {
  return /^Bearer ([0-9a-f]{64})$/.exec(header ?? '')?.[1];
}

interface SeatRow {
  seat_id: string;
  device_fingerprint_hash: string;
  seat_revoked: Date | null;
  license_id: string;
  expires_at: Date;
  license_revoked: Date | null;
  rollout_stage: RolloutStage;
  oem_slug: string;
}

async function insertSnapshot(c: { query: (...a: unknown[]) => Promise<unknown> }, seatId: string, body: Record<string, unknown>): Promise<void> {
  await c.query(
    'INSERT INTO telemetry_snapshots (seat_id, payload, os_version, apt_channel, license_status) VALUES ($1, $2::jsonb, $3, $4, $5)',
    [seatId, JSON.stringify(body), body.os_version, body.apt_channel, body.license_status],
  );
}

export function heartbeatRouter(deps: HeartbeatDeps): Router {
  const { pool, signer, now } = deps;
  const router = Router();

  router.post(
    '/api/v1/fleet/heartbeat',
    asyncRoute(async (req, res) => {
      const body = heartbeatSchema.parse(req.body);
      const seat = bearer(req.get('authorization'));
      const licence = req.get('x-aether-license');

      if (seat) {
        const reply = await ongoing(pool, now, seat, body);
        res.json(reply);
        return;
      }
      if (licence) {
        const reply = await activate(pool, signer, now, licence, body);
        res.json(reply);
        return;
      }
      throw unauthorised();
    }),
  );

  return router;
}

async function ongoing(pool: Pool, now: () => Date, seatToken: string, body: Record<string, unknown> & { device_fingerprint_hash: string; license_id: string | null }) {
  return withTx(pool, async (c) => {
    const r = await c.query<SeatRow>(
      `SELECT s.id AS seat_id, s.device_fingerprint_hash, s.revoked_at AS seat_revoked,
              l.license_id, l.expires_at, l.revoked_at AS license_revoked, o.rollout_stage, l.oem_slug
         FROM seats s
         JOIN licenses l ON l.id = s.license_id
         JOIN oem_brands o ON o.slug = l.oem_slug
        WHERE s.seat_token_hash = $1
        FOR UPDATE OF s`,
      [sha256(seatToken)],
    );
    const seat = r.rows[0];
    if (!seat || seat.seat_revoked) throw unauthorised();
    if (seat.device_fingerprint_hash !== body.device_fingerprint_hash) throw unauthorised();
    if (body.license_id !== null && body.license_id !== seat.license_id) throw unauthorised();
    if (seat.license_revoked) throw forbidden('licence_revoked', 'the licence has been revoked');
    if (seat.expires_at.getTime() <= now().getTime()) throw forbidden('licence_expired', 'the licence has expired');

    await c.query('UPDATE seats SET last_seen = now() WHERE id = $1', [seat.seat_id]);
    await insertSnapshot(c, seat.seat_id, body);
    return { license_status: 'active', desired_apt_channel: channelFor(seat.rollout_stage, seat.oem_slug) };
  });
}

async function activate(pool: Pool, signer: Signer, now: () => Date, licenceToken: string, body: Record<string, unknown> & { device_fingerprint_hash: string; license_id: string | null }) {
  let parsed: { payload: Buffer; signature: Buffer };
  try {
    parsed = parseToken(licenceToken);
  } catch {
    throw forbidden('invalid_licence', 'the licence token is malformed');
  }
  if (!verify(null, parsed.payload, signer.publicKeyObject, parsed.signature)) {
    throw forbidden('invalid_licence', 'the licence token is not signed by this server');
  }
  let claims: { license_id?: unknown; oem_slug?: unknown; max_seats?: unknown };
  try {
    claims = JSON.parse(parsed.payload.toString('utf8')) as typeof claims;
  } catch {
    throw forbidden('invalid_licence', 'the licence token is malformed');
  }
  if (typeof claims.license_id !== 'string' || body.license_id !== claims.license_id) {
    throw forbidden('invalid_licence', 'the licence does not match the heartbeat');
  }

  return withTx(pool, async (c) => {
    // Locking the licence row serialises activations, so concurrent devices cannot exceed max_seats.
    const lic = await c.query<{ id: string; oem_slug: string; max_seats: number; expires_at: Date; revoked_at: Date | null; hardware_hash: string | null; rollout_stage: RolloutStage }>(
      `SELECT l.id, l.oem_slug, l.max_seats, l.expires_at, l.revoked_at, l.hardware_hash, o.rollout_stage
         FROM licenses l JOIN oem_brands o ON o.slug = l.oem_slug
        WHERE l.license_id = $1 FOR UPDATE OF l`,
      [claims.license_id],
    );
    const row = lic.rows[0];
    if (!row) throw forbidden('invalid_licence', 'the licence is not known to this server');
    if (row.revoked_at) throw forbidden('licence_revoked', 'the licence has been revoked');
    if (row.expires_at.getTime() <= now().getTime()) throw forbidden('licence_expired', 'the licence has expired');
    if (claims.oem_slug !== row.oem_slug || claims.max_seats !== row.max_seats) {
      throw forbidden('invalid_licence', 'the licence does not match the server record');
    }
    if (row.hardware_hash && row.hardware_hash !== body.device_fingerprint_hash) {
      throw forbidden('hardware_mismatch', 'the licence is bound to other hardware');
    }

    // An administrator's seat revocation is final: the licence token alone must not reinstate it.
    const prior = await c.query<{ revoked_at: Date | null }>(
      'SELECT revoked_at FROM seats WHERE license_id = $1 AND device_fingerprint_hash = $2 FOR UPDATE',
      [row.id, body.device_fingerprint_hash],
    );
    if (prior.rows[0]?.revoked_at) {
      throw forbidden('seat_revoked', 'this seat was revoked by an administrator');
    }

    const others = await c.query<{ n: number }>(
      'SELECT count(*)::int AS n FROM seats WHERE license_id = $1 AND revoked_at IS NULL AND device_fingerprint_hash <> $2',
      [row.id, body.device_fingerprint_hash],
    );
    if ((others.rows[0]?.n ?? 0) >= row.max_seats) {
      throw new ApiError(409, 'seat_limit', 'the seat limit for this licence is reached');
    }

    const token = randomBytes(32).toString('hex');
    const seat = await c.query<{ id: string }>(
      `INSERT INTO seats (license_id, device_fingerprint_hash, seat_token_hash)
            VALUES ($1, $2, $3)
       ON CONFLICT (license_id, device_fingerprint_hash)
         DO UPDATE SET seat_token_hash = EXCLUDED.seat_token_hash, revoked_at = NULL, last_seen = now()
       RETURNING id`,
      [row.id, body.device_fingerprint_hash, sha256(token)],
    );
    await insertSnapshot(c, seat.rows[0]!.id, body);
    return {
      license_status: 'active',
      desired_apt_channel: channelFor(row.rollout_stage, row.oem_slug),
      seat_token: token,
    };
  });
}
