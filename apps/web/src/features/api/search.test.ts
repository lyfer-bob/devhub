import { describe, expect, it } from 'vitest';
import type { TreeNode } from '@devhub/shared';
import { highlight, search, searchIndex } from './search';
import { budget } from '../../lib/budget';

const req = (id: string, name: string, url: string, method = 'POST'): TreeNode => ({
  kind: 'request',
  id,
  name,
  method: method as 'POST',
  url,
});

const tree = {
  children: [
    req('a', 'POST getCaseHistory', '{{baseUrl}}/find/caseHistory'),
    req('b', 'POST getCase', '{{baseUrl}}/find/case'),
    {
      kind: 'folder' as const,
      id: 'f',
      name: 'Billing',
      children: [req('f/c', 'POST getShippingNote', '{{baseUrl}}/find/shippingNote')],
    },
    req('d', 'GET loginSaml', '{{baseUrl}}/loginSaml', 'GET'),
  ],
};

describe('collection search', () => {
  const index = searchIndex(tree);

  it('matches name, URL, method and folder, any case, every word', () => {
    expect(search(index, 'CASE').map((e) => e.id)).toEqual(['a', 'b']);
    expect(search(index, 'shippingnote').map((e) => e.id)).toEqual(['f/c']);
    expect(search(index, 'find/case').map((e) => e.id)).toEqual(['a', 'b']);
    expect(search(index, 'get saml').map((e) => e.id)).toEqual(['d']);
    expect(search(index, 'billing').map((e) => e.path)).toEqual([['Billing']]);
    expect(search(index, 'case nothing')).toEqual([]);
    expect(search(index, '   ')).toEqual([]);
  });

  it('ranks names that start with the word first', () => {
    // The exact name first, then names that start with it...
    expect(search(index, 'getcase').map((e) => e.id)).toEqual(['b', 'a']);
    // Several words are also read as one name ("get case" → getCase).
    expect(search(index, 'get case').map((e) => e.id)).toEqual(['b', 'a']);
    // ...a URL-only match ranks after name matches.
    expect(search(index, 'find').map((e) => e.id)).toEqual(['a', 'b', 'f/c']);
  });

  it('highlights every matched word', () => {
    expect(highlight('POST getCase', 'get case')).toEqual([
      { t: 'POST ', hit: false },
      { t: 'getCase', hit: true },
    ]);
    expect(highlight('abc', '')).toEqual([{ t: 'abc', hit: false }]);
  });

  it('stays fast on a big collection (20,000 requests)', () => {
    const big = {
      children: Array.from({ length: 20_000 }, (_, i) =>
        req(String(i), `POST find${i}`, `{{baseUrl}}/find/item${i}?page=${i % 7}`),
      ),
    };
    const t = performance.now();
    const idx = searchIndex(big);
    const build = performance.now() - t;
    // Typing "item 199" one key at a time: every prefix is a full search. One warm-up pass
    // (JIT), then the median of five passes, so one busy moment or GC pause does not decide it.
    const typing = () => {
      const t0 = performance.now();
      for (const q of ['i', 'it', 'ite', 'item', 'item ', 'item 1', 'item 19', 'item 199'])
        search(idx, q);
      return (performance.now() - t0) / 8;
    };
    typing();
    const passes = Array.from({ length: 5 }, typing).sort((a, b) => a - b);
    const perKey = passes[2]!;
    expect(search(idx, 'item199').length).toBe(111); // item199, item1990–1999, item19900–19999
    expect(build).toBeLessThan(budget(150));
    // One keystroke must fit inside a frame (16 ms).
    expect(perKey).toBeLessThan(budget(16));
  });
});
