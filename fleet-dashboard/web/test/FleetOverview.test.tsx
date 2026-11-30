// SPDX-License-Identifier: Apache-2.0
// Fleet Overview shows aggregates and non-personal device rows only. Written before implementation (TDD).
import { describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import FleetOverview from '../src/pages/FleetOverview';

const stats = {
  active_seats: 3,
  reporting_last_24h: 2,
  seats_by_channel: { stable: 2, canary: 1 },
  seats_by_os_version: { '1.0': 3 },
  licenses: { active: 2, expired: 1, revoked: 0 },
  oem_brands: 1,
};
const device = {
  seat_id: 's1',
  license_id: 'lic-' + '0'.repeat(32),
  oem_slug: 'acme',
  device_fingerprint_hash: 'a'.repeat(64),
  first_seen: '2027-01-01T00:00:00Z',
  last_seen: '2027-01-15T08:00:00Z',
  revoked_at: null,
  os_version: '1.0',
  apt_channel: 'stable',
  license_status: 'licensed',
  payload: { uptime_sec: 100, ram_used_pct: 40 },
};

describe('FleetOverview', () => {
  it('renders the headline numbers and the channel split', async () => {
    const client = { stats: vi.fn(async () => stats), devices: vi.fn(async () => ({ devices: [device], next_before: null })) };
    render(<FleetOverview client={client as never} />);
    await waitFor(() => expect(screen.getByText(/active seats/i)).toBeInTheDocument());
    expect(screen.getByTestId('stat-active-seats')).toHaveTextContent('3');
    expect(screen.getByTestId('stat-reporting')).toHaveTextContent('2');
    expect(screen.getByTestId('channel-stable')).toHaveTextContent('2');
  });

  it('lists devices by hash prefix, OEM, channel and OS, and never shows tokens', async () => {
    const client = { stats: vi.fn(async () => stats), devices: vi.fn(async () => ({ devices: [device], next_before: null })) };
    render(<FleetOverview client={client as never} />);
    const row = await screen.findByRole('row', { name: /acme/i });
    expect(row).toHaveTextContent('aaaaaaaaaaaa');
    expect(row).toHaveTextContent('stable');
    expect(row).toHaveTextContent('1.0');
    expect(document.body.textContent).not.toMatch(/token|hostname|username/i);
  });

  it('shows the loading state and a readable error when the API fails', async () => {
    const client = {
      stats: vi.fn(async () => {
        throw Object.assign(new Error('boom'), { code: 'internal' });
      }),
      devices: vi.fn(async () => ({ devices: [], next_before: null })),
    };
    render(<FleetOverview client={client as never} />);
    expect(await screen.findByRole('alert')).toHaveTextContent(/could not load/i);
  });
});
