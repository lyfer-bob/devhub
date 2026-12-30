// The Claude sidecar: the only Node code at run time. It hosts the Claude Agent
// SDK (TypeScript only) and nothing else: no HTTP, no database, no keychain. The Rust core talks
// to it over stdin/stdout, one JSON object per line:
//
//   core → sidecar   {id, method, params}            calls (answered with {id, result} / {id, error})
//                    {reply, result}                 answers to the sidecar's own questions
//   sidecar → core   {event: 'ready' | 'message' | 'end' | 'abort', …}
//                    {ask, method: 'guard' | 'canUseTool', params}
//
// Every tool call is checked by the core (deny rules, approvals); the sidecar decides nothing.
import type {
  CanUseTool,
  EffortLevel,
  HookCallback,
  Options,
  PermissionResult,
  SDKUserMessage,
} from '@anthropic-ai/claude-agent-sdk';
import type { ClaudePermissionMode } from './modes';
import type { ClaudeSdk, QueryLike } from './sdk';
import { fileStore, lines } from './transcript';

type Json = Record<string, unknown>;

/** Writes one line; stdout carries only protocol lines. */
function out(msg: Json) {
  process.stdout.write(`${JSON.stringify(msg)}\n`);
}

// Anything the SDK or a dependency prints must not corrupt the protocol stream.
console.log = console.info = console.warn = console.debug = () => {};

let asks = 0;
const waiting = new Map<number, (v: unknown) => void>();
function ask<T>(method: string, params: Json, onAbort?: (k: number) => void): Promise<T> {
  const k = ++asks;
  onAbort?.(k);
  return new Promise<T>((resolve) => {
    waiting.set(k, resolve as (v: unknown) => void);
    out({ ask: k, method, params });
  });
}

class InputQueue implements AsyncIterable<SDKUserMessage> {
  private buf: SDKUserMessage[] = [];
  private wake: (() => void) | null = null;
  private done = false;
  push(m: SDKUserMessage) {
    this.buf.push(m);
    this.wake?.();
  }
  end() {
    this.done = true;
    this.wake?.();
  }
  async *[Symbol.asyncIterator]() {
    for (;;) {
      if (this.buf.length) yield this.buf.shift()!;
      else if (this.done) return;
      else await new Promise<void>((r) => (this.wake = r));
      this.wake = null;
    }
  }
}

type ImageType = 'image/png' | 'image/jpeg' | 'image/gif' | 'image/webp';
/** Attached images go in the message itself; the text lists every attached file's path. */
const userMessage = (text: string, images: unknown): SDKUserMessage => ({
  type: 'user',
  message: {
    role: 'user',
    content:
      Array.isArray(images) && images.length
        ? [
            ...(images as { mediaType: ImageType; data: string }[]).map((i) => ({
              type: 'image' as const,
              source: { type: 'base64' as const, media_type: i.mediaType, data: i.data },
            })),
            { type: 'text' as const, text },
          ]
        : text,
  },
  parent_tool_use_id: null,
  origin: { kind: 'human' },
});

interface Live {
  q: QueryLike;
  input: InputQueue;
}
const runs = new Map<string, Live>();

/** Never bypassPermissions (security rule 3): the core sends only these. */
const MODES = new Set<ClaudePermissionMode>(['default', 'acceptEdits', 'plan', 'auto']);

/** SDK-level deny rules as well; the core's guard hook is authoritative. */
const DISALLOWED_TOOLS = [
  'Bash(rm -rf:*)',
  'Bash(rm -fr:*)',
  'Bash(git push --force:*)',
  'Bash(git push -f:*)',
  'Read(**/.env)',
  'Edit(**/.env)',
  'Write(**/.env)',
];

/**
 * SDK errors the user can act on (the core also checks the version up front). Always English:
 * the core recognises this exact text (`claude/sidecar.rs` `CLI_TOO_OLD`) and shows it in the
 * user's language.
 */
function friendly(msg: string): string {
  if (/does not honor onFailure|claude code (is )?(too old|outdated)/i.test(msg))
    return 'Claude Code on this machine is too old for DevHub — open Terminal, run `claude update`, then try again';
  return msg;
}

/** The model and effort the next message will use, as Claude Code itself reports them. */
async function applied(q: QueryLike): Promise<{ model: string | null; effort: string | null }> {
  const a = (await q.getSettings?.().catch(() => undefined))?.applied;
  return { model: a?.model ?? null, effort: a?.effort ?? null };
}

/** The models to choose from. Starts Claude Code without a prompt, so no model is called. */
async function models(sdk: ClaudeSdk, p: Json) {
  const o = (p.options ?? {}) as { cwd: string; apiKey?: string; claudePath?: string };
  const input = new InputQueue();
  const q = sdk.query({ prompt: input, options: { ...common(o), persistSession: false } });
  // The stream has to be read for the control calls to be answered.
  void (async () => {
    try {
      for await (const m of q) void m;
    } catch {
      /* closed below */
    }
  })();
  try {
    return { models: await q.supportedModels(), current: await applied(q) };
  } finally {
    input.end();
    q.close();
  }
}

