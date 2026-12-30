import { execFile } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { readFile, writeFile } from 'node:fs/promises';
import { isAbsolute, join } from 'node:path';
import { promisify } from 'node:util';
import type {
  HookCallback,
  Options,
  PermissionResult,
  SDKMessage,
  SDKSessionInfo,
  SDKUserMessage,
  SessionMessage,
} from '@anthropic-ai/claude-agent-sdk';
import type { ClaudePermissionMode } from './modes';
import type { ClaudeSdk, QueryLike } from './sdk';

const execFileP = promisify(execFile);

// A scripted stand-in for the Agent SDK, used by tests and E2E (DEVHUB_CLAUDE_FAKE=1).
// It follows the real permission flow: PreToolUse hooks first, then the mode, then canUseTool.
// Prompts it understands:
//   "edit <file> <old> => <new>"   Edit tool (needs approval in default mode)
//   "bash <command>"                Bash tool
//   "unsure <command>"              Bash the classifier is not sure about: it asks in auto mode too
//   "slow <command>"                Bash that runs until the turn is interrupted
//   "background <command>"          Bash that goes on after the turn, until it is stopped
//   "notion <tool> <json>"          A tool of the Notion MCP server
//   "read <file>"                   Read tool (auto-allowed, but hooks still run)
//   "plan"                          TodoWrite with three steps
//   "ask" / "ask many" / "ask long" AskUserQuestion (asks the user in every mode, as the real one)
//   "system prompt"                 what DevHub adds to Claude Code's own system prompt
//   anything else                   a streamed text reply

/** Marks a command the fake classifier leaves to the user. */
const UNSURE = 'not sure';

interface FakeSession {
  id: string;
  dir: string;
  title: string;
  customTitle?: string;
  tag?: string;
  createdAt: number;
  lastModified: number;
  entries: SessionMessage[];
  cost?: number;
}

