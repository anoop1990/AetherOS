// SPDX-License-Identifier: Apache-2.0
// Licence token format, shared with aether-licensed: AETHER1.<base64url(payload)>.<base64url(signature)>.
// The signature covers the exact payload bytes.

export const PREFIX = 'AETHER1';
const SIGNATURE_BYTES = 64;
const MAX_TOKEN_CHARS = 16 * 1024;
const B64URL = /^[A-Za-z0-9_-]*$/;

export function canonicalPayload(fields: Record<string, unknown>): Buffer {
  return Buffer.from(JSON.stringify(fields), 'utf8');
}

export function encodeToken(payload: Buffer, signature: Buffer): string {
  return `${PREFIX}.${payload.toString('base64url')}.${signature.toString('base64url')}`;
}

export function parseToken(token: string): { payload: Buffer; signature: Buffer } {
  if (token.length === 0 || token.length > MAX_TOKEN_CHARS) throw new Error('malformed licence token');
  const parts = token.split('.');
  if (parts.length !== 3 || parts[0] !== PREFIX) throw new Error('malformed licence token');
  const [, body, sig] = parts as [string, string, string];
  if (!B64URL.test(body) || !B64URL.test(sig)) throw new Error('malformed licence token');
  const signature = Buffer.from(sig, 'base64url');
  if (signature.length !== SIGNATURE_BYTES) throw new Error('malformed licence token');
  return { payload: Buffer.from(body, 'base64url'), signature };
}
