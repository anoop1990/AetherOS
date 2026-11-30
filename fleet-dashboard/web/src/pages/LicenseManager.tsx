// SPDX-License-Identifier: Apache-2.0
// Issue and download .lic files, revoke licences and seats. Destructive actions ask first.
import { useEffect, useState, type FormEvent } from 'react';
import type { Brand, Client, IssueReply, LicenseRow } from '../api';

const FLAG_LIST = /^[a-z][a-z0-9_.-]{0,47}$/;

export default function LicenseManager({ client }: { client: Client }) {
  const [brands, setBrands] = useState<Brand[]>([]);
  const [licences, setLicences] = useState<LicenseRow[]>([]);
  const [oem, setOem] = useState('');
  const [seats, setSeats] = useState('1');
  const [days, setDays] = useState('365');
  const [flags, setFlags] = useState('');
  const [issued, setIssued] = useState<IssueReply | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [seatId, setSeatId] = useState('');
  const [notice, setNotice] = useState<string | null>(null);

  const reload = async () => {
    const [b, l] = await Promise.all([client.oems(), client.licenses()]);
    setBrands(b.brands);
    setLicences(l.licenses);
    setOem((current) => current || b.brands[0]?.slug || '');
  };

  useEffect(() => {
    reload().catch(() => setError('Could not load licences.'));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [client]);

  async function onIssue(e: FormEvent) {
    e.preventDefault();
    setError(null);
    setIssued(null);
    const maxSeats = Number(seats);
    const validity = Number(days);
    if (!Number.isInteger(maxSeats) || maxSeats < 1 || maxSeats > 100_000) {
      setError('Seats must be a whole number from 1 to 100000.');
      return;
    }
    if (!Number.isInteger(validity) || validity < 1 || validity > 3650) {
      setError('Validity must be a whole number of days from 1 to 3650.');
      return;
    }
    const featureFlags = flags.split(',').map((f) => f.trim()).filter(Boolean);
    if (featureFlags.some((f) => !FLAG_LIST.test(f))) {
      setError('Feature flags may only use lowercase letters, digits, dots, underscores and hyphens.');
      return;
    }
    try {
      const reply = await client.issue({ oem_slug: oem, max_seats: maxSeats, validity_days: validity, feature_flags: featureFlags });
      setIssued(reply);
      await reload();
    } catch (err) {
      setError(`The licence could not be issued (${(err as { code?: string }).code ?? 'error'}).`);
    }
  }

  async function onRevoke(id: string) {
    if (!window.confirm(`Revoke ${id}? Its devices lose paid features at their next heartbeat.`)) return;
    await client.revokeLicense(id);
    await reload();
  }

  async function onRevokeSeat(e: FormEvent) {
    e.preventDefault();
    if (!seatId.trim()) return;
    if (!window.confirm(`Revoke seat ${seatId.trim()}? The device will need a new seat to report again.`)) return;
    try {
      await client.revokeSeat(seatId.trim());
      setNotice('Seat revoked.');
      setSeatId('');
    } catch {
      setError('The seat could not be revoked. Check the seat id.');
    }
  }

  return (
    <section aria-labelledby="licence-heading" className="space-y-8">
      <h2 id="licence-heading" className="text-xl font-semibold">Licence manager</h2>

      <form onSubmit={onIssue} className="grid gap-4 md:grid-cols-2" aria-label="Issue a licence">
        <label className="flex flex-col text-sm">
          OEM
          <select value={oem} onChange={(e) => setOem(e.target.value)} className="mt-1 rounded border px-2 py-1">
            {brands.map((b) => (
              <option key={b.slug} value={b.slug}>{b.slug}</option>
            ))}
          </select>
        </label>
        <label className="flex flex-col text-sm">
          Max seats
          <input value={seats} onChange={(e) => setSeats(e.target.value)} inputMode="numeric" className="mt-1 rounded border px-2 py-1" />
        </label>
        <label className="flex flex-col text-sm">
          Validity (days)
          <input value={days} onChange={(e) => setDays(e.target.value)} inputMode="numeric" className="mt-1 rounded border px-2 py-1" />
        </label>
        <label className="flex flex-col text-sm">
          Feature flags (comma separated)
          <input value={flags} onChange={(e) => setFlags(e.target.value)} className="mt-1 rounded border px-2 py-1" />
        </label>
        <div className="md:col-span-2">
          <button type="submit" className="rounded bg-slate-900 px-4 py-2 text-white">Issue licence</button>
        </div>
      </form>

      {error && <p role="alert" className="text-red-700">{error}</p>}
      {issued && (
        <div className="rounded border border-green-700 p-4 text-sm">
          <p>Issued <span className="font-mono">{issued.license_id}</span>, valid until {new Date(issued.expires_at).toLocaleDateString()}.</p>
          <a className="mt-2 inline-block underline" download="license.lic" href={`data:text/plain;charset=utf-8,${encodeURIComponent(issued.token)}`}>
            Download license.lic
          </a>
        </div>
      )}

      <div className="overflow-x-auto">
        <table className="min-w-full text-left text-sm">
          <thead className="border-b text-slate-600">
            <tr>
              <th className="py-2 pr-4">Licence</th>
              <th className="py-2 pr-4">OEM</th>
              <th className="py-2 pr-4">Seats</th>
              <th className="py-2 pr-4">Status</th>
              <th className="py-2 pr-4">Expires</th>
              <th className="py-2 pr-4"><span className="sr-only">Actions</span></th>
            </tr>
          </thead>
          <tbody>
            {licences.map((l) => (
              <tr key={l.license_id} className="border-b">
                <td className="py-2 pr-4 font-mono">{l.license_id}</td>
                <td className="py-2 pr-4">{l.oem_slug}</td>
                <td className="py-2 pr-4">{`${l.seats_used} / ${l.max_seats}`}</td>
                <td className="py-2 pr-4">{l.status}</td>
                <td className="py-2 pr-4">{new Date(l.expires_at).toLocaleDateString()}</td>
                <td className="py-2 pr-4">
                  {l.status !== 'revoked' && (
                    <button type="button" aria-label={`Revoke ${l.license_id}`} onClick={() => onRevoke(l.license_id)} className="text-red-700 underline">
                      Revoke
                    </button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <form onSubmit={onRevokeSeat} className="flex items-end gap-3" aria-label="Revoke a seat">
        <label className="flex flex-col text-sm">
          Seat ID
          <input value={seatId} onChange={(e) => setSeatId(e.target.value)} className="mt-1 w-96 rounded border px-2 py-1 font-mono" />
        </label>
        <button type="submit" className="rounded border border-red-700 px-3 py-2 text-red-700">Revoke seat</button>
      </form>
      {notice && <p role="status" className="text-sm text-slate-700">{notice}</p>}
    </section>
  );
}