const uuidFrom = (s: string) => {
  const h = createHash('sha256').update(s).digest('hex');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-4${h.slice(13, 16)}-8${h.slice(17, 20)}-${h.slice(20, 32)}`;
};

const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'] as const;
const model = (value: string, resolvedModel: string, displayName: string, description: string) => ({
  value,
  resolvedModel,
  displayName,
  description,
  supportsEffort: true,
  supportedEffortLevels: [...EFFORTS],
  supportsAutoMode: true,
});
/** Same shape as Claude Code's list: aliases first, then exact ids. */
const FAKE_MODELS = [
  model('default', 'fake-large-2', 'Default (recommended)', 'Large 2 · For complex work'),
  model('large', 'fake-large-2', 'Large 2', 'For complex work'),
  model('small', 'fake-small-2', 'Small 2', 'Fastest for quick answers'),
  {
    value: 'claude-fake-small-1',
    resolvedModel: 'claude-fake-small-1',
    displayName: 'Small 1',
    description: 'Older',
  },
];

export function createFakeSdk(opts: { seedTerminalSession?: boolean } = {}) {
  const sessions = new Map<string, FakeSession>();
  let costSeq = 0;

  const seed = (dir: string) => {
    if (!opts.seedTerminalSession) return;
    const id = uuidFrom(`terminal:${dir}`);
    if (sessions.has(id)) return;
    const t = Date.now() - 3 * 86400_000;
    sessions.set(id, {
      id,
      dir,
      title: 'Explain the auth module flow',
      createdAt: t,
      lastModified: t,
      entries: [
        entry(id, 'user', { role: 'user', content: 'Explain the auth module flow' }),
        entry(id, 'assistant', {
          id: `msg_${id.slice(0, 8)}`,
          role: 'assistant',
          content: [
            {
              type: 'text',
              text: 'The auth module uses JWT (this session started in the terminal)',
            },
          ],
          usage: { input_tokens: 1200, output_tokens: 80 },
        }),
        // Claude Code reports background work as user text.
        entry(id, 'user', {
          role: 'user',
          content:
            '<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n<summary>Background command "Run the tests" completed (exit code 0)</summary>\n</task-notification>',
        }),
      ],
    });
  };

  function entry(sid: string, type: 'user' | 'assistant', message: unknown): SessionMessage {
    return {
      type,
      uuid: randomUUID(),
      session_id: sid,
      message,
      parent_tool_use_id: null,
      parent_agent_id: null,
    };
  }

  const sdk: ClaudeSdk & { sessions: Map<string, FakeSession> } = {
    sessions,
    async listSessions({ dir }) {
      seed(dir);
      return (
        [...sessions.values()]
          // Without a message there is no transcript (the model list opens Claude Code too).
          .filter((s) => s.dir === dir && s.entries.length)
          .map((s): SDKSessionInfo => ({
            sessionId: s.id,
            summary: s.customTitle ?? s.title,
            lastModified: s.lastModified,
            createdAt: s.createdAt,
            ...(s.customTitle ? { customTitle: s.customTitle } : {}),
            ...(s.tag ? { tag: s.tag } : {}),
            cwd: s.dir,
          }))
      );
    },
    async getSessionMessages(id, { sessionStore }) {
      const stored = await sessionStore?.load({ projectKey: '', sessionId: id });
      if (stored) return stored as unknown as SessionMessage[];
      return sessions.get(id)?.entries ?? [];
    },
    async renameSession(id, title) {
      const s = sessions.get(id);
      if (s) s.customTitle = title;
    },
    async tagSession(id, tag) {
      const s = sessions.get(id);
      if (s) s.tag = tag ?? undefined;
    },
    async forkSession(id) {
      const s = sessions.get(id);
      const nid = randomUUID();
      if (s)
        sessions.set(nid, {
          ...s,
          id: nid,
          title: `${s.customTitle ?? s.title} (fork)`,
          customTitle: undefined,
          entries: s.entries.map((e) => ({ ...e, session_id: nid })),
          lastModified: Date.now(),
        });
      return { sessionId: nid };
    },
    query({ prompt, options }) {
      if (typeof options.systemPrompt === 'string') return fakeText(prompt, options);
      return fakeQuery(prompt, options, sessions, () => ++costSeq);
    },
  };
  return sdk;
}

/** One-shot texts (the daily report): one entry per task of the prompt; "FAIL" in it fails. */
function fakeText(prompt: AsyncIterable<SDKUserMessage>, options: Options): QueryLike {
  async function* run() {
    for await (const m of prompt) {
      const text = String(m.message.content);
      const bare = String(options.tools) === '' && options.settingSources?.length === 0;
      const tasks = JSON.parse(text.slice(text.indexOf('['))) as { n: number; notes: string }[];
      const result = JSON.stringify(
        tasks.map(({ n, notes }) => ({
          n,
          did: `Work on ${n}${bare ? '' : ' WITH TOOLS'}`,
          problem: notes ? `Problem of ${n}` : null,
          solution: notes ? `Fix of ${n}` : null,
        })),
      );
      const bad = text.includes('FAIL');
      yield {
        type: 'result',
        subtype: 'success',
        is_error: bad,
        result: bad ? 'usage limit reached' : `Here it is:\n${result}`,
      } as unknown as SDKMessage;
      return;
    }
  }
  return { [Symbol.asyncIterator]: run, close() {} } as unknown as QueryLike;
}

function fakeQuery(
  prompt: AsyncIterable<SDKUserMessage>,
  options: Options,
  sessions: Map<string, FakeSession>,
  nextCost: () => number,
): QueryLike {
  const dir = options.cwd ?? process.cwd();
  let mode = (options.permissionMode ?? 'default') as ClaudePermissionMode;
  let interrupted = false;
  let closed = false;
  /** Ends the `slow …` command in progress. */
  let stopSlow = () => {};
  let modelId = options.model ?? 'default';
  let effort: string = options.effort ?? 'medium';
  const background = new Map<string, string>();
  // Like the real SDK, messages can also arrive between turns (background tasks).
  const box: SDKMessage[] = [];
  let wake = () => {};
  const emit = (m: unknown) => {
    box.push(m as SDKMessage);
    wake();
  };
  let total = 0;
  let turns = 0;
  const resumeId = options.resume;
  const sid = resumeId && !options.forkSession ? resumeId : randomUUID();
  if (!sessions.has(sid)) {
    const base = resumeId ? sessions.get(resumeId) : undefined;
    sessions.set(sid, {
      id: sid,
      dir,
      title: '',
      createdAt: Date.now(),
      lastModified: Date.now(),
      entries: base ? base.entries.map((e) => ({ ...e, session_id: sid })) : [],
      cost: base?.cost ?? 0,
    });
  }
  const session = sessions.get(sid)!;
  // Like the real SDK: a resumed session's total includes what it cost before.
  total = session.cost ?? 0;
  const record = (type: 'user' | 'assistant', message: unknown) => {
    session.entries.push({
      type,
      uuid: randomUUID(),
      session_id: sid,
      message,
      parent_tool_use_id: null,
      parent_agent_id: null,
    });
    session.lastModified = Date.now();
  };

  const base = {
    session_id: sid,
    uuid: randomUUID() as `${string}-${string}-${string}-${string}-${string}`,
  };
  const u = () => randomUUID() as `${string}-${string}-${string}-${string}-${string}`;

  async function permission(
    tool: string,
    input: Record<string, unknown>,
    id: string,
  ): Promise<PermissionResult> {
    let hookAsk: string | null = null;
    for (const m of options.hooks?.PreToolUse ?? [])
      for (const h of m.hooks as HookCallback[]) {
        const out = (await h(
          {
            hook_event_name: 'PreToolUse',
            tool_name: tool,
            tool_input: input,
            tool_use_id: id,
            session_id: sid,
            transcript_path: '',
            cwd: dir,
          } as Parameters<HookCallback>[0],
          id,
          { signal: new AbortController().signal },
        )) as {
          hookSpecificOutput?: { permissionDecision?: string; permissionDecisionReason?: string };
        };
        if (out.hookSpecificOutput?.permissionDecision === 'deny')
          return {
            behavior: 'deny',
            message: out.hookSpecificOutput.permissionDecisionReason ?? 'denied',
          };
        if (out.hookSpecificOutput?.permissionDecision === 'ask') {
          hookAsk = out.hookSpecificOutput.permissionDecisionReason ?? 'ask';
        }
      }
    if (hookAsk !== null) return askUser(hookAsk);
    if (tool === 'AskUserQuestion') return askUser(null);
    if (tool === 'Read' || tool === 'TodoWrite') return { behavior: 'allow' };
    if (mode === 'plan') return { behavior: 'deny', message: 'plan mode: no changes' };
    if (mode === 'acceptEdits' && tool === 'Edit') return { behavior: 'allow' };
    // Auto: the real SDK's classifier approves routine calls; the fake approves all.
    if (mode === 'auto' && input.description !== UNSURE) return { behavior: 'allow' };
    return askUser(null);

    async function askUser(reason: string | null): Promise<PermissionResult> {
      if (!options.canUseTool) return { behavior: 'deny', message: 'no approval surface' };
      const r = await options.canUseTool(tool, input, {
        signal: new AbortController().signal,
        toolUseID: id,
        ...(reason ? { decisionReason: reason } : {}),
        title: `Claude wants to use ${tool}`,
        suggestions: [
          {
            type: 'addRules',
            rules: [{ toolName: tool }],
            behavior: 'allow',
            destination: 'session',
          },
        ],
      } as Parameters<NonNullable<Options['canUseTool']>>[2]);
      return r ?? { behavior: 'deny', message: 'no answer' };
    }
  }

  const system = (subtype: string, more: Record<string, unknown>) => ({
    type: 'system',
    subtype,
    ...more,
    session_id: sid,
    uuid: u(),
  });
  const tasksChanged = () =>
    system('background_tasks_changed', {
      tasks: [...background].map(([task_id, description]) => ({
        task_id,
        task_type: 'local_bash',
        description,
      })),
    });

  async function* run(): AsyncGenerator<SDKMessage> {
    // Like the real one: once at the start, and again when a waiting message begins its turn.
    const init = () =>
      ({
        type: 'system',
        subtype: 'init',
        session_id: sid,
        uuid: u(),
        apiKeySource: 'none',
        claude_code_version: 'fake',
        cwd: dir,
        tools: ['Read', 'Edit', 'Bash', 'TodoWrite'],
        mcp_servers: [],
        model: 'fake',
        permissionMode: mode,
        slash_commands: [],
        output_style: 'default',
        skills: [],
        plugins: [],
      }) as unknown as SDKMessage;
    yield init();
    for await (const m of prompt) {
      if (closed) return;
      interrupted = false;
      turns++;
      if (turns > 1) yield init();
      const content = m.message.content;
      const blocks = typeof content === 'string' ? [] : content;
      const images = blocks.filter((b) => b.type === 'image').length;
      const text =
        typeof content === 'string'
          ? content
          : blocks.map((b) => (b.type === 'text' ? b.text : '')).join('');
      if (!session.title) session.title = text.slice(0, 80);
      record('user', { role: 'user', content });
      const mid = `msg_${randomUUID().slice(0, 12)}`;
      const sys = options.systemPrompt;
      const added = typeof sys === 'object' && 'append' in sys ? sys.append : '';
      const reply =
        text === 'system prompt'
          ? `Added: ${added}`
          : `Got it: ${text}${images ? ` (images: ${images})` : ''}`;
      // Streamed text block.
      yield {
        type: 'stream_event',
        event: { type: 'message_start', message: { id: mid } },
        parent_tool_use_id: null,
        ...base,
        uuid: u(),
      } as unknown as SDKMessage;
      yield {
        type: 'stream_event',
        event: { type: 'content_block_start', index: 0, content_block: { type: 'text', text: '' } },
        parent_tool_use_id: null,
        ...base,
        uuid: u(),
      } as unknown as SDKMessage;
      for (const part of [reply.slice(0, 6), reply.slice(6)])
        yield {
          type: 'stream_event',
          event: {
            type: 'content_block_delta',
            index: 0,
            delta: { type: 'text_delta', text: part },
          },
          parent_tool_use_id: null,
          ...base,
          uuid: u(),
        } as unknown as SDKMessage;
      const textMsg = {
        id: mid,
        role: 'assistant',
        content: [{ type: 'text', text: reply }],
        usage: { input_tokens: 100, output_tokens: 20 },
      };
      record('assistant', textMsg);
      yield {
        type: 'assistant',
        message: textMsg,
        parent_tool_use_id: null,
        ...base,
        uuid: u(),
      } as unknown as SDKMessage;

      const tool = toolFor(text);
      if (tool) {
        const tid = `toolu_${randomUUID().slice(0, 12)}`;
        const toolMsg = {
          id: `${mid}_t`,
          role: 'assistant',
          content: [{ type: 'tool_use', id: tid, name: tool.name, input: tool.input }],
          usage: { input_tokens: 10, output_tokens: 10 },
        };
        record('assistant', toolMsg);
        yield {
          type: 'assistant',
          message: toolMsg,
          parent_tool_use_id: null,
          ...base,
          uuid: u(),
        } as unknown as SDKMessage;
        const p = await permission(tool.name, tool.input, tid);
        let result: { content: string; is_error: boolean };
        if (interrupted) result = { content: 'interrupted', is_error: true };
        else if (p.behavior === 'deny')
          result = { content: `Permission denied: ${p.message}`, is_error: true };
        else if (tool.hold === 'slow') {
          await new Promise<void>((r) => (stopSlow = r));
          result = { content: 'interrupted', is_error: true };
        } else if (tool.hold === 'background') {
          const task = `b${randomUUID().slice(0, 8)}`;
          background.set(task, String(tool.input.description));
          yield tasksChanged() as unknown as SDKMessage;
          yield system('task_started', {
            task_id: task,
            tool_use_id: tid,
            task_type: 'local_bash',
            description: tool.input.description,
            is_backgrounded: true,
          }) as unknown as SDKMessage;
          result = { content: `Command running in background with ID: ${task}`, is_error: false };
        } else
          result = await tool.exec(dir, (p.updatedInput as Record<string, unknown>) ?? tool.input);
        const resMsg = {
          role: 'user',
          content: [{ type: 'tool_result', tool_use_id: tid, ...result }],
        };
        record('user', resMsg);
        yield {
          type: 'user',
          message: resMsg,
          parent_tool_use_id: null,
          ...base,
          uuid: u(),
        } as unknown as SDKMessage;
      }
      total += 0.01 * nextCost();
      session.cost = total;
      yield {
        type: 'result',
        subtype: 'success',
        is_error: false,
        duration_ms: 5,
        duration_api_ms: 5,
        num_turns: 1,
        result: reply,
        stop_reason: 'end_turn',
        total_cost_usd: total,
        usage: {
          input_tokens: 110,
          output_tokens: 30,
          cache_read_input_tokens: 0,
          cache_creation_input_tokens: 0,
        },
        modelUsage: {},
        permission_denials: [],
        ...base,
        uuid: u(),
      } as unknown as SDKMessage;
      // As the real one: not after the first turn, nor in plan mode.
      if (options.promptSuggestions && turns > 1 && mode !== 'plan')
        yield {
          type: 'prompt_suggestion',
          suggestion: 'run the tests',
          ...base,
          uuid: u(),
        } as unknown as SDKMessage;
    }
  }

  const gen = run();
  let finished = false;
  let failure: unknown;
  void (async () => {
    try {
      for await (const m of gen) emit(m);
    } catch (e) {
      failure = e;
    }
    finished = true;
    wake();
  })();
  async function* messages(): AsyncGenerator<SDKMessage> {
    for (;;) {
      if (box.length) yield box.shift()!;
      else if (finished) {
        if (failure) throw failure;
        return;
      } else await new Promise<void>((r) => (wake = r));
    }
  }
  const stream = messages();
  return {
    [Symbol.asyncIterator]: () => stream,
    async interrupt() {
      interrupted = true;
      stopSlow();
    },
    async stopTask(id) {
      const description = background.get(id);
      if (description === undefined) throw new Error(`No task found with ID: ${id}`);
      background.delete(id);
      emit(
        system('task_notification', {
          task_id: id,
          status: 'stopped',
          output_file: '',
          summary: description,
        }),
      );
      emit(tasksChanged());
    },
    async setPermissionMode(m) {
      mode = m;
    },
    async supportedModels() {
      return FAKE_MODELS;
    },
    async setModel(m) {
      if (m && !FAKE_MODELS.some((x) => x.value === m)) throw new Error(`Model '${m}' not found`);
      modelId = m ?? 'default';
    },
    async applyFlagSettings(s) {
      if (s.effortLevel !== undefined) effort = s.effortLevel ?? 'medium';
    },
    async getSettings() {
      const row = FAKE_MODELS.find((x) => x.value === modelId);
      return {
        applied: {
          model: row?.resolvedModel ?? modelId,
          effort: row && 'supportsEffort' in row ? effort : null,
        },
      };
    },
    close() {
      closed = true;
      stopSlow();
      void gen.return(undefined);
    },
  };
}

interface FakeTool {
  name: string;
  /** `slow`: runs until interrupted. `background`: goes on after the turn, until stopped. */
  hold?: 'slow' | 'background';
  input: Record<string, unknown>;
  exec(
    dir: string,
    input: Record<string, unknown>,
  ): Promise<{ content: string; is_error: boolean }>;
}

function toolFor(text: string): FakeTool | null {
  const abs = (dir: string, p: string) => (isAbsolute(p) ? p : join(dir, p));
  let m = /^edit (\S+) (.+?) => (.*)$/s.exec(text);
  if (m) {
    const [, file, oldS, newS] = m as unknown as [string, string, string, string];
    return {
      name: 'Edit',
      input: { file_path: file, old_string: oldS, new_string: newS },
      async exec(dir) {
        const p = abs(dir, file);
        const cur = await readFile(p, 'utf8');
        if (!cur.includes(oldS)) return { content: 'old_string not found', is_error: true };
        await writeFile(p, cur.replace(oldS, newS));
        return { content: `Edited ${file}`, is_error: false };
      },
    };
  }
  m = /^(bash|unsure) (.+)$/s.exec(text);
  if (m) {
    const cmd = m[2]!;
    return {
      name: 'Bash',
      input: { command: cmd, ...(m[1] === 'unsure' ? { description: UNSURE } : {}) },
      // Plain `git …` commands really run (in the project folder), so undo points can be tested.
      async exec(dir) {
        if (!/^git [\w ./~^:@=-]+$/.test(cmd))
          return { content: `(fake) ran ${cmd}`, is_error: false };
        try {
          const { stdout } = await execFileP('git', cmd.split(/\s+/).slice(1), { cwd: dir });
          return { content: stdout || `(fake) ran ${cmd}`, is_error: false };
        } catch (e) {
          return { content: String((e as Error).message), is_error: true };
        }
      },
    };
  }
  m = /^(slow|background) (.+)$/s.exec(text);
  if (m) {
    const hold = m[1] as 'slow' | 'background';
    return {
      name: 'Bash',
      hold,
      input: {
        command: m[2]!,
        description: hold === 'slow' ? 'Run the test suite' : 'Start the dev server',
        ...(hold === 'background' ? { run_in_background: true } : {}),
      },
      exec: async () => ({ content: '', is_error: false }),
    };
  }
  m = /^notion (\S+) (\{.*\})$/s.exec(text);
  if (m)
    return {
      name: `mcp__notion__${m[1]}`,
      input: JSON.parse(m[2]!) as Record<string, unknown>,
      exec: async () => ({ content: '(fake) done', is_error: false }),
    };
  m = /^read (\S+)$/.exec(text);
  if (m) {
    const file = m[1]!;
    return {
      name: 'Read',
      input: { file_path: file },
      async exec(dir) {
        try {
          return {
            content: (await readFile(abs(dir, file), 'utf8')).slice(0, 200),
            is_error: false,
          };
        } catch {
          return { content: 'not found', is_error: true };
        }
      },
    };
  }
  if (text.trim() === 'ask long')
    return {
      name: 'AskUserQuestion',
      input: {
        questions: [
          {
            question:
              'DEV-152 (Import orders: replace the old rows in one database transaction) — which base branch, and how many days? (the task has no estimate yet)',
            header: 'Base + days',
            multiSelect: false,
            options: [
              {
                label: 'release-2.4, 1 day (Recommended)',
                description:
                  'same release branch as DEV-151; fix one query + a failing test first + review and checks, done today',
              },
              {
                label: 'release-2.4, 2 days',
                description: 'day 1 fix + test + review, day 2 checks on staging + close',
              },
              { label: 'next-major, 1 day', description: 'work on the next major version DEV-153' },
            ],
          },
        ],
      },
      exec: async (_dir, input) => ({
        content: `User has answered your questions: ${Object.entries(
          (input.answers ?? {}) as Record<string, string>,
        )
          .map(([q, a]) => `"${q}"="${a}"`)
          .join(', ')}.`,
        is_error: false,
      }),
    };
  if (text.trim() === 'ask' || text.trim() === 'ask many') {
    const questions = [
      {
        question: 'Which base branch?',
        header: 'Base branch',
        multiSelect: false,
        options: [
          { label: 'release-2.4 (Recommended)', description: 'same release branch as DEV-151' },
          { label: 'next-major', description: 'the next major version, DEV-153' },
          { label: 'main', description: 'straight from main' },
        ],
      },
    ];
    if (text.trim() === 'ask many')
      questions.push({
        question: 'Which tests should run?',
        header: 'Tests',
        multiSelect: true,
        options: [
          { label: 'Unit', description: 'flutter test' },
          { label: 'Integration', description: 'on a real device' },
        ],
      });
    return {
      name: 'AskUserQuestion',
      input: { questions },
      async exec(_dir, input) {
        const answers = (input.answers ?? {}) as Record<string, string>;
        const parts = Object.entries(answers).map(([q, a]) => `"${q}"="${a}"`);
        return {
          content: `User has answered your questions: ${parts.join(', ')}. You can now continue with the user's answers in mind.`,
          is_error: false,
        };
      },
    };
  }
  if (text.trim() === 'plan')
    return {
      name: 'TodoWrite',
      input: {
        todos: [
          { content: 'Read the auth module', status: 'completed', activeForm: 'Reading' },
          {
            content: 'Create RateLimitGuard',
            status: 'in_progress',
            activeForm: 'Creating RateLimitGuard',
          },
          { content: 'Write tests', status: 'pending', activeForm: 'Writing tests' },
        ],
      },
      exec: async () => ({ content: 'Todos updated', is_error: false }),
    };
  return null;
}
