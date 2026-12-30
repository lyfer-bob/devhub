import { useMemo } from 'react';
import { useQuery } from '@tanstack/react-query';
import { t, type Task, type TaskBoard, type TaskLink } from '@devhub/shared';
import { Icon } from '@devhub/ui';
import { api } from '../../lib/api';
import { qk } from '../../lib/query';
import { PrBadge } from '../github/PrBadge';
import { useRepoPrs } from '../github/queries';
import { useGoto } from '../../lib/goto';
import { fields, isDone, isLocked, statusMeta } from './model';
import { useBoard } from './queries';

// Cross-links: task ↔ branch ↔ Claude session ↔ API requests. A task is linked to a branch and
// a session when it was started from the Tasks page; requests are linked when their name holds
// the task ID (e.g. "DEV-142 login").

export interface LinkedTask {
  task: Task;
  /** "DEV-142", or '' when the task has no ID property. */
  code: string;
  link: TaskLink;
  /** Nothing left to do on it here: done, or with the lead. */
  finished: boolean;
}

export function taskLinkIndex(b: TaskBoard | undefined) {
  const byBranch = new Map<string, LinkedTask>();
  const bySession = new Map<string, LinkedTask>();
  if (!b?.mapping) return { byBranch, bySession };
  const tasks = new Map(b.tasks.map((t) => [t.id, t]));
  const status = statusMeta(b);
  for (const link of b.links) {
    const task = tasks.get(link.pageId);
    if (!task) continue;
    const f = fields(task, b.mapping, b.projects);
    const finished = isDone(status, f.status?.id) || isLocked(b, task);
    const lt = { task, code: f.id, link, finished };
    if (link.branch) byBranch.set(link.branch, lt);
    if (link.sessionId) bySession.set(link.sessionId, lt);
  }
  return { byBranch, bySession };
}

/** Links from the cached board (no Notion call: the board comes from SQLite). */
export function useTaskLinks() {
  const board = useBoard();
  return useMemo(() => taskLinkIndex(board.data), [board.data]);
}

/** "DEV-142 Login page" */
export const taskTitle = (lt: LinkedTask) => `${lt.code} ${lt.task.title}`.trim();

/** "◆ DEV-142 Login page" — opens the task drawer. `short`: the ID alone, beside its title. */
export function TaskChip({ lt, short = false }: { lt: LinkedTask; short?: boolean }) {
  const goto = useGoto();
  return (
    <button
      type="button"
      className="xlink"
      title={t(`Open task: ${lt.task.title}`, `เปิด task: ${lt.task.title}`)}
      data-testid="xlink-task"
      onClick={() => goto.task(lt.task.id)}
    >
      <Icon name="tasks" size={12} />
      {lt.code && <span className="mono">{lt.code}</span>}
      {!(short && lt.code) && <span className="xlink-t">{lt.task.title}</span>}
    </button>
  );
}

/** Requests in every collection whose name contains the task ID. */
function useRequestsFor(code: string) {
  return useQuery({
    queryKey: ['xlink', 'requests', code],
    enabled: code.length >= 2,
    staleTime: 30_000,
    queryFn: async () => {
      const out: { collectionId: number; id: string; name: string; method: string }[] = [];
      const needle = code.toLowerCase();
      for (const c of await api.http.collections()) {
        const tree = await api.http.tree(c.id).catch(() => null);
        const walk = (nodes: NonNullable<typeof tree>['children']) => {
          for (const n of nodes) {
            if (n.kind === 'folder') walk(n.children);
            else if (n.name.toLowerCase().includes(needle))
              out.push({ collectionId: c.id, id: n.id, name: n.name, method: n.method });
          }
        };
        if (tree) walk(tree.children);
      }
      return out.slice(0, 10);
    },
  });
}

/** Row of links shown in the task drawer. */
export function TaskRelated({ task, board }: { task: Task; board: TaskBoard }) {
  const goto = useGoto();
  const link = board.links.find((l) => l.pageId === task.id);
  const code = board.mapping ? fields(task, board.mapping, board.projects).id : '';
  const requests = useRequestsFor(code);
  const projects = useQuery({
    queryKey: ['claude', 'projects'],
    queryFn: api.claude.projects,
    enabled: !!link?.claudeProjectId,
  });
  const project = projects.data?.find((p) => p.id === link?.claudeProjectId);
  const reqs = requests.data ?? [];
  const repos = useQuery({ queryKey: qk.repos, queryFn: api.repos, enabled: !!project });
  const repoId = repos.data?.find((r) => r.path === project?.path)?.id;
  const pr = useRepoPrs(repoId).byBranch.get(link?.branch ?? '');
  if (!link?.branch && !link?.sessionId && !reqs.length) return null;
  return (
    <div className="xlinks" data-testid="task-related">
      <span className="muted" style={{ fontSize: 'var(--fs-sm)' }}>
        {t('Related', 'เกี่ยวข้อง')}
      </span>
      {link?.branch && (
        <button
          type="button"
          className="xlink"
          title={t('Open branch in Git Viewer', 'เปิด branch ใน Git Viewer')}
          disabled={!project}
          onClick={() => project && void goto.repoAt(project.path)}
        >
          <Icon name="git" size={12} />
          <span className="mono xlink-t">{link.branch}</span>
        </button>
      )}
      {pr && <PrBadge pr={pr} />}
      {link?.sessionId && link.claudeProjectId && (
        <button
          type="button"
          className="xlink"
          title={t('Open Claude session', 'เปิด Claude session')}
          onClick={() => goto.session(link.claudeProjectId!, link.sessionId!)}
        >
          <Icon name="claude" size={12} />
          <span className="xlink-t">Claude session{project ? ` · ${project.name}` : ''}</span>
        </button>
      )}
      {reqs.map((r) => (
        <button
          type="button"
          className="xlink"
          key={`${r.collectionId}:${r.id}`}
          title={t('Open request on the API page', 'เปิด request ในหน้า API')}
          onClick={() => void goto.request(r.collectionId, r.id)}
        >
          <Icon name="api" size={12} />
          <span className="mono">{r.method}</span>
          <span className="xlink-t">{r.name}</span>
        </button>
      ))}
    </div>
  );
}
