import { z } from 'zod';
import {
  ConnectionList,
  ConnectionTest,
  Health,
  Settings,
  ClaudeUpdateStatus,
  EnvReport,
  BlameResult,
  CommitDetail,
  CompareResult,
  FileHistory,
  FilePair,
  LogPage,
  Repo,
  RepoList,
  RefsResponse,
  SearchResult,
  TreeResponse,
  type SearchField,
  ApiRequest,
  CollectionSummary,
  CollectionTree,
  EnvVar,
  FolderSettings,
  HistoryDetail,
  HistoryEntry,
  SendResponse,
  type Environment,
  type SendBody,
  type ClaudeMode,
  type ConnectionId,
  Attachment,
  ChatItem,
  OpenedFile,
  ClaudeAuth,
  type ClaudeEffort,
  ClaudeModels,
  ClaudeProject,
  CloneJob,
  ClaudeSession,
  RunInfo,
  SessionHistory,
  type ApprovalDecision,
  type ClaudePermissionMode,
  type StartRunBody,
  DataSourceSummary,
  NotionComment,
  PropertyMeta,
  Task,
  TaskBoard,
  TaskMapping,
  TaskFilter,
  type PropValue,
  CalendarState,
  type GoogleClientBody,
  PointsConfig,
  PeopleResponse,
  PointsResponse,
  OverviewResponse,
  TimesheetResponse,
  type TimesheetTask,
  type TsRecord,
  DailyReport,
  SprintSummary,
  TelegramState,
  TgLogEntry,
} from '@devhub/shared';
import type { GitHubState, RepoGitHub } from '@devhub/shared';
import { ordered } from './ordered';
import { coreFetch } from './transport';

export class ApiFailure extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
    message?: string,
  ) {
    super(message ?? code);
  }
}

async function request<S extends z.ZodType>(
  schema: S,
  path: string,
  init: { method?: string; body?: unknown; signal?: AbortSignal } = {},
): Promise<z.infer<S>> {
  const method = (init.method ?? 'GET').toUpperCase();
  // Whole-value saves (PUT / PATCH) of one resource go out one at a time, in order.
  const res =
    method === 'PUT' || method === 'PATCH'
      ? await ordered(`${method} ${path.split('?')[0]}`, () => coreFetch(path, init, true))
      : await coreFetch(path, init, true);
  if (!res) throw new ApiFailure(401, 'no_session');
  const data: unknown = await res.json().catch(() => null);
  if (!res.ok) {
    const err = (data ?? {}) as { error?: string; message?: string };
    throw new ApiFailure(res.status, err.error ?? 'http_error', err.message);
  }
  return schema.parse(data);
}

const isArray = (v: unknown) => Array.isArray(v);
// Ten thousand tasks: checking each value of each one takes longer than everything else together,
// and they come from our own core, so only the list itself is checked.
const BoardReply = TaskBoard.extend({
  tasks: z.custom<TaskBoard['tasks'] | null>((v) => v === null || isArray(v)),
  related: z.custom<TaskBoard['related']>(isArray),
});

/** The last tasks the core sent. It leaves them out while they are still the same. */
let lastTasks: { rev: number; tasks: TaskBoard['tasks'] } | null = null;

async function board(sync?: { full: boolean }): Promise<TaskBoard> {
  const have = lastTasks;
  const r = sync
    ? await request(BoardReply, '/tasks/sync', {
        method: 'POST',
        body: { full: sync.full, ...(have && { rev: have.rev }) },
      })
    : await request(BoardReply, `/tasks/board${qs({ rev: have?.rev })}`);
  const tasks = r.tasks ?? have?.tasks ?? [];
  if (r.tasks) lastTasks = { rev: r.rev, tasks };
  return { ...r, tasks };
}

