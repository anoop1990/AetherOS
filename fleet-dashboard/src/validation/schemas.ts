// SPDX-License-Identifier: Apache-2.0
// Strict request schemas. Unknown fields are refused. Error messages name fields, never values.
import { z } from 'zod';

export const SLUG = z.string().min(2).max(32).regex(/^[a-z][a-z0-9]*(-[a-z0-9]+)*$/);
const HASH64 = z.string().regex(/^[0-9a-f]{64}$/);
const LICENSE_ID = z.string().regex(/^lic-[0-9a-f]{32}$/);
const FLAG = z.string().regex(/^[a-z][a-z0-9_.-]{0,47}$/);
const CHANNEL = z.string().refine(
  (c) => c === 'canary' || c === 'stable' || c === 'unset' || (c.startsWith('oem-') && SLUG.safeParse(c.slice(4)).success),
  'invalid channel',
);
const IDENT_32 = z.string().regex(/^[0-9A-Za-z][0-9A-Za-z._-]{0,31}$/);

export const tenantSchema = z.strictObject({ name: z.string().min(1).max(128) });

export const oemCreateSchema = z.strictObject({ slug: SLUG, tenant_id: z.uuid() });

export const promoteSchema = z.strictObject({ to: z.enum(['stable', 'oem']) });

export const issueSchema = z.strictObject({
  oem_slug: SLUG,
  max_seats: z.number().int().min(1).max(100_000),
  validity_days: z.number().int().min(1).max(3650),
  feature_flags: z.array(FLAG).max(64).optional(),
  hardware_hash: HASH64.optional(),
});

export const revokeSchema = z.strictObject({ license_id: LICENSE_ID, reason: z.string().max(200).optional() });

export const seatIdSchema = z.uuid();
export const slugParamSchema = SLUG;

/** The heartbeat payload: exactly the eleven allowlisted fields, nothing else. */
export const heartbeatSchema = z.strictObject({
  device_fingerprint_hash: HASH64,
  license_id: LICENSE_ID.nullable(),
  os_version: IDENT_32,
  oem_slug: SLUG.nullable(),
  apt_channel: CHANNEL,
  uptime_sec: z.number().int().min(0).max(315_360_000),
  cpu_load_avg: z.number().min(0).max(1024),
  ram_used_pct: z.number().int().min(0).max(100),
  disk_used_pct: z.number().int().min(0).max(100),
  license_status: z.enum(['licensed', 'grace', 'degraded', 'unlicensed']),
  last_apt_update: z.number().int().min(0).max(4_102_444_800).nullable(),
});

export const devicesQuerySchema = z.strictObject({
  oem_slug: SLUG.optional(),
  apt_channel: CHANNEL.optional(),
  limit: z.coerce.number().int().min(1).max(200).default(50),
  before: z.iso.datetime().optional(),
});

export const licensesQuerySchema = z.strictObject({ oem_slug: SLUG.optional() });