/** Longest wait for one text (the core gives up a little later). */
const TEXT_MS = 120_000;

/**
 * One answer to one prompt, about text DevHub collected (the daily report). Others can write in
 * that text, so Claude gets nothing to act with: no tools, no MCP servers, no settings, no saved
 * session, and a hook that refuses any tool call all the same.
 */
async function text(sdk: ClaudeSdk, p: Json) {
  const o = (p.options ?? {}) as { cwd: string; apiKey?: string; claudePath?: string };
  const refuse: HookCallback = async () => ({
    hookSpecificOutput: {
      hookEventName: 'PreToolUse',
      permissionDecision: 'deny',
      permissionDecisionReason: 'no tools here',
    },
  });
  const input = new InputQueue();
  const q = sdk.query({
    prompt: input,
    options: {
      ...common(o),
      settingSources: [],
      tools: [],
      mcpServers: {},
      strictMcpConfig: true,
      persistSession: false,
      maxTurns: 1,
      model: String(p.model),
      permissionMode: 'default',
      canUseTool: async () => ({ behavior: 'deny', message: 'no tools here' }),
      hooks: { PreToolUse: [{ hooks: [refuse], onFailure: 'block' }] },
      systemPrompt: String(p.system),
    },
  });
  const timer = setTimeout(() => q.close(), TEXT_MS);
  try {
    input.push(userMessage(String(p.prompt), null));
    for await (const m of q) {
      if (m.type !== 'result') continue;
      if (m.subtype === 'success' && !m.is_error) return m.result;
      throw new Error(m.subtype === 'success' ? m.result : m.subtype);
    }
    throw new Error('no answer');
  } catch (err) {
    throw new Error(friendly(err instanceof Error ? err.message : String(err)), { cause: err });
  } finally {
    clearTimeout(timer);
    input.end();
    q.close();
  }
}

/** Claude Code alone sometimes writes its questions as a numbered list, which nobody can press. */
const ASKING = `You are running inside DevHub, a desktop app. The user may also be answering from a phone.
When the user has to decide, choose or confirm something, ask with the AskUserQuestion tool, which shows buttons. Do not end a turn with questions or numbered choices written as text.
Say what the user needs to know in your message first, then ask. Give each question 2-4 short options, with the one you recommend first and "(Recommended)" at the end of its label, and say in each description what it means or costs. Ask up to 4 questions in one call. The app adds a field for another answer by itself.
Do not ask what the code, the docs or the rules of the project already answer.`;

/** Options shared by runs and the model list: same folder, settings, login and binary. */
const common = (o: { cwd: string; apiKey?: string; claudePath?: string }): Options => ({
  cwd: o.cwd,
  // Same settings as Claude Code in the terminal (CLAUDE.md, permissions, MCP).
  settingSources: ['user', 'project', 'local'],
  // API-key mode: the key comes from the core (keychain) for this run only.
  ...(o.apiKey ? { env: { ...process.env, ANTHROPIC_API_KEY: o.apiKey } } : {}),
  ...(o.claudePath ? { pathToClaudeCodeExecutable: o.claudePath } : {}),
  stderr: () => {
    /* Claude Code's stderr can contain paths and prompts; keep it out of every log. */
  },
});

function start(sdk: ClaudeSdk, p: Json) {
  const runId = String(p.runId);
  const o = (p.options ?? {}) as {
    cwd: string;
    resume?: string;
    forkSession?: boolean;
    permissionMode: ClaudePermissionMode;
    apiKey?: string;
    /** The machine's own Claude Code binary (found by the core on PATH). */
    claudePath?: string;
    model?: string;
    effort?: EffortLevel;
    /** The folder with the user's attached files. */
    additionalDirectories?: string[];
  };
  if (!MODES.has(o.permissionMode)) throw new Error('permission mode not allowed');
  const guard: HookCallback = async (input) => {
    if (input.hook_event_name !== 'PreToolUse') return {};
    const r = await ask<{ deny: string | null; ask?: string | null }>('guard', {
      runId,
      tool: input.tool_name,
      input: input.tool_input ?? {},
      toolUseId: input.tool_use_id ?? null,
    });
    if (r?.deny)
      return {
        hookSpecificOutput: {
          hookEventName: 'PreToolUse',
          permissionDecision: 'deny',
          permissionDecisionReason: r.deny,
        },
      };
    // DevHub could not tell what the command runs: the user decides (never sent in Auto mode).
    if (r?.ask)
      return {
        hookSpecificOutput: {
          hookEventName: 'PreToolUse',
          permissionDecision: 'ask',
          permissionDecisionReason: r.ask,
        },
      };
    return {};
  };
  const canUseTool: CanUseTool = (tool, input, opts) =>
    ask<PermissionResult>(
      'canUseTool',
      {
        runId,
        tool,
        input,
        title: opts.title ?? null,
        toolUseId: opts.toolUseID ?? null,
        decisionReason: opts.decisionReason ?? null,
        suggestions: opts.suggestions ?? [],
      },
      (k) => opts.signal.addEventListener('abort', () => out({ event: 'abort', runId, ask: k })),
    );
  const options: Options = {
    ...common(o),
    ...(o.model ? { model: o.model } : {}),
    ...(o.effort ? { effort: o.effort } : {}),
    ...(o.resume ? { resume: o.resume } : {}),
    ...(o.resume && o.forkSession ? { forkSession: true } : {}),
    permissionMode: o.permissionMode,
    canUseTool,
    disallowedTools: DISALLOWED_TOOLS,
    hooks: { PreToolUse: [{ hooks: [guard], onFailure: 'block' }] },
    includePartialMessages: true,
    // The likely next prompt, after each turn (off when the user's own settings turn it off).
    promptSuggestions: true,
    ...(o.additionalDirectories ? { additionalDirectories: o.additionalDirectories } : {}),
    systemPrompt: { type: 'preset', preset: 'claude_code', append: ASKING },
  };
  const input = new InputQueue();
  const q = sdk.query({ prompt: input, options });
  runs.set(runId, { q, input });
  input.push(userMessage(String(p.prompt ?? ''), p.images));
  void (async () => {
    try {
      for await (const m of q) {
        out({ event: 'message', runId, message: m });
        // Claude Code can change the model itself (a limit, a fallback): report it each turn.
        if ((m.type === 'system' && m.subtype === 'init') || m.type === 'result')
          void applied(q).then((a) =>
            out({ event: 'message', runId, message: { type: 'devhub_model', ...a } }),
          );
      }
      out({ event: 'end', runId });
    } catch (err) {
      out({
        event: 'end',
        runId,
        error: friendly(err instanceof Error ? err.message : String(err)),
      });
    } finally {
      runs.delete(runId);
    }
  })();
}

