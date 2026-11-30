// SPDX-License-Identifier: Apache-2.0
// The admin key lives in sessionStorage only: it is cleared when the tab closes and never written to localStorage.
export const SESSION_KEY = 'aether.adminKey';

export function getKey(): string | null {
  try {
    return sessionStorage.getItem(SESSION_KEY);
  } catch {
    return null;
  }
}

export function setKey(key: string): void {
  sessionStorage.setItem(SESSION_KEY, key);
}

export function clearKey(): void {
  try {
    sessionStorage.removeItem(SESSION_KEY);
  } catch {
    // storage unavailable: nothing was stored
  }
}
