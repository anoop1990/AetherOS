// SPDX-License-Identifier: Apache-2.0
// Typed client for the fleet API. The admin key is sent only in the Authorization header.
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

export interface Stats {
  active_seats: number;
  reporting_last_24h: number;
  seats_by_channel: Record<string, number>;
  seats_by_os_version: Record<string, number>;
  licenses: { active: number; expired: number; revoked: number };
  oem_brands: number;
}

export interface Device {
  seat_id: string;
  license_id: string;
  oem_slug: string;
  device_fingerprint_hash: string;
  first_seen: string;
  last_seen: string;
  revoked_at: string | null;
  os_version: string | null;
  apt_channel: string | null;
  license_status: string | null;
  payload: Record<string, unknown> | null;
}

export interface LicenseRow {
  license_id: string;
  oem_slug: string;
  max_seats: number;
  seats_used: number;
  status: 'active' | 'expired' | 'revoked';
  expires_at: string;
}

export interface Brand {
  slug: string;
  tenant_id: string;
  rollout_stage: 'canary' | 'stable' | 'oem';
  apt_channel: string;
}

export interface IssueBody {
  oem_slug: string;
  max_seats: number;
  validity_days: number;
  feature_flags?: string[];
}

export interface IssueReply {
  license_id: string;
  token: string;
  expires_at: string;
}

export interface Client {
  stats(): Promise<Stats>;
  devices(params?: { oem_slug?: string; limit?: number; before?: string }): Promise<{ devices: Device[]; next_before: string | null }>;
  licenses(oem_slug?: string): Promise<{ licenses: LicenseRow[] }>;
  issue(body: IssueBody): Promise<IssueReply>;
  revokeLicense(licenseId: string, reason?: string): Promise<unknown>;
  revokeSeat(seatId: string): Promise<unknown>;
  oems(): Promise<{ brands: Brand[] }>;
  promote(slug: string, to: 'stable' | 'oem'): Promise<{ slug: string; rollout_stage: string; apt_channel: string }>;
}

interface Options {
  getKey: () => string | null;
  fetchImpl?: typeof fetch;
  baseUrl?: string;
}

export function createClient(opts: Options): Client {
  const doFetch = opts.fetchImpl ?? ((...args: Parameters<typeof fetch>) => fetch(...args));
  const base = opts.baseUrl ?? '';

  async function request<T>(method: 'GET' | 'POST', path: string, body?: unknown): Promise<T> {
    const headers = new Headers({ Accept: 'application/json' });
    const key = opts.getKey();
    if (key) headers.set('Authorization', `Bearer ${key}`);
    const init: RequestInit = { method, headers, credentials: 'omit', cache: 'no-store' };
    if (body !== undefined) {
      headers.set('Content-Type', 'application/json');
      init.body = JSON.stringify(body);
    }
    const res = await doFetch(`${base}${path}`, init);
    const text = await res.text();
    let parsed: unknown = {};
    try {
      parsed = text ? JSON.parse(text) : {};
    } catch {
      parsed = {};
    }
    if (!res.ok) {
      const e = parsed as { error?: string; message?: string };
      throw new ApiError(res.status, e.error ?? 'error', e.message ?? `request failed (${res.status})`);
    }
    return parsed as T;
  }

  return {
    stats: () => request('GET', '/api/v1/fleet/stats'),
    devices: (params = {}) => {
      const q = new URLSearchParams();
      if (params.oem_slug) q.set('oem_slug', params.oem_slug);
      if (params.limit !== undefined) q.set('limit', String(params.limit));
      if (params.before) q.set('before', params.before);
      const qs = q.toString();
      return request('GET', `/api/v1/fleet/devices${qs ? `?${qs}` : ''}`);
    },
    licenses: (oem) => request('GET', `/api/v1/licenses${oem ? `?oem_slug=${encodeURIComponent(oem)}` : ''}`),
    issue: (body) => request('POST', '/api/v1/licenses/issue', body),
    revokeLicense: (licenseId, reason) => request('POST', '/api/v1/licenses/revoke', { license_id: licenseId, ...(reason ? { reason } : {}) }),
    revokeSeat: (seatId) => request('POST', `/api/v1/seats/${encodeURIComponent(seatId)}/revoke`),
    oems: () => request('GET', '/api/v1/oem-brands'),
    promote: (slug, to) => request('POST', `/api/v1/oem-brands/${encodeURIComponent(slug)}/promote`, { to }),
  };
}
