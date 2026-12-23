import type { CollectionTree, TreeNode } from '@devhub/shared';

/** One searchable request of a collection. */
export interface Entry {
  id: string;
  name: string;
  method: string;
  url: string;
  /** Folder names from the collection root, for display. */
  path: string[];
  /** Lower-cased "method name url path", built once per tree. */
  hay: string;
  /** Lower-cased name, and the same without a leading method ("POST getCase" → "getcase"). */
  lname: string;
  bare: string;
}

/** Flat list of a tree's requests (build once per tree with useMemo). */
export function searchIndex(tree: Pick<CollectionTree, 'children'>): Entry[] {
  const out: Entry[] = [];
  const walk = (nodes: TreeNode[], path: string[]) => {
    for (const n of nodes) {
      if (n.kind === 'folder') walk(n.children, [...path, n.name]);
      else {
        const url = n.url ?? '';
        const lname = n.name.toLowerCase();
        out.push({
          id: n.id,
          name: n.name,
          method: n.method,
          url,
          path,
          hay: `${n.method} ${n.name} ${url} ${path.join(' ')}`.toLowerCase(),
          lname,
          // Names imported from OpenAPI start with the method ("POST getCase"): rank on the rest too.
          bare: lname.replace(/^[a-z]+ /, ''),
        });
      }
    }
  };
  walk(tree.children, []);
  return out;
}

/** Words of a query, lower-cased ("get case" → ["get", "case"]). */
export const words = (q: string) => q.toLowerCase().trim().split(/\s+/).filter(Boolean);

/**
 * Requests whose method, name, URL or folder contain every word (like SQL `LIKE %word%`),
 * best first: the exact name, a name that starts with the first word, then a name that contains it, then the
 * rest in tree order.
 */
export function search(index: Entry[], q: string): Entry[] {
  const ws = words(q);
  if (!ws.length) return [];
  const first = ws[0]!;
  // "get invoice" means "getInvoice" too: compare names with the words joined.
  const joined = ws.join('');
  // One list per rank, best first. Entries are visited in tree order, so each list already is.
  const ranked: [Entry[], Entry[], Entry[], Entry[]] = [[], [], [], []];
  for (const e of index) {
    let all = true;
    for (const w of ws) {
      if (!e.hay.includes(w)) {
        all = false;
        break;
      }
    }
    if (!all) continue;
    const { lname: name, bare } = e;
    const rank =
      bare === first || name === first || bare === joined
        ? 0
        : bare.startsWith(first) || name.startsWith(first)
          ? 1
          : name.includes(first)
            ? 2
            : 3;
    ranked[rank].push(e);
  }
  return ranked.flat();
}

/** Split `text` into plain and matched parts for highlighting (case-insensitive). */
export function highlight(text: string, q: string): { t: string; hit: boolean }[] {
  const ws = words(q);
  if (!ws.length || !text) return [{ t: text, hit: false }];
  const lower = text.toLowerCase();
  const mark = new Array<boolean>(text.length).fill(false);
  for (const w of ws) {
    for (let at = lower.indexOf(w); at !== -1; at = lower.indexOf(w, at + w.length)) {
      for (let k = at; k < at + w.length; k++) mark[k] = true;
    }
  }
  const out: { t: string; hit: boolean }[] = [];
  for (let k = 0; k < text.length; k++) {
    const last = out[out.length - 1];
    if (last && last.hit === mark[k]) last.t += text[k];
    else out.push({ t: text[k]!, hit: mark[k]! });
  }
  return out;
}
