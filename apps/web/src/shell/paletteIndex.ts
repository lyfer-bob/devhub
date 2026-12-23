import { useQuery } from '@tanstack/react-query';
import { dateFormat, t, type HttpMethod, type TaskBoard, type TreeNode } from '@devhub/shared';
import { api } from '../lib/api';
import { fields } from '../features/tasks/model';

// What Cmd+K can find besides pages and commands. Built in one background fetch (cached by
// the core, so it is quick) and kept for 30 s; the palette opens at once with pages and
// commands and adds these when they arrive.

export type IndexItem =
  | { kind: 'task'; id: string; title: string; sub: string }
  | {
      kind: 'request';
      collectionId: number;
      id: string;
      title: string;
      sub: string;
      method: HttpMethod;
    }
  | { kind: 'session'; projectId: number; id: string; title: string; sub: string }
  | { kind: 'meeting'; id: string; title: string; sub: string; url: string | null }
  | { kind: 'repo'; id: number; title: string; sub: string };

const MAX_SESSIONS_PER_PROJECT = 15;

function taskItems(b: TaskBoard): IndexItem[] {
  if (!b.mapping) return [];
  return b.tasks.map((task) => {
    const f = fields(task, b.mapping!, b.projects);
    return {
      kind: 'task',
      id: task.id,
      title: task.title || t('(untitled)', '(ไม่มีชื่อ)'),
      sub: [f.id, f.status?.name, f.projectLabel].filter(Boolean).join(' · '),
    };
  });
}

function requestItems(cid: number, cname: string, nodes: TreeNode[], path: string[]): IndexItem[] {
  return nodes.flatMap((n) =>
    n.kind === 'folder'
      ? requestItems(cid, cname, n.children, [...path, n.name])
      : [
          {
            kind: 'request' as const,
            collectionId: cid,
            id: n.id,
            title: n.name,
            method: n.method,
            sub: [cname, ...path].join(' / '),
          },
        ],
  );
}

const WHEN = {
  weekday: 'short',
  day: 'numeric',
  month: 'short',
  hour: '2-digit',
  minute: '2-digit',
} as const;

async function buildIndex(): Promise<IndexItem[]> {
  const settled = await Promise.allSettled([
    api.tasks.board().then(taskItems),
    api.http
      .collections()
      .then(async (cs) =>
        (
          await Promise.allSettled(
            cs.map(async (c) =>
              requestItems(c.id, c.name, (await api.http.tree(c.id)).children, []),
            ),
          )
        ).flatMap((r) => (r.status === 'fulfilled' ? r.value : [])),
      ),
    api.claude.projects().then(async (ps) =>
      (
        await Promise.allSettled(
          ps.map(async (p) =>
            (await api.claude.sessions(p.id))
              .slice(0, MAX_SESSIONS_PER_PROJECT)
              .map((s): IndexItem => ({
                kind: 'session',
                projectId: p.id,
                id: s.id,
                title: s.title,
                sub: [p.name, s.gitBranch].filter(Boolean).join(' · '),
              })),
          ),
        )
      ).flatMap((r) => (r.status === 'fulfilled' ? r.value : [])),
    ),
    api.calendar.state().then((c) => {
      const from = Date.now() - 2 * 3600_000;
      const to = Date.now() + 7 * 86400_000;
      return c.events
        .filter((e) => {
          const t = Date.parse(e.start);
          return !e.allDay && t >= from && t <= to;
        })
        .map((e): IndexItem => ({
          kind: 'meeting',
          id: e.id,
          title: e.title,
          sub: dateFormat(WHEN).format(new Date(e.start)) + (e.meetUrl ? ' · Meet' : ''),
          url: e.meetUrl && /^https:\/\/meet\.google\.com\//.test(e.meetUrl) ? e.meetUrl : null,
        }));
    }),
    api
      .repos()
      .then((rs) =>
        rs.map((r): IndexItem => ({ kind: 'repo', id: r.id, title: r.name, sub: r.path })),
      ),
  ]);
  return settled.flatMap((r) => (r.status === 'fulfilled' ? r.value : []));
}

export const PALETTE_INDEX_KEY = ['palette', 'index'] as const;

export function usePaletteIndex(enabled: boolean) {
  return useQuery({
    queryKey: PALETTE_INDEX_KEY,
    queryFn: buildIndex,
    enabled,
    staleTime: 30_000,
    gcTime: 10 * 60_000,
  });
}
