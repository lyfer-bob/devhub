/**
 * How the UI reaches the DevHub core.
 * - Desktop app (Tauri): one IPC command, `api`, and the `devhub://event` event. No port, no token.
 * - Dev/test only (Playwright, `pnpm dev`, the `perf` build): HTTP to the dev-only test server
 *   with the session token. The shipped build has no HTTP path at all: `HTTP_DEV` is a build-time
 *   constant, so the minifier drops that code (scripts/check-bundle.mjs checks it).
 */
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export const inTauri = (): boolean =>
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

/**
 * Dev/test builds in a plain browser use HTTP. Callers must write the build check inline as
 * `(import.meta.env.DEV || import.meta.env.MODE === 'perf') && httpDev()` so the minifier sees
 * a constant and removes the branch from the app build.
 */
export const httpDev = (): boolean => !inTauri();

interface CoreRaw {
  contentType: string;
  disposition?: string | null;
  data: string;
}
interface CoreResponse {
  status: number;
  json?: unknown;
  raw?: CoreRaw;
}
type CoreBody = { kind: 'none' } | { kind: 'json'; value: unknown };

function fromBase64(b64: string): Uint8Array<ArrayBuffer> {
  const s = atob(b64);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

const toCoreBody = (body: unknown): CoreBody =>
  body === undefined ? { kind: 'none' } : { kind: 'json', value: body };

/** One request to the core as a fetch() Response; null when a dev build has no session token. */
export async function coreFetch(
  path: string,
  init: { method?: string; body?: unknown; signal?: AbortSignal },
  json: boolean,
): Promise<Response | null> {
  if ((import.meta.env.DEV || import.meta.env.MODE === 'perf') && httpDev()) {
    const { httpFetch } = await import('./devhttp');
    return httpFetch(path, init, json);
  }
  init.signal?.throwIfAborted();
  return ipcFetch(path, init);
}

/** One request through IPC, returned as a fetch() Response so callers don't care which way. */
export async function ipcFetch(
  path: string,
  init: { method?: string; body?: unknown },
): Promise<Response> {
  const res = await invoke<CoreResponse>('api', {
    req: { method: init.method ?? 'GET', path, body: toCoreBody(init.body) },
  });
  if (res.raw) {
    const headers: Record<string, string> = { 'content-type': res.raw.contentType };
    if (res.raw.disposition) headers['content-disposition'] = res.raw.disposition;
    return new Response(fromBase64(res.raw.data), { status: res.status, headers });
  }
  return new JsonReply(res);
}

/** The core's JSON arrives parsed: hand it over as it is, not through text and back. */
class JsonReply extends Response {
  readonly #json: unknown;
  constructor(res: CoreResponse) {
    super(null, { status: res.status, headers: { 'content-type': 'application/json' } });
    this.#json = res.json ?? null;
  }
  override json(): Promise<unknown> {
    return Promise.resolve(this.#json);
  }
  override text(): Promise<string> {
    return Promise.resolve(JSON.stringify(this.#json));
  }
}

/** Core events (desktop app). */
export function listenCore(fn: (ev: unknown) => void): Promise<UnlistenFn> {
  return listen('devhub://event', (e) => fn(e.payload));
}
