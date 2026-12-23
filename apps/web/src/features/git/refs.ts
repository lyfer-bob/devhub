import { getLang, relativeTime, type GitRef, type RefsResponse } from '@devhub/shared';

export function refsBySha(data: RefsResponse | undefined): Map<string, GitRef[]> {
  const m = new Map<string, GitRef[]>();
  if (!data) return m;
  for (const r of data.refs) {
    const list = m.get(r.sha) ?? [];
    list.push(r);
    m.set(r.sha, list);
  }
  // Local branches first (current one first), then remotes, then tags.
  const rank = (r: GitRef) => (r.current ? 0 : r.kind === 'head' ? 1 : r.kind === 'remote' ? 2 : 3);
  for (const list of m.values()) list.sort((a, b) => rank(a) - rank(b));
  return m;
}

/** Branch status text in the sidebar, as in demo.html: ↑3, ↓2, ✓, merged, gone. */
export function branchStatus(r: GitRef): string {
  if (r.upstreamGone) return 'gone';
  if (r.upstream) {
    const parts = [];
    if (r.ahead) parts.push(`↑${r.ahead}`);
    if (r.behind) parts.push(`↓${r.behind}`);
    if (parts.length) return parts.join(' ');
    if (!r.merged) return '✓';
  }
  if (r.merged) return 'merged';
  return '';
}

/** "3 days ago" (Thai "3 วันที่แล้ว") for relative values; dates and "yesterday" stay as they are. */
export function ago(unixSeconds: number): string {
  const s = relativeTime(unixSeconds);
  if (getLang() === 'th') return /(นาที|ชม\.|วัน)$/.test(s) ? `${s}ที่แล้ว` : s;
  return /(min|h|days)$/.test(s) ? `${s} ago` : s;
}
