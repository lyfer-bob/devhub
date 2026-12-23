import { z } from 'zod';
import { Approval, ChatItem, RunInfo } from './claude.ts';

export const API_PREFIX = '/api';
export const WS_PATH = '/ws';
/** WebSocket subprotocol. The session token travels as a second protocol `auth.<token>`. */
export const WS_PROTOCOL = 'devhub.v1';
export const WS_AUTH_PREFIX = 'auth.';
export const SESSION_HEADER = 'x-devhub-token';
export const Health = z.object({ ok: z.literal(true), version: z.string(), startedAt: z.string() });
export type Health = z.infer<typeof Health>;

export const ApiError = z.object({ error: z.string(), message: z.string().optional() });
export type ApiError = z.infer<typeof ApiError>;

/** Whose tasks and points a page shows: a Notion user, or null for everyone. */
export const PersonChoice = z.object({ id: z.string(), name: z.string() }).nullable();
export type PersonChoice = z.infer<typeof PersonChoice>;
/** Pages that can show another person than the rest. */
export const PERSON_SCOPES = ['home', 'tasks', 'overview', 'points'] as const;
export type PersonScope = (typeof PERSON_SCOPES)[number];
/** `all` is every page's choice (missing: never chosen); `pages` holds the ones that differ. */
export const PersonFilter = z.object({
  /** The user's own Notion id, when they said which person they are. */
  me: z.string().optional(),
  all: PersonChoice.optional(),
  pages: z.partialRecord(z.enum(PERSON_SCOPES), PersonChoice),
});
export type PersonFilter = z.infer<typeof PersonFilter>;

export const Settings = z.object({
  claudeUpdate: z.boolean(),
  language: z.enum(['en', 'th']),
  personFilter: PersonFilter,
});
export type Settings = z.infer<typeof Settings>;
/** `GET /claude/update`: the machine's Claude Code version and how the last update went. */
export const ClaudeUpdateStatus = z.object({
  state: z.enum(['idle', 'running', 'current', 'updated', 'failed']),
  version: z.string().nullable(),
  /** The version before (`updated`). */
  from: z.string().nullable(),
  /** Why it failed (`failed`). */
  message: z.string().nullable(),
  at: z.string().nullable(),
});
export type ClaudeUpdateStatus = z.infer<typeof ClaudeUpdateStatus>;

/** `.env` settings file report: key names and problems only, never values. */
export const EnvReport = z.object({
  path: z.string(),
  found: z.boolean(),
  applied: z.array(z.string()),
  problems: z.array(z.object({ key: z.string(), reason: z.string() })),
  keys: z.array(z.object({ key: z.string(), about: z.string() })),
});
export type EnvReport = z.infer<typeof EnvReport>;

/** Core → UI events (Tauri events in the app, a WebSocket with the test server). */
export const ServerEvent = z.discriminatedUnion('type', [
  z.object({ type: z.literal('hello'), serverTime: z.string() }),
  z.object({ type: z.literal('pong'), at: z.string() }),
  z.object({ type: z.literal('connections.changed') }),
  z.object({ type: z.literal('git.changed'), repoId: z.number().int() }),
  // Claude runs: rows are upserted by id; `run` carries state, mode, usage and open approvals.
  z.object({ type: z.literal('claude.run'), run: RunInfo }),
  z.object({ type: z.literal('claude.item'), runId: z.string(), item: ChatItem }),
  z.object({ type: z.literal('claude.approval'), runId: z.string(), approval: Approval }),
  z.object({ type: z.literal('claude.sessions'), projectId: z.number().int() }),
  z.object({ type: z.literal('tasks.changed') }),
  /** Commits / Claude sessions were rescanned: timesheet, dashboard and points may change. */
  z.object({ type: z.literal('dashboard.changed') }),
  z.object({ type: z.literal('calendar.changed') }),
  z.object({ type: z.literal('telegram.changed') }),
]);
export type ServerEvent = z.infer<typeof ServerEvent>;

/** UI → test server WebSocket messages (dev and tests only). */
export const ClientMessage = z.discriminatedUnion('type', [z.object({ type: z.literal('ping') })]);
export type ClientMessage = z.infer<typeof ClientMessage>;
