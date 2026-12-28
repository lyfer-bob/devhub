import type {
  EffortLevel,
  ModelInfo,
  Options,
  SDKMessage,
  SDKSessionInfo,
  SDKUserMessage,
  SessionMessage,
  SessionStore,
} from '@anthropic-ai/claude-agent-sdk';
import type { ClaudePermissionMode } from './modes';

/** The part of the SDK's Query object the sidecar uses. */
export interface QueryLike extends AsyncIterable<SDKMessage> {
  interrupt(): Promise<unknown>;
  /** Stops one background task (command or subagent). */
  stopTask(taskId: string): Promise<unknown>;
  setPermissionMode(mode: ClaudePermissionMode): Promise<unknown>;
  /** The models this Claude Code login can use. Asks Claude Code, never a model. */
  supportedModels(): Promise<ModelInfo[]>;
  setModel(model?: string): Promise<void>;
  applyFlagSettings(s: { effortLevel?: EffortLevel | null }): Promise<void>;
  /** What the next message will run with. In the SDK at run time but not in its types. */
  getSettings?(): Promise<{ applied?: { model?: string | null; effort?: string | null } }>;
  close(): void;
}
export type QueryFn = (p: { prompt: AsyncIterable<SDKUserMessage>; options: Options }) => QueryLike;

/** The SDK functions DevHub uses. Tests and E2E pass a scripted fake. */
export interface ClaudeSdk {
  query: QueryFn;
  listSessions(o: { dir: string; limit?: number }): Promise<SDKSessionInfo[]>;
  getSessionMessages(
    id: string,
    o: { dir: string; sessionStore?: SessionStore },
  ): Promise<SessionMessage[]>;
  renameSession(id: string, title: string, o: { dir: string }): Promise<void>;
  tagSession(id: string, tag: string | null, o: { dir: string }): Promise<void>;
  forkSession(id: string, o: { dir: string }): Promise<{ sessionId: string }>;
}

export async function loadRealSdk(): Promise<ClaudeSdk> {
  const sdk = await import('@anthropic-ai/claude-agent-sdk');
  return {
    query: sdk.query as unknown as QueryFn,
    listSessions: sdk.listSessions,
    getSessionMessages: sdk.getSessionMessages,
    renameSession: sdk.renameSession,
    tagSession: sdk.tagSession,
    forkSession: sdk.forkSession,
  };
}
