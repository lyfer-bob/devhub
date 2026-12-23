import { z } from 'zod';
import { t } from './i18n.ts';

/** Order used by the Connections page and the Setup wizard. */
export const CONNECTION_IDS = ['notion', 'google', 'github', 'claude', 'telegram'] as const;
export const ConnectionId = z.enum(CONNECTION_IDS);
export type ConnectionId = z.infer<typeof ConnectionId>;

export const ConnectionState = z.enum(['off', 'pending', 'on']);
export type ConnectionState = z.infer<typeof ConnectionState>;

export const ClaudeMode = z.enum(['local', 'api']);
export type ClaudeMode = z.infer<typeof ClaudeMode>;

/**
 * What the UI is allowed to know about a connection. Never contains a secret:
 * only state plus non-secret display info (security rule 1).
 */
export const ConnectionStatus = z.object({
  id: ConnectionId,
  state: ConnectionState,
  /** Non-secret label such as an account name or "token ••••a7f2". */
  account: z.string().nullable(),
  /** True once the core has actually called the service with the credential. */
  verified: z.boolean(),
  updatedAt: z.string().nullable(),
  /** Claude only. */
  claudeMode: ClaudeMode.optional(),
  /** Claude only: Claude Code CLI found on this machine. */
  claudeLocal: z.boolean().optional(),
});
export type ConnectionStatus = z.infer<typeof ConnectionStatus>;

export const ConnectionList = z.array(ConnectionStatus);

/** `POST /connections/:id/test`: what the service said and how long it took. */
export const ConnectionTest = z.object({ detail: z.string(), ms: z.number() });

/** Body for services that use a pasted token (Notion, Telegram, Claude API key). */
export const SaveTokenBody = z.object({
  token: z
    .string()
    .trim()
    .min(8, { error: () => t('Token is too short', 'token สั้นเกินไป') })
    .max(4096),
});
export type SaveTokenBody = z.infer<typeof SaveTokenBody>;

export function isConnected(c: ConnectionStatus): boolean {
  if (c.id === 'claude') return c.claudeMode === 'local' ? !!c.claudeLocal : c.state === 'on';
  return c.state === 'on';
}
