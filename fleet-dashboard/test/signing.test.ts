// SPDX-License-Identifier: Apache-2.0
// Ed25519 key handling and licence token format. Written before implementation (TDD).
import { describe, expect, it } from 'vitest';
import { generateKeyPairSync, verify } from 'node:crypto';
import { chmodSync, symlinkSync, writeFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { keyFile, signerFor } from './helpers.js';
import { loadSigningKey, KeyError } from '../src/crypto/signing.js';
import { encodeToken, parseToken, canonicalPayload } from '../src/crypto/licenseToken.js';

describe('signing key handling', () => {
  it('loads an owner-only Ed25519 key', () => {
    const s = signerFor(keyFile(0o600));
    expect(s.publicKeyHex).toMatch(/^[0-9a-f]{64}$/);
  });

  it('refuses a group- or world-readable key file', () => {
    expect(() => loadSigningKey(keyFile(0o640))).toThrow(KeyError);
    expect(() => loadSigningKey(keyFile(0o604))).toThrow(KeyError);
  });

  it('refuses a symlinked key file', () => {
    const real = keyFile(0o600);
    const link = path.join(mkdtempSync(path.join(tmpdir(), 'lnk-')), 'signing.pem');
    symlinkSync(real, link);
    expect(() => loadSigningKey(link)).toThrow(KeyError);
  });

  it('refuses a non-Ed25519 key', () => {
    const { privateKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
    const file = path.join(mkdtempSync(path.join(tmpdir(), 'rsa-')), 'k.pem');
    writeFileSync(file, privateKey.export({ type: 'pkcs8', format: 'pem' }) as string, { mode: 0o600 });
    chmodSync(file, 0o600);
    expect(() => loadSigningKey(file)).toThrow(KeyError);
  });

  it('error messages never contain key material', () => {
    const { privateKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
    const pem = privateKey.export({ type: 'pkcs8', format: 'pem' }) as string;
    const file = path.join(mkdtempSync(path.join(tmpdir(), 'leak-')), 'k.pem');
    writeFileSync(file, pem, { mode: 0o600 });
    try {
      loadSigningKey(file);
    } catch (e) {
      const msg = String((e as Error).message);
      expect(msg).not.toContain('PRIVATE KEY');
      expect(msg).not.toContain(pem.split('\n')[1]!.slice(0, 20));
    }
  });
});

describe('licence token', () => {
  it('uses the AETHER1.<payload>.<signature> format the Rust verifier expects', () => {
    const s = signerFor();
    const payload = canonicalPayload({ license_id: 'lic-' + '0'.repeat(32), tenant_id: 't', oem_slug: 'acme', max_seats: 2, issued_at: 1, expires_at: 2, feature_flags: [] });
    const token = encodeToken(payload, s.sign(payload));
    expect(token.startsWith('AETHER1.')).toBe(true);
    expect(token.split('.')).toHaveLength(3);
    const parsed = parseToken(token);
    expect(parsed.payload.equals(payload)).toBe(true);
  });

  it('the signature covers the exact payload bytes and verifies with the public key', () => {
    const s = signerFor();
    const payload = Buffer.from('{"a":1}');
    const sig = s.sign(payload);
    const pub = s.publicKeyObject;
    expect(verify(null, payload, pub, sig)).toBe(true);
    expect(verify(null, Buffer.from('{"a":2}'), pub, sig)).toBe(false);
  });

  it('parseToken rejects malformed tokens', () => {
    for (const bad of ['', 'AETHER1.x', 'AETHER9.a.b', 'AETHER1.!!!.!!!', `AETHER1.e30.${'A'.repeat(10)}`]) {
      expect(() => parseToken(bad)).toThrow();
    }
  });
});
