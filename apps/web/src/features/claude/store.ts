import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import type {
  Attachment,
  ChatItem,
  ClaudeEffort,
  ClaudePermissionMode,
  RunInfo,
  ServerEvent,
} from '@devhub/shared';

// Live runs and what the chat is showing. Persisted: only which project/session was open.

/** What is typed (and attached) but not sent yet. */
export interface Draft {
  text: string;
  files: Attachment[];
}
export const NO_DRAFT: Draft = { text: '', files: [] };

/** One draft per session; a session that has no id yet uses its project's "new" one. */
export const draftKey = (projectId: number, sessionId: string | null) =>
  sessionId ?? `new:${projectId}`;

const KEEP_DRAFTS = 50;
/** Secrets are never written to localStorage: a draft holding a key or token stays in memory. */
const SECRET =
  /sk-[\w-]{16}|ntn_\w{16}|secret_\w{16}|gh[pousr]_\w{16}|github_pat_|GOCSPX-|ya29\.|AIza[\w-]{20}|(AKIA|ASIA)[0-9A-Z]{12}|xox[abprs]-|eyJ[\w-]{10,}\.|\d{8,10}:[\w-]{30}|-----BEGIN|(password|passwd|secret|token|api_?key)\s*[=:]\s*\S/i;
export const savedDrafts = (d: Record<string, Draft>) =>
  Object.fromEntries(
    Object.entries(d)
      .filter(([, v]) => !SECRET.test(v.text))
      .slice(-KEEP_DRAFTS),
  );

/** A new session got its id: what was typed meanwhile goes with it. */
function followDraft(
  drafts: Record<string, Draft>,
  projectId: number,
  sessionId: string | null | undefined,
) {
  const from = draftKey(projectId, null);
  const d = drafts[from];
  if (!sessionId || !d || drafts[sessionId]) return drafts;
  const { [from]: _, ...rest } = drafts;
  return { ...rest, [sessionId]: d };
}

export interface ClaudeState {
  projectId: number | null;
  sessionId: string | null;
  /** The run shown in the chat (a new session has a run but no session id yet). */
  runId: string | null;
  /** Mode picked before a run exists. */
  draftMode: ClaudePermissionMode;
  /** Last model and effort picked, for the next run (null: Claude Code's own default). */
  draftModel: string | null;
  draftEffort: ClaudeEffort | null;
  /** The running bar lists its rows (false: only the count). */
  showRunning: boolean;
  drafts: Record<string, Draft>;
  runs: Record<string, RunInfo>;
  /** Rows streamed by each run, in order. */
  items: Record<string, ChatItem[]>;
  /** Rows of the session as it was when the run started (resume / fork). */
  base: Record<string, ChatItem[]>;

  setDraft(key: string, change: (d: Draft) => Draft): void;
  openProject(id: number | null): void;
  openSession(id: string | null): void;
  startedRun(run: RunInfo, base: ChatItem[]): void;
  setRunItems(runId: string, items: ChatItem[]): void;
  onEvent(ev: Extract<ServerEvent, { type: `claude.${string}` }>): void;
}

export function upsertItem(list: ChatItem[], item: ChatItem): ChatItem[] {
  const i = list.findIndex((x) => x.id === item.id);
  if (i < 0) return [...list, item];
  const next = list.slice();
  next[i] = item;
  return next;
}

export const useClaude = create<ClaudeState>()(
  persist(
    (set, get) => ({
      projectId: null,
      sessionId: null,
      runId: null,
      draftMode: 'auto',
      draftModel: null,
      draftEffort: null,
      showRunning: true,
      drafts: {},
      runs: {},
      items: {},
      base: {},

      setDraft: (key, change) =>
        set((s) => {
          // Last changed goes last, so the oldest are the ones dropped.
          const { [key]: old, ...rest } = s.drafts;
          const d = change(old ?? NO_DRAFT);
          return { drafts: d.text || d.files.length ? { ...rest, [key]: d } : rest };
        }),

      openProject: (id) => set({ projectId: id, sessionId: null, runId: null }),

      openSession: (id) => {
        // Show the live run of that session if this tab has one.
        const run = id ? Object.values(get().runs).find((r) => r.sessionId === id) : undefined;
        set({ sessionId: id, runId: run?.id ?? null });
      },

      startedRun: (run, base) =>
        set((s) => ({
          // Live events can arrive before the POST response: keep the newer state.
          runs: { ...s.runs, [run.id]: s.runs[run.id] ?? run },
          items: { ...s.items, [run.id]: s.items[run.id] ?? [] },
          base: { ...s.base, [run.id]: base },
          runId: run.id,
          ...(s.runs[run.id]?.sessionId
            ? {
                sessionId: s.runs[run.id]!.sessionId,
                drafts: followDraft(s.drafts, run.projectId, s.runs[run.id]!.sessionId),
              }
            : {}),
        })),

      setRunItems: (runId, items) => set((s) => ({ items: { ...s.items, [runId]: items } })),

      onEvent: (ev) => {
        if (ev.type === 'claude.run') {
          const r = ev.run;
          set((s) => ({
            runs: { ...s.runs, [r.id]: r },
            // A new or forked session gets its id at init: follow it in the list.
            ...(s.runId === r.id && r.sessionId && s.sessionId !== r.sessionId
              ? {
                  sessionId: r.sessionId,
                  drafts: s.sessionId ? s.drafts : followDraft(s.drafts, r.projectId, r.sessionId),
                }
              : {}),
          }));
        } else if (ev.type === 'claude.item') {
          set((s) => ({
            items: { ...s.items, [ev.runId]: upsertItem(s.items[ev.runId] ?? [], ev.item) },
          }));
        } else if (ev.type === 'claude.approval') {
          set((s) => {
            const r = s.runs[ev.runId];
            if (!r || r.approvals.some((a) => a.id === ev.approval.id)) return s;
            return {
              runs: { ...s.runs, [r.id]: { ...r, approvals: [...r.approvals, ev.approval] } },
            };
          });
        }
      },
    }),
    {
      name: 'devhub.claude',
      version: 1,
      partialize: (s) => ({
        projectId: s.projectId,
        sessionId: s.sessionId,
        draftMode: s.draftMode,
        draftModel: s.draftModel,
        draftEffort: s.draftEffort,
        showRunning: s.showRunning,
        drafts: savedDrafts(s.drafts),
      }),
    },
  ),
);
