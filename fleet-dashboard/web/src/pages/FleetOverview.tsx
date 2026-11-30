// SPDX-License-Identifier: Apache-2.0
// Headline numbers and a list of devices. Only non-personal fields are shown.
import { useEffect, useState } from 'react';
import type { Client, Device, Stats } from '../api';

export default function FleetOverview({ client }: { client: Client }) {
  const [stats, setStats] = useState<Stats | null>(null);
  const [devices, setDevices] = useState<Device[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    Promise.all([client.stats(), client.devices({ limit: 50 })])
      .then(([s, d]) => {
        if (!live) return;
        setStats(s);
        setDevices(d.devices);
      })
      .catch(() => live && setError('Could not load fleet data. Check the admin key and try again.'));
    return () => {
      live = false;
    };
  }, [client]);

  if (error) return <p role="alert" className="text-red-700">{error}</p>;
  if (!stats) return <p className="text-slate-600">Loading fleet data…</p>;

  return (
    <section aria-labelledby="overview-heading" className="space-y-6">
      <h2 id="overview-heading" className="text-xl font-semibold">Fleet overview</h2>
      <dl className="grid grid-cols-2 gap-4 md:grid-cols-4">
        <Stat label="Active seats" value={stats.active_seats} testid="stat-active-seats" />
        <Stat label="Reporting (24 h)" value={stats.reporting_last_24h} testid="stat-reporting" />
        <Stat label="Active licences" value={stats.licenses.active} testid="stat-licences" />
        <Stat label="OEM brands" value={stats.oem_brands} testid="stat-oems" />
      </dl>
      <div>
        <h3 className="mb-2 font-medium">Seats by channel</h3>
        <ul className="flex flex-wrap gap-2 text-sm">
          {Object.entries(stats.seats_by_channel).map(([channel, n]) => (
            <li key={channel} data-testid={`channel-${channel}`} className="rounded bg-slate-100 px-2 py-1">
              {channel}: {n}
            </li>
          ))}
        </ul>
      </div>
      <div className="overflow-x-auto">
        <table className="min-w-full text-left text-sm">
          <thead className="border-b text-slate-600">
            <tr>
              <th className="py-2 pr-4">Device</th>
              <th className="py-2 pr-4">OEM</th>
              <th className="py-2 pr-4">Channel</th>
              <th className="py-2 pr-4">OS</th>
              <th className="py-2 pr-4">Licence</th>
              <th className="py-2 pr-4">Last seen</th>
            </tr>
          </thead>
          <tbody>
            {devices.map((d) => (
              <tr key={d.seat_id} className="border-b">
                <td className="py-2 pr-4 font-mono">{d.device_fingerprint_hash.slice(0, 12)}</td>
                <td className="py-2 pr-4">{d.oem_slug}</td>
                <td className="py-2 pr-4">{d.apt_channel ?? '—'}</td>
                <td className="py-2 pr-4">{d.os_version ?? '—'}</td>
                <td className="py-2 pr-4">{d.license_status ?? '—'}</td>
                <td className="py-2 pr-4">{new Date(d.last_seen).toLocaleString()}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {devices.length === 0 && <p className="mt-4 text-slate-600">No devices have reported yet.</p>}
      </div>
    </section>
  );
}

function Stat({ label, value, testid }: { label: string; value: number; testid: string }) {
  return (
    <div className="rounded border p-4">
      <dt className="text-sm text-slate-600">{label}</dt>
      <dd data-testid={testid} className="text-2xl font-semibold">{value}</dd>
    </div>
  );
}
