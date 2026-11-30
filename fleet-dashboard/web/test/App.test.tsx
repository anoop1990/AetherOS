// SPDX-License-Identifier: Apache-2.0
// The sign-in gate keeps the admin key in session storage only. Written before implementation (TDD).
import { describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import App from '../src/App';
import { SESSION_KEY } from '../src/session';

function quietClient() {
  return {
    stats: vi.fn(async () => ({ active_seats: 0, reporting_last_24h: 0, seats_by_channel: {}, seats_by_os_version: {}, licenses: { active: 0, expired: 0, revoked: 0 }, oem_brands: 0 })),
    devices: vi.fn(async () => ({ devices: [], next_before: null })),
    licenses: vi.fn(async () => ({ licenses: [] })),
    oems: vi.fn(async () => ({ brands: [] })),
    issue: vi.fn(),
    revokeLicense: vi.fn(),
    revokeSeat: vi.fn(),
    promote: vi.fn(),
  };
}

describe('sign-in gate', () => {
  it('asks for an admin key before showing any fleet data', () => {
    render(<App client={quietClient() as never} />);
    expect(screen.getByLabelText(/admin key/i)).toBeInTheDocument();
    expect(screen.queryByText(/active seats/i)).toBeNull();
  });

  it('keeps the key in sessionStorage, never in localStorage, and clears it on sign-out', async () => {
    const user = userEvent.setup();
    render(<App client={quietClient() as never} />);
    await user.type(screen.getByLabelText(/admin key/i), 'afk_abcdefghijklmnopqrstuvwxyz012345');
    await user.click(screen.getByRole('button', { name: /sign in/i }));
    expect(sessionStorage.getItem(SESSION_KEY)).toBe('afk_abcdefghijklmnopqrstuvwxyz012345');
    expect(localStorage.length).toBe(0);
    await waitFor(() => expect(screen.getByText(/active seats/i)).toBeInTheDocument());
    await user.click(screen.getByRole('button', { name: /sign out/i }));
    expect(sessionStorage.getItem(SESSION_KEY)).toBeNull();
  });

  it('rejects a key with the wrong shape without storing it', async () => {
    const user = userEvent.setup();
    render(<App client={quietClient() as never} />);
    await user.type(screen.getByLabelText(/admin key/i), 'not-a-key');
    await user.click(screen.getByRole('button', { name: /sign in/i }));
    expect(sessionStorage.getItem(SESSION_KEY)).toBeNull();
    expect(screen.getByRole('alert')).toHaveTextContent(/admin key/i);
  });
});