const live = (p: Json) => {
  const r = runs.get(String(p.runId));
  if (!r) throw new Error('run not found');
  return r;
};

async function call(sdk: ClaudeSdk, method: string, p: Json): Promise<unknown> {
  const dir = String(p.dir ?? '');
  switch (method) {
    case 'listSessions':
      return sdk.listSessions({ dir, limit: Number(p.limit ?? 200) });
    case 'getSessionMessages':
      return sdk.getSessionMessages(String(p.sessionId), {
        dir,
        // A big file, found by the core: read without its pictures.
        ...(typeof p.file === 'string' ? { sessionStore: fileStore(p.file) } : {}),
      });
    case 'renameSession':
      return sdk.renameSession(String(p.sessionId), String(p.title), { dir });
    case 'tagSession':
      return sdk.tagSession(String(p.sessionId), (p.tag as string | null) ?? null, { dir });
    case 'forkSession':
      return sdk.forkSession(String(p.sessionId), { dir });
    case 'start':
      return start(sdk, p);
    case 'send':
      return live(p).input.push(userMessage(String(p.text ?? ''), p.images));
    case 'setMode': {
      const mode = p.mode as ClaudePermissionMode;
      if (!MODES.has(mode)) throw new Error('permission mode not allowed');
      return live(p).q.setPermissionMode(mode);
    }
    case 'text':
      return text(sdk, p);
    case 'models':
      return models(sdk, p);
    case 'setModel': {
      const { q } = live(p);
      if (typeof p.model === 'string') await q.setModel(p.model);
      if (p.effort !== undefined)
        await q.applyFlagSettings({ effortLevel: p.effort as EffortLevel | null });
      return applied(q);
    }
    case 'interrupt':
      return live(p).q.interrupt();
    case 'stopTask':
      return live(p).q.stopTask(String(p.taskId));
    case 'close': {
      const r = runs.get(String(p.runId));
      r?.input.end();
      r?.q.close();
      runs.delete(String(p.runId));
      return null;
    }
    default:
      throw new Error(`unknown method ${method}`);
  }
}

export async function main() {
  // DEVHUB_CLAUDE_FAKE=1 (tests, E2E): a scripted agent that never calls a model.
  const sdk: ClaudeSdk = process.env.DEVHUB_CLAUDE_FAKE
    ? (await import('./fake-sdk')).createFakeSdk({ seedTerminalSession: true })
    : await (await import('./sdk')).loadRealSdk();
  const onLine = (line: string) => {
    let msg: Json;
    try {
      msg = JSON.parse(line) as Json;
    } catch {
      return;
    }
    if (typeof msg.reply === 'number') {
      const w = waiting.get(msg.reply);
      waiting.delete(msg.reply);
      w?.(msg.result);
      return;
    }
    const id = msg.id;
    Promise.resolve()
      .then(() => call(sdk, String(msg.method), (msg.params ?? {}) as Json))
      .then(
        (result) => out({ id, result: result ?? null }),
        (err: unknown) => out({ id, error: err instanceof Error ? err.message : String(err) }),
      );
  };
  out({ event: 'ready' });
  for await (const line of lines(process.stdin)) onLine(line);
  // The core went away: stop every run and exit.
  for (const r of runs.values()) r.q.close();
  process.exit(0);
}

void main();
