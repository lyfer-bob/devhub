import type { ApiRequest, KV } from '@devhub/shared';

/** URL shown in the editor: base URL plus enabled params. */
export function fullUrl(r: ApiRequest): string {
  const q = r.params
    .filter((p) => p.enabled && p.key)
    .map((p) => (p.value === '' ? p.key : `${p.key}=${p.value}`))
    .join('&');
  return q ? `${r.url}?${q}` : r.url;
}

/** Typing in the URL bar rewrites the enabled params; disabled ones are kept. */
export function splitUrl(v: string, prev: KV[]): { url: string; params: KV[] } {
  const i = v.indexOf('?');
  if (i < 0) return { url: v, params: prev.filter((p) => !p.enabled) };
  const params: KV[] = v
    .slice(i + 1)
    .split('&')
    .filter(Boolean)
    .map((part) => {
      const eq = part.indexOf('=');
      const key = eq >= 0 ? part.slice(0, eq) : part;
      const old = prev.find((p) => p.enabled && p.key === key);
      return {
        key,
        value: eq >= 0 ? part.slice(eq + 1) : '',
        enabled: true,
        ...(old?.description ? { description: old.description } : {}),
      };
    });
  return { url: v.slice(0, i), params: [...params, ...prev.filter((p) => !p.enabled)] };
}
