// SPDX-License-Identifier: Apache-2.0
// Phased rollout. A brand moves one step at a time: canary, then stable, then oem. Each step is confirmed.
import { useEffect, useState } from 'react';
import type { Brand, Client } from '../api';
import { nextStage, stageLabel } from '../channel-labels';

export default function ChannelRollout({ client }: { client: Client }) {
  const [brands, setBrands] = useState<Brand[]>([]);
  const [error, setError] = useState<string | null>(null);

  const reload = () =>
    client
      .oems()
      .then((r) => setBrands(r.brands))
      .catch(() => setError('Could not load OEM brands.'));

  useEffect(() => {
    void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [client]);

  async function promote(brand: Brand, to: 'stable' | 'oem') {
    const label = to === 'oem' ? 'OEM' : to;
    if (!window.confirm(`Move ${brand.slug} from ${brand.rollout_stage} to ${label}? Devices will change channel on their next heartbeat.`)) return;
    try {
      await client.promote(brand.slug, to);
      await reload();
    } catch (err) {
      setError(`Promotion failed (${(err as { code?: string }).code ?? 'error'}).`);
    }
  }

  return (
    <section aria-labelledby="rollout-heading" className="space-y-6">
      <h2 id="rollout-heading" className="text-xl font-semibold">APT channel rollout</h2>
      <p className="text-sm text-slate-700">Rollout order: canary, then stable, then oem. Each brand moves one step at a time.</p>
      {error && <p role="alert" className="text-red-700">{error}</p>}
      <table className="min-w-full text-left text-sm">
        <thead className="border-b text-slate-600">
          <tr>
            <th className="py-2 pr-4">Brand</th>
            <th className="py-2 pr-4">Stage</th>
            <th className="py-2 pr-4">Channel</th>
            <th className="py-2 pr-4"><span className="sr-only">Actions</span></th>
          </tr>
        </thead>
        <tbody>
          {brands.map((b) => {
            const next = nextStage(b.rollout_stage);
            return (
              <tr key={b.slug} className="border-b">
                <td className="py-2 pr-4">{b.slug}</td>
                <td className="py-2 pr-4">{stageLabel(b.rollout_stage)}</td>
                <td className="py-2 pr-4 font-mono">{b.apt_channel}</td>
                <td className="py-2 pr-4">
                  {next && (
                    <button
                      type="button"
                      aria-label={`Promote ${b.slug} to ${stageLabel(next)}`}
                      onClick={() => promote(b, next)}
                      className="rounded bg-slate-900 px-3 py-1 text-white"
                    >
                      Promote to {stageLabel(next)}
                    </button>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}
