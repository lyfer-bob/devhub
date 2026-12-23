import { beforeEach, describe, expect, it } from 'vitest';
import { bootstrapSession, readTokenFromLocation } from './session';

const TOKEN = 'a'.repeat(43);

describe('session bootstrap', () => {
  beforeEach(() => {
    sessionStorage.clear();
    history.replaceState(null, '', '/');
  });

  it('reads a token from the fragment only when long enough', () => {
    expect(readTokenFromLocation({ hash: `#token=${TOKEN}` })).toBe(TOKEN);
    expect(readTokenFromLocation({ hash: '#token=short' })).toBeNull();
    expect(readTokenFromLocation({ hash: '' })).toBeNull();
  });

  it('stores the token for this tab and strips it from the address bar', () => {
    history.replaceState(null, '', `/git?x=1#token=${TOKEN}`);
    expect(bootstrapSession()).toBe(TOKEN);
    expect(location.hash).toBe('');
    expect(location.pathname + location.search).toBe('/git?x=1');
    // Reload: comes back from sessionStorage.
    expect(bootstrapSession()).toBe(TOKEN);
  });

  it('never touches localStorage', () => {
    history.replaceState(null, '', `/#token=${TOKEN}`);
    bootstrapSession();
    expect(JSON.stringify({ ...localStorage })).not.toContain(TOKEN);
  });
});