export const api = {
  /** The system's folder window; null when cancelled. */
  pickFolder: () =>
    request(z.object({ path: z.string().nullable() }), '/folder', { method: 'POST' }),
  health: () => request(Health, '/health'),
  connections: () => request(ConnectionList, '/connections'),
  saveToken: (id: ConnectionId, token: string) =>
    request(ConnectionList, `/connections/${id}/token`, { method: 'PUT', body: { token } }),
  setClaudeMode: (mode: ClaudeMode) =>
    request(ConnectionList, '/connections/claude/mode', { method: 'PUT', body: { mode } }),
  disconnect: (id: ConnectionId) =>
    request(ConnectionList, `/connections/${id}`, { method: 'DELETE' }),
  testConnection: (id: ConnectionId) =>
    request(ConnectionTest, `/connections/${id}/test`, { method: 'POST' }),
  settings: () => request(Settings, '/settings'),
  patchSettings: (patch: Partial<Settings>) =>
    request(Settings, '/settings', { method: 'PATCH', body: patch }),
  claudeUpdate: () => request(ClaudeUpdateStatus, '/claude/update'),
  updateClaude: () => request(Ok, '/claude/update', { method: 'POST' }),
  envFile: () => request(EnvReport, '/settings/env'),
  reloadEnvFile: () => request(EnvReport, '/settings/env/reload', { method: 'POST' }),

  // Git viewer
  repos: () => request(RepoList, '/repos'),
  addRepo: (path: string) => request(Repo, '/repos', { method: 'POST', body: { path } }),
  /** Answers when the clone is done; `cloning` follows it meanwhile. */
  cloneRepo: (url: string, parent: string) =>
    request(Repo, '/repos/clone', { method: 'POST', body: { url, parent } }),
  cloning: () => request(CloneJob.nullable(), '/repos/clone'),
  stopClone: () => request(Ok, '/repos/clone', { method: 'DELETE' }),
  removeRepo: (id: number) => request(RepoList, `/repos/${id}`, { method: 'DELETE' }),
  log: (id: number, skip: number, limit: number, gen?: number) =>
    request(LogPage, `/repos/${id}/log${qs({ skip, limit, gen })}`),
  refs: (id: number) => request(RefsResponse, `/repos/${id}/refs`),
  commit: (id: number, rev: string) =>
    request(CommitDetail, `/repos/${id}/commits/${encodeURIComponent(rev)}`),
  filePair: (
    id: number,
    p: { from: string | null; to: string; path: string; oldPath?: string | null },
  ) => request(FilePair, `/repos/${id}/file-pair${qs(p)}`),
  compare: (id: number, base: string, head: string) =>
    request(CompareResult, `/repos/${id}/compare${qs({ base, head })}`),
  fileHistory: (id: number, rev: string, path: string) =>
    request(FileHistory, `/repos/${id}/file-history${qs({ rev, path })}`),
  blame: (id: number, rev: string, path: string) =>
    request(BlameResult, `/repos/${id}/blame${qs({ rev, path })}`),
  tree: (id: number, rev: string) => request(TreeResponse, `/repos/${id}/tree${qs({ rev })}`),
  search: (id: number, field: SearchField, q: string) =>
    request(SearchResult, `/repos/${id}/search${qs({ field, q })}`),

  // API Collection
  http: {
    collections: () => request(z.array(CollectionSummary), '/http/collections'),
    createCollection: (name: string) =>
      request(CollectionSummary, '/http/collections', { method: 'POST', body: { name } }),
    openCollection: (path: string) =>
      request(CollectionSummary, '/http/collections/open', { method: 'POST', body: { path } }),
    removeCollection: (id: number, files = false) =>
      request(z.array(CollectionSummary), `/http/collections/${id}${files ? '?files=1' : ''}`, {
        method: 'DELETE',
      }),
    tree: (id: number) => request(CollectionTree, `/http/collections/${id}`),
    folder: (id: number, item: string) =>
      request(FolderSettings, `/http/collections/${id}/folder${qs({ item })}`),
    saveFolder: (id: number, item: string, s: FolderSettings) =>
      request(Ok, `/http/collections/${id}/folder${qs({ item })}`, { method: 'PUT', body: s }),
    createFolder: (id: number, parent: string, name: string) =>
      request(Created, `/http/collections/${id}/folders`, {
        method: 'POST',
        body: { parent, name },
      }),
    request: (id: number, item: string) =>
      request(ApiRequest, `/http/collections/${id}/request${qs({ item })}`),
    saveRequest: (id: number, item: string, r: ApiRequest) =>
      request(Ok, `/http/collections/${id}/request${qs({ item })}`, { method: 'PUT', body: r }),
    createRequest: (id: number, parent: string, r: ApiRequest) =>
      request(Created, `/http/collections/${id}/requests`, {
        method: 'POST',
        body: { parent, request: r },
      }),
    duplicate: (id: number, item: string) =>
      request(Created, `/http/collections/${id}/duplicate${qs({ item })}`, { method: 'POST' }),
    move: (id: number, item: string, to: string) =>
      request(Created, `/http/collections/${id}/move${qs({ item })}`, {
        method: 'POST',
        body: { to },
      }),
    remove: (id: number, item: string) =>
      request(Ok, `/http/collections/${id}/item${qs({ item })}`, { method: 'DELETE' }),
    saveEnvironment: (id: number, env: Environment, previousName?: string) =>
      request(CollectionTree, `/http/collections/${id}/environments`, {
        method: 'PUT',
        body: { env, previousName },
      }),
    deleteEnvironment: (id: number, name: string) =>
      request(CollectionTree, `/http/collections/${id}/environments/${encodeURIComponent(name)}`, {
        method: 'DELETE',
      }),
    globals: () => request(z.object({ variables: z.array(EnvVar) }), '/http/globals'),
    saveGlobals: (variables: EnvVar[]) =>
      request(z.object({ variables: z.array(EnvVar) }), '/http/globals', {
        method: 'PUT',
        body: { variables },
      }),
    importPostman: (collection: unknown, environments: unknown[]) =>
      request(
        z.object({ collection: CollectionSummary, warnings: z.array(z.string()) }),
        '/http/import/postman',
        {
          method: 'POST',
          body: { collection, environments },
        },
      ),
    importOpenApi: (src: { url?: string; text?: string; name?: string }) =>
      request(
        z.object({
          collection: CollectionSummary,
          warnings: z.array(z.string()),
          operations: z.number(),
        }),
        '/http/import/openapi',
        { method: 'POST', body: src },
      ),
    importEnvironment: (id: number, environment: unknown) =>
      request(CollectionTree, `/http/collections/${id}/import/environment`, {
        method: 'POST',
        body: { environment },
      }),
    importCurl: (curl: string) =>
      request(ApiRequest, '/http/import/curl', { method: 'POST', body: { curl } }),
    exportPostman: (id: number) => request(z.unknown(), `/http/collections/${id}/export/postman`),
    exportEnvironment: (id: number, name: string) =>
      request(z.unknown(), `/http/collections/${id}/export/environment${qs({ name })}`),
    send: (b: SendBody, signal?: AbortSignal) =>
      request(SendResponse, '/http/send', { method: 'POST', body: b, signal }),
    curl: (b: SendBody) =>
      request(z.object({ curl: z.string() }), '/http/curl', { method: 'POST', body: b }),
    history: () => request(z.array(HistoryEntry), '/http/history'),
    historyItem: (hid: number) => request(HistoryDetail, `/http/history/${hid}`),
    clearHistory: () => request(Ok, '/http/history', { method: 'DELETE' }),
  },

  claude: {
    auth: () => request(ClaudeAuth, '/claude/auth'),
    projects: () => request(z.array(ClaudeProject), '/claude/projects'),
    addProject: (path: string) =>
      request(ClaudeProject, '/claude/projects', { method: 'POST', body: { path } }),
    trustProject: (id: number) =>
      request(ClaudeProject, `/claude/projects/${id}/trust`, { method: 'POST' }),
    removeProject: (id: number) => request(Ok, `/claude/projects/${id}`, { method: 'DELETE' }),
    sessions: (pid: number) => request(z.array(ClaudeSession), `/claude/projects/${pid}/sessions`),
    deleteSession: (pid: number, sid: string) =>
      request(Ok, `/claude/projects/${pid}/sessions/${sid}`, { method: 'DELETE' }),
    history: (pid: number, sid: string) =>
      request(SessionHistory, `/claude/projects/${pid}/sessions/${sid}`),
    rename: (pid: number, sid: string, title: string) =>
      request(Ok, `/claude/projects/${pid}/sessions/${sid}/title`, {
        method: 'PUT',
        body: { title },
      }),
    tag: (pid: number, sid: string, tag: string | null) =>
      request(Ok, `/claude/projects/${pid}/sessions/${sid}/tag`, { method: 'PUT', body: { tag } }),
    fork: (pid: number, sid: string) =>
      request(z.object({ sessionId: z.string() }), `/claude/projects/${pid}/sessions/${sid}/fork`, {
        method: 'POST',
      }),
    runs: () => request(z.array(RunInfo), '/claude/runs'),
    runItems: (id: string) => request(z.array(ChatItem), `/claude/runs/${id}/items`),
    start: (b: Partial<StartRunBody> & Pick<StartRunBody, 'projectId' | 'prompt'>) =>
      request(RunInfo, '/claude/runs', { method: 'POST', body: b }),
    send: (id: string, text: string, files: string[] = []) =>
      request(RunInfo, `/claude/runs/${id}/messages`, { method: 'POST', body: { text, files } }),
    /** Keeps a copy of a file for a message. `data`: base64. */
    attach: (name: string, data: string) =>
      request(Attachment, '/claude/attachments', { method: 'POST', body: { name, data } }),
    detach: (id: string) => request(Ok, `/claude/attachments/${id}`, { method: 'DELETE' }),
    /** An attached image. */
    attachedImage: async (id: string) => (await rawFetch(`/claude/attachments/${id}`)).blob(),
    /** Opens a file Claude mentioned (path, maybe with `:line`); `reveal`: show it in its folder. */
    openFile: (pid: number, path: string, reveal = false) =>
      request(OpenedFile, `/claude/projects/${pid}/open`, {
        method: 'POST',
        body: { path, reveal },
      }),
    setMode: (id: string, mode: ClaudePermissionMode) =>
      request(Ok, `/claude/runs/${id}/mode`, { method: 'PUT', body: { mode } }),
    models: (pid: number) => request(ClaudeModels, `/claude/projects/${pid}/models`),
    setModel: (id: string, b: { model?: string; effort?: ClaudeEffort }) =>
      request(Ok, `/claude/runs/${id}/model`, { method: 'PUT', body: b }),
    interrupt: (id: string) => request(Ok, `/claude/runs/${id}/interrupt`, { method: 'POST' }),
    /** Stop one background task; Claude is told it was stopped. */
    stopTask: (id: string, taskId: string) =>
      request(Ok, `/claude/runs/${id}/tasks/${encodeURIComponent(taskId)}/stop`, {
        method: 'POST',
      }),
    decide: (id: string, aid: string, decision: ApprovalDecision) =>
      request(Ok, `/claude/runs/${id}/approvals/${aid}`, { method: 'POST', body: { decision } }),
    /** Answers to Claude's question card, keyed by question text. */
    answer: (id: string, aid: string, answers: Record<string, string>) =>
      request(Ok, `/claude/runs/${id}/approvals/${aid}`, {
        method: 'POST',
        body: { decision: 'answer', answers },
      }),
    close: (id: string) => request(Ok, `/claude/runs/${id}`, { method: 'DELETE' }),
    /** Undo: the repo as it was before tool call `toolId`. Redo: as it was just before that Undo. */
    undo: (id: string, toolId: string, redo = false) =>
      request(
        z.object({ ok: z.literal(true), redo: z.string().nullable(), undo: z.string().nullable() }),
        `/claude/runs/${id}/${redo ? 'redo' : 'undo'}`,
        { method: 'POST', body: { toolId } },
      ),
  },

  // Google Calendar
  calendar: {
    state: () => request(CalendarState, '/calendar/state'),
    sync: (full = false) =>
      request(CalendarState, `/calendar/sync${full ? '?full=1' : ''}`, { method: 'POST' }),
    setClient: (b: GoogleClientBody) =>
      request(CalendarState, '/calendar/client', { method: 'PUT', body: b }),
    startAuth: () =>
      request(z.object({ authUrl: z.string() }), '/calendar/auth/start', { method: 'POST' }),
    cancelAuth: () => request(Ok, '/calendar/auth/cancel', { method: 'POST' }),
  },

  // Dashboard: timesheet + points
  dashboard: {
    timesheet: (month: string) =>
      request(TimesheetResponse, `/dashboard/timesheet${qs({ month })}`),
    timesheetTasks: () => request(z.custom<TimesheetTask[]>(isArray), '/dashboard/timesheet/tasks'),
    setOverride: (date: string, records: TsRecord[]) =>
      request(Ok, `/dashboard/timesheet/overrides/${date}`, { method: 'PUT', body: { records } }),
    clearOverride: (date: string) =>
      request(Ok, `/dashboard/timesheet/overrides/${date}`, { method: 'DELETE' }),
    rescan: () => request(Ok, '/dashboard/rescan', { method: 'POST' }),
    people: () => request(PeopleResponse, '/dashboard/people'),
    overview: (person = '') => request(OverviewResponse, `/dashboard/overview${qs({ person })}`),
    points: (sprint = 0, person = '') =>
      request(PointsResponse, `/dashboard/points${qs({ sprint, person })}`),
    setLeaveNames: (names: string[]) =>
      request(z.object({ names: z.array(z.string()) }), '/dashboard/timesheet/leave-names', {
        method: 'PUT',
        body: { names },
      }),
    config: () => request(PointsConfig, '/dashboard/config'),
    setConfig: (c: PointsConfig) =>
      request(PointsConfig, '/dashboard/config', { method: 'PUT', body: c }),
    /** Downloads the export with the session header (a plain link would not carry it). */
    exportFile: async (month: string, format: 'csv' | 'xlsx') =>
      (await rawFetch(`/dashboard/timesheet/export${qs({ month, format })}`)).blob(),
  },

  // GitHub through the gh CLI login (PR / CI status)
  github: {
    state: () => request(z.custom<GitHubState>(), '/github'),
    connect: () => request(z.custom<GitHubState>(), '/github/connect', { method: 'POST' }),
    repo: (repoId: number, fresh = false) =>
      request(z.custom<RepoGitHub>(), `/github/repos/${repoId}${fresh ? '?fresh=1' : ''}`),
  },

  // Telegram bot
  telegram: {
    state: () => request(TelegramState, '/telegram'),
    newCode: () => request(TelegramState, '/telegram/pairing', { method: 'POST' }),
    unpair: () => request(TelegramState, '/telegram/pairing', { method: 'DELETE' }),
    setEnabled: (enabled: boolean) =>
      request(TelegramState, '/telegram/enabled', { method: 'PUT', body: { enabled } }),
    log: (limit = 100) => request(z.array(TgLogEntry), `/telegram/log?limit=${limit}`),
    summary: () => request(SprintSummary, '/telegram/summary'),
    setSummary: (s: { on: boolean; time: string }) =>
      request(SprintSummary, '/telegram/summary', { method: 'PUT', body: s }),
    sendSummary: () => request(Ok, '/telegram/summary/send', { method: 'POST' }),
    daily: () => request(DailyReport, '/telegram/daily'),
    setDaily: (s: Pick<DailyReport, 'on' | 'time' | 'from' | 'to' | 'lang'>) =>
      request(DailyReport, '/telegram/daily', { method: 'PUT', body: s }),
    sendDaily: () => request(Ok, '/telegram/daily/send', { method: 'POST' }),
  },

  // Tasks from Notion
  tasks: {
    board: () => board(),
    sync: (full = false) => board({ full }),
    sources: () => request(z.array(DataSourceSummary), '/tasks/sources'),
    schema: (id: string) => request(z.array(PropertyMeta), `/tasks/sources/${id}/schema`),
    setMapping: (m: TaskMapping) =>
      request(TaskMapping, '/tasks/mapping', { method: 'PUT', body: m }),
    setFilter: (f: TaskFilter) => request(TaskFilter, '/tasks/filter', { method: 'PUT', body: f }),
    update: (pageId: string, propId: string, value: PropValue) =>
      request(Task, `/tasks/pages/${pageId}`, { method: 'PATCH', body: { propId, value } }),
    create: (title: string, statusOptionId: string | null) =>
      request(Task, '/tasks/pages', { method: 'POST', body: { title, statusOptionId } }),
    content: (pageId: string) =>
      request(
        z.object({ markdown: z.string(), truncated: z.boolean() }),
        `/tasks/pages/${pageId}/content`,
      ),
    /** An image in the page body, fetched by the core (never a URL from the page). */
    image: async (pageId: string, block: string) =>
      (
        await rawFetch(
          `/tasks/pages/${encodeURIComponent(pageId)}/images/${encodeURIComponent(block)}`,
        )
      ).blob(),
    comments: (pageId: string) =>
      request(z.array(NotionComment), `/tasks/pages/${pageId}/comments`),
    addComment: (pageId: string, text: string) =>
      request(z.array(NotionComment), `/tasks/pages/${pageId}/comments`, {
        method: 'POST',
        body: { text },
      }),
    start: (pageId: string, claudeProjectId: number) =>
      request(
        z.object({ run: RunInfo, branch: z.string().nullable(), note: z.string().nullable() }),
        `/tasks/pages/${pageId}/start`,
        { method: 'POST', body: { claudeProjectId } },
      ),
  },
};

const Ok = z.object({ ok: z.literal(true) });

/** A core call with a non-JSON body or response; throws on HTTP errors. */
async function rawFetch(path: string, init: { method?: string; body?: BodyInit } = {}) {
  const res = await coreFetch(path, init, false);
  if (!res) throw new ApiFailure(401, 'no_session');
  if (!res.ok) {
    const err = ((await res.json().catch(() => null)) ?? {}) as {
      error?: string;
      message?: string;
    };
    throw new ApiFailure(res.status, err.error ?? 'http_error', err.message);
  }
  return res;
}
const Created = z.object({ id: z.string() });

/** Query string from defined, non-null values. */
function qs(params: Record<string, string | number | null | undefined>): string {
  const u = new URLSearchParams();
  for (const [k, v] of Object.entries(params))
    if (v !== undefined && v !== null) u.set(k, String(v));
  const s = u.toString();
  return s ? `?${s}` : '';
}
