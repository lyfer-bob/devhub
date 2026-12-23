/**
 * The per-launch session token reaches the page in the URL fragment (#token=…), which the
 * browser never sends to a server or puts in Referer. We keep it in sessionStorage (this tab
 * only, cleared when the tab closes) and strip it from the address bar right away.
 * This is NOT a service secret: service credentials never reach the browser (rule 1).
 */
const KEY = 'devhub.session';

export function readTokenFromLocation(loc: Pick<Location, 'hash'>): string | null {
  const params = new URLSearchParams(loc.hash.replace(/^#/, ''));
  const t = params.get('token');
  return t && t.length >= 32 ? t : null;
}

export function bootstrapSession(win: Window = window): string | null {
  const fromUrl = readTokenFromLocation(win.location);
  if (fromUrl) {
    win.sessionStorage.setItem(KEY, fromUrl);
    const { pathname, search } = win.location;
    win.history.replaceState(win.history.state, '', pathname + search);
    return fromUrl;
  }
  return win.sessionStorage.getItem(KEY);
}

let current: string | null = null;
export const setSessionToken = (t: string | null) => {
  current = t;
};
export const getSessionToken = () => current;
