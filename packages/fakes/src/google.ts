import type { FetchLike, GoogleEndpoints } from './types';

/**
 * In-memory Google OAuth + Calendar API for tests and E2E (DEVHUB_GOOGLE_FAKE=1).
 * Sign-in skips the consent screen: the auth URL redirects straight to the loopback callback.
 */

type J = Record<string, any>; // eslint-disable-line @typescript-eslint/no-explicit-any

export const FAKE_GOOGLE_ENDPOINTS: GoogleEndpoints = {
  auth: 'https://fake-google.test/auth',
  token: 'https://fake-google.test/token',
  revoke: 'https://fake-google.test/revoke',
  api: 'https://fake-google.test/calendar/v3',
};
export const FAKE_CLIENT_ID = 'fake-desktop-client.apps.googleusercontent.com';
export const FAKE_ACCOUNT = 'dev@example.com';

export interface FakeGoogle {
  fetch: FetchLike;
  calls: string[];
  /** Add or change an event (shows up in the next incremental sync). */
  put(ev: J): void;
  remove(id: string): void;
  /** Make the next sync-token request fail with 410 Gone. */
  expireSyncToken(): void;
  revoked: string[];
}

/** The day the events are seeded around (tests may pin it). */
let base = () => new Date();

function at(dayOffset: number, h: number, m = 0): string {
  const d = base();
  d.setDate(d.getDate() + dayOffset);
  d.setHours(h, m, 0, 0);
  return d.toISOString();
}
function dateOnly(dayOffset: number): string {
  const d = base();
  d.setDate(d.getDate() + dayOffset);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

export function seedEvents(): J[] {
  const me = { email: FAKE_ACCOUNT, self: true, responseStatus: 'accepted' };
  const people = (n: number) =>
    Array.from({ length: n }, (_, i) => ({
      email: `p${i}@example.com`,
      displayName: `Teammate ${i + 1}`,
      responseStatus: i % 3 === 2 ? 'tentative' : 'accepted',
    }));
  // Always ~40 minutes ahead, so "next meeting" exists whatever time the tests run.
  const soon = new Date(Math.ceil((base().getTime() + 40 * 60_000) / 300_000) * 300_000);
  return [
    {
      id: 'ev-soon',
      status: 'confirmed',
      summary: 'Design sync',
      start: { dateTime: soon.toISOString() },
      end: { dateTime: new Date(soon.getTime() + 30 * 60_000).toISOString() },
      hangoutLink: 'https://meet.google.com/des-ign-syn',
      attendees: [me, ...people(2)],
    },
    {
      id: 'ev-standup',
      status: 'confirmed',
      summary: 'Daily standup',
      start: { dateTime: at(0, 9, 30) },
      end: { dateTime: at(0, 9, 45) },
      hangoutLink: 'https://meet.google.com/abc-defg-hij',
      attendees: [me, ...people(4)],
    },
    {
      id: 'ev-review',
      status: 'confirmed',
      summary: 'Sprint review',
      description: '<p>Agenda:</p><ul><li>demo</li><li>retro</li></ul><script>alert(1)</script>',
      start: { dateTime: at(0, 14) },
      end: { dateTime: at(0, 15) },
      conferenceData: {
        entryPoints: [
          { entryPointType: 'video', uri: 'https://meet.google.com/xyz-uvwx-rst' },
          { entryPointType: 'phone', uri: 'tel:+1-555-0100' },
        ],
      },
      attendees: [{ ...me, organizer: true }, ...people(7)],
      attachments: [{ title: 'Sprint 24 notes', fileUrl: 'https://docs.google.com/document/d/x' }],
    },
    {
      id: 'ev-1on1',
      status: 'confirmed',
      summary: '1:1 with team lead',
      start: { dateTime: at(0, 16) },
      end: { dateTime: at(0, 16, 30) },
      hangoutLink: 'https://meet.google.com/one-on-one-x',
      attendees: [
        me,
        { email: 'lead@example.com', displayName: 'Team Lead', responseStatus: 'accepted' },
      ],
    },
    {
      id: 'ev-declined',
      status: 'confirmed',
      summary: 'Optional brown bag',
      start: { dateTime: at(0, 12) },
      end: { dateTime: at(0, 13) },
      attendees: [{ ...me, responseStatus: 'declined' }],
    },
    {
      id: 'ev-planning',
      status: 'confirmed',
      summary: 'Sprint planning',
      start: { dateTime: at(1, 10) },
      end: { dateTime: at(1, 11) },
      hangoutLink: 'https://meet.google.com/plan-ning-xx',
      attendees: [me, ...people(5)],
    },
    {
      id: 'ev-holiday',
      status: 'confirmed',
      summary: 'Company outing',
      start: { date: dateOnly(3) },
      end: { date: dateOnly(4) },
    },
  ];
}

export function createFakeGoogle(opts: { today?: Date } = {}): FakeGoogle {
  const { today } = opts;
  if (today) base = () => new Date(today);
  const calls: string[] = [];
  const revoked: string[] = [];
  const events = new Map<string, J>(seedEvents().map((e) => [e.id, e]));
  let version = 1;
  const changedAt = new Map<string, number>([...events.keys()].map((k) => [k, 1]));
  let expire = false;
  let accessSeq = 0;
  const access = new Set<string>();

  const json = (status: number, body: unknown) =>
    new Response(JSON.stringify(body), {
      status,
      headers: { 'content-type': 'application/json' },
    });

  const fetchImpl: FetchLike = async (input, init) => {
    const url = new URL(String(input));
    const method = (init?.method ?? 'GET').toUpperCase();
    calls.push(`${method} ${url.pathname}`);
    if (url.href.startsWith(FAKE_GOOGLE_ENDPOINTS.token)) {
      const p = new URLSearchParams(String(init?.body ?? ''));
      if (p.get('client_id') !== FAKE_CLIENT_ID) return json(401, { error: 'invalid_client' });
      const issue = () => {
        const t = `fake-access-${++accessSeq}`;
        access.add(t);
        return t;
      };
      if (p.get('grant_type') === 'authorization_code') {
        if (p.get('code') !== 'fake-code' || (p.get('code_verifier') ?? '').length < 43)
          return json(400, { error: 'invalid_grant' });
        return json(200, {
          access_token: issue(),
          expires_in: 3599,
          refresh_token: 'fake-refresh-token',
          scope: 'https://www.googleapis.com/auth/calendar.readonly',
          token_type: 'Bearer',
        });
      }
      if (p.get('grant_type') === 'refresh_token') {
        if (p.get('refresh_token') !== 'fake-refresh-token')
          return json(400, { error: 'invalid_grant' });
        return json(200, { access_token: issue(), expires_in: 3599, token_type: 'Bearer' });
      }
      return json(400, { error: 'unsupported_grant_type' });
    }
    if (url.href.startsWith(FAKE_GOOGLE_ENDPOINTS.revoke)) {
      revoked.push(url.searchParams.get('token') ?? '');
      return json(200, {});
    }
    const auth = new Headers(init?.headers as ConstructorParameters<typeof Headers>[0]).get(
      'authorization',
    );
    if (!auth || !access.has(auth.replace(/^Bearer /, '')))
      return json(401, { error: { code: 401, message: 'Invalid Credentials' } });
    const path = url.pathname.replace('/calendar/v3', '');
    if (path === '/calendars/primary')
      return json(200, { id: FAKE_ACCOUNT, summary: FAKE_ACCOUNT, timeZone: 'Asia/Bangkok' });
    if (path === '/calendars/primary/events') {
      const q = url.searchParams;
      if (q.get('singleEvents') !== 'true')
        return json(400, { error: { message: 'singleEvents' } });
      const token = q.get('syncToken');
      let items: J[];
      if (token) {
        if (q.get('timeMin') || q.get('timeMax'))
          return json(400, { error: { message: 'syncToken with timeMin' } });
        if (expire) {
          expire = false;
          return json(410, { error: { code: 410, message: 'Sync token is no longer valid' } });
        }
        const since = Number(token.replace('sync-', ''));
        items = [...changedAt.entries()]
          .filter(([, v]) => v > since)
          .map(([id]) => events.get(id) ?? { id, status: 'cancelled' });
      } else {
        const min = q.get('timeMin') ? Date.parse(q.get('timeMin')!) : -Infinity;
        const max = q.get('timeMax') ? Date.parse(q.get('timeMax')!) : Infinity;
        items = [...events.values()].filter((e) => {
          const s = Date.parse(e.start.dateTime ?? e.start.date);
          return s >= min - 86_400_000 && s <= max;
        });
      }
      return json(200, { kind: 'calendar#events', items, nextSyncToken: `sync-${version}` });
    }
    return json(404, { error: { message: `fake: ${method} ${path}` } });
  };

  return {
    fetch: fetchImpl,
    calls,
    revoked,
    put(ev) {
      version += 1;
      events.set(ev.id, ev);
      changedAt.set(ev.id, version);
    },
    remove(id) {
      version += 1;
      events.delete(id);
      changedAt.set(id, version);
    },
    expireSyncToken() {
      expire = true;
    },
  };
}
