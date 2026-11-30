// SPDX-License-Identifier: Apache-2.0
// Ed25519 signing key handling. The private key is read from a file that only its owner can read.
// Its contents never appear in logs or error messages.
import { createPrivateKey, createPublicKey, sign as edSign, type KeyObject } from 'node:crypto';
import { lstatSync, readFileSync, statSync } from 'node:fs';

export class KeyError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'KeyError';
  }
}

export interface Signer {
  readonly publicKeyHex: string;
  readonly publicKeyObject: KeyObject;
  sign(data: Buffer): Buffer;
}

export function loadSigningKey(file: string): Signer {
  const link = lstatSync(file, { throwIfNoEntry: false });
  if (!link) throw new KeyError('signing key file does not exist');
  if (link.isSymbolicLink()) throw new KeyError('signing key must not be a symbolic link');
  const meta = statSync(file);
  if (!meta.isFile()) throw new KeyError('signing key must be a regular file');
  if ((meta.mode & 0o077) !== 0) throw new KeyError('signing key must be readable only by its owner (mode 0600 or 0400)');
  const uid = process.getuid?.();
  if (uid !== undefined && meta.uid !== uid && meta.uid !== 0) throw new KeyError('signing key owner is not this service user or root');

  let privateKey: KeyObject;
  try {
    privateKey = createPrivateKey({ key: readFileSync(file, 'utf8'), format: 'pem' });
  } catch {
    throw new KeyError('signing key could not be parsed as PEM');
  }
  if (privateKey.asymmetricKeyType !== 'ed25519') throw new KeyError('signing key must be Ed25519');

  const publicKeyObject = createPublicKey(privateKey);
  const der = publicKeyObject.export({ type: 'spki', format: 'der' });
  const publicKeyHex = Buffer.from(der).subarray(der.length - 32).toString('hex');
  return {
    publicKeyHex,
    publicKeyObject,
    sign: (data: Buffer) => edSign(null, data, privateKey),
  };
}
