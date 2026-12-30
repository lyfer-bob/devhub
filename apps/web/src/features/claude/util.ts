import {
  t,
  type ChatItem,
  type ClaudeEffort,
  type ClaudeModel,
  type ClaudeModels,
  type ClaudeUsage,
} from '@devhub/shared';
import { ApiFailure } from '../../lib/api';

export const errMsg = (e: unknown) =>
  e instanceof ApiFailure && e.message !== e.code
    ? e.message
    : e instanceof Error
      ? e.message
      : t('Error', 'ผิดพลาด');

/** What a session is called until Claude Code has a title for it: how its first message starts. */
export function firstLine(items: ChatItem[] | undefined) {
  const first = items?.find((i) => i.kind === 'user');
  return (first?.kind === 'user' && first.text.trim().split('\n')[0]) || 'session';
}

/** How many sessions the list shows before the rest folds away. */
export const RECENT = 8;

/**
 * One session per task adds up, so the list keeps what is worked on: sessions of finished tasks
 * and all but the newest others are folded, never removed. `keep`: running, or open right now.
 */
export function groupSessions<S extends { id: string }>(
  sessions: S[],
  finished: (s: S) => boolean,
  keep: (s: S) => boolean,
) {
  const recent: S[] = [];
  const done: S[] = [];
  const older: S[] = [];
  let shown = 0;
  for (const s of sessions) {
    if (finished(s)) (keep(s) ? recent : done).push(s);
    else if (shown++ < RECENT || keep(s)) recent.push(s);
    else older.push(s);
  }
  // A heading for one or two costs as much room as they do.
  if (older.length <= 2)
    return { recent: sessions.filter((s) => !done.includes(s)), done, older: [] };
  return { recent, done, older };
}

export function fmtTokens(n: number) {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1000) return `${Math.round(n / 1000)}k`;
  return String(n);
}

/** Elapsed time like Claude Code: "8s", "7m 58s", "1h 02m". */
export function fmtElapsed(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${String(s % 60).padStart(2, '0')}s`;
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, '0')}m`;
}

export function usageText(u: ClaudeUsage) {
  const n = fmtTokens(u.inputTokens + u.outputTokens + u.cacheReadTokens);
  const used = t(`${n} tokens used`, `ใช้ไป ${n} tokens`);
  return u.costUsd ? `${used} · ~$${u.costUsd.toFixed(2)}` : used;
}

/** A session's history plus the run going on in it. The run's cost already covers the whole session. */
export function sumUsage(a: ClaudeUsage, b: ClaudeUsage): ClaudeUsage {
  return {
    inputTokens: a.inputTokens + b.inputTokens,
    outputTokens: a.outputTokens + b.outputTokens,
    cacheReadTokens: a.cacheReadTokens + b.cacheReadTokens,
    costUsd: b.costUsd || a.costUsd,
  };
}

const FILE_TOOLS = new Set(['Edit', 'MultiEdit', 'Write', 'NotebookEdit']);

/** Files Claude changed in these rows (successful edit tools). */
export function changedFiles(
  items: ChatItem[],
): { path: string; kind: 'A' | 'M'; count: number }[] {
  const out = new Map<string, { path: string; kind: 'A' | 'M'; count: number }>();
  for (const it of items) {
    if (it.kind !== 'tool' || it.status !== 'ok' || !FILE_TOOLS.has(it.name)) continue;
    const p = String(it.input.file_path ?? it.input.notebook_path ?? '');
    if (!p) continue;
    const prev = out.get(p);
    out.set(p, {
      path: p,
      kind: prev?.kind ?? (it.name === 'Write' ? 'A' : 'M'),
      count: (prev?.count ?? 0) + 1,
    });
  }
  return [...out.values()];
}

/**
 * Claude's question as one line: the answers once given (the SDK's tool result reads
 * `User has answered your questions: "q"="a", …`), else the first question.
 */
export function questionSummary(input: Record<string, unknown>, result?: string): string {
  const answers = [...(result ?? '').matchAll(/"((?:[^"\\]|\\.)*)"="((?:[^"\\]|\\.)*)"/g)].map(
    (m) => m[2]!.replace(/\s*\((?:Recommended|แนะนำ)\)/gi, ''),
  );
  if (answers.length) return `→ ${answers.join(' · ')}`;
  const qs = Array.isArray(input.questions) ? (input.questions as { question?: unknown }[]) : [];
  const q = qs[0]?.question;
  return typeof q === 'string' ? q : '';
}

export interface ModelView {
  /** The row in use (undefined: not in the list). */
  row: ClaudeModel | undefined;
  name: string;
  effort: ClaudeEffort | null;
}

/** Same model, whatever the context-window suffix ("…[1m]"). */
const bare = (id: string) => id.replace(/\[.*\]$/, '');

/**
 * The model to show. A live run reports what it really uses; before that it is the pick for the
 * next message, else Claude Code's own default.
 */
export function modelView(
  data: ClaudeModels | undefined,
  run: { model: string | null; effort: ClaudeEffort | null } | null,
  pick: { model: string | null; effort: ClaudeEffort | null },
): ModelView {
  const models = data?.models ?? [];
  const picked = models.find((m) => m.value === pick.model);
  const id = run?.model ?? picked?.id ?? data?.current.model ?? null;
  // Several rows can stand for one model ("Default" and "Opus"): prefer the one picked.
  const same = models.filter((m) => id !== null && bare(m.id) === bare(id));
  const row =
    picked && same.includes(picked) ? picked : (same.find((m) => m.value !== 'default') ?? same[0]);
  const named = same.find((m) => m.value !== 'default') ?? row;
  const fallback = id !== null && id === data?.current.model ? data.current.effort : null;
  return {
    row,
    name: named?.name ?? id ?? 'Model',
    effort: run?.model ? run.effort : row && !row.efforts.length ? null : (pick.effort ?? fallback),
  };
}

/** One-line summary of a tool call for its card header. */
export function toolSummary(name: string, input: Record<string, unknown>): string {
  const s = (k: string) => (typeof input[k] === 'string' ? (input[k] as string) : '');
  switch (name) {
    case 'Bash':
      return s('command');
    case 'Read':
    case 'Edit':
    case 'MultiEdit':
    case 'Write':
      return s('file_path');
    case 'Grep':
      return `"${s('pattern')}"${s('path') ? t(` in ${s('path')}`, ` ใน ${s('path')}`) : ''}`;
    case 'Glob':
      return s('pattern');
    case 'WebFetch':
      return s('url');
    case 'WebSearch':
      return s('query');
    case 'Task':
    case 'Agent':
      return s('description');
    case 'TodoWrite':
      return t('Update plan', 'อัปเดตแผนงาน');
    default:
      return '';
  }
}
