// SPDX-License-Identifier: Apache-2.0
// APT channel rollout: only the next legal promotion is offered, and each one needs confirmation. Written before implementation (TDD).
import { describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import ChannelRollout from '../src/pages/ChannelRollout';

const brand = (slug: string, stage: string, channel: string) => ({ slug, tenant_id: 't', rollout_stage: stage, apt_channel: channel });

describe('ChannelRollout', () => {
  it('offers only the next stage for each OEM', async () => {
    const c = { oems: vi.fn(async () => ({ brands: [brand('acme', 'canary', 'canary'), brand('globex', 'stable', 'stable'), brand('initech', 'oem', 'oem-initech')] })), promote: vi.fn() };
    render(<ChannelRollout client={c as never} />);
    const acme = await screen.findByRole('row', { name: /acme/i });
    expect(acme).toHaveTextContent(/promote to stable/i);
    expect(acme).not.toHaveTextContent(/promote to oem/i);
    const globex = screen.getByRole('row', { name: /globex/i });
    expect(globex).toHaveTextContent(/promote to oem/i);
    expect(screen.getByRole('row', { name: /initech/i })).not.toHaveTextContent(/promote/i);
  });

  it('promotes only after confirmation, and shows the new channel', async () => {
    const user = userEvent.setup();
    // The mock behaves like the server: a successful promotion changes the stored stage.
    let stage = 'canary';
    const c = {
      oems: vi.fn(async () => ({ brands: [brand('acme', stage, stage)] })),
      promote: vi.fn(async () => {
        stage = 'stable';
        return { slug: 'acme', rollout_stage: 'stable', apt_channel: 'stable' };
      }),
    };
    vi.spyOn(window, 'confirm').mockReturnValue(false);
    render(<ChannelRollout client={c as never} />);
    await user.click(await screen.findByRole('button', { name: /promote acme to stable/i }));
    expect(c.promote).not.toHaveBeenCalled();

    vi.mocked(window.confirm).mockReturnValue(true);
    await user.click(screen.getByRole('button', { name: /promote acme to stable/i }));
    await waitFor(() => expect(c.promote).toHaveBeenCalledWith('acme', 'stable'));
    expect(await screen.findByRole('row', { name: /acme/i })).toHaveTextContent('stable');
  });

  it('explains the canary, stable and OEM order', async () => {
    render(<ChannelRollout client={{ oems: async () => ({ brands: [] }), promote: vi.fn() } as never} />);
    expect(await screen.findByText(/canary.*stable.*oem/i)).toBeInTheDocument();
  });
});
