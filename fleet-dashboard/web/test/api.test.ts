// SPDX-License-Identifier: Apache-2.0
// The API client: bearer auth in a header only, typed errors, no key in URLs. Written before implementation (TDD).
import { describe, expect, it, vi } from 'vitest';
import { ApiError, createClient } from '../src/api';

function fakeFetch(status: number, body: unknown) {
  return vi.fn(async (_url: string, _init?: RequestInit) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } }));
}

describe('createClient', () => {
  it('sends the admin key only in the Authorization header', async () => {
    const f = fakeFetch(200, { active_seats: 0 });
    const client = createClient({ getKey: () => 'afk_secretsecretsecretsecretsecret', fetchImpl: f as unknown as typeof fetch });
    await client.stats();
    const [url, init] = f.mock.calls[0]!;
    expect(url).not.toContain('afk_');
    expect(new Headers(init!.headers).get('Authorization')).toBe('Bearer afk_secretsecretsecretsecretsecret');
  });

  it('sends no Authorization header when there is no key', async () => {
    const f = fakeFetch(401, { error: 'unauthorised', message: 'x' });
    const client = createClient({ getKey: () => null, fetchImpl: f as unknown as typeof fetch });
    await expect(client.stats()).rejects.toBeInstanceOf(ApiError);
    const [, init] = f.mock.calls[0]!;
    expect(new Headers(init!.headers).has('Authorization')).toBe(false);
  });

  it('turns error responses into ApiError with the server code and status', async () => {
    const f = fakeFetch(409, { error: 'seat_limit', message: 'full' });
    const client = createClient({ getKey: () => 'k', fetchImpl: f as unknown as typeof fetch });
    const err = await client.issue({ oem_slug: 'acme', max_seats: 1, validity_days: 1 }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).status).toBe(409);
    expect((err as ApiError).code).toBe('seat_limit');
  });

  it('puts query filters in the query string, encoded, and posts JSON bodies', async () => {
    const f = fakeFetch(200, { devices: [], next_before: null });
    const client = createClient({ getKey: () => 'k', fetchImpl: f as unknown as typeof fetch });
    await client.devices({ oem_slug: 'acme', limit: 25 });
    expect(f.mock.calls[0]![0]).toBe('/api/v1/fleet/devices?oem_slug=acme&limit=25');
    await client.promote('acme', 'stable');
    const [url, init] = f.mock.calls[1]!;
    expect(url).toBe('/api/v1/oem-brands/acme/promote');
    expect(init!.method).toBe('POST');
    expect(JSON.parse(String(init!.body))).toEqual({ to: 'stable' });
  });
});
