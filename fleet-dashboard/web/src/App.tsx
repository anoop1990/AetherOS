// SPDX-License-Identifier: Apache-2.0
// Shell with a sign-in gate. No fleet data loads until an admin key is present.
import { useMemo, useState, type FormEvent } from 'react';
import { createClient, type Client } from './api';
import { clearKey, getKey, setKey } from './session';
import FleetOverview from './pages/FleetOverview';
import LicenseManager from './pages/LicenseManager';
import ChannelRollout from './pages/ChannelRollout';

type Tab = 'overview' | 'licences' | 'rollout';
const KEY_SHAPE = /^afk_[A-Za-z0-9_-]{32,128}$/;

export default function App({ client: injected }: { client?: Client }) {
  const [key, setLocalKey] = useState<string | null>(() => getKey());
  const [draft, setDraft] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>('overview');
  const client = useMemo(() => injected ?? createClient({ getKey }), [injected]);

  function signIn(e: FormEvent) {
    e.preventDefault();
    if (!KEY_SHAPE.test(draft.trim())) {
      setError('That does not look like an admin key.');
      return;
    }
    setKey(draft.trim());
    setLocalKey(draft.trim());
    setDraft('');
    setError(null);
  }

  function signOut() {
    clearKey();
    setLocalKey(null);
    setTab('overview');
  }

  if (!key) {
    return (
      <main className="mx-auto max-w-md p-8">
        <h1 className="mb-4 text-2xl font-semibold">AetherOS fleet</h1>
        <form onSubmit={signIn} className="space-y-3">
          <label className="flex flex-col text-sm">
            Admin key
            <input
              type="password"
              autoComplete="off"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              className="mt-1 rounded border px-2 py-1 font-mono"
            />
          </label>
          {error && <p role="alert" className="text-sm text-red-700">{error}</p>}
          <button type="submit" className="rounded bg-slate-900 px-4 py-2 text-white">Sign in</button>
        </form>
        <p className="mt-4 text-xs text-slate-600">The key is kept for this browser tab only and is cleared when the tab closes.</p>
      </main>
    );
  }

  return (
    <div className="min-h-screen">
      <header className="flex items-center justify-between border-b px-6 py-3">
        <nav aria-label="Main" className="flex gap-4 text-sm">
          <button type="button" aria-current={tab === 'overview'} onClick={() => setTab('overview')} className="underline-offset-4 hover:underline">
            Fleet overview
          </button>
          <button type="button" aria-current={tab === 'licences'} onClick={() => setTab('licences')} className="underline-offset-4 hover:underline">
            Licences
          </button>
          <button type="button" aria-current={tab === 'rollout'} onClick={() => setTab('rollout')} className="underline-offset-4 hover:underline">
            Channel rollout
          </button>
        </nav>
        <button type="button" onClick={signOut} className="text-sm underline">Sign out</button>
      </header>
      <main className="p-6">
        {tab === 'overview' && <FleetOverview client={client} />}
        {tab === 'licences' && <LicenseManager client={client} />}
        {tab === 'rollout' && <ChannelRollout client={client} />}
      </main>
    </div>
  );
}
