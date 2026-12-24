/**
 * DEV/TEST ONLY: the HTTP + WebSocket path to the dev-only test server (Playwright, `pnpm dev`,
 * the perf build). Loaded only behind a build-time check, so the app bundle never contains it.
 */
import {
  API_PREFIX,
  SESSION_HEADER,
  ServerEvent,
  WS_AUTH_PREFIX,
  WS_PATH,
  WS_PROTOCOL,
} from '@devhub/shared';
import { queryClient, qk } from './query';
import { getSessionToken } from './session';
import { useServerStatus } from '../stores/server';

/** One API call with the session token. `json` bodies are sent as JSON, others as-is. */
export async function httpFetch(
  path: string,
  init: { method?: string; body?: unknown; signal?: AbortSignal },
  json: boolean,
): Promise<Response | null> {
  const token = getSessionToken();
  if (!token) return null;
  const hasBody = init.body !== undefined;
  return fetch(API_PREFIX + path, {
    method: init.method ?? 'GET',
    headers: {
      [SESSION_HEADER]: token,
      ...(json && hasBody ? { 'content-type': 'application/json' } : {}),
    },
    body: hasBody ? (json ? JSON.stringify(init.body) : (init.body as BodyInit)) : undefined,
    credentials: 'omit',
    cache: 'no-store',
    signal: init.signal,
  });
}

let socket: WebSocket | null = null;
let retry = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

/** One WebSocket per tab with exponential-backoff reconnect. Token travels as a subprotocol. */
export function connectSocket(onEvent: (ev: ServerEvent) => void) {
  const token = getSessionToken();
  if (!token || socket) return;
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  const ws = new WebSocket(`${proto}://${location.host}${WS_PATH}`, [
    WS_PROTOCOL,
    WS_AUTH_PREFIX + token,
  ]);
  socket = ws;
  useServerStatus.getState().set('connecting');
  ws.onopen = () => {
    retry = 0;
    useServerStatus.getState().set('online');
    // What changed before the socket was open was never told.
    void queryClient.invalidateQueries({ queryKey: qk.connections });
  };
  ws.onmessage = (e) => {
    try {
      const parsed = ServerEvent.safeParse(JSON.parse(String(e.data)));
      if (parsed.success) onEvent(parsed.data);
    } catch {
      /* ignore malformed */
    }
  };
  ws.onclose = () => {
    socket = null;
    useServerStatus.getState().set('offline');
    const delay = Math.min(30_000, 500 * 2 ** retry++);
    clearTimeout(timer);
    timer = setTimeout(() => connectSocket(onEvent), delay);
  };
}
