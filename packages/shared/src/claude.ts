import { z } from 'zod';

// Claude Workspace: wire shapes between the core and the UI.

/** Modes the UI may pick. `bypassPermissions` is deliberately not offered (security rule 3). */
export const CLAUDE_MODES = ['auto', 'default', 'acceptEdits', 'plan'] as const;
export const ClaudePermissionMode = z.enum(CLAUDE_MODES);
export type ClaudePermissionMode = z.infer<typeof ClaudePermissionMode>;

export const ClaudeProject = z.object({
  id: z.number().int(),
  path: z.string(),
  name: z.string(),
  addedAt: z.string(),
  /** Its own settings that can run programs; not empty: Claude waits until the user trusts it. */
  untrusted: z.array(z.string()),
  /** It has a CLAUDE.md: its own steps decide how a task is done, the branch too. */
  rules: z.boolean(),
});
export type ClaudeProject = z.infer<typeof ClaudeProject>;

export const ClaudeSession = z.object({
  id: z.string(),
  title: z.string(),
  lastModified: z.number(),
  createdAt: z.number().optional(),
  gitBranch: z.string().optional(),
  tag: z.string().optional(),
  customTitle: z.boolean(),
});
export type ClaudeSession = z.infer<typeof ClaudeSession>;

export const ToolStatus = z.enum(['running', 'ok', 'error', 'denied']);
export type ToolStatus = z.infer<typeof ToolStatus>;

/** A file the user attached to a message; the core keeps a copy at `path`. */
export const Attachment = z.object({
  id: z.string(),
  name: z.string(),
  path: z.string(),
  image: z.boolean(),
});
export type Attachment = z.infer<typeof Attachment>;
export const ATTACH_LIMITS = { files: 10, bytes: 20_000_000 } as const;

/** What opening a file did: its text to show here, or it was opened / shown by the system. */
export const OpenedFile = z.object({
  action: z.enum(['view', 'open', 'reveal']),
  path: z.string(),
  line: z.number().int().nullish(),
  text: z.string().optional(),
});
export type OpenedFile = z.infer<typeof OpenedFile>;

/** One row in the chat. Ids are stable across history and live streaming so updates replace rows. */
export const ChatItem = z.discriminatedUnion('kind', [
  z.object({
    kind: z.literal('user'),
    id: z.string(),
    text: z.string(),
    files: z.array(Attachment).optional(),
  }),
  z.object({
    kind: z.literal('assistant'),
    id: z.string(),
    text: z.string(),
    streaming: z.boolean().optional(),
  }),
  z.object({
    kind: z.literal('tool'),
    id: z.string(),
    name: z.string(),
    /** Tool input, long strings shortened. */
    input: z.record(z.string(), z.unknown()),
    status: ToolStatus,
    /** Tool output text, shortened. */
    result: z.string().optional(),
    /** Lines an edit adds and removes. */
    lines: z.tuple([z.number(), z.number()]).optional(),
  }),
  z.object({ kind: z.literal('notice'), id: z.string(), text: z.string(), error: z.boolean() }),
]);
export type ChatItem = z.infer<typeof ChatItem>;

export const ClaudeUsage = z.object({
  inputTokens: z.number(),
  outputTokens: z.number(),
  cacheReadTokens: z.number(),
  /** Only known for turns run from DevHub (result messages). */
  costUsd: z.number().nullable(),
});
export type ClaudeUsage = z.infer<typeof ClaudeUsage>;

export const SessionHistory = z.object({
  items: z.array(ChatItem),
  usage: ClaudeUsage,
});
export type SessionHistory = z.infer<typeof SessionHistory>;

/** A file change waiting for approval, shown as a diff. */
export const ApprovalDiff = z.object({
  path: z.string(),
  before: z.string(),
  after: z.string(),
});
export type ApprovalDiff = z.infer<typeof ApprovalDiff>;

/** One option of Claude's multiple-choice question (AskUserQuestion). */
export const QuestionOption = z.object({
  label: z.string(),
  /** Exact text sent back when picked (the label may carry "(Recommended)"). */
  value: z.string(),
  description: z.string(),
  recommended: z.boolean(),
  preview: z.string().optional(),
});
export type QuestionOption = z.infer<typeof QuestionOption>;

export const Question = z.object({
  question: z.string(),
  header: z.string(),
  multiSelect: z.boolean(),
  options: z.array(QuestionOption),
});
export type Question = z.infer<typeof Question>;

export const Approval = z.object({
  id: z.string(),
  tool: z.string(),
  title: z.string(),
  input: z.record(z.string(), z.unknown()),
  diff: ApprovalDiff.nullable(),
  reason: z.string().optional(),
  /** "question": Claude asks the user to pick (answered with `answer`, not Allow). */
  kind: z.literal('question').optional(),
  questions: z.array(Question).optional(),
});
export type Approval = z.infer<typeof Approval>;

