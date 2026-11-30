// SPDX-License-Identifier: Apache-2.0
// Issue and download .lic files, revoke licences and seats, with confirmation before destructive actions. Written before implementation (TDD).
import { describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import LicenseManager from '../src/pages/LicenseManager';

function client(overrides: Record<string, unknown> = {}) {
  return {
    oems: vi.fn(async () => ({ brands: [{ slug: 'acme', tenant_id: 't', rollout_stage: 'canary', apt_channel: 'canary' }] })),
    licenses: vi.fn(async () => ({ licenses: [{ license_id: 'lic-' + '1'.repeat(32), oem_slug: 'acme', max_seats: 5, seats_used: 2, status: 'active', expires_at: '2027-02-01T00:00:00Z' }] })),
    issue: vi.fn(async () => ({ license_id: 'lic-' + '2'.repeat(32), token: 'AETHER1.e30.AAAA', expires_at: '2027-02-14T00:00:00Z' })),
    revokeLicense: vi.fn(async () => ({ license_id: 'x', revoked: true })),
    revokeSeat: vi.fn(async () => ({ seat_id: 's', revoked: true })),
    ...overrides,
  };
}

describe('LicenseManager', () => {
  it('issues a licence and offers the .lic file as a download', async () => {
    const user = userEvent.setup();
    const c = client();
    render(<LicenseManager client={c as never} />);
    await screen.findByRole('option', { name: 'acme' });
    await user.selectOptions(screen.getByLabelText(/oem/i), 'acme');
    await user.clear(screen.getByLabelText(/max seats/i));
    await user.type(screen.getByLabelText(/max seats/i), '5');
    await user.clear(screen.getByLabelText(/validity/i));
    await user.type(screen.getByLabelText(/validity/i), '14');
    await user.type(screen.getByLabelText(/feature flags/i), 'ai-assistant, fleet-reporting');
    await user.click(screen.getByRole('button', { name: /issue licence/i }));

    expect(c.issue).toHaveBeenCalledWith({ oem_slug: 'acme', max_seats: 5, validity_days: 14, feature_flags: ['ai-assistant', 'fleet-reporting'] });
    const link = await screen.findByRole('link', { name: /download license\.lic/i });
    expect(link).toHaveAttribute('download', 'license.lic');
    expect(link.getAttribute('href')).toMatch(/^blob:|^data:/);
  });

  it('rejects an invalid seat count before calling the API', async () => {
    const user = userEvent.setup();
    const c = client();
    render(<LicenseManager client={c as never} />);
    await screen.findByRole('option', { name: 'acme' });
    await user.selectOptions(screen.getByLabelText(/oem/i), 'acme');
    await user.clear(screen.getByLabelText(/max seats/i));
    await user.type(screen.getByLabelText(/max seats/i), '0');
    await user.click(screen.getByRole('button', { name: /issue licence/i }));
    expect(c.issue).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent(/seats/i);
  });

  it('asks before revoking a licence and does nothing if the admin declines', async () => {
    const user = userEvent.setup();
    const c = client();
    vi.spyOn(window, 'confirm').mockReturnValue(false);
    render(<LicenseManager client={c as never} />);
    await user.click(await screen.findByRole('button', { name: /revoke lic-1/i }));
    expect(window.confirm).toHaveBeenCalled();
    expect(c.revokeLicense).not.toHaveBeenCalled();
  });

  it('revokes a licence once the admin confirms', async () => {
    const user = userEvent.setup();
    const c = client();
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    render(<LicenseManager client={c as never} />);
    await user.click(await screen.findByRole('button', { name: /revoke lic-1/i }));
    await waitFor(() => expect(c.revokeLicense).toHaveBeenCalledWith('lic-' + '1'.repeat(32)));
  });

  it('shows licence status and seat usage', async () => {
    render(<LicenseManager client={client() as never} />);
    const row = await screen.findByRole('row', { name: /lic-1/ });
    expect(row).toHaveTextContent('2 / 5');
    expect(row).toHaveTextContent(/active/i);
  });
});

describe('seat revocation from the License Manager', () => {
  it('revokes a seat by id only after confirmation', async () => {
    const user = userEvent.setup();
    const c = client();
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    render(<LicenseManager client={c as never} />);
    await user.type(await screen.findByLabelText(/seat id/i), '6f1d6c2e-8f3a-4b57-9c1e-2a7d5e9b0a11');
    await user.click(screen.getByRole('button', { name: /revoke seat/i }));
    await waitFor(() => expect(c.revokeSeat).toHaveBeenCalledWith('6f1d6c2e-8f3a-4b57-9c1e-2a7d5e9b0a11'));
  });
});
