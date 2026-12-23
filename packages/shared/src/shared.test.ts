import { describe, expect, it } from 'vitest';
import {
  CONNECTION_IDS,
  ClientMessage,
  ConnectionStatus,
  PAGES,
  PAGE_IDS,
  SaveTokenBody,
  isConnected,
} from './index.ts';

describe('pages', () => {
  it('has one entry per page id, unique paths and go-keys', () => {
    expect(PAGES.map((p) => p.id)).toEqual([...PAGE_IDS]);
    expect(new Set(PAGES.map((p) => p.path)).size).toBe(PAGES.length);
    expect(new Set(PAGES.map((p) => p.goKey)).size).toBe(PAGES.length);
  });
});

describe('connections', () => {
  it('lists the 5 services in wizard order', () => {
    expect(CONNECTION_IDS).toEqual(['notion', 'google', 'github', 'claude', 'telegram']);
  });

  it('status schema rejects unknown fields that could carry secrets', () => {
    const parsed = ConnectionStatus.strict().safeParse({
      id: 'notion',
      state: 'on',
      account: null,
      verified: false,
      updatedAt: null,
      token: 'secret_abc',
    });
    expect(parsed.success).toBe(false);
  });

  it('isConnected handles claude local vs api', () => {
    const base = { account: null, verified: false, updatedAt: null } as const;
    expect(
      isConnected({ ...base, id: 'claude', state: 'off', claudeMode: 'local', claudeLocal: true }),
    ).toBe(true);
    expect(
      isConnected({ ...base, id: 'claude', state: 'off', claudeMode: 'api', claudeLocal: true }),
    ).toBe(false);
    expect(isConnected({ ...base, id: 'claude', state: 'on', claudeMode: 'api' })).toBe(true);
    expect(isConnected({ ...base, id: 'notion', state: 'pending' })).toBe(false);
  });

  it('rejects short tokens', () => {
    expect(SaveTokenBody.safeParse({ token: 'abc' }).success).toBe(false);
    expect(SaveTokenBody.safeParse({ token: '  ntn_12345678  ' }).data?.token).toBe('ntn_12345678');
  });

  it('parses client ws messages', () => {
    expect(ClientMessage.safeParse({ type: 'ping' }).success).toBe(true);
    expect(ClientMessage.safeParse({ type: 'exec', cmd: 'rm' }).success).toBe(false);
  });
});

describe('relativeTime', async () => {
  const { relativeTime } = await import('./time.ts');
  const { setLang } = await import('./i18n.ts');
  const now = Date.UTC(2026, 11, 4, 10, 0, 0);
  const ago = (s: number) => now / 1000 - s;
  it('English by default', () => {
    setLang('en');
    expect(relativeTime(ago(10), now)).toBe('just now');
    expect(relativeTime(ago(600), now)).toBe('10 min');
    expect(relativeTime(ago(86_400 + 5), now)).toBe('yesterday');
    expect(relativeTime(ago(40 * 86_400), now)).toBe('25 Oct 26');
  });
  it('Thai when chosen', () => {
    setLang('th');
    expect(relativeTime(ago(10), now)).toBe('เมื่อสักครู่');
    expect(relativeTime(ago(600), now)).toBe('10 นาที');
    expect(relativeTime(ago(7200), now)).toBe('2 ชม.');
    expect(relativeTime(ago(86_400 + 5), now)).toBe('เมื่อวาน');
    expect(relativeTime(ago(3 * 86_400), now)).toBe('3 วัน');
    setLang('en');
  });
});

describe('until (meeting countdown)', async () => {
  const { until, setLang, TG_COMMANDS } = await import('./index.ts');
  const now = Date.parse('2026-12-10T09:00:00Z');
  const at = (mins: number) => new Date(now + mins * 60_000).toISOString();

  it('is English by default and Thai after setLang', () => {
    expect(until(at(0), now)).toBe('In a meeting');
    expect(until(at(12), now)).toBe('in 12 min');
    expect(until(at(198), now)).toBe('in 3 h 18 min');
    expect(until(at(120), now)).toBe('in 2 h');
    expect(until(at(60 * 30), now)).toBe('in 1 day');
    setLang('th');
    try {
      expect(until(at(0), now)).toBe('กำลังประชุม');
      expect(until(at(198), now)).toBe('อีก 3 ชม. 18 นาที');
      // Labels built once at module load still follow the language.
      expect(TG_COMMANDS.find((c) => c.cmd === '/help')?.desc).toBe('คำสั่งทั้งหมด');
    } finally {
      setLang('en');
    }
    expect(TG_COMMANDS.find((c) => c.cmd === '/task')?.args).toBe('<ID> <status>');
  });
});
