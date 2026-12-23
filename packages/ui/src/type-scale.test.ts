/// <reference types="node" />
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { expect, it } from 'vitest';

// Text sizes come from the scale in tokens.css, so the pages stay in balance with each other.
it('no text size outside the scale', () => {
  const root = fileURLToPath(new URL('../../..', import.meta.url));
  const own: string[] = [];
  for (const dir of ['packages/ui/src', 'apps/web/src'])
    for (const f of readdirSync(join(root, dir), { recursive: true, encoding: 'utf8' })) {
      if (!/\.(css|tsx)$/.test(f)) continue;
      const text = readFileSync(join(root, dir, f), 'utf8');
      for (const m of text.matchAll(
        /font-size: *[\d.]+(px|rem)|fontSize: *['"]?\d|font: (?:(?!\/)[^;])*\dpx/g,
      ))
        own.push(`${f}: ${m[0]}`);
    }
  expect(own).toEqual([]);
});
