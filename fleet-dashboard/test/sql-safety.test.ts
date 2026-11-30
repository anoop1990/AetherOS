// SPDX-License-Identifier: Apache-2.0
// Static guard: SQL text must be a constant, and user values must travel as parameters. Written before implementation (TDD).
import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) return sources(full);
    return full.endsWith('.ts') ? [full] : [];
  });
}

describe('parameterised SQL', () => {
  const root = path.resolve(import.meta.dirname, '..', 'src');
  const files = sources(root);

  it('never interpolates a value into a SQL template literal', () => {
    for (const file of files) {
      const text = readFileSync(file, 'utf8');
      const templates = [...text.matchAll(/`([^`]*)`/g)].map((m) => m[1]!);
      for (const t of templates) {
        if (/\b(SELECT|INSERT|UPDATE|DELETE|WITH)\b/.test(t)) {
          expect(t.includes('${'), `${file} builds SQL with interpolation: ${t.slice(0, 80)}`).toBe(false);
        }
      }
    }
  });

  it('never concatenates strings into a query call', () => {
    for (const file of files) {
      const text = readFileSync(file, 'utf8');
      expect(/query\([^)]*\+\s*\w/.test(text), `${file} concatenates into a query`).toBe(false);
    }
  });
});
