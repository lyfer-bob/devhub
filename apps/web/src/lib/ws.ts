import { ServerEvent } from '@devhub/shared';
import { httpDev, listenCore } from './transport';
import { queryClient, qk } from './query';
import { useServerStatus } from '../stores/server';

const gitListeners = new Set<(repoId: number) => void>();

/** Called when a repo's refs move (commit, checkout, fetch…). Returns an unsubscribe function. */
export function onGitChanged(fn: (repoId: number) => void): () => void {
  gitListeners.add(fn);
  return () => gitListeners.delete(fn);
}
type ClaudeEvent = Extract<ServerEvent, { type: `claude.${string}` }>;
const claudeListeners = new Set<(ev: ClaudeEvent) => void>();
/** Live Claude run events (rows, approvals, state). Returns an unsubscribe function. */
export function onClaudeEvent(fn: (ev: ClaudeEvent) => void): () => void {
  claudeListeners.add(fn);
  return () => claudeListeners.delete(fn);
}

export function handleServerEvent(ev: ServerEvent) {
  switch (ev.type) {
    case 'connections.changed':
      void queryClient.invalidateQueries({ queryKey: qk.connections });
      break;
    case 'git.changed':
      void queryClient.invalidateQueries({ queryKey: ['git', ev.repoId] });
      for (const fn of gitListeners) fn(ev.repoId);
      break;
    case 'claude.sessions':
      void queryClient.invalidateQueries({ queryKey: ['claude', 'sessions', ev.projectId] });
      for (const fn of claudeListeners) fn(ev);
      break;
    case 'dashboard.changed':
      void queryClient.invalidateQueries({ queryKey: ['dashboard'] });
      break;
    case 'calendar.changed':
      void queryClient.invalidateQueries({ queryKey: ['calendar'] });
      break;
    case 'telegram.changed':
      void queryClient.invalidateQueries({ queryKey: ['telegram'] });
      break;
    case 'tasks.changed':
      void queryClient.invalidateQueries({ queryKey: ['tasks', 'board'] });
      void queryClient.invalidateQueries({ queryKey: ['dashboard'] });
      break;
    case 'claude.run':
    case 'claude.item':
    case 'claude.approval':
      for (const fn of claudeListeners) fn(ev);
      break;
    default:
      break;
  }
}

let listening = false;

/** Core events: over IPC in the app; over the dev-only WebSocket in a dev/test browser. */
export function connectEvents() {
  if ((import.meta.env.DEV || import.meta.env.MODE === 'perf') && httpDev()) {
    void import('./devhttp').then((m) => m.connectSocket(handleServerEvent));
    return;
  }
  if (listening) return;
  listening = true;
  useServerStatus.getState().set('online');
  void listenCore((payload) => {
    const parsed = ServerEvent.safeParse(payload);
    if (parsed.success) handleServerEvent(parsed.data);
  });
}