export const ApprovalDecision = z.enum(['allow', 'allowSession', 'deny']);
export type ApprovalDecision = z.infer<typeof ApprovalDecision>;

export const RunState = z.enum(['starting', 'running', 'idle', 'ended', 'error']);
export type RunState = z.infer<typeof RunState>;

/** Something Claude is running now: a tool call of this turn, or a background task. */
export const Activity = z.object({
  /** Background: the task id (used to stop it). Otherwise the tool-use id. */
  id: z.string(),
  /** Tool name, e.g. "Bash" or "Agent". */
  name: z.string(),
  /** Claude's own words for it; may be empty. */
  description: z.string(),
  /** The command, file, pattern or URL; may be empty. */
  detail: z.string(),
  /** Unix time in ms. */
  startedAt: z.number(),
  /** Keeps running after the turn ends. */
  background: z.boolean(),
});
export type Activity = z.infer<typeof Activity>;

/** Shown lowest to highest; a model lists the ones it has. */
export const CLAUDE_EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'] as const;
export const ClaudeEffort = z.enum(CLAUDE_EFFORTS);
export type ClaudeEffort = z.infer<typeof ClaudeEffort>;

/** One model this Claude Code login can use. */
export const ClaudeModel = z.object({
  /** What to pass back to pick it: an alias ("opus", "default") or an exact id. */
  value: z.string(),
  /** The exact id it stands for. */
  id: z.string(),
  name: z.string(),
  description: z.string(),
  efforts: z.array(ClaudeEffort),
  /** Has Auto mode. */
  auto: z.boolean(),
});
export type ClaudeModel = z.infer<typeof ClaudeModel>;

export const ClaudeModels = z.object({
  models: z.array(ClaudeModel),
  /** What Claude Code uses when nothing is picked (null: unknown). */
  current: z.object({ model: z.string().nullable(), effort: ClaudeEffort.nullable().catch(null) }),
});
export type ClaudeModels = z.infer<typeof ClaudeModels>;

export const RunInfo = z.object({
  id: z.string(),
  projectId: z.number().int(),
  /** Known after the SDK reports init. */
  sessionId: z.string().nullable(),
  state: RunState,
  mode: ClaudePermissionMode,
  /** In use now, as Claude Code reports it (null until then). */
  model: z.string().nullable().default(null),
  effort: ClaudeEffort.nullable().default(null).catch(null),
  approvals: z.array(Approval),
  usage: ClaudeUsage,
  error: z.string().optional(),
  /** Undo points taken before git commands that change the repo, by tool-use id. */
  undo: z.record(z.string(), z.string()).default({}),
  /** After an Undo: tool-use ids that can be redone. */
  redo: z.record(z.string(), z.string()).default({}),
  /** What is running now. Background tasks can be here while the run is idle. */
  activity: z.array(Activity).default([]),
  /** The next prompt Claude Code expects, after a turn (null: none). */
  suggestion: z.string().nullable().default(null),
});
export type RunInfo = z.infer<typeof RunInfo>;

export const StartRunBody = z.object({
  projectId: z.number().int(),
  /** Continue this session; null starts a new one. */
  sessionId: z.string().nullable().default(null),
  /** With sessionId: branch into a new session instead of appending. */
  fork: z.boolean().default(false),
  /** May be empty when files are attached. */
  prompt: z.string().max(100_000),
  /** Attachment ids. */
  files: z.array(z.string()).max(ATTACH_LIMITS.files).default([]),
  mode: ClaudePermissionMode.default('default'),
  /** Null: what Claude Code's own settings say. */
  model: z.string().nullable().default(null),
  effort: ClaudeEffort.nullable().default(null),
});
export type StartRunBody = z.infer<typeof StartRunBody>;

export const ClaudeAuth = z.object({
  mode: z.enum(['local', 'api']),
  ready: z.boolean(),
  /** e.g. "claude.ai", "API key" — never the key itself. */
  method: z.string().nullable(),
  detail: z.string().optional(),
});
export type ClaudeAuth = z.infer<typeof ClaudeAuth>;

/** Latest TodoWrite list in a chat, for the plan panel. */
export interface Todo {
  content: string;
  status: 'pending' | 'in_progress' | 'completed';
  activeForm?: string;
}
export function latestTodos(items: ChatItem[]): Todo[] {
  for (let i = items.length - 1; i >= 0; i--) {
    const it = items[i]!;
    if (it.kind === 'tool' && it.name === 'TodoWrite' && Array.isArray(it.input.todos))
      return (it.input.todos as unknown[]).filter(
        (t): t is Todo => !!t && typeof t === 'object' && typeof (t as Todo).content === 'string',
      );
  }
  return [];
}
